//! Bit operations, extends, bit fields, saturation, packing, and the parallel (SIMD) adds and subtracts of the DSP
//! extension, composed from the ops of the IR. No operand is the pc: the decoder rejects it.

use sim::ir::Value;

use super::alu::shift_c;
use super::ops::Ops;
use super::{B, slot};
use crate::instr::{
    BitExtract, BitsOp, Extend, ExtendFrom, Parallel, ParallelKind, ParallelOp, Pkh, QArith, Reg,
    Sat,
};
use crate::slots::Armv8mSlot as S;

fn get<'t>(ir: &mut B<'_, 't>, r: Reg) -> Value<'t> {
    ir.get(slot(r))
}

/// Sets APSR.Q if `saturated`, sticky.
fn sticky_q<'t>(ir: &mut B<'_, 't>, saturated: Value<'t>) {
    let q = ir.get(S::Q);
    let q = ir.or(q, saturated);
    ir.set(S::Q, q);
}

/// CLZ, RBIT, REV, REV16, REVSH.
pub(super) fn bits(ir: &mut B<'_, '_>, op: BitsOp, rd: Reg, rm: Reg) {
    let v = get(ir, rm);
    let result = match op {
        BitsOp::Clz => clz(ir, v),
        BitsOp::Rbit => rbit(ir, v),
        BitsOp::Rev => {
            let rev16 = rev16(ir, v);
            ir.rori(rev16, 16)
        }
        BitsOp::Rev16 => rev16(ir, v),
        BitsOp::Revsh => {
            let low = ir.shli(v, 24);
            let low = ir.ashri(low, 16);
            let high = ir.field(v, 8, 8, false);
            ir.or(low, high)
        }
    };
    ir.set(slot(rd), result);
}

/// The leading zeros: a binary search, then 1 more if the rest is 0, which only 0 leaves.
fn clz<'t>(ir: &mut B<'_, 't>, v: Value<'t>) -> Value<'t> {
    let mut x = v;
    let mut n = ir.k(0);
    for shift in [16, 8, 4, 2, 1] {
        let top = ir.lshri(x, 32 - shift);
        let empty = ir.eqi(top, 0);
        let moved = ir.shli(x, shift);
        x = ir.select(empty, moved, x);
        let step = ir.k(shift);
        let zero = ir.k(0);
        let add = ir.select(empty, step, zero);
        n = ir.add(n, add);
    }
    let rest = ir.eqi(x, 0);
    ir.add(n, rest)
}

/// The bits reversed: swaps of ever larger groups.
fn rbit<'t>(ir: &mut B<'_, 't>, v: Value<'t>) -> Value<'t> {
    let mut x = v;
    for (shift, mask) in [
        (1, 0x5555_5555),
        (2, 0x3333_3333),
        (4, 0x0F0F_0F0F),
        (8, 0x00FF_00FF),
    ] {
        let down = ir.lshri(x, shift);
        let down = ir.andi(down, mask);
        let up = ir.andi(x, mask);
        let up = ir.shli(up, shift);
        x = ir.or(down, up);
    }
    ir.rori(x, 16)
}

/// The bytes of each halfword swapped.
fn rev16<'t>(ir: &mut B<'_, 't>, v: Value<'t>) -> Value<'t> {
    let down = ir.lshri(v, 8);
    let down = ir.andi(down, 0x00FF_00FF);
    let up = ir.shli(v, 8);
    let up = ir.andi(up, 0xFF00_FF00);
    ir.or(down, up)
}

/// SXTB, SXTH, SXTB16, UXTB, UXTH, UXTB16, and their accumulating forms.
pub(super) fn extend(ir: &mut B<'_, '_>, e: Extend) {
    let v = get(ir, e.rm);
    let rotated = ir.rori(v, e.rot.into());
    let result = match e.from {
        ExtendFrom::Byte | ExtendFrom::Half => {
            let width = if e.from == ExtendFrom::Byte { 8 } else { 16 };
            let value = ir.field(rotated, 0, width, e.signed);
            match e.rn {
                Some(rn) => {
                    let base = get(ir, rn);
                    ir.add(base, value)
                }
                None => value,
            }
        }
        ExtendFrom::DualByte => {
            let low = ir.field(rotated, 0, 8, e.signed);
            let high = ir.field(rotated, 16, 8, e.signed);
            let (low, high) = match e.rn {
                Some(rn) => {
                    let base = get(ir, rn);
                    let base_high = ir.lshri(base, 16);
                    (ir.add(base, low), ir.add(base_high, high))
                }
                None => (low, high),
            };
            pack(ir, low, high)
        }
    };
    ir.set(slot(e.rd), result);
}

/// The low halfwords of `low` and `high` as one word.
fn pack<'t>(ir: &mut B<'_, 't>, low: Value<'t>, high: Value<'t>) -> Value<'t> {
    let low = ir.andi(low, 0xFFFF);
    let high = ir.shli(high, 16);
    ir.or(low, high)
}

/// BFI, BFC.
pub(super) fn bit_insert(ir: &mut B<'_, '_>, rd: Reg, rn: Option<Reg>, lsb: u8, width: u8) {
    let mask = (u32::MAX >> (32 - u32::from(width))) << lsb;
    let old = get(ir, rd);
    let kept = ir.andi(old, !mask);
    let result = match rn {
        Some(rn) => {
            let v = get(ir, rn);
            let moved = ir.shli(v, lsb.into());
            let inserted = ir.andi(moved, mask);
            ir.or(kept, inserted)
        }
        None => kept,
    };
    ir.set(slot(rd), result);
}

/// SBFX, UBFX.
pub(super) fn bit_extract(ir: &mut B<'_, '_>, e: BitExtract) {
    let v = get(ir, e.rn);
    let result = ir.field(v, e.lsb.into(), e.width.into(), e.signed);
    ir.set(slot(e.rd), result);
}

/// `v` clamped to `bits` bits, signed (`SignedSatQ` [DDI0553 rB.z §E2.1.381 p.2074]) or unsigned (`UnsignedSatQ`
/// [DDI0553 rB.z §E2.1.416 p.2086]); and whether it saturated. `v` is a signed word.
fn sat_q<'t>(ir: &mut B<'_, 't>, v: Value<'t>, bits: u32, signed: bool) -> (Value<'t>, Value<'t>) {
    let (max, min) = if signed {
        let max = (1_u32 << (bits - 1)).wrapping_sub(1);
        (max, !max)
    } else {
        ((1_u32 << bits) - 1, 0)
    };
    let (max, min) = (ir.k(max), ir.k(min));
    let over = ir.lts(max, v);
    let under = ir.lts(v, min);
    let low = ir.select(under, min, v);
    let result = ir.select(over, max, low);
    (result, ir.or(over, under))
}

/// SSAT, USAT.
pub(super) fn sat(ir: &mut B<'_, '_>, s: Sat) {
    let v = get(ir, s.rn);
    let (shifted, _) = shift_c(ir, v, s.shift, false);
    let (result, saturated) = sat_q(ir, shifted, s.bits.into(), s.signed);
    sticky_q(ir, saturated);
    ir.set(slot(s.rd), result);
}

/// SSAT16, USAT16.
pub(super) fn sat16(ir: &mut B<'_, '_>, signed: bool, rd: Reg, rn: Reg, bits: u8) {
    let v = get(ir, rn);
    let low = ir.field(v, 0, 16, true);
    let high = ir.field(v, 16, 16, true);
    let (low, low_saturated) = sat_q(ir, low, bits.into(), signed);
    let (high, high_saturated) = sat_q(ir, high, bits.into(), signed);
    let saturated = ir.or(low_saturated, high_saturated);
    sticky_q(ir, saturated);
    let result = pack(ir, low, high);
    ir.set(slot(rd), result);
}

/// `a + b` (`sub`: `a - b`) saturated to a signed word, and whether it saturated.
fn add_sat<'t>(
    ir: &mut B<'_, 't>,
    a: Value<'t>,
    b: Value<'t>,
    sub: bool,
) -> (Value<'t>, Value<'t>) {
    let (sum, overflow) = if sub {
        let sum = ir.sub(a, b);
        (sum, ir.sub_overflow(a, b, sum))
    } else {
        let sum = ir.add(a, b);
        (sum, ir.add_overflow(a, b, sum))
    };
    let saturated = ir.saturated(a);
    (ir.select(overflow, saturated, sum), overflow)
}

/// QADD, QSUB, QDADD, QDSUB [DDI0553 rB.z §C2.4.149 p.801].
pub(super) fn q_arith(ir: &mut B<'_, '_>, q: QArith) {
    let (vm, vn) = (get(ir, q.rm), get(ir, q.rn));
    let vn = if q.double {
        let (doubled, saturated) = add_sat(ir, vn, vn, false);
        sticky_q(ir, saturated);
        doubled
    } else {
        vn
    };
    let (result, saturated) = add_sat(ir, vm, vn, q.sub);
    sticky_q(ir, saturated);
    ir.set(slot(q.rd), result);
}

/// One lane's operation: whether it subtracts, and which lanes of the operands it takes.
struct Lane {
    sub: bool,
    n: u32,
    m: u32,
}

/// The lanes of `op`, low first, and their width.
fn lanes(op: ParallelOp) -> (Vec<Lane>, u32) {
    let same = |sub, count| (0..count).map(|l| Lane { sub, n: l, m: l }).collect();
    match op {
        ParallelOp::Add8 => (same(false, 4), 8),
        ParallelOp::Sub8 => (same(true, 4), 8),
        ParallelOp::Add16 => (same(false, 2), 16),
        ParallelOp::Sub16 => (same(true, 2), 16),
        ParallelOp::Asx => (
            vec![
                Lane {
                    sub: true,
                    n: 0,
                    m: 1,
                },
                Lane {
                    sub: false,
                    n: 1,
                    m: 0,
                },
            ],
            16,
        ),
        ParallelOp::Sax => (
            vec![
                Lane {
                    sub: false,
                    n: 0,
                    m: 1,
                },
                Lane {
                    sub: true,
                    n: 1,
                    m: 0,
                },
            ],
            16,
        ),
    }
}

/// The parallel adds and subtracts [DDI0553 rB.z §C2.3.8.2 p.523]: S, U set APSR.GE, a bit per byte of each lane
/// whose result is at least 0 (signed, unsigned subtract) or carries out (unsigned add) [DDI0553 rB.z §C2.4.171
/// p.832]; Q, UQ saturate; SH, UH halve.
pub(super) fn parallel(ir: &mut B<'_, '_>, p: Parallel) {
    let (vn, vm) = (get(ir, p.rn), get(ir, p.rm));
    let (lanes, width) = lanes(p.op);
    let mut result = ir.k(0);
    let mut ge = ir.k(0);
    for (index, lane) in (0_u32..).zip(&lanes) {
        let ln = ir.field(vn, lane.n * width, width, p.signed);
        let lm = ir.field(vm, lane.m * width, width, p.signed);
        let exact = if lane.sub {
            ir.sub(ln, lm)
        } else {
            ir.add(ln, lm)
        };
        let value = match p.kind {
            ParallelKind::Modular => {
                let bits = ge_bits(ir, exact, lane.sub, p.signed, width);
                let bits = ir.shli(bits, index * width / 8);
                ge = ir.or(ge, bits);
                exact
            }
            ParallelKind::Saturating => sat_q(ir, exact, width, p.signed).0,
            ParallelKind::Halving => ir.ashri(exact, 1),
        };
        let value = ir.field(value, 0, width, false);
        let value = ir.shli(value, index * width);
        result = ir.or(result, value);
    }
    if p.kind == ParallelKind::Modular {
        ir.set(S::Ge, ge);
    }
    ir.set(slot(p.rd), result);
}

/// The GE bits of one lane's exact result: one bit per byte of the lane, all set or all clear.
fn ge_bits<'t>(
    ir: &mut B<'_, 't>,
    exact: Value<'t>,
    sub: bool,
    signed: bool,
    width: u32,
) -> Value<'t> {
    let set = if signed || sub {
        let negative = ir.ltsi(exact, 0);
        ir.not1(negative)
    } else {
        let below = ir.ltui(exact, 1 << width);
        ir.not1(below)
    };
    let all = ir.k((1 << (width / 8)) - 1);
    ir.mul(set, all)
}

/// SEL: each byte from Rn where its GE bit is set, else from Rm [DDI0553 rB.z §C2.4.178 p.842].
pub(super) fn sel(ir: &mut B<'_, '_>, rd: Reg, rn: Reg, rm: Reg) {
    let (a, b) = (get(ir, rn), get(ir, rm));
    let ge = ir.get(S::Ge);
    let mut mask = ir.k(0);
    for byte in 0..4 {
        let set = ir.bit(ge, byte);
        let ones = ir.k(0xFF << (8 * byte));
        let lane = ir.mul(set, ones);
        mask = ir.or(mask, lane);
    }
    let from_a = ir.and(a, mask);
    let not = ir.not(mask);
    let from_b = ir.and(b, not);
    let result = ir.or(from_a, from_b);
    ir.set(slot(rd), result);
}

/// PKHBT, PKHTB.
pub(super) fn pkh(ir: &mut B<'_, '_>, p: Pkh) {
    let (a, b) = (get(ir, p.rn), get(ir, p.rm));
    let (shifted, _) = shift_c(ir, b, p.shift, false);
    let (low, high) = if p.top { (shifted, a) } else { (a, shifted) };
    let low = ir.andi(low, 0xFFFF);
    let high = ir.andi(high, 0xFFFF_0000);
    let result = ir.or(low, high);
    ir.set(slot(p.rd), result);
}
