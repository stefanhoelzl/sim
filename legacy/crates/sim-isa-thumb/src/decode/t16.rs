//! 16-bit encodings (DDI0553 rB.z §C2.2 p.479-488). Inside an IT block, data-processing instructions other
//! than `CMP`/`CMN`/`TST` do not set flags.

use sim_types::Size;

use super::{bit, field, imm_shift, is_pc, low8, low16, reg, sext, unless};
use crate::ids::Gpr;
use crate::instr::{
    Access, Address, BitsOp, DataProc, DpOp, Extend, ExtendFrom, Hint, Instr, Offset, Operand,
    Shift, ShiftKind,
};
use crate::it::Cond;

pub(super) fn decode(h: u32, in_it: bool) -> Instr {
    match field(h, 15, 12) {
        0b0000 | 0b0001 => shift_add_sub(h, in_it),
        0b0010 | 0b0011 => imm8(h, in_it),
        0b0100 => match field(h, 11, 10) {
            0b00 => alu(h, in_it),
            0b01 => special(h),
            _ => Instr::Load {
                access: access(Size::Word, false),
                rt: low(h, 8),
                addr: Address::offset(Gpr::PC, (field(h, 7, 0) * 4).cast_signed()),
            },
        },
        0b0101 => reg_offset(h),
        0b0110..=0b1000 => imm5(h),
        0b1001 => sp_relative(h),
        0b1010 => adr_add_sp(h),
        0b1011 => misc(h, in_it),
        0b1100 => multiple(h),
        0b1101 => cond_branch_svc(h),
        _ => Instr::B {
            cond: None,
            offset: sext(field(h, 10, 0) << 1, 12),
        },
    }
}

const fn low(h: u32, lo: u32) -> Gpr {
    Gpr::new(field(h, lo + 2, lo))
}

const fn imm(value: u32) -> Operand {
    Operand::Imm { value, carry: None }
}

const fn dp(op: DpOp, flags: bool, rd: Gpr, rn: Gpr, op2: Operand) -> Instr {
    Instr::Dp(DataProc {
        op,
        flags,
        rd,
        rn,
        op2,
    })
}

/// Shift (immediate), add, subtract (C2.2.1).
fn shift_add_sub(h: u32, in_it: bool) -> Instr {
    let (rd, rm, s) = (low(h, 0), low(h, 3), !in_it);
    let imm5 = field(h, 10, 6);
    match field(h, 12, 9) {
        0b1100 => dp(DpOp::Add, s, rd, rm, Operand::Reg(low(h, 6), Shift::NONE)),
        0b1101 => dp(DpOp::Sub, s, rd, rm, Operand::Reg(low(h, 6), Shift::NONE)),
        0b1110 => dp(DpOp::Add, s, rd, rm, imm(field(h, 8, 6))),
        0b1111 => dp(DpOp::Sub, s, rd, rm, imm(field(h, 8, 6))),
        // MOVS Rd, Rm (LSL #0) is UNPREDICTABLE inside an IT block (MOV (register) T2).
        _ if field(h, 12, 11) == 0 && imm5 == 0 && in_it => Instr::Undefined,
        _ => dp(
            DpOp::Mov,
            s,
            rd,
            rm,
            Operand::Reg(rm, imm_shift(field(h, 12, 11), imm5)),
        ),
    }
}

/// `MOV`/`CMP`/`ADD`/`SUB` with an 8-bit immediate.
fn imm8(h: u32, in_it: bool) -> Instr {
    let rdn = low(h, 8);
    let op2 = imm(field(h, 7, 0));
    let op = match field(h, 12, 11) {
        0 => DpOp::Mov,
        1 => return dp(DpOp::Cmp, true, rdn, rdn, op2),
        2 => DpOp::Add,
        _ => DpOp::Sub,
    };
    dp(op, !in_it, rdn, rdn, op2)
}

/// Data processing on two low registers (C2.2.2).
fn alu(h: u32, in_it: bool) -> Instr {
    let (rdn, rm, s) = (low(h, 0), low(h, 3), !in_it);
    let reg = Operand::Reg(rm, Shift::NONE);
    let shifted = |kind| Operand::RegShifted {
        rm: rdn,
        kind,
        rs: rm,
    };
    match field(h, 9, 6) {
        0b0000 => dp(DpOp::And, s, rdn, rdn, reg),
        0b0001 => dp(DpOp::Eor, s, rdn, rdn, reg),
        0b0010 => dp(DpOp::Mov, s, rdn, rdn, shifted(ShiftKind::Lsl)),
        0b0011 => dp(DpOp::Mov, s, rdn, rdn, shifted(ShiftKind::Lsr)),
        0b0100 => dp(DpOp::Mov, s, rdn, rdn, shifted(ShiftKind::Asr)),
        0b0101 => dp(DpOp::Adc, s, rdn, rdn, reg),
        0b0110 => dp(DpOp::Sbc, s, rdn, rdn, reg),
        0b0111 => dp(DpOp::Mov, s, rdn, rdn, shifted(ShiftKind::Ror)),
        0b1000 => dp(DpOp::Tst, true, rdn, rdn, reg),
        0b1001 => dp(DpOp::Rsb, s, rdn, rm, imm(0)),
        0b1010 => dp(DpOp::Cmp, true, rdn, rdn, reg),
        0b1011 => dp(DpOp::Cmn, true, rdn, rdn, reg),
        0b1100 => dp(DpOp::Orr, s, rdn, rdn, reg),
        0b1101 => Instr::Mul {
            flags: s,
            rd: rdn,
            rn: rm,
            rm: rdn,
        },
        0b1110 => dp(DpOp::Bic, s, rdn, rdn, reg),
        _ => dp(DpOp::Mvn, s, rdn, rdn, reg),
    }
}

/// Special data instructions and branch and exchange (C2.2.3).
fn special(h: u32) -> Instr {
    let rdn = Gpr::new(u32::from(bit(h, 7)) << 3 | field(h, 2, 0));
    let rm = reg(h, 3);
    let op2 = Operand::Reg(rm, Shift::NONE);
    match field(h, 9, 8) {
        0b00 => unless(is_pc(rdn) && is_pc(rm), dp(DpOp::Add, false, rdn, rdn, op2)),
        0b01 => unless(
            (rdn.index() < 8 && rm.index() < 8) || is_pc(rdn) || is_pc(rm),
            dp(DpOp::Cmp, true, rdn, rdn, op2),
        ),
        0b10 => dp(DpOp::Mov, false, rdn, rdn, op2),
        _ if bit(h, 7) => unless(is_pc(rm), Instr::Blx { rm }),
        _ => Instr::Bx { rm },
    }
}

const fn access(size: Size, signed: bool) -> Access {
    Access {
        size,
        signed,
        unpriv: false,
    }
}

/// Load/store with register offset (C2.2.4).
fn reg_offset(h: u32) -> Instr {
    let (rt, rn, rm) = (low(h, 0), low(h, 3), low(h, 6));
    let addr = Address {
        rn,
        offset: Offset::Reg { rm, shift: 0 },
        index: true,
        wback: false,
    };
    let (load, size, signed) = match field(h, 11, 9) {
        0b000 => (false, Size::Word, false),
        0b001 => (false, Size::Half, false),
        0b010 => (false, Size::Byte, false),
        0b011 => (true, Size::Byte, true),
        0b100 => (true, Size::Word, false),
        0b101 => (true, Size::Half, false),
        0b110 => (true, Size::Byte, false),
        _ => (true, Size::Half, true),
    };
    single(load, access(size, signed), rt, addr)
}

const fn single(load: bool, access: Access, rt: Gpr, addr: Address) -> Instr {
    if load {
        Instr::Load { access, rt, addr }
    } else {
        Instr::Store { access, rt, addr }
    }
}

/// Load/store word/byte/halfword with a 5-bit immediate (C2.2.5, C2.2.6).
fn imm5(h: u32) -> Instr {
    let size = match field(h, 15, 12) {
        0b0110 => Size::Word,
        0b0111 => Size::Byte,
        _ => Size::Half,
    };
    let offset = field(h, 10, 6) * size.bytes();
    let addr = Address::offset(low(h, 3), offset.cast_signed());
    single(bit(h, 11), access(size, false), low(h, 0), addr)
}

/// SP-relative load/store (C2.2.7).
fn sp_relative(h: u32) -> Instr {
    let addr = Address::offset(Gpr::SP, (field(h, 7, 0) * 4).cast_signed());
    single(bit(h, 11), access(Size::Word, false), low(h, 8), addr)
}

/// `ADR` and `ADD Rd, SP, #imm` (C2.2.8).
fn adr_add_sp(h: u32) -> Instr {
    let (rd, offset) = (low(h, 8), field(h, 7, 0) * 4);
    if bit(h, 11) {
        dp(DpOp::Add, false, rd, Gpr::SP, imm(offset))
    } else {
        Instr::Adr {
            rd,
            offset: offset.cast_signed(),
        }
    }
}

/// Miscellaneous 16-bit instructions (C2.2.9).
fn misc(h: u32, in_it: bool) -> Instr {
    match field(h, 11, 8) {
        0b0000 => sp_adjust(h),
        0b0010 => extend(h),
        0b0100 | 0b0101 => push_pop(false, h),
        0b0110 if field(h, 7, 5) == 0b011 => Instr::Cps {
            disable: bit(h, 4),
            i: bit(h, 1),
            f: bit(h, 0),
        },
        0b1010 => reverse(h),
        0b1100 | 0b1101 => push_pop(true, h),
        0b1110 => Instr::Bkpt {
            imm: low8(field(h, 7, 0)),
        },
        0b1111 => it_hint(h, in_it),
        op if op & 0b0101 == 0b0001 => Instr::Cbz {
            nonzero: bit(h, 11),
            rn: low(h, 0),
            offset: u32::from(bit(h, 9)) << 6 | field(h, 7, 3) << 1,
        },
        _ => Instr::Undefined,
    }
}

fn sp_adjust(h: u32) -> Instr {
    let op = if bit(h, 7) { DpOp::Sub } else { DpOp::Add };
    dp(op, false, Gpr::SP, Gpr::SP, imm(field(h, 6, 0) * 4))
}

fn extend(h: u32) -> Instr {
    let from = if bit(h, 6) {
        ExtendFrom::Byte
    } else {
        ExtendFrom::Half
    };
    Instr::Extend(Extend {
        signed: !bit(h, 7),
        from,
        rd: low(h, 0),
        rn: None,
        rm: low(h, 3),
        rot: 0,
    })
}

fn reverse(h: u32) -> Instr {
    let op = match field(h, 7, 6) {
        0b00 => BitsOp::Rev,
        0b01 => BitsOp::Rev16,
        0b11 => BitsOp::Revsh,
        _ => return Instr::Undefined,
    };
    Instr::Bits {
        op,
        rd: low(h, 0),
        rm: low(h, 3),
    }
}

/// `PUSH` (`pop` = false: STMDB SP!) and `POP` (LDM SP!); bit 8 adds LR / PC.
fn push_pop(pop: bool, h: u32) -> Instr {
    let extra = u32::from(bit(h, 8)) << if pop { 15 } else { 14 };
    let regs = low16(field(h, 7, 0) | extra);
    if pop {
        Instr::LoadMultiple {
            rn: Gpr::SP,
            regs,
            wback: true,
            before: false,
        }
    } else {
        Instr::StoreMultiple {
            rn: Gpr::SP,
            regs,
            wback: true,
            before: true,
        }
    }
}

/// `IT` and the hints (C2.2.9.4).
fn it_hint(h: u32, in_it: bool) -> Instr {
    let (firstcond, mask) = (field(h, 7, 4), field(h, 3, 0));
    if mask != 0 {
        // firstcond 1111, or AL with a mask that is not "T" only: CONSTRAINED UNPREDICTABLE (C2.4.66).
        let bad_cond = firstcond == 0b1111 || (firstcond == 0b1110 && mask.count_ones() != 1);
        return unless(bad_cond || in_it, Instr::It { state: low8(h) });
    }
    Instr::Hint(match firstcond {
        2 => Hint::Wfe,
        3 => Hint::Wfi,
        4 => Hint::Sev,
        _ => Hint::Nop,
    })
}

/// `LDM`/`STM` (C2.2.10): `STM` always writes back; `LDM` writes back unless the base is in the list.
fn multiple(h: u32) -> Instr {
    let rn = low(h, 8);
    let regs = low16(field(h, 7, 0));
    if bit(h, 11) {
        Instr::LoadMultiple {
            rn,
            regs,
            wback: regs & (1 << rn.index()) == 0,
            before: false,
        }
    } else {
        Instr::StoreMultiple {
            rn,
            regs,
            wback: true,
            before: false,
        }
    }
}

/// `B<cond>` T1, `UDF` T1, `SVC` (C2.2.11).
fn cond_branch_svc(h: u32) -> Instr {
    match Cond::new(field(h, 11, 8)) {
        Some(cond) => Instr::B {
            cond: Some(cond),
            offset: sext(field(h, 7, 0) << 1, 9),
        },
        None if bit(h, 8) => Instr::Svc,
        None => Instr::Undefined,
    }
}
