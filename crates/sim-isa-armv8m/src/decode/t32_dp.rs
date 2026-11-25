//! 32-bit data processing: shifted register [DDI0553 rB.z §C2.3.3 p.508], modified immediate [DDI0553 rB.z §C2.3.5
//! p.514], plain binary immediate [DDI0553 rB.z §C2.3.6 p.514], and register [DDI0553 rB.z §C2.3.8 p.522]. `w` is hw1:hw2.

use super::{bad, bit, field, imm_shift, is_pc, low8, low16, reg, unless};
use crate::instr::{
    BitExtract, BitsOp, DataProc, DpOp, Extend, ExtendFrom, Instr, Operand, Parallel, ParallelKind,
    ParallelOp, Pkh, QArith, Reg, Sat, Shift, ShiftKind,
};

/// The shared opcode table of the shifted-register and modified-immediate forms; `None` = undefined.
/// Test forms (Rd = PC with S) and MOV/MVN (Rn = PC) are resolved here.
fn dp_op(op: u32, s: bool, rd: Reg, rn: Reg) -> Option<DpOp> {
    let test = is_pc(rd) && s;
    Some(match op {
        0b0000 if test => DpOp::Tst,
        0b0000 => DpOp::And,
        0b0001 => DpOp::Bic,
        0b0010 if is_pc(rn) => DpOp::Mov,
        0b0010 => DpOp::Orr,
        0b0011 if is_pc(rn) => DpOp::Mvn,
        0b0011 => DpOp::Orn,
        0b0100 if test => DpOp::Teq,
        0b0100 => DpOp::Eor,
        0b1000 if test => DpOp::Cmn,
        0b1000 => DpOp::Add,
        0b1010 => DpOp::Adc,
        0b1011 => DpOp::Sbc,
        0b1101 if test => DpOp::Cmp,
        0b1101 => DpOp::Sub,
        0b1110 => DpOp::Rsb,
        _ => return None,
    })
}

/// UNPREDICTABLE register uses of a data-processing instruction; `sp_shift_ok` = the operand is an
/// immediate or `LSL #0..3` (the only forms allowed when writing SP from an SP-based ADD/SUB).
fn dp_unpredictable(op: DpOp, rd: Reg, rn: Reg, rm: Option<Reg>, sp_shift_ok: bool) -> bool {
    let rm_bad = rm.is_some_and(bad);
    match op {
        DpOp::Tst | DpOp::Teq => bad(rn) || rm_bad,
        DpOp::Cmp | DpOp::Cmn => is_pc(rn) || rm_bad,
        DpOp::Mov | DpOp::Mvn => bad(rd) || rm_bad,
        DpOp::Add | DpOp::Sub if rn == Reg::SP => {
            is_pc(rd) || rm_bad || (rd == Reg::SP && !sp_shift_ok)
        }
        DpOp::Add | DpOp::Sub => bad(rd) || is_pc(rn) || rm_bad,
        _ => bad(rd) || bad(rn) || rm_bad,
    }
}

/// Data processing (shifted register).
pub(super) fn shifted_reg(w: u32) -> Instr {
    let (rn, rd, rm, s) = (reg(w, 16), reg(w, 8), reg(w, 0), bit(w, 20));
    let shift = imm_shift(field(w, 5, 4), field(w, 14, 12) << 2 | field(w, 7, 6));
    let op = field(w, 24, 21);
    if op == 0b0110 {
        return pkh(w, s, shift);
    }
    let Some(dp) = dp_op(op, s, rd, rn) else {
        return Instr::Undefined;
    };
    let sp_shift_ok = matches!(shift, Shift::Lsl(0..=3));
    let mov_plain = dp == DpOp::Mov && !s && shift == Shift::NONE;
    let unpredictable = if mov_plain {
        is_pc(rd) || is_pc(rm) || (rd == Reg::SP && rm == Reg::SP)
    } else {
        dp_unpredictable(dp, rd, rn, Some(rm), sp_shift_ok)
    };
    unless(
        unpredictable,
        Instr::Dp(DataProc {
            op: dp,
            flags: s,
            rd,
            rn,
            op2: Operand::Reg(rm, shift),
        }),
    )
}

fn pkh(w: u32, s: bool, shift: Shift) -> Instr {
    let (rn, rd, rm) = (reg(w, 16), reg(w, 8), reg(w, 0));
    let top = bit(w, 5);
    unless(
        s || bit(w, 4) || bad(rd) || bad(rn) || bad(rm),
        Instr::Pkh(Pkh {
            top,
            rd,
            rn,
            rm,
            shift,
        }),
    )
}

/// `ThumbExpandImm_C` [DDI0553 rB.z §E2.1.399 p.2078]; `None` for the UNPREDICTABLE zero-byte forms.
fn expand_imm(imm12: u32) -> Option<Operand> {
    let byte = imm12 & 0xFF;
    if imm12 >> 10 != 0 {
        let value = (0x80 | (imm12 & 0x7F)).rotate_right(imm12 >> 7);
        return Some(Operand::Imm {
            value,
            carry: Some(value >> 31 == 1),
        });
    }
    let value = match imm12 >> 8 {
        0 => byte,
        1 => byte << 16 | byte,
        2 => byte << 24 | byte << 8,
        _ => byte * 0x0101_0101,
    };
    (byte != 0 || imm12 >> 8 == 0).then_some(Operand::Imm { value, carry: None })
}

/// Data processing (modified immediate).
pub(super) fn modified_imm(w: u32) -> Instr {
    let (rn, rd, s) = (reg(w, 16), reg(w, 8), bit(w, 20));
    let imm12 = u32::from(bit(w, 26)) << 11 | field(w, 14, 12) << 8 | field(w, 7, 0);
    let (Some(op), Some(op2)) = (dp_op(field(w, 24, 21), s, rd, rn), expand_imm(imm12)) else {
        return Instr::Undefined;
    };
    unless(
        dp_unpredictable(op, rd, rn, None, true),
        Instr::Dp(DataProc {
            op,
            flags: s,
            rd,
            rn,
            op2,
        }),
    )
}

/// Data processing (plain binary immediate).
pub(super) fn plain_imm(w: u32) -> Instr {
    let (rn, rd) = (reg(w, 16), reg(w, 8));
    let imm12 = u32::from(bit(w, 26)) << 11 | field(w, 14, 12) << 8 | field(w, 7, 0);
    let imm16 = field(w, 19, 16) << 12 | imm12;
    match field(w, 24, 20) {
        0b00000 | 0b01010 if is_pc(rn) => {
            let offset = if bit(w, 23) {
                -imm12.cast_signed()
            } else {
                imm12.cast_signed()
            };
            unless(bad(rd), Instr::Adr { rd, offset })
        }
        0b00000 | 0b01010 => add_sub_wide(w, rd, rn, imm12),
        0b00100 => unless(
            bad(rd),
            Instr::Dp(DataProc {
                op: DpOp::Mov,
                flags: false,
                rd,
                rn,
                op2: Operand::Imm {
                    value: imm16,
                    carry: None,
                },
            }),
        ),
        0b01100 => unless(
            bad(rd),
            Instr::Movt {
                rd,
                imm: low16(imm16),
            },
        ),
        op if op & 0b10101 == 0b10000 => saturate(w, op),
        0b10100 | 0b11100 => bit_extract(w),
        0b10110 => bit_insert(w),
        _ => Instr::Undefined,
    }
}

/// `ADDW`/`SUBW` (ADD/SUB immediate T4, SP-based T4/T3).
fn add_sub_wide(w: u32, rd: Reg, rn: Reg, imm12: u32) -> Instr {
    let op = if bit(w, 23) { DpOp::Sub } else { DpOp::Add };
    let unpredictable = if rn == Reg::SP { is_pc(rd) } else { bad(rd) };
    unless(
        unpredictable,
        Instr::Dp(DataProc {
            op,
            flags: false,
            rd,
            rn,
            op2: Operand::Imm {
                value: imm12,
                carry: None,
            },
        }),
    )
}

/// `SSAT`, `USAT`, `SSAT16`, `USAT16` (op = 1u0s0: u = unsigned, s = shift type bit).
fn saturate(w: u32, op: u32) -> Instr {
    let (rn, rd) = (reg(w, 16), reg(w, 8));
    let signed = op & 0b01000 == 0;
    let imm5 = field(w, 14, 12) << 2 | field(w, 7, 6);
    let asr = op & 0b00010 != 0;
    // The signed forms encode `bits - 1`.
    let bias = u8::from(signed);
    let instr = if asr && imm5 == 0 {
        Instr::Sat16 {
            signed,
            rd,
            rn,
            bits: low8(field(w, 3, 0)) + bias,
        }
    } else {
        Instr::Sat(Sat {
            signed,
            rd,
            rn,
            bits: low8(field(w, 4, 0)) + bias,
            shift: imm_shift(u32::from(asr) << 1, imm5),
        })
    };
    unless(bad(rd) || bad(rn), instr)
}

/// `SBFX`, `UBFX`.
fn bit_extract(w: u32) -> Instr {
    let (rn, rd) = (reg(w, 16), reg(w, 8));
    let lsb = field(w, 14, 12) << 2 | field(w, 7, 6);
    let width = field(w, 4, 0) + 1;
    unless(
        bad(rd) || bad(rn) || lsb + width > 32,
        Instr::BitExtract(BitExtract {
            signed: !bit(w, 23),
            rd,
            rn,
            lsb: low8(lsb),
            width: low8(width),
        }),
    )
}

/// `BFI`, `BFC` (Rn = PC).
fn bit_insert(w: u32) -> Instr {
    let (rn, rd) = (reg(w, 16), reg(w, 8));
    let lsb = field(w, 14, 12) << 2 | field(w, 7, 6);
    let msb = field(w, 4, 0);
    unless(
        bad(rd) || rn == Reg::SP || msb < lsb,
        Instr::BitInsert {
            rd,
            rn: (!is_pc(rn)).then_some(rn),
            lsb: low8(lsb),
            width: low8((msb + 1).wrapping_sub(lsb)),
        },
    )
}

/// Data processing (register): register shifts, extends, parallel add/subtract, miscellaneous.
pub(super) fn register(w: u32) -> Instr {
    let (rn, rd, rm) = (reg(w, 16), reg(w, 8), reg(w, 0));
    let (op1, op2) = (field(w, 23, 20), field(w, 7, 4));
    let instr = match (op1 >> 3, op2 >> 3) {
        _ if field(w, 15, 12) != 0b1111 => Instr::Undefined,
        (0, 0) if op2 == 0 => reg_shift(op1, rd, rn, rm),
        (0, 1) => extend(op1, rd, rn, rm, field(w, 5, 4)),
        (1, 0) => parallel(op1 & 7, op2, rd, rn, rm),
        (1, 1) if op1 & 0b0100 == 0 => misc(field(w, 21, 20), field(w, 5, 4), rd, rn, rm),
        _ => Instr::Undefined,
    };
    let any_bad =
        bad(rd) || bad(rm) || (bad(rn) && !matches!(instr, Instr::Extend(Extend { rn: None, .. })));
    unless(any_bad, instr)
}

/// `LSL`/`LSR`/`ASR`/`ROR` (register), `MOV` register-shifted register T2.
fn reg_shift(op1: u32, rd: Reg, rn: Reg, rm: Reg) -> Instr {
    let kind = match op1 >> 1 {
        0 => ShiftKind::Lsl,
        1 => ShiftKind::Lsr,
        2 => ShiftKind::Asr,
        _ => ShiftKind::Ror,
    };
    Instr::Dp(DataProc {
        op: DpOp::Mov,
        flags: op1 & 1 == 1,
        rd,
        rn,
        op2: Operand::RegShifted {
            rm: rn,
            kind,
            rs: rm,
        },
    })
}

fn extend(op1: u32, rd: Reg, rn: Reg, rm: Reg, rotate: u32) -> Instr {
    let from = match op1 >> 1 {
        0 => ExtendFrom::Half,
        1 => ExtendFrom::DualByte,
        2 => ExtendFrom::Byte,
        _ => return Instr::Undefined,
    };
    Instr::Extend(Extend {
        signed: op1 & 1 == 0,
        from,
        rd,
        rn: (!is_pc(rn)).then_some(rn),
        rm,
        rot: low8(rotate * 8),
    })
}

/// Parallel addition and subtraction [DDI0553 rB.z §C2.3.8.2 p.523]: op = hw1\[6:4\], op2 = hw2\[7:4\].
fn parallel(op: u32, op2: u32, rd: Reg, rn: Reg, rm: Reg) -> Instr {
    let lanes = match op {
        0b000 => ParallelOp::Add8,
        0b001 => ParallelOp::Add16,
        0b010 => ParallelOp::Asx,
        0b100 => ParallelOp::Sub8,
        0b101 => ParallelOp::Sub16,
        0b110 => ParallelOp::Sax,
        _ => return Instr::Undefined,
    };
    let kind = match op2 & 3 {
        0 => ParallelKind::Modular,
        1 => ParallelKind::Saturating,
        2 => ParallelKind::Halving,
        _ => return Instr::Undefined,
    };
    Instr::Parallel(Parallel {
        signed: op2 & 4 == 0,
        kind,
        op: lanes,
        rd,
        rn,
        rm,
    })
}

/// Miscellaneous operations [DDI0553 rB.z §C2.3.8.3 p.524]: saturating arithmetic, `REV*`, `RBIT`, `SEL`, `CLZ`.
fn misc(op1: u32, op2: u32, rd: Reg, rn: Reg, rm: Reg) -> Instr {
    let bits = |op| unless(rn != rm, Instr::Bits { op, rd, rm });
    match (op1, op2) {
        (0, _) => Instr::QArith(QArith {
            sub: op2 & 2 != 0,
            double: op2 & 1 != 0,
            rd,
            rm,
            rn,
        }),
        (1, 0) => bits(BitsOp::Rev),
        (1, 1) => bits(BitsOp::Rev16),
        (1, 2) => bits(BitsOp::Rbit),
        (1, _) => bits(BitsOp::Revsh),
        (2, 0) => Instr::Sel { rd, rn, rm },
        (3, 0) => bits(BitsOp::Clz),
        _ => Instr::Undefined,
    }
}
