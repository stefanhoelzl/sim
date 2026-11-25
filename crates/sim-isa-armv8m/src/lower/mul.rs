//! Multiplies, multiply-accumulates, long multiplies, divides, and USAD8 [DDI0553 rB.z §C2.3.9 p.525]
//! [DDI0553 rB.z §C2.3.10 p.525]. A 64-bit value is a pair of words, low first.

use sim::ir::{BinOp, Value};

use super::ops::Ops;
use super::{B, set_nz, slot};
use crate::instr::{DspMul, DspMulOp, LongMulOp, MulAcc, MulLong, Reg};
use crate::slots::Armv8mSlot as S;

type Pair<'t> = (Value<'t>, Value<'t>);
/// The values of Rn and Rm.
type Operands<'t> = (Value<'t>, Value<'t>);

/// MUL, MULS.
pub(super) fn mul(ir: &mut B<'_, '_>, flags: bool, rd: Reg, rn: Reg, rm: Reg) {
    let (a, b) = (get(ir, rn), get(ir, rm));
    let product = ir.mul(a, b);
    if flags {
        set_nz(ir, product);
    }
    ir.set(slot(rd), product);
}

/// SDIV, UDIV: a divisor of 0 gives 0, `CCR.DIV_0_TRP` being 0 at reset [DDI0553 rB.z §C2.4.177 p.841]; the IR's
/// `DivS` gives `i32::MIN` for `i32::MIN / -1`, as SDIV does.
pub(super) fn div(ir: &mut B<'_, '_>, signed: bool, rd: Reg, rn: Reg, rm: Reg) {
    let (a, b) = (get(ir, rn), get(ir, rm));
    let op = if signed { BinOp::DivS } else { BinOp::DivU };
    let quotient = ir.op(op, a, b);
    ir.set(slot(rd), quotient);
}

/// A register of a multiply: never the pc, which the decoder rejects.
fn get<'t>(ir: &mut B<'_, 't>, r: Reg) -> Value<'t> {
    ir.get(slot(r))
}

/// MLA, MLS.
pub(super) fn mul_acc(ir: &mut B<'_, '_>, m: MulAcc) {
    let (a, b, acc) = (get(ir, m.rn), get(ir, m.rm), get(ir, m.ra));
    let product = ir.mul(a, b);
    let result = if m.sub {
        ir.sub(acc, product)
    } else {
        ir.add(acc, product)
    };
    ir.set(slot(m.rd), result);
}

/// The 64-bit sum of two pairs.
fn add64<'t>(ir: &mut B<'_, 't>, (alo, ahi): Pair<'t>, (blo, bhi): Pair<'t>) -> Pair<'t> {
    let lo = ir.add(alo, blo);
    let carry = ir.ltu(lo, alo);
    let hi = ir.add(ahi, bhi);
    (lo, ir.add(hi, carry))
}

/// The 64-bit difference of two pairs.
fn sub64<'t>(ir: &mut B<'_, 't>, (alo, ahi): Pair<'t>, (blo, bhi): Pair<'t>) -> Pair<'t> {
    let lo = ir.sub(alo, blo);
    let borrow = ir.ltu(alo, blo);
    let hi = ir.sub(ahi, bhi);
    (lo, ir.sub(hi, borrow))
}

/// A signed word as a 64-bit pair.
fn widen<'t>(ir: &mut B<'_, 't>, v: Value<'t>) -> Pair<'t> {
    (v, ir.ashri(v, 31))
}

/// Halfword `top` of `v`, sign-extended.
fn half<'t>(ir: &mut B<'_, 't>, v: Value<'t>, top: bool) -> Value<'t> {
    ir.field(v, if top { 16 } else { 0 }, 16, true)
}

/// The 64-bit product of two words.
fn product64<'t>(ir: &mut B<'_, 't>, a: Value<'t>, b: Value<'t>, signed: bool) -> Pair<'t> {
    let lo = ir.mul(a, b);
    let op = if signed { BinOp::MulHiS } else { BinOp::MulHiU };
    (lo, ir.op(op, a, b))
}

/// SMULL, UMULL, SMLAL, UMLAL, UMAAL, `SMLALxy`, SMLALD, SMLSLD.
pub(super) fn long(ir: &mut B<'_, '_>, m: MulLong) {
    let (vn, vm) = (get(ir, m.rn), get(ir, m.rm));
    let acc = (get(ir, m.lo), get(ir, m.hi));
    let (lo, hi) = match m.op {
        LongMulOp::Smull => product64(ir, vn, vm, true),
        LongMulOp::Umull => product64(ir, vn, vm, false),
        LongMulOp::Smlal => {
            let p = product64(ir, vn, vm, true);
            add64(ir, acc, p)
        }
        LongMulOp::Umlal => {
            let p = product64(ir, vn, vm, false);
            add64(ir, acc, p)
        }
        LongMulOp::Umaal => {
            let p = product64(ir, vn, vm, false);
            let zero = ir.k(0);
            let with_lo = add64(ir, p, (acc.0, zero));
            add64(ir, with_lo, (acc.1, zero))
        }
        LongMulOp::SmlalHalves { n, m: top } => {
            let (hn, hm) = (half(ir, vn, n), half(ir, vm, top));
            let product = ir.mul(hn, hm);
            let p = widen(ir, product);
            add64(ir, acc, p)
        }
        LongMulOp::SmlalDual { sub, exchange } => {
            let p = dual_products(ir, (vn, vm), sub, exchange);
            add64(ir, acc, p)
        }
    };
    ir.set(slot(m.lo), lo);
    ir.set(slot(m.hi), hi);
}

/// `a.lo * b.lo ± a.hi * b.hi` of the signed halfwords, in 64 bits; `exchange` swaps `b`'s halves.
fn dual_products<'t>(
    ir: &mut B<'_, 't>,
    (a, b): Operands<'t>,
    sub: bool,
    exchange: bool,
) -> Pair<'t> {
    let (alo, ahi) = (half(ir, a, false), half(ir, a, true));
    let (blo, bhi) = (half(ir, b, exchange), half(ir, b, !exchange));
    let low = ir.mul(alo, blo);
    let high = ir.mul(ahi, bhi);
    let (low, high) = (widen(ir, low), widen(ir, high));
    if sub {
        sub64(ir, low, high)
    } else {
        add64(ir, low, high)
    }
}

/// Sets APSR.Q if `overflow`, sticky.
fn saturate_q<'t>(ir: &mut B<'_, 't>, overflow: Value<'t>) {
    let q = ir.get(S::Q);
    let q = ir.or(q, overflow);
    ir.set(S::Q, q);
}

/// `SMULxy`, `SMLAxy`, `SMULWy`, `SMLAWy`, SMUAD, SMLAD, SMUSD, SMLSD, SMMUL, SMMLA, SMMLS.
pub(super) fn dsp(ir: &mut B<'_, '_>, m: DspMul) {
    let (vn, vm) = (get(ir, m.rn), get(ir, m.rm));
    let acc = m.ra.map(|ra| get(ir, ra));
    let result = match m.op {
        DspMulOp::Halves { n, m: top } => {
            let (hn, hm) = (half(ir, vn, n), half(ir, vm, top));
            let product = ir.mul(hn, hm);
            accumulate(ir, product, acc)
        }
        DspMulOp::Word { m: top } => {
            let hm = half(ir, vm, top);
            let (lo, hi) = product64(ir, vn, hm, true);
            let lo = ir.lshri(lo, 16);
            let hi = ir.shli(hi, 16);
            let product = ir.or(lo, hi);
            accumulate(ir, product, acc)
        }
        DspMulOp::Dual { sub, exchange } => dual(ir, (vn, vm), acc, sub, exchange),
        DspMulOp::MostSignificant { sub, round } => most_significant(ir, (vn, vm), acc, sub, round),
    };
    ir.set(slot(m.rd), result);
}

/// `product + acc`, APSR.Q set on a signed overflow; the product alone without an accumulator.
fn accumulate<'t>(ir: &mut B<'_, 't>, product: Value<'t>, acc: Option<Value<'t>>) -> Value<'t> {
    match acc {
        None => product,
        Some(acc) => {
            let sum = ir.add(product, acc);
            let overflow = ir.add_overflow(product, acc, sum);
            saturate_q(ir, overflow);
            sum
        }
    }
}

/// SMUAD, SMLAD, SMUSD, SMLSD: APSR.Q set if the exact result doesn't fit 32 bits, except for SMUSD, which can't
/// overflow (its pseudocode sets no Q).
fn dual<'t>(
    ir: &mut B<'_, 't>,
    operands: Operands<'t>,
    acc: Option<Value<'t>>,
    sub: bool,
    exchange: bool,
) -> Value<'t> {
    let products = dual_products(ir, operands, sub, exchange);
    let (lo, hi) = match acc {
        Some(acc) => {
            let acc = widen(ir, acc);
            add64(ir, products, acc)
        }
        None => products,
    };
    if !(sub && acc.is_none()) {
        let sign = ir.ashri(lo, 31);
        let fits = ir.eq(sign, hi);
        let overflow = ir.not1(fits);
        saturate_q(ir, overflow);
    }
    lo
}

/// SMMUL, SMMLA, SMMLS: the top word of `(acc << 32) ± a * b`, rounded if `round`.
fn most_significant<'t>(
    ir: &mut B<'_, 't>,
    (vn, vm): Operands<'t>,
    acc: Option<Value<'t>>,
    sub: bool,
    round: bool,
) -> Value<'t> {
    let product = product64(ir, vn, vm, true);
    let zero = ir.k(0);
    let acc = (zero, acc.unwrap_or(zero));
    let (lo, hi) = if sub {
        sub64(ir, acc, product)
    } else {
        add64(ir, acc, product)
    };
    if round {
        let half = ir.k(0x8000_0000);
        add64(ir, (lo, hi), (half, zero)).1
    } else {
        hi
    }
}

/// USAD8, USADA8: the sum of the absolute differences of the bytes.
pub(super) fn usad8(ir: &mut B<'_, '_>, rd: Reg, rn: Reg, rm: Reg, ra: Option<Reg>) {
    let (vn, vm) = (get(ir, rn), get(ir, rm));
    let mut sum = match ra {
        Some(ra) => get(ir, ra),
        None => ir.k(0),
    };
    for lane in 0..4 {
        let bn = ir.field(vn, 8 * lane, 8, false);
        let bm = ir.field(vm, 8 * lane, 8, false);
        let diff = ir.sub(bn, bm);
        let negative = ir.ltsi(diff, 0);
        let zero = ir.k(0);
        let negated = ir.sub(zero, diff);
        let absolute = ir.select(negative, negated, diff);
        sum = ir.add(sum, absolute);
    }
    ir.set(slot(rd), sum);
}
