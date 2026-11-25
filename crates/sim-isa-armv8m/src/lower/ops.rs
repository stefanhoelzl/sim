//! Short names for the ops of the IR, and the compositions every family uses.

use sim::ir::{BinOp, InstrBuilder, Value};

use crate::slots::Armv8mSlot;

/// The ops of one instruction's builder; a suffix `i` names the form with an immediate, a constant operand.
pub(super) trait Ops<'t> {
    fn k(&mut self, value: u32) -> Value<'t>;
    fn op(&mut self, op: BinOp, a: Value<'t>, b: Value<'t>) -> Value<'t>;

    fn opi(&mut self, op: BinOp, a: Value<'t>, b: u32) -> Value<'t> {
        let b = self.k(b);
        self.op(op, a, b)
    }
    fn add(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::Add, a, b)
    }
    fn sub(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::Sub, a, b)
    }
    fn and(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::And, a, b)
    }
    fn or(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::Or, a, b)
    }
    fn xor(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::Xor, a, b)
    }
    fn shl(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::Shl, a, b)
    }
    fn lshr(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::Lshr, a, b)
    }
    fn ashr(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::Ashr, a, b)
    }
    fn eq(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::Eq, a, b)
    }
    fn ltu(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::LtU, a, b)
    }
    fn lts(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::LtS, a, b)
    }
    fn mul(&mut self, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.op(BinOp::Mul, a, b)
    }
    fn addi(&mut self, a: Value<'t>, b: u32) -> Value<'t> {
        self.opi(BinOp::Add, a, b)
    }
    fn andi(&mut self, a: Value<'t>, b: u32) -> Value<'t> {
        self.opi(BinOp::And, a, b)
    }
    fn ori(&mut self, a: Value<'t>, b: u32) -> Value<'t> {
        self.opi(BinOp::Or, a, b)
    }
    fn xori(&mut self, a: Value<'t>, b: u32) -> Value<'t> {
        self.opi(BinOp::Xor, a, b)
    }
    fn shli(&mut self, a: Value<'t>, b: u32) -> Value<'t> {
        self.opi(BinOp::Shl, a, b)
    }
    fn lshri(&mut self, a: Value<'t>, b: u32) -> Value<'t> {
        self.opi(BinOp::Lshr, a, b)
    }
    fn ashri(&mut self, a: Value<'t>, b: u32) -> Value<'t> {
        self.opi(BinOp::Ashr, a, b)
    }
    fn eqi(&mut self, a: Value<'t>, b: u32) -> Value<'t> {
        self.opi(BinOp::Eq, a, b)
    }
    fn ltui(&mut self, a: Value<'t>, b: u32) -> Value<'t> {
        self.opi(BinOp::LtU, a, b)
    }
    fn ltsi(&mut self, a: Value<'t>, b: u32) -> Value<'t> {
        self.opi(BinOp::LtS, a, b)
    }
    /// The bitwise NOT.
    fn not(&mut self, a: Value<'t>) -> Value<'t> {
        self.xori(a, u32::MAX)
    }
    /// The NOT of a 0 or 1.
    fn not1(&mut self, a: Value<'t>) -> Value<'t> {
        self.xori(a, 1)
    }
    /// Bit `n` of `a`, 0 or 1.
    fn bit(&mut self, a: Value<'t>, n: u32) -> Value<'t> {
        let shifted = self.lshri(a, n);
        self.andi(shifted, 1)
    }
    /// Bits `lsb + width - 1..=lsb` of `a`, sign-extended if `signed`.
    fn field(&mut self, a: Value<'t>, lsb: u32, width: u32, signed: bool) -> Value<'t> {
        let up = self.shli(a, 32 - lsb - width);
        if signed {
            self.ashri(up, 32 - width)
        } else {
            self.lshri(up, 32 - width)
        }
    }
    /// `a` rotated right by `n`, mod 32: a rotation by 0 gives `a | a`.
    fn ror(&mut self, a: Value<'t>, n: Value<'t>) -> Value<'t> {
        let right = self.lshr(a, n);
        let zero = self.k(0);
        let back = self.sub(zero, n);
        let left = self.shl(a, back);
        self.or(right, left)
    }
    fn rori(&mut self, a: Value<'t>, n: u32) -> Value<'t> {
        let n = self.k(n);
        self.ror(a, n)
    }
    /// The signed overflow of `r = a + b`: 1 if `a` and `b` have one sign and `r` the other.
    fn add_overflow(&mut self, a: Value<'t>, b: Value<'t>, r: Value<'t>) -> Value<'t> {
        let ar = self.xor(a, r);
        let br = self.xor(b, r);
        let both = self.and(ar, br);
        self.lshri(both, 31)
    }
    /// The signed overflow of `r = a - b`.
    fn sub_overflow(&mut self, a: Value<'t>, b: Value<'t>, r: Value<'t>) -> Value<'t> {
        let ab = self.xor(a, b);
        let ar = self.xor(a, r);
        let both = self.and(ab, ar);
        self.lshri(both, 31)
    }
    /// The saturated value of a signed 32-bit result that overflowed, from the sign of the first operand `a`:
    /// `i32::MIN` for a negative one, else `i32::MAX`.
    fn saturated(&mut self, a: Value<'t>) -> Value<'t> {
        let sign = self.ashri(a, 31);
        self.xori(sign, 0x7FFF_FFFF)
    }
}

impl<'t> Ops<'t> for InstrBuilder<'_, 't, Armv8mSlot> {
    fn k(&mut self, value: u32) -> Value<'t> {
        self.constant(value)
    }
    fn op(&mut self, op: BinOp, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.binary(op, a, b)
    }
}
