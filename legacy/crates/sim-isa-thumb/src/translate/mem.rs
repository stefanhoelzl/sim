//! Loads and stores: single, dual, multiple, exclusive, acquire/release, table branches.
//!
//! Alignment (DDI0553 rB.z §B7.6 p.228): dual, multiple, exclusive and acquire/release accesses always fault
//! when misaligned (`UsageFault` UNALIGNED through [`Helper::Trap`]); single halfword/word accesses fault only
//! with `CCR.UNALIGN_TRP`, so their check is emitted only when the translation configuration has it set. The check
//! is skipped when the address is aligned by construction (SP- or PC-relative with an aligned offset; SP bits
//! 1:0 are always 0).
//!
//! Writeback into a transferred register (100230 r1p0-08 §C.4, §C.11): a load writes the base first, so the
//! loaded value wins; a store stores the original register value.
//!
//! Exclusive monitor (confirmed): `ExclusiveMonitorsPass` checks alignment and the MPU
//! first (a fault there leaves the monitor unchanged), then tests and clears the local monitor, and only
//! then does `STREX` perform `MemA` (DDI0553 rB.z §E2.1.125 p.1976; §C2.4.230 p.924). The monitor is the
//! state field [`StateReg::ExclValid`] (plain IR): the reservation granule of the M33 is the whole address
//! space (100230 r1p0-08 §2.5 p.26), so `STREX` passes whenever the monitor is set, and a bus fault of the
//! store happens with the monitor already cleared.
//!
//! Misaligned `STREX`/`STLEX`: the pseudocode raises UNALIGNED before the monitor check, but both L1
//! oracles fail the store instead (status 1, monitor cleared; vector `ldst_exclusive/0073`). The front-end
//! follows the oracles (QEMU is the reference) until a hardware capture decides; `LDREX`/`LDAEX` of a
//! misaligned address do raise UNALIGNED, so a reservation never covers a misaligned address.

use sim_ir::{AccessKind, BinOp, CmpOp, Size, Ty, UnOp, Val};

use super::emit::{Emit, Skip, SpChecked};
use crate::ids::{Gpr, Helper, StateReg};
use crate::instr::{Access, Address, Offset, StoreExcl};

/// The base register writeback of an access: `new` is written after the accesses, `checked` shows that the
/// stack limit check of an SP base ran before the first one.
pub(super) struct Writeback {
    rn: Gpr,
    new: Val,
    checked: SpChecked,
}

impl Writeback {
    /// The writeback of `rn` to `new` (`wback`), checked against the stack limit (`rn` = SP) from `old`.
    pub(super) fn new(em: &mut Emit, wback: bool, rn: Gpr, (old, new): (Val, Val)) -> Option<Self> {
        wback.then(|| Self {
            rn,
            new,
            checked: em.writeback_check(rn, old, new),
        })
    }

    /// Writes the base register.
    pub(super) fn commit(wb: Option<Self>, em: &mut Emit) {
        if let Some(Self { rn, new, checked }) = wb {
            em.set_base(rn, new, checked);
        }
    }
}

/// `(address, writeback)` of a single or dual access; the writeback value is the offset address. The stack
/// limit check of a writeback to SP is emitted here, before any fault or access of the instruction.
fn address(em: &mut Emit, a: Address) -> (Val, Option<Writeback>) {
    let base = if a.rn == Gpr::PC {
        let aligned = em.pc_value() & !3;
        em.c32(aligned)
    } else {
        em.reg(a.rn)
    };
    let offset = match a.offset {
        Offset::Imm(i) => em.c32(i.cast_unsigned()),
        Offset::Reg { rm, shift } => {
            let m = em.reg(rm);
            em.bin_imm(BinOp::Shl, m, shift.into())
        }
    };
    let offset_addr = em.bin(BinOp::Add, base, offset);
    let wb = Writeback::new(em, a.wback, a.rn, (base, offset_addr));
    (if a.index { offset_addr } else { base }, wb)
}

/// Whether the address of `a` is a multiple of `bytes` by construction.
fn aligned_by_construction(a: Address, bytes: u32) -> bool {
    let base_aligned = a.rn == Gpr::SP || a.rn == Gpr::PC;
    let offset_aligned = match a.offset {
        Offset::Imm(i) => !a.index || i.unsigned_abs().is_multiple_of(bytes),
        Offset::Reg { .. } => false,
    };
    base_aligned && offset_aligned
}

/// A data access, unprivileged for `LDRT`/`STRT` and their kin.
const fn kind(access: Access) -> (AccessKind, bool) {
    (AccessKind::Data, access.unpriv)
}

/// `LoadWritePC`: an interworking branch (`BXWritePC`). Addresses with bits 31:24 = 0xFF are passed on
/// unchanged as `EXC_RETURN` candidates (the core decides by mode); otherwise bit 0 selects the state and a
/// clear bit 0 calls [`Helper::ArmStateBranch`].
pub(super) fn bx_write_pc(em: &mut Emit, target: Val) {
    let exc_return = em.cmp_imm(CmpOp::GeUnsigned, target, 0xFF00_0000);
    let thumb = em.bit(target, 0);
    let fine = em.bin(BinOp::Or, exc_return, thumb);
    let skip = em.skip_if(fine);
    em.call(Helper::ArmStateBranch, &[target]);
    em.end_skip(skip);
    let cleared = em.and_imm(target, !1);
    let next = em.select(exc_return, target, cleared);
    em.branch_to(next);
}

/// Writes a loaded value; the PC is written with `LoadWritePC`, SP without a stack limit check.
fn write_loaded(em: &mut Emit, rt: Gpr, v: Val) {
    match rt {
        Gpr::PC => bx_write_pc(em, v),
        Gpr::SP => em.set_sp_loaded(v),
        _ => em.set_reg(rt, v),
    }
}

/// The alignment check of a single access with `CCR.UNALIGN_TRP` (in the translation configuration).
fn check_single(em: &mut Emit, a: Address, addr: Val, size: Size) {
    if em.config().unalign_trp && !aligned_by_construction(a, size.bytes()) {
        em.check_aligned(addr, size);
    }
}

pub(super) fn load(em: &mut Emit, access: Access, rt: Gpr, a: Address) {
    let (addr, wb) = address(em, a);
    check_single(em, a, addr, access.size);
    let v = em.load(addr, access.size, access.signed, kind(access));
    Writeback::commit(wb, em);
    write_loaded(em, rt, v);
}

pub(super) fn store(em: &mut Emit, access: Access, rt: Gpr, a: Address) {
    let v = em.reg(rt);
    let (addr, wb) = address(em, a);
    check_single(em, a, addr, access.size);
    em.store(addr, v, access.size, kind(access));
    Writeback::commit(wb, em);
}

/// `addr + k`.
pub(super) fn plus(em: &mut Emit, addr: Val, k: u32) -> Val {
    em.bin_imm(BinOp::Add, addr, k.into())
}

pub(super) fn load_dual(em: &mut Emit, rt: Gpr, rt2: Gpr, a: Address) {
    let (addr, wb) = address(em, a);
    if !aligned_by_construction(a, 4) {
        em.check_aligned(addr, Size::Word);
    }
    let v1 = em.load(addr, Size::Word, false, (AccessKind::Data, false));
    let addr2 = plus(em, addr, 4);
    let v2 = em.load(addr2, Size::Word, false, (AccessKind::Data, false));
    Writeback::commit(wb, em);
    em.set_reg(rt, v1);
    em.set_reg(rt2, v2);
}

pub(super) fn store_dual(em: &mut Emit, rt: Gpr, rt2: Gpr, a: Address) {
    let (v1, v2) = (em.reg(rt), em.reg(rt2));
    let (addr, wb) = address(em, a);
    if !aligned_by_construction(a, 4) {
        em.check_aligned(addr, Size::Word);
    }
    em.store(addr, v1, Size::Word, (AccessKind::Data, false));
    let addr2 = plus(em, addr, 4);
    em.store(addr2, v2, Size::Word, (AccessKind::Data, false));
    Writeback::commit(wb, em);
}

/// Start address and writeback (`wback`) of `LDM`/`STM` (`before` = decrement before). The stack limit check
/// of a writeback to SP is emitted here, before any fault or access of the instruction.
pub(super) fn multiple_range(
    em: &mut Emit,
    (rn, wback): (Gpr, bool),
    count: u32,
    before: bool,
) -> (Val, Option<Writeback>) {
    let base = em.reg(rn);
    let bytes = 4 * count;
    let end = if before {
        em.bin_imm(BinOp::Sub, base, bytes.into())
    } else {
        plus(em, base, bytes)
    };
    let start = if before { end } else { base };
    let wb = Writeback::new(em, wback, rn, (base, end));
    if rn != Gpr::SP {
        em.check_aligned(start, Size::Word);
    }
    (start, wb)
}

/// The registers of a list in ascending order.
fn list(regs: u16) -> impl Iterator<Item = Gpr> {
    (0..16).filter(move |i| regs & 1 << i != 0).map(Gpr::new)
}

/// `LDM`, `LDMDB`, `POP`. An empty list is a NOP (100230 r1p0-08 §C.4).
pub(super) fn load_multiple(em: &mut Emit, rn: Gpr, regs: u16, wback: bool, before: bool) {
    if regs == 0 {
        return;
    }
    let (start, wb) = multiple_range(em, (rn, wback), regs.count_ones(), before);
    let mut values = Vec::new();
    for (i, r) in (0u32..).zip(list(regs)) {
        let addr = plus(em, start, 4 * i);
        values.push((
            r,
            em.load(addr, Size::Word, false, (AccessKind::Data, false)),
        ));
    }
    Writeback::commit(wb, em);
    for (r, v) in values {
        write_loaded(em, r, v);
    }
}

/// `STM`, `STMDB`, `PUSH`. An empty list is a NOP.
pub(super) fn store_multiple(em: &mut Emit, rn: Gpr, regs: u16, wback: bool, before: bool) {
    if regs == 0 {
        return;
    }
    let values: Vec<Val> = list(regs).map(|r| em.reg(r)).collect();
    let (start, wb) = multiple_range(em, (rn, wback), regs.count_ones(), before);
    for (i, v) in (0u32..).zip(values) {
        let addr = plus(em, start, 4 * i);
        em.store(addr, v, Size::Word, (AccessKind::Data, false));
    }
    Writeback::commit(wb, em);
}

/// `[rn, #imm]` of an exclusive access, checked for alignment.
fn excl_address(em: &mut Emit, rn: Gpr, imm: u32, size: Size) -> Val {
    let base = em.reg(rn);
    let addr = plus(em, base, imm);
    if rn != Gpr::SP || !imm.is_multiple_of(size.bytes()) {
        em.check_aligned(addr, size);
    }
    addr
}

/// Whether `addr` is in the Private Peripheral Bus (`0xE000_0000..=0xE00F_FFFF`): exclusives there do not touch the
/// local monitor and `STREX` succeeds [100230 r1p0-08 §C.9 p.125].
fn in_ppb(em: &mut Emit, addr: Val) -> Val {
    let top = em.and_imm(addr, 0xFFF0_0000);
    em.cmp_imm(CmpOp::Eq, top, 0xE000_0000)
}

/// `LDREX*`, `LDAEX*`: a data load that sets the monitor.
pub(super) fn load_excl(em: &mut Emit, size: Size, rt: Gpr, rn: Gpr, imm: u32) {
    let addr = excl_address(em, rn, imm, size);
    let v = em.load(addr, size, false, (AccessKind::Data, false));
    let ppb = in_ppb(em, addr);
    let held = em.get(StateReg::ExclValid);
    let set = em.c(Ty::I1, 1);
    let valid = em.select(ppb, held, set);
    em.put(StateReg::ExclValid, valid);
    em.set_reg(rt, v);
}

/// `STREX*`, `STLEX*`. A misaligned address fails like a lost reservation (status 1, monitor cleared)
/// instead of raising UNALIGNED: see the module documentation.
pub(super) fn store_excl(em: &mut Emit, x: StoreExcl) {
    let v = em.reg(x.rt);
    let base = em.reg(x.rn);
    let addr = plus(em, base, x.imm);
    let checked =
        x.size != Size::Byte && (x.rn != Gpr::SP || !x.imm.is_multiple_of(x.size.bytes()));
    let skip = checked.then(|| fail_misaligned(em, x, addr));
    let held = em.get(StateReg::ExclValid);
    let ppb = in_ppb(em, addr);
    let clear = em.c(Ty::I1, 0);
    let valid = em.select(ppb, held, clear);
    em.put(StateReg::ExclValid, valid);
    let passes = em.bin(BinOp::Or, held, ppb);
    let failed = em.not(passes);
    let lost = em.skip_if(failed);
    em.store(addr, v, x.size, (AccessKind::Data, false));
    em.end_skip(lost);
    let status = em.convert(UnOp::ZeroExtend, Ty::I32, failed);
    em.set_reg(x.rd, status);
    if let Some(skip) = skip {
        em.end_skip(skip);
    }
}

/// The misaligned path of `STREX` (status 1, monitor cleared); opens the region of the aligned path.
fn fail_misaligned(em: &mut Emit, x: StoreExcl, addr: Val) -> Skip {
    let low = em.and_imm(addr, x.size.bytes() - 1);
    let aligned = em.cmp_imm(CmpOp::Eq, low, 0);
    let skip = em.skip_if(aligned);
    clear_monitor(em);
    let one = em.c32(1);
    em.set_reg(x.rd, one);
    em.end_skip(skip);
    let misaligned = em.not(aligned);
    em.skip_if(misaligned)
}

/// `LDA*`, `STL*` (ordinary accesses in a single-core, in-order model, but always alignment-checked).
pub(super) fn acquire_release(em: &mut Emit, store: bool, size: Size, rt: Gpr, rn: Gpr) {
    let addr = excl_address(em, rn, 0, size);
    if store {
        let v = em.reg(rt);
        em.store(addr, v, size, (AccessKind::Data, false));
    } else {
        let v = em.load(addr, size, false, (AccessKind::Data, false));
        em.set_reg(rt, v);
    }
}

/// `TBB`, `TBH`: branch forward by twice the table entry.
pub(super) fn table_branch(em: &mut Emit, half: bool, rn: Gpr, rm: Gpr) {
    let (n, m) = (em.reg(rn), em.reg(rm));
    let size = if half { Size::Half } else { Size::Byte };
    let index = if half {
        em.bin_imm(BinOp::Shl, m, 1)
    } else {
        m
    };
    let addr = em.bin(BinOp::Add, n, index);
    if rn != Gpr::PC && em.config().unalign_trp {
        em.check_aligned(addr, size);
    }
    let entry = em.load(addr, size, false, (AccessKind::Data, false));
    let offset = em.bin_imm(BinOp::Shl, entry, 1);
    let pc_value = em.pc_value();
    let pc = em.c32(pc_value);
    let target = em.bin(BinOp::Add, pc, offset);
    em.branch_to(target);
}

/// Clears the local monitor (`CLREX`, and every `STREX`).
fn clear_monitor(em: &mut Emit) {
    let clear = em.c(Ty::I1, 0);
    em.put(StateReg::ExclValid, clear);
}

/// `CLREX`.
pub(super) fn clrex(em: &mut Emit) {
    clear_monitor(em);
}
