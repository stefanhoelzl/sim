//! Multiplies (32- and 64-bit results, DSP), `USAD8` and divides.

use sim_ir::{BinOp, CmpOp, DivByZero, DivOverflow, DivSemantics, Ty, UnOp, Val};

use super::alu::{ext, set_nz, set_q};
use super::emit::Emit;
use crate::ids::{Gpr, Trap, UsageFault};
use crate::instr::{DspMul, DspMulOp, LongMulOp, MulAcc, MulLong};

/// `MUL`, `MULS` (N and Z only).
pub(super) fn mul(em: &mut Emit, flags: bool, rd: Gpr, rn: Gpr, rm: Gpr) {
    let (vn, vm) = (em.reg(rn), em.reg(rm));
    let v = em.bin(BinOp::Mul, vn, vm);
    em.set_reg(rd, v);
    if flags {
        set_nz(em, v);
    }
}

/// `MLA`, `MLS`.
pub(super) fn mul_acc(em: &mut Emit, ins: MulAcc) {
    let (vn, vm, a) = (em.reg(ins.rn), em.reg(ins.rm), em.reg(ins.ra));
    let p = em.bin(BinOp::Mul, vn, vm);
    let v = if ins.sub {
        em.bin(BinOp::Sub, a, p)
    } else {
        em.bin(BinOp::Add, a, p)
    };
    em.set_reg(ins.rd, v);
}

/// `x` extended to 64 bits.
fn wide(em: &mut Emit, ins: Val, signed: bool) -> Val {
    let op = if signed {
        UnOp::SignExtend
    } else {
        UnOp::ZeroExtend
    };
    em.convert(op, Ty::I64, ins)
}

/// The signed halfword of `x` (`top` or bottom) as a 32-bit value.
fn half(em: &mut Emit, ins: Val, top: bool) -> Val {
    if top {
        em.bin_imm(BinOp::AShr, ins, 16)
    } else {
        ext(em, ins, Ty::I16, true)
    }
}

/// The two signed halfword products of `SMUAD`-style instructions (Rm's halves swapped by `exchange`).
fn dual_products(em: &mut Emit, vn: Val, vm: Val, exchange: bool) -> (Val, Val) {
    let vm = if exchange {
        em.bin_imm(BinOp::RotR, vm, 16)
    } else {
        vm
    };
    let (nl, ml) = (half(em, vn, false), half(em, vm, false));
    let (nh, mh) = (half(em, vn, true), half(em, vm, true));
    let lo = em.bin(BinOp::Mul, nl, ml);
    let hi = em.bin(BinOp::Mul, nh, mh);
    (lo, hi)
}

/// 64-bit products: `SMULL` .. `SMLSLD`; writes `RdLo` then `RdHi`.
pub(super) fn mul_long(em: &mut Emit, ins: MulLong) {
    let (vn, vm) = (em.reg(ins.rn), em.reg(ins.rm));
    let acc = |em: &mut Emit| {
        let (lo, hi) = (em.reg(ins.lo), em.reg(ins.hi));
        let lo = wide(em, lo, false);
        let hi = wide(em, hi, false);
        let hi = em.bin_imm(BinOp::Shl, hi, 32);
        em.bin(BinOp::Or, hi, lo)
    };
    let res = match ins.op {
        LongMulOp::Smull | LongMulOp::Umull => product(em, vn, vm, ins.op == LongMulOp::Smull),
        LongMulOp::Smlal | LongMulOp::Umlal => {
            let p = product(em, vn, vm, ins.op == LongMulOp::Smlal);
            let a = acc(em);
            em.bin(BinOp::Add, p, a)
        }
        LongMulOp::Umaal => {
            let p = product(em, vn, vm, false);
            let (lo, hi) = (em.reg(ins.lo), em.reg(ins.hi));
            let lo = wide(em, lo, false);
            let hi = wide(em, hi, false);
            let p = em.bin(BinOp::Add, p, lo);
            em.bin(BinOp::Add, p, hi)
        }
        LongMulOp::SmlalHalves { n: nt, m: mt } => {
            let (a, b) = (half(em, vn, nt), half(em, vm, mt));
            let p = em.bin(BinOp::Mul, a, b);
            let p = wide(em, p, true);
            let a = acc(em);
            em.bin(BinOp::Add, p, a)
        }
        LongMulOp::SmlalDual { sub, exchange } => {
            let (lo, hi) = dual_products(em, vn, vm, exchange);
            let (lo, hi) = (wide(em, lo, true), wide(em, hi, true));
            let op = if sub { BinOp::Sub } else { BinOp::Add };
            let p = em.bin(op, lo, hi);
            let a = acc(em);
            em.bin(BinOp::Add, p, a)
        }
    };
    let lo = em.convert(UnOp::Truncate, Ty::I32, res);
    let hi = em.bin_imm(BinOp::LShr, res, 32);
    let hi = em.convert(UnOp::Truncate, Ty::I32, hi);
    em.set_reg(ins.lo, lo);
    em.set_reg(ins.hi, hi);
}

/// The 64-bit product of two 32-bit values.
fn product(em: &mut Emit, a: Val, b: Val, signed: bool) -> Val {
    let (a, b) = (wide(em, a, signed), wide(em, b, signed));
    em.bin(BinOp::Mul, a, b)
}

/// DSP multiplies with a 32-bit result. The sum is formed in 64 bits; Q is set when the 32-bit result
/// differs from it (the Arm pseudocode's `result != SInt(result<31:0>)`), for the forms that can overflow.
pub(super) fn dsp_mul(em: &mut Emit, ins: DspMul) {
    let (vn, vm) = (em.reg(ins.rn), em.reg(ins.rm));
    let (sum, check_q) = match ins.op {
        DspMulOp::Halves { n: nt, m: mt } => {
            let (a, b) = (half(em, vn, nt), half(em, vm, mt));
            let p = em.bin(BinOp::Mul, a, b);
            (wide(em, p, true), false)
        }
        DspMulOp::Word { m: mt } => {
            let b = half(em, vm, mt);
            let p = product(em, vn, b, true);
            (em.bin_imm(BinOp::AShr, p, 16), false)
        }
        DspMulOp::Dual { sub, exchange } => {
            let (lo, hi) = dual_products(em, vn, vm, exchange);
            let (lo, hi) = (wide(em, lo, true), wide(em, hi, true));
            let op = if sub { BinOp::Sub } else { BinOp::Add };
            // Only SMUAD can overflow without an accumulator (0x8000 * 0x8000 twice).
            (em.bin(op, lo, hi), !sub)
        }
        DspMulOp::MostSignificant { sub, round } => {
            most_significant(em, ins, vn, vm, (sub, round));
            return;
        }
    };
    let sum = match ins.ra {
        Some(ra) => {
            let a = em.reg(ra);
            let a = wide(em, a, true);
            em.bin(BinOp::Add, sum, a)
        }
        None => sum,
    };
    let res = em.convert(UnOp::Truncate, Ty::I32, sum);
    em.set_reg(ins.rd, res);
    if check_q || ins.ra.is_some() {
        let back = wide(em, res, true);
        let q = em.cmp(CmpOp::Ne, back, sum);
        set_q(em, q);
    }
}

/// `SMMUL`, `SMMLA`, `SMMLS` (`R` rounds by adding `0x8000_0000` before taking the top word).
fn most_significant(em: &mut Emit, ins: DspMul, vn: Val, vm: Val, (sub, round): (bool, bool)) {
    let p = product(em, vn, vm, true);
    let v = match ins.ra {
        Some(ra) => {
            let a = em.reg(ra);
            let a = wide(em, a, false);
            let a = em.bin_imm(BinOp::Shl, a, 32);
            let op = if sub { BinOp::Sub } else { BinOp::Add };
            em.bin(op, a, p)
        }
        None => p,
    };
    let v = if round {
        em.bin_imm(BinOp::Add, v, 0x8000_0000)
    } else {
        v
    };
    let top = em.bin_imm(BinOp::LShr, v, 32);
    let res = em.convert(UnOp::Truncate, Ty::I32, top);
    em.set_reg(ins.rd, res);
}

/// `USAD8`, `USADA8`: sum of absolute byte differences (+ Ra).
pub(super) fn usad8(em: &mut Emit, rd: Gpr, rn: Gpr, rm: Gpr, ra: Option<Gpr>) {
    let (vn, vm) = (em.reg(rn), em.reg(rm));
    let mut sum = match ra {
        Some(ra) => em.reg(ra),
        None => em.c32(0),
    };
    for i in 0..4 {
        let (a, b) = (byte(em, vn, i), byte(em, vm, i));
        let d = em.bin(BinOp::Sub, a, b);
        let neg = em.un(UnOp::Neg, d);
        let below = em.cmp_imm(CmpOp::LtSigned, d, 0);
        let abs = em.select(below, neg, d);
        sum = em.bin(BinOp::Add, sum, abs);
    }
    em.set_reg(rd, sum);
}

/// Byte `i` of `x`, zero-extended.
fn byte(em: &mut Emit, ins: Val, i: u32) -> Val {
    let shifted = em.bin_imm(BinOp::LShr, ins, u64::from(8 * i));
    em.and_imm(shifted, 0xFF)
}

/// `SDIV`, `UDIV`: a zero divisor raises DIVBYZERO with `CCR.DIV_0_TRP` (in the translation configuration), else
/// gives 0; `MIN / -1` wraps.
pub(super) fn div(em: &mut Emit, signed: bool, rd: Gpr, rn: Gpr, rm: Gpr) {
    let (vn, vm) = (em.reg(rn), em.reg(rm));
    if em.config().div_0_trp {
        let nonzero = em.cmp_imm(CmpOp::Ne, vm, 0);
        let skip = em.skip_if(nonzero);
        em.trap(Trap::Usage(UsageFault::DivByZero));
        em.end_skip(skip);
    }
    let op = if signed {
        BinOp::DivSigned(DivSemantics {
            by_zero: DivByZero::Zero,
            overflow: DivOverflow::Wrap,
        })
    } else {
        BinOp::DivUnsigned(DivByZero::Zero)
    };
    let v = em.bin(op, vn, vm);
    em.set_reg(rd, v);
}
