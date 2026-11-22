//! Floating-point instructions (crates/sim-isa-thumb/README.md "Floating point", fp-and-stack-limit.md "First FP instruction of a block").
//!
//! - Every FP instruction first passes the FP check ([`Emit::fp_check`]): NOCP, lazy preservation and a new FP
//!   context are the core's, through [`Helper::FpCheck`], skipped while `fp_ready` = 1 and after an earlier
//!   check of the block.
//! - Moves, `VMRS`/`VMSR`, the sign operations and loads/stores are integer IR on the `I32` S register and
//!   FPSCR fields: bit copies, exact by construction (FZ does not apply to them [100230 r1p0-08 §6.2.2 p.51]).
//! - Arithmetic, compares and conversions call a pure soft-float helper ([`FpOp`]) with the operands and FPSCR;
//!   its `I64` result is split into the result word and the new FPSCR, so the data flow stays visible and the
//!   state cache survives the call.
//! - `VLDR`/`VSTR`/`VLDM`/`VSTM` are word accesses that always check alignment [DDI0553 rB.z §B7.6 p.228],
//!   executed whole like `LDM`/`STM`; a D register is two words, `S[2n]` at the lower address.

use sim_ir::{AccessKind, BinOp, Size, Ty, UnOp, Val};

use super::Flow;
use super::alu::cond_holds;
use super::emit::Emit;
use super::mem::{Writeback, multiple_range, plus};
use crate::fp::{FPSCR_BITS, FpOp};
use crate::ids::{FpCheckKind, Gpr, Helper, SReg, StateReg, Trap};
use crate::instr::{Fp, FpUnary, SRegs};
use crate::it::Cond;

/// Emits `f` (inside the instruction's conditional region, if any).
pub(super) fn fp(em: &mut Emit, f: Fp) -> Flow {
    em.fp_check(if f == Fp::Undefined {
        FpCheckKind::CpOnly
    } else {
        FpCheckKind::Execute
    });
    match f {
        Fp::Undefined => return Flow::Trap(Trap::Undefined),
        Fp::MovCore { to_core, rt, sn } => mov_core(em, to_core, rt, sn),
        Fp::MovPair {
            to_core,
            rt,
            rt2,
            sm,
        } => mov_pair(em, to_core, (rt, rt2), sm),
        Fp::MovImm { sd, imm } => {
            let v = em.c32(imm);
            put(em, sd, v);
        }
        Fp::Unary { op, sd, sm } => unary(em, op, sd, sm),
        Fp::Vmrs { rt } => vmrs(em, rt),
        Fp::Vmsr { rt } => {
            let v = em.reg(rt);
            let v = em.and_imm(v, FPSCR_BITS);
            em.put(StateReg::Fpscr, v);
        }
        Fp::Transfer {
            store,
            regs,
            rn,
            offset,
        } => transfer(em, store, regs, rn, offset),
        Fp::Multiple {
            store,
            regs,
            rn,
            wback,
            before,
        } => multiple(em, store, regs, (rn, wback), before),
        Fp::Binary { op, sd, sn, sm } => operate(em, op, sd, &[sn, sm]),
        // The accumulator is the destination.
        Fp::MulAdd { op, sd, sn, sm } => operate(em, op, sd, &[sd, sn, sm]),
        Fp::Monadic { op, sd, sm } => operate(em, op, sd, &[sm]),
        Fp::Select { cond, sd, sn, sm } => select(em, cond, sd, (sn, sm)),
        Fp::Compare { op, sd, sm } => compare(em, op, sd, sm),
        Fp::Fixed { op, sd, fbits } => fixed(em, op, sd, fbits),
        Fp::Half { op, top, sd, sm } => half(em, (op, top), sd, sm),
    }
    Flow::Next
}

/// `VCVT` between F32 and fixed point: `Sd = op(Sd, fbits)`, the fraction bits a constant operand.
fn fixed(em: &mut Emit, op: FpOp, sd: SReg, fbits: u8) {
    let a = get(em, sd);
    let fbits = em.c32(fbits.into());
    let r = soft_float(em, op, &[a, fbits]);
    put(em, sd, r);
}

/// `VCVTB`/`VCVTT`: the helper converts a halfword, or returns one, and integer IR moves it between the halves
/// of the S registers (the other half of the destination is kept).
fn half(em: &mut Emit, (op, top): (FpOp, bool), sd: SReg, sm: SReg) {
    let source = get(em, sm);
    if op == FpOp::HalfToSingle {
        // The helper reads the low halfword.
        let half = if top {
            em.bin_imm(BinOp::LShr, source, 16)
        } else {
            source
        };
        let r = soft_float(em, op, &[half]);
        put(em, sd, r);
        return;
    }
    let r = soft_float(em, op, &[source]);
    let old = get(em, sd);
    let (kept, new) = if top {
        (em.and_imm(old, 0xFFFF), em.bin_imm(BinOp::Shl, r, 16))
    } else {
        (em.and_imm(old, 0xFFFF_0000), r)
    };
    let merged = em.bin(BinOp::Or, kept, new);
    put(em, sd, merged);
}

/// `Sd = op(sources..)` as a soft-float helper call.
fn operate(em: &mut Emit, op: FpOp, sd: SReg, sources: &[SReg]) {
    let operands: Vec<Val> = sources.iter().map(|&s| get(em, s)).collect();
    let r = soft_float(em, op, &operands);
    put(em, sd, r);
}

/// `VSEL`: `Sd = Sn` if the condition holds, else `Sm`. A bit copy.
fn select(em: &mut Emit, cond: Cond, sd: SReg, (sn, sm): (SReg, SReg)) {
    let holds = cond_holds(em, cond);
    let (a, b) = (get(em, sn), get(em, sm));
    let r = em.select(holds, a, b);
    put(em, sd, r);
}

/// `VCMP{E}` of `Sd` with `Sm` or with zero (`None`): only FPSCR changes.
fn compare(em: &mut Emit, op: FpOp, sd: SReg, sm: Option<SReg>) {
    let a = get(em, sd);
    let b = match sm {
        Some(sm) => get(em, sm),
        None => em.c32(0),
    };
    soft_float(em, op, &[a, b]);
}

fn get(em: &mut Emit, s: SReg) -> Val {
    em.get(StateReg::S(s))
}

fn put(em: &mut Emit, s: SReg, v: Val) {
    em.put(StateReg::S(s), v);
}

/// `S[s + i]`.
fn nth(s: SReg, i: u8) -> SReg {
    SReg::new(u32::from(s.index()) + u32::from(i))
}

fn mov_core(em: &mut Emit, to_core: bool, rt: Gpr, sn: SReg) {
    if to_core {
        let v = get(em, sn);
        em.set_reg(rt, v);
    } else {
        let v = em.reg(rt);
        put(em, sn, v);
    }
}

fn mov_pair(em: &mut Emit, to_core: bool, (rt, rt2): (Gpr, Gpr), sm: SReg) {
    if to_core {
        let (lo, hi) = (get(em, sm), get(em, nth(sm, 1)));
        em.set_reg(rt, lo);
        em.set_reg(rt2, hi);
    } else {
        let (lo, hi) = (em.reg(rt), em.reg(rt2));
        put(em, sm, lo);
        put(em, nth(sm, 1), hi);
    }
}

/// `VMOV`, `VABS`, `VNEG` (register): `FPAbs`/`FPNeg` change only the sign bit, also of a NaN, and raise
/// nothing [DDI0553 rB.z §E2.1.141 p.1983] [DDI0553 rB.z §E2.1.163 p.1991].
fn unary(em: &mut Emit, op: FpUnary, sd: SReg, sm: SReg) {
    let v = get(em, sm);
    let r = match op {
        FpUnary::Mov => v,
        FpUnary::Abs => em.and_imm(v, 0x7FFF_FFFF),
        FpUnary::Neg => em.bin_imm(BinOp::Xor, v, 0x8000_0000),
    };
    put(em, sd, r);
}

/// `VMRS Rt, FPSCR`, or `VMRS APSR_nzcv, FPSCR` (`rt` = `None`): the flags from FPSCR[31:28] in the encoding of
/// [`crate::flags`] (N = bit 31 of the N word, Z = the Z word is 0).
fn vmrs(em: &mut Emit, rt: Option<Gpr>) {
    let fpscr = em.get(StateReg::Fpscr);
    if let Some(rt) = rt {
        em.set_reg(rt, fpscr);
        return;
    }
    let n = em.and_imm(fpscr, 0x8000_0000);
    let z = em.bin_imm(BinOp::LShr, fpscr, 30);
    let z = em.and_imm(z, 1);
    let z = em.bin_imm(BinOp::Xor, z, 1);
    let c = em.bit(fpscr, 29);
    let v = em.bit(fpscr, 28);
    em.put(StateReg::N, n);
    em.put(StateReg::Z, z);
    em.put(StateReg::C, c);
    em.put(StateReg::V, v);
}

/// `VLDR`/`VSTR`: one or two words at `[Rn, #offset]` (`Rn` = PC: `Align(PC, 4)`, aligned by construction like
/// an SP base).
fn transfer(em: &mut Emit, store: bool, regs: SRegs, rn: Gpr, offset: i32) {
    let base = if rn == Gpr::PC {
        let aligned = em.pc_value() & !3;
        em.c32(aligned)
    } else {
        em.reg(rn)
    };
    let addr = em.bin_imm(BinOp::Add, base, u64::from(offset.cast_unsigned()));
    if rn != Gpr::SP && rn != Gpr::PC {
        em.check_aligned(addr, Size::Word);
    }
    words(em, store, regs, addr);
}

/// `VLDM`/`VSTM`/`VPUSH`/`VPOP`: the words of `regs` from the start address on, then the writeback.
fn multiple(em: &mut Emit, store: bool, regs: SRegs, (rn, wback): (Gpr, bool), before: bool) {
    let (start, wb) = multiple_range(em, (rn, wback), regs.count.into(), before);
    words(em, store, regs, start);
    Writeback::commit(wb, em);
}

/// Loads or stores `S[first]`.. at consecutive words from `addr`. A load writes the registers only after all
/// its accesses, so a fault leaves them unchanged.
fn words(em: &mut Emit, store: bool, regs: SRegs, addr: Val) {
    let at = |em: &mut Emit, i: u8| {
        if i == 0 {
            addr
        } else {
            plus(em, addr, 4 * u32::from(i))
        }
    };
    if store {
        for i in 0..regs.count {
            let v = get(em, nth(regs.first, i));
            let a = at(em, i);
            em.store(a, v, Size::Word, (AccessKind::Data, false));
        }
        return;
    }
    let loaded: Vec<Val> = (0..regs.count)
        .map(|i| {
            let a = at(em, i);
            em.load(a, Size::Word, false, (AccessKind::Data, false))
        })
        .collect();
    for (i, v) in (0u8..).zip(loaded) {
        put(em, nth(regs.first, i), v);
    }
}

/// Calls the pure helper of `op` with `operands` and FPSCR; writes the new FPSCR and returns the result word.
fn soft_float(em: &mut Emit, op: FpOp, operands: &[Val]) -> Val {
    let fpscr = em.get(StateReg::Fpscr);
    let mut args = operands.to_vec();
    args.push(fpscr);
    let r = em.call_wide(Helper::Fp(op), &args);
    let high = em.bin_imm(BinOp::LShr, r, 32);
    let new_fpscr = em.convert(UnOp::Truncate, Ty::I32, high);
    em.put(StateReg::Fpscr, new_fpscr);
    em.convert(UnOp::Truncate, Ty::I32, r)
}
