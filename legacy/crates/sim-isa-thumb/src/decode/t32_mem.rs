//! 32-bit loads and stores: multiple (C2.3.2.1), dual/exclusive/acquire-release/table branch (C2.3.2.2-5),
//! single (C2.3.7). `w` = hw1:hw2.

use sim_types::Size;

use super::{bad, bit, field, is_pc, low8, low16, reg, unless};
use crate::ids::Gpr;
use crate::instr::{Access, Address, Hint, Instr, Offset, StoreExcl};

/// `LDM`/`LDMDB`/`STM`/`STMDB` (incl. `PUSH`/`POP` T2). SP in the list, PC in a store list and P and M both
/// set in a load list raise UNDEFINSTR on the M33 (100230 r1p0-08 §C.4 p.122).
pub(super) fn multiple(w: u32) -> Instr {
    let (rn, wback, load) = (reg(w, 16), bit(w, 21), bit(w, 20));
    let regs = low16(w);
    let before = match field(w, 24, 23) {
        0b01 => false,
        0b10 => true,
        _ => return Instr::Undefined,
    };
    let pc_lr = regs & 0xC000 == 0xC000;
    let unpredictable =
        is_pc(rn) || regs & 1 << 13 != 0 || if load { pc_lr } else { regs & 1 << 15 != 0 };
    let instr = if load {
        Instr::LoadMultiple {
            rn,
            regs,
            wback,
            before,
        }
    } else {
        Instr::StoreMultiple {
            rn,
            regs,
            wback,
            before,
        }
    };
    unless(unpredictable, instr)
}

/// Load/store dual, exclusive, acquire/release, table branch.
pub(super) fn dual_exclusive(w: u32) -> Instr {
    let (op1, op2) = (field(w, 24, 23), field(w, 21, 20));
    match (op1, op2) {
        (0b00, 0b00) => store_excl(w, Size::Word, field(w, 7, 0) * 4, reg(w, 8)),
        (0b00, 0b01) => load_excl(w, Size::Word, field(w, 7, 0) * 4),
        (0b01, 0b00) => store_excl_ar(w),
        (0b01, 0b01) => load_excl_ar_tb(w),
        _ => dual(w),
    }
}

/// `LDRD`/`STRD` (immediate, literal).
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

fn load_excl(w: u32, size: Size, imm: u32) -> Instr {
    let (rn, rt) = (reg(w, 16), reg(w, 12));
    unless(bad(rt) || is_pc(rn), Instr::LoadExcl { size, rt, rn, imm })
}

fn store_excl(w: u32, size: Size, imm: u32, rd: Gpr) -> Instr {
    let (rn, rt) = (reg(w, 16), reg(w, 12));
    unless(
        bad(rd) || bad(rt) || is_pc(rn) || rd == rn || rd == rt,
        Instr::StoreExcl(StoreExcl {
            size,
            rd,
            rt,
            rn,
            imm,
        }),
    )
}

/// The size in hw2\[5:4\] of the byte/halfword/word exclusive and acquire/release forms.
const fn size54(w: u32) -> Option<Size> {
    match field(w, 5, 4) {
        0 => Some(Size::Byte),
        1 => Some(Size::Half),
        2 => Some(Size::Word),
        _ => None,
    }
}

fn acquire_release(w: u32, store: bool, size: Size) -> Instr {
    let (rn, rt) = (reg(w, 16), reg(w, 12));
    unless(
        bad(rt) || is_pc(rn),
        Instr::AcquireRelease {
            store,
            size,
            rt,
            rn,
        },
    )
}

/// `STREXB`/`STREXH`, `STL*`, `STLEX*` (op3 = hw2\[7:4\]).
fn store_excl_ar(w: u32) -> Instr {
    let rd = reg(w, 0);
    match (field(w, 7, 6), size54(w)) {
        (0b01, Some(size @ (Size::Byte | Size::Half))) | (0b11, Some(size)) => {
            store_excl(w, size, 0, rd)
        }
        (0b10, Some(size)) => acquire_release(w, true, size),
        _ => Instr::Undefined,
    }
}

/// `TBB`/`TBH`, `LDREXB`/`LDREXH`, `LDA*`, `LDAEX*`.
fn load_excl_ar_tb(w: u32) -> Instr {
    let (rn, rm) = (reg(w, 16), reg(w, 0));
    match (field(w, 7, 6), size54(w)) {
        (0b00, Some(size @ (Size::Byte | Size::Half))) => unless(
            rn == Gpr::SP || bad(rm),
            Instr::TableBranch {
                half: size == Size::Half,
                rn,
                rm,
            },
        ),
        (0b01, Some(size @ (Size::Byte | Size::Half))) | (0b11, Some(size)) => {
            load_excl(w, size, 0)
        }
        (0b10, Some(size)) => acquire_release(w, false, size),
        _ => Instr::Undefined,
    }
}

/// Size of a single load/store from hw1\[6:5\].
const fn size65(w: u32) -> Option<Size> {
    match field(w, 22, 21) {
        0 => Some(Size::Byte),
        1 => Some(Size::Half),
        2 => Some(Size::Word),
        _ => None,
    }
}

/// The addressing forms shared by single loads and stores: `None` if undefined; the flag is `true` for the
/// unprivileged (`T`) forms.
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

/// Store single data item.
pub(super) fn store_single(w: u32) -> Instr {
    let rt = reg(w, 12);
    let (Some(size), Some((addr, unpriv))) = (size65(w), single_address(w)) else {
        return Instr::Undefined;
    };
    let rt_bad = if size == Size::Word {
        is_pc(rt)
    } else {
        bad(rt)
    };
    let unpredictable = is_pc(addr.rn) || rt_bad || offset_bad(addr) || (unpriv && bad(rt));
    unless(
        unpredictable,
        Instr::Store {
            access: Access {
                size,
                signed: false,
                unpriv,
            },
            rt,
            addr,
        },
    )
}

/// An index register that is SP or PC.
fn offset_bad(addr: Address) -> bool {
    matches!(addr.offset, Offset::Reg { rm, .. } if bad(rm))
}

/// Load single data item, memory hints.
pub(super) fn load_single(w: u32) -> Instr {
    let (rt, signed) = (reg(w, 12), bit(w, 24));
    let (Some(size), Some((addr, unpriv))) = (size65(w), single_address(w)) else {
        return Instr::Undefined;
    };
    if size == Size::Word && signed {
        return Instr::Undefined;
    }
    if is_pc(rt) && size != Size::Word {
        return hint(addr, unpriv);
    }
    let rt_bad = size != Size::Word && rt == Gpr::SP;
    unless(
        rt_bad || offset_bad(addr) || (unpriv && bad(rt)),
        Instr::Load {
            access: Access {
                size,
                signed,
                unpriv,
            },
            rt,
            addr,
        },
    )
}

/// `PLD`/`PLI` and unallocated memory hints (byte/halfword loads into the PC): NOPs; the pre/post-indexed
/// and unprivileged forms are UNPREDICTABLE.
fn hint(addr: Address, unpriv: bool) -> Instr {
    unless(
        unpriv || addr.wback || !addr.index || offset_bad(addr),
        Instr::Hint(Hint::Nop),
    )
}
