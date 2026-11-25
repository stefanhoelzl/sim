//! Data processing: the shifter [DDI0553 rB.z §E2.1.378 p.2073] and `AddWithCarry` [DDI0553 rB.z §E2.1.20 p.1933],
//! composed from the ops of the IR.

use sim::ir::Value;

use super::ops::Ops;
use super::{B, Ctx, End, read, set_nz, write};
use crate::instr::{DataProc, DpOp, Operand, Reg, Shift, ShiftKind};
use crate::slots::Armv8mSlot as S;

pub(super) fn data_processing<'t>(ir: &mut B<'_, 't>, ctx: &Ctx<'_, '_>, dp: DataProc) -> End<'t> {
    let logical = !matches!(
        dp.op,
        DpOp::Add | DpOp::Adc | DpOp::Sub | DpOp::Sbc | DpOp::Rsb | DpOp::Cmp | DpOp::Cmn
    );
    let (op2, carry) = operand(ir, ctx, dp.op2, dp.flags && logical);
    let result = if logical {
        let result = logic(ir, ctx, dp, op2);
        if dp.flags {
            set_nz(ir, result);
            if let Some(carry) = carry {
                ir.set(S::C, carry);
            }
        }
        result
    } else {
        arithmetic(ir, ctx, dp, op2)
    };
    if matches!(dp.op, DpOp::Tst | DpOp::Teq | DpOp::Cmp | DpOp::Cmn) {
        End::Next
    } else if dp.rd == Reg::PC {
        // ALUWritePC: BranchWritePC, bit 0 cleared [DDI0553 rB.z §E2.1.35 p.1938].
        End::Pc(ir.andi(result, !1))
    } else {
        write(ir, dp.rd, result);
        End::Next
    }
}

fn logic<'t>(ir: &mut B<'_, 't>, ctx: &Ctx<'_, '_>, dp: DataProc, op2: Value<'t>) -> Value<'t> {
    match dp.op {
        DpOp::Mov => op2,
        DpOp::Mvn => ir.not(op2),
        op => {
            let rn = read(ir, ctx, dp.rn);
            match op {
                DpOp::Bic => {
                    let not = ir.not(op2);
                    ir.and(rn, not)
                }
                DpOp::Orr => ir.or(rn, op2),
                DpOp::Orn => {
                    let not = ir.not(op2);
                    ir.or(rn, not)
                }
                DpOp::Eor | DpOp::Teq => ir.xor(rn, op2),
                _ => ir.and(rn, op2),
            }
        }
    }
}

/// The carry into `AddWithCarry`.
#[derive(Clone, Copy)]
enum Carry<'t> {
    Zero,
    One,
    Flag(Value<'t>),
}

fn arithmetic<'t>(
    ir: &mut B<'_, 't>,
    ctx: &Ctx<'_, '_>,
    dp: DataProc,
    op2: Value<'t>,
) -> Value<'t> {
    let rn = read(ir, ctx, dp.rn);
    let (x, y, carry) = match dp.op {
        DpOp::Add | DpOp::Cmn => (rn, op2, Carry::Zero),
        DpOp::Adc => (rn, op2, Carry::Flag(ir.get(S::C))),
        DpOp::Sbc => (rn, ir.not(op2), Carry::Flag(ir.get(S::C))),
        DpOp::Rsb => (ir.not(rn), op2, Carry::One),
        _ => (rn, ir.not(op2), Carry::One),
    };
    let (result, c, v) = add_with_carry(ir, x, y, carry);
    if dp.flags {
        set_nz(ir, result);
        ir.set(S::C, c);
        ir.set(S::V, v);
    }
    result
}

/// `AddWithCarry(x, y, carry)`: the sum, the carry out, the signed overflow.
fn add_with_carry<'t>(
    ir: &mut B<'_, 't>,
    x: Value<'t>,
    y: Value<'t>,
    carry: Carry<'t>,
) -> (Value<'t>, Value<'t>, Value<'t>) {
    let sum = ir.add(x, y);
    let first = ir.ltu(sum, x);
    let carry = match carry {
        Carry::Zero => None,
        Carry::One => Some(ir.k(1)),
        Carry::Flag(c) => Some(c),
    };
    let (result, c) = match carry {
        None => (sum, first),
        Some(carry) => {
            let result = ir.add(sum, carry);
            let second = ir.ltu(result, sum);
            (result, ir.or(first, second))
        }
    };
    let v = ir.add_overflow(x, y, result);
    (result, c, v)
}

/// The second operand and, if `carry`, the shifter's carry out (`None`: APSR.C stays).
fn operand<'t>(
    ir: &mut B<'_, 't>,
    ctx: &Ctx<'_, '_>,
    op2: Operand,
    carry: bool,
) -> (Value<'t>, Option<Value<'t>>) {
    match op2 {
        Operand::Imm { value, carry: out } => (ir.k(value), out.map(|c| ir.k(u32::from(c)))),
        Operand::Reg(rm, shift) => {
            let value = read(ir, ctx, rm);
            shift_c(ir, value, shift, carry)
        }
        Operand::RegShifted { rm, kind, rs } => {
            let value = read(ir, ctx, rm);
            let amount = read(ir, ctx, rs);
            let amount = ir.andi(amount, 0xFF);
            reg_shift_c(ir, value, kind, amount, carry)
        }
    }
}

/// `Shift_C` by an immediate [DDI0553 rB.z §E2.1.379 p.2073]; the carry only if `carry`.
pub(super) fn shift_c<'t>(
    ir: &mut B<'_, 't>,
    v: Value<'t>,
    shift: Shift,
    carry: bool,
) -> (Value<'t>, Option<Value<'t>>) {
    let (result, out) = match shift {
        Shift::Lsl(0) => return (v, None),
        Shift::Lsl(n) => (ir.shli(v, n.into()), 32 - u32::from(n)),
        Shift::Lsr(32) => (ir.k(0), 31),
        Shift::Lsr(n) => (ir.lshri(v, n.into()), u32::from(n) - 1),
        Shift::Asr(n) => (ir.ashri(v, u32::from(n).min(31)), u32::from(n) - 1),
        Shift::Ror(n) => {
            let result = ir.rori(v, n.into());
            return (result, carry.then(|| ir.bit(result, 31)));
        }
        Shift::Rrx => {
            let c = ir.get(S::C);
            let top = ir.shli(c, 31);
            let rest = ir.lshri(v, 1);
            (ir.or(top, rest), 0)
        }
    };
    (result, carry.then(|| ir.bit(v, out.min(31))))
}

/// `Shift_C` by the low byte of a register, `amount` [DDI0553 rB.z §E2.1.379 p.2073]: LSL and LSR by 32 or more
/// give 0, ASR gives the sign; an amount of 0 leaves the value and the carry.
fn reg_shift_c<'t>(
    ir: &mut B<'_, 't>,
    v: Value<'t>,
    kind: ShiftKind,
    amount: Value<'t>,
    carry: bool,
) -> (Value<'t>, Option<Value<'t>>) {
    let below32 = ir.ltui(amount, 32);
    let zero = ir.k(0);
    let (result, out) = match kind {
        ShiftKind::Lsl | ShiftKind::Lsr => {
            let shifted = if kind == ShiftKind::Lsl {
                ir.shl(v, amount)
            } else {
                ir.lshr(v, amount)
            };
            (
                ir.select(below32, shifted, zero),
                carry.then(|| out_lsl_lsr(ir, v, kind, amount)),
            )
        }
        ShiftKind::Asr => {
            let thirty_one = ir.k(31);
            let by = ir.select(below32, amount, thirty_one);
            (ir.ashr(v, by), carry.then(|| out_asr(ir, v, amount)))
        }
        ShiftKind::Ror => {
            let by = ir.andi(amount, 31);
            let result = ir.ror(v, by);
            (result, carry.then(|| ir.bit(result, 31)))
        }
    };
    let out = out.map(|out| {
        let none = ir.eqi(amount, 0);
        let c = ir.get(S::C);
        ir.select(none, c, out)
    });
    (result, out)
}

/// The carry out of LSL or LSR by 1 or more: the last bit shifted out, 0 past 32.
fn out_lsl_lsr<'t>(
    ir: &mut B<'_, 't>,
    v: Value<'t>,
    kind: ShiftKind,
    amount: Value<'t>,
) -> Value<'t> {
    let less = ir.addi(amount, u32::MAX);
    let bit = if kind == ShiftKind::Lsl {
        let up = ir.shl(v, less);
        ir.lshri(up, 31)
    } else {
        let down = ir.lshr(v, less);
        ir.andi(down, 1)
    };
    let within = ir.ltui(amount, 33);
    let zero = ir.k(0);
    ir.select(within, bit, zero)
}

/// The carry out of ASR by 1 or more: bit `amount - 1`, the sign from 32 on.
fn out_asr<'t>(ir: &mut B<'_, 't>, v: Value<'t>, amount: Value<'t>) -> Value<'t> {
    let less = ir.addi(amount, u32::MAX);
    let within = ir.ltui(amount, 33);
    let thirty_one = ir.k(31);
    let by = ir.select(within, less, thirty_one);
    let down = ir.ashr(v, by);
    ir.andi(down, 1)
}

/// ADR: `Align(PC, 4) + offset`.
pub(super) fn adr<'t>(ir: &mut B<'_, 't>, ctx: &Ctx<'_, '_>, rd: Reg, offset: i32) -> End<'t> {
    let value = ir.k((ctx.pc() & !3).wrapping_add_signed(offset));
    write(ir, rd, value);
    End::Next
}

/// MOVT: the immediate into the top halfword.
pub(super) fn movt<'t>(ir: &mut B<'_, 't>, rd: Reg, imm: u16) -> End<'t> {
    let old = ir.get(super::slot(rd));
    let low = ir.andi(old, 0xFFFF);
    let value = ir.ori(low, u32::from(imm) << 16);
    write(ir, rd, value);
    End::Next
}
