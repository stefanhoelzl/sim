//! 32-bit loads and stores: multiple [DDI0553 rB.z §C2.3.2.1 p.505], dual, exclusive, acquire-release, and table
//! branch [DDI0553 rB.z §C2.3.2.2 p.505-508], single [DDI0553 rB.z §C2.3.7 p.516]. `w` is hw1:hw2.

use sim::memory::Width;

use super::{bad, bit, field, is_pc, low8, low16, reg, unless};
use crate::instr::{Access, Address, Exclusive, Hint, Instr, Multiple, Offset, Reg};

/// LDM, LDMDB, STM, STMDB, also PUSH and POP T2. SP in the list, PC in a store list, and P and M both set in a
/// load list raise UNDEFINSTR on the M33 [100230 r1p0-08 §C.4 p.122].
pub(super) fn multiple(w: u32) -> Instr {
    let (rn, wback, load) = (reg(w, 16), bit(w, 21), bit(w, 20));
    let regs = low16(w);
    let before = match field(w, 24, 23) {
        0b01 => false,
        0b10 => true,
        _ => return Instr::Undefined,
    };
    let pc_lr = regs & 0xC000 == 0xC000;
    let unpredictable = is_pc(rn)
        || regs & Reg::SP.bit() != 0
        || if load {
            pc_lr
        } else {
            regs & Reg::PC.bit() != 0
        };
    let multiple = Multiple {
        rn,
        regs,
        wback,
        before,
    };
    let instr = if load {
        Instr::LoadMultiple(multiple)
    } else {
        Instr::StoreMultiple(multiple)
    };
    unless(unpredictable, instr)
}

/// Load and store dual, exclusive, acquire-release, table branch.
pub(super) fn dual_exclusive(w: u32) -> Instr {
    let (op1, op2) = (field(w, 24, 23), field(w, 21, 20));
    match (op1, op2) {
        (0b00, 0b00) => store_excl(w, (Width::W32, false), field(w, 7, 0) * 4, reg(w, 8)),
        (0b00, 0b01) => load_excl(w, (Width::W32, false), field(w, 7, 0) * 4),
        (0b01, 0b00) => store_excl_ar(w),
        (0b01, 0b01) => load_excl_ar_tb(w),
        _ => dual(w),
    }
}

/// LDRD, STRD (immediate, literal).
fn dual(w: u32) -> Instr {
    let (rn, rt, rt2) = (reg(w, 16), reg(w, 12), reg(w, 8));
    let (index, add, wback, load) = (bit(w, 24), bit(w, 23), bit(w, 21), bit(w, 20));
    let imm = (field(w, 7, 0) * 4).cast_signed();
    let addr = Address {
        rn,
        offset: Offset::Imm(if add { imm } else { -imm }),
        index,
        wback,
    };
    let regs_bad = bad(rt) || bad(rt2) || (wback && (rn == rt || rn == rt2));
    if load {
        unless(
            regs_bad || rt == rt2 || (is_pc(rn) && wback),
            Instr::LoadDual { rt, rt2, addr },
        )
    } else {
        unless(regs_bad || is_pc(rn), Instr::StoreDual { rt, rt2, addr })
    }
}

fn load_excl(w: u32, (width, ordered): (Width, bool), imm: u32) -> Instr {
    let (rn, rt) = (reg(w, 16), reg(w, 12));
    unless(
        bad(rt) || is_pc(rn),
        Instr::LoadExclusive(Exclusive {
            width,
            rd: rt,
            rt,
            rn,
            imm,
            ordered,
        }),
    )
}

fn store_excl(w: u32, (width, ordered): (Width, bool), imm: u32, rd: Reg) -> Instr {
    let (rn, rt) = (reg(w, 16), reg(w, 12));
    unless(
        bad(rd) || bad(rt) || is_pc(rn) || rd == rn || rd == rt,
        Instr::StoreExclusive(Exclusive {
            width,
            rd,
            rt,
            rn,
            imm,
            ordered,
        }),
    )
}

/// The width in hw2\[5:4\] of the exclusive and acquire-release forms.
const fn width54(w: u32) -> Option<Width> {
    match field(w, 5, 4) {
        0 => Some(Width::W8),
        1 => Some(Width::W16),
        2 => Some(Width::W32),
        _ => None,
    }
}

fn acquire_release(w: u32, store: bool, width: Width) -> Instr {
    let (rn, rt) = (reg(w, 16), reg(w, 12));
    let instr = if store {
        Instr::StoreRelease { width, rt, rn }
    } else {
        Instr::LoadAcquire { width, rt, rn }
    };
    unless(bad(rt) || is_pc(rn), instr)
}

/// STREXB, STREXH, STL*, STLEX* (op3 = hw2\[7:4\]).
fn store_excl_ar(w: u32) -> Instr {
    let rd = reg(w, 0);
    match (field(w, 7, 6), width54(w)) {
        (0b01, Some(width @ (Width::W8 | Width::W16))) => store_excl(w, (width, false), 0, rd),
        (0b11, Some(width)) => store_excl(w, (width, true), 0, rd),
        (0b10, Some(width)) => acquire_release(w, true, width),
        _ => Instr::Undefined,
    }
}

/// TBB, TBH, LDREXB, LDREXH, LDA*, LDAEX*.
fn load_excl_ar_tb(w: u32) -> Instr {
    let (rn, rm) = (reg(w, 16), reg(w, 0));
    match (field(w, 7, 6), width54(w)) {
        (0b00, Some(width @ (Width::W8 | Width::W16))) => unless(
            rn == Reg::SP || bad(rm),
            Instr::TableBranch {
                half: width == Width::W16,
                rn,
                rm,
            },
        ),
        (0b01, Some(width @ (Width::W8 | Width::W16))) => load_excl(w, (width, false), 0),
        (0b11, Some(width)) => load_excl(w, (width, true), 0),
        (0b10, Some(width)) => acquire_release(w, false, width),
        _ => Instr::Undefined,
    }
}

/// The width of a single load or store, hw1\[6:5\].
const fn width65(w: u32) -> Option<Width> {
    match field(w, 22, 21) {
        0 => Some(Width::W8),
        1 => Some(Width::W16),
        2 => Some(Width::W32),
        _ => None,
    }
}

/// The addressing forms of single loads and stores: `None` if undefined; the flag is set for the unprivileged
/// (`T`) forms.
fn single_address(w: u32) -> Option<(Address, bool)> {
    let rn = reg(w, 16);
    if is_pc(rn) {
        let imm = field(w, 11, 0).cast_signed();
        return Some((
            Address::offset(rn, if bit(w, 23) { imm } else { -imm }),
            false,
        ));
    }
    if bit(w, 23) {
        return Some((Address::offset(rn, field(w, 11, 0).cast_signed()), false));
    }
    if field(w, 11, 6) == 0 {
        let offset = Offset::Reg {
            rm: reg(w, 0),
            shift: low8(field(w, 5, 4)),
        };
        let addr = Address {
            rn,
            offset,
            index: true,
            wback: false,
        };
        return Some((addr, false));
    }
    let (p, u, wb) = (bit(w, 10), bit(w, 9), bit(w, 8));
    let imm = field(w, 7, 0).cast_signed();
    let addr = Address {
        rn,
        offset: Offset::Imm(if u { imm } else { -imm }),
        index: p,
        wback: wb,
    };
    match (bit(w, 11), p, u, wb) {
        (false, ..) | (true, false, _, false) => None,
        (true, true, true, false) => Some((addr, true)),
        _ => Some((addr, false)),
    }
}

/// Store a single data item.
pub(super) fn store_single(w: u32) -> Instr {
    let rt = reg(w, 12);
    let (Some(width), Some((addr, unpriv))) = (width65(w), single_address(w)) else {
        return Instr::Undefined;
    };
    let rt_bad = if width == Width::W32 {
        is_pc(rt)
    } else {
        bad(rt)
    };
    let unpredictable = is_pc(addr.rn) || rt_bad || offset_bad(addr) || (unpriv && bad(rt));
    let access = Access {
        width,
        signed: false,
        unprivileged: unpriv,
    };
    unless(unpredictable, Instr::Store { access, rt, addr })
}

/// An index register that is SP or PC.
fn offset_bad(addr: Address) -> bool {
    matches!(addr.offset, Offset::Reg { rm, .. } if bad(rm))
}

/// Load a single data item, the memory hints.
pub(super) fn load_single(w: u32) -> Instr {
    let (rt, signed) = (reg(w, 12), bit(w, 24));
    let (Some(width), Some((addr, unpriv))) = (width65(w), single_address(w)) else {
        return Instr::Undefined;
    };
    if width == Width::W32 && signed {
        return Instr::Undefined;
    }
    if is_pc(rt) && width != Width::W32 {
        return hint(addr, unpriv);
    }
    let rt_bad = width != Width::W32 && rt == Reg::SP;
    unless(
        rt_bad || offset_bad(addr) || (unpriv && bad(rt)),
        Instr::Load {
            access: Access {
                width,
                signed,
                unprivileged: unpriv,
            },
            rt,
            addr,
        },
    )
}

/// PLD, PLI, and the unallocated memory hints (byte and halfword loads into the pc): NOPs; their pre- and
/// post-indexed and unprivileged forms are UNPREDICTABLE.
fn hint(addr: Address, unpriv: bool) -> Instr {
    unless(
        unpriv || addr.wback || !addr.index || offset_bad(addr),
        Instr::Hint(Hint::Nop),
    )
}
