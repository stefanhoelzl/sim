//! Pure operations (`Bin`, `Un`, `Cmp`, `Select`, carry arithmetic) per `sim_ir::semantics`.

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{InstBuilder, Type, Value, types};
use sim_ir::{BinOp, CmpOp, DivByZero, DivOverflow, DivSemantics, Ty, UnOp, Val};

use super::{Lower, cl_ty};

impl Lower<'_, '_> {
    pub(super) fn bin_op(&mut self, d: Val, op: BinOp, (a, b): (Val, Val)) {
        let x = match self.consts.get(&b) {
            Some(&amount) if is_shift(op) => self.shift_by(op, a.ty(), self.val(a), amount),
            _ => self.bin(op, a.ty(), self.val(a), self.val(b)),
        };
        self.set(d, x);
    }

    pub(super) fn un_op(&mut self, d: Val, op: UnOp, a: Val) {
        let x = self.un(op, (a.ty(), d.ty()), self.val(a));
        self.set(d, x);
    }

    pub(super) fn cmp_op(&mut self, d: Val, op: CmpOp, (a, b): (Val, Val)) {
        let x = self.cmp(op, a.ty(), self.val(a), self.val(b));
        self.set(d, x);
    }

    pub(super) fn select_op(&mut self, dst: Val, cond: Val, (yes, no): (Val, Val)) {
        let (cond, yes, no) = (self.val(cond), self.val(yes), self.val(no));
        let picked = self.b.ins().select(cond, yes, no);
        self.set(dst, picked);
    }

    fn signed_min(&mut self, ty: Ty) -> Value {
        self.iconst(ty, 1 << (ty.bits() - 1))
    }

    fn signed_max(&mut self, ty: Ty) -> Value {
        self.iconst(ty, ty.mask() >> 1)
    }

    fn bin(&mut self, op: BinOp, ty: Ty, a: Value, b: Value) -> Value {
        let i = self.b.ins();
        match op {
            BinOp::Add => i.iadd(a, b),
            BinOp::Sub => i.isub(a, b),
            BinOp::Mul => i.imul(a, b),
            BinOp::And => i.band(a, b),
            BinOp::Or => i.bor(a, b),
            BinOp::Xor => i.bxor(a, b),
            BinOp::MulHiSigned | BinOp::MulHiUnsigned | BinOp::MulHiSignedUnsigned => {
                self.mul_hi(op, ty, a, b)
            }
            BinOp::DivUnsigned(z) => self.div_unsigned(ty, (a, b), z, true),
            BinOp::RemUnsigned(z) => self.div_unsigned(ty, (a, b), z, false),
            BinOp::DivSigned(s) => self.div_signed(ty, (a, b), s, true),
            BinOp::RemSigned(s) => self.div_signed(ty, (a, b), s, false),
            BinOp::Shl | BinOp::LShr | BinOp::AShr | BinOp::RotR | BinOp::RotL => {
                self.shift(op, ty, a, b)
            }
            BinOp::SatAddSigned | BinOp::SatSubSigned => self.sat_signed(op, ty, a, b),
            BinOp::SatAddUnsigned | BinOp::SatSubUnsigned => self.sat_unsigned(op, ty, a, b),
        }
    }

    /// Shifts and rotates by the constant `amount` (as [`Self::shift`], without its range checks).
    fn shift_by(&mut self, op: BinOp, ty: Ty, a: Value, amount: u64) -> Value {
        let w = u64::from(ty.bits());
        let i = self.b.ins();
        match op {
            BinOp::Shl if amount < w => i.ishl_imm_u(a, amount.cast_signed()),
            BinOp::LShr if amount < w => i.ushr_imm_u(a, amount.cast_signed()),
            BinOp::Shl | BinOp::LShr => self.iconst(ty, 0),
            BinOp::AShr => i.sshr_imm_u(a, amount.min(w - 1).cast_signed()),
            BinOp::RotR => i.rotr_imm_u(a, (amount % w).cast_signed()),
            _ => i.rotl_imm_u(a, (amount % w).cast_signed()),
        }
    }

    /// Shifts (amount unsigned, not masked) and rotates (amount modulo the width).
    fn shift(&mut self, op: BinOp, ty: Ty, a: Value, b: Value) -> Value {
        let w = i64::from(ty.bits());
        let big = self
            .b
            .ins()
            .icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, b, w);
        let zero = self.iconst(ty, 0);
        match op {
            BinOp::Shl => {
                let x = self.b.ins().ishl(a, b);
                self.b.ins().select(big, zero, x)
            }
            BinOp::LShr => {
                let x = self.b.ins().ushr(a, b);
                self.b.ins().select(big, zero, x)
            }
            BinOp::AShr => {
                let top = self.iconst(ty, u64::from(ty.bits() - 1));
                let amount = self.b.ins().select(big, top, b);
                self.b.ins().sshr(a, amount)
            }
            BinOp::RotR => {
                let amount = self.b.ins().band_imm_u(b, w - 1);
                self.b.ins().rotr(a, amount)
            }
            _ => {
                let amount = self.b.ins().band_imm_u(b, w - 1);
                self.b.ins().rotl(a, amount)
            }
        }
    }

    /// Signed saturating add/sub: the wrapped result unless it overflowed.
    fn sat_signed(&mut self, op: BinOp, ty: Ty, a: Value, b: Value) -> Value {
        let (r, overflow) = self.signed_overflow(op == BinOp::SatAddSigned, a, b);
        let negative = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, a, 0);
        let (min, max) = (self.signed_min(ty), self.signed_max(ty));
        let sat = self.b.ins().select(negative, min, max);
        self.b.ins().select(overflow, sat, r)
    }

    /// Signed overflow of `r = a ± b (± carry)`: add: a, b same sign and r different; sub: a, b different
    /// sign and r differs from a.
    fn overflowed(&mut self, add: bool, lhs: Value, rhs: Value, res: Value) -> Value {
        let lhs_flipped = self.b.ins().bxor(lhs, res);
        let other = if add {
            self.b.ins().bxor(rhs, res)
        } else {
            self.b.ins().bxor(lhs, rhs)
        };
        let both = self.b.ins().band(lhs_flipped, other);
        self.b.ins().icmp_imm_s(IntCC::SignedLessThan, both, 0)
    }

    fn sat_unsigned(&mut self, op: BinOp, ty: Ty, a: Value, b: Value) -> Value {
        if op == BinOp::SatAddUnsigned {
            let r = self.b.ins().iadd(a, b);
            let wrapped = self.b.ins().icmp(IntCC::UnsignedLessThan, r, a);
            let max = self.iconst(ty, ty.mask());
            self.b.ins().select(wrapped, max, r)
        } else {
            let r = self.b.ins().isub(a, b);
            let below = self.b.ins().icmp(IntCC::UnsignedLessThan, a, b);
            let zero = self.iconst(ty, 0);
            self.b.ins().select(below, zero, r)
        }
    }

    fn mul_hi(&mut self, op: BinOp, ty: Ty, a: Value, b: Value) -> Value {
        if ty == Ty::I64 {
            return self.mul_hi64(op, a, b);
        }
        let (sa, sb) = match op {
            BinOp::MulHiSigned => (true, true),
            BinOp::MulHiUnsigned => (false, false),
            _ => (true, false),
        };
        let a = self.ext(a, (cl_ty(ty), types::I64), sa);
        let b = self.ext(b, (cl_ty(ty), types::I64), sb);
        let p = self.b.ins().imul(a, b);
        let hi = self.b.ins().sshr_imm_u(p, i64::from(ty.bits()));
        self.b.ins().ireduce(cl_ty(ty), hi)
    }

    fn mul_hi64(&mut self, op: BinOp, a: Value, b: Value) -> Value {
        match op {
            BinOp::MulHiSigned => self.b.ins().smulhi(a, b),
            BinOp::MulHiUnsigned => self.b.ins().umulhi(a, b),
            _ => {
                // signed(a) * b = a * b - 2^64 * b * [a < 0]  ⇒  hi = umulhi(a, b) - (a < 0 ? b : 0)
                let hi = self.b.ins().umulhi(a, b);
                let negative = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, a, 0);
                let zero = self.b.ins().iconst(types::I64, 0);
                let fix = self.b.ins().select(negative, b, zero);
                self.b.ins().isub(hi, fix)
            }
        }
    }

    /// Zero- or sign-extends `x` from `from` to `to` (no-op unless wider).
    fn ext(&mut self, x: Value, (from, to): (Type, Type), signed: bool) -> Value {
        match (to.bits() > from.bits(), signed) {
            (false, _) => x,
            (true, false) => self.b.ins().uextend(to, x),
            (true, true) => self.b.ins().sextend(to, x),
        }
    }

    fn by_zero(&mut self, ty: Ty, z: DivByZero, a: Value) -> Value {
        match z {
            DivByZero::Zero => self.iconst(ty, 0),
            DivByZero::AllOnes => self.iconst(ty, ty.mask()),
            DivByZero::Dividend => a,
        }
    }

    /// Division operands narrower than 32 bits are divided at 32 bits.
    fn div_ty(ty: Ty) -> Type {
        cl_ty(if ty.bits() < 32 { Ty::I32 } else { ty })
    }

    fn div_unsigned(
        &mut self,
        ty: Ty,
        (a, b): (Value, Value),
        z: DivByZero,
        quotient: bool,
    ) -> Value {
        let zero = self.b.ins().icmp_imm_u(IntCC::Equal, b, 0);
        let one = self.iconst(ty, 1);
        let divisor = self.b.ins().select(zero, one, b);
        let (narrow, wide) = (cl_ty(ty), Self::div_ty(ty));
        let wa = self.ext(a, (narrow, wide), false);
        let wb = self.ext(divisor, (narrow, wide), false);
        let r = if quotient {
            self.b.ins().udiv(wa, wb)
        } else {
            self.b.ins().urem(wa, wb)
        };
        let r = self.narrow(r, wide, narrow);
        let special = self.by_zero(ty, z, a);
        self.b.ins().select(zero, special, r)
    }

    fn div_signed(
        &mut self,
        ty: Ty,
        (a, b): (Value, Value),
        s: DivSemantics,
        quotient: bool,
    ) -> Value {
        let zero = self.b.ins().icmp_imm_u(IntCC::Equal, b, 0);
        let min = self.signed_min(ty);
        let is_min = self.b.ins().icmp(IntCC::Equal, a, min);
        let all_ones = self.iconst(ty, ty.mask());
        let is_m1 = self.b.ins().icmp(IntCC::Equal, b, all_ones);
        let overflow = self.b.ins().band(is_min, is_m1);
        let bad = self.b.ins().bor(zero, overflow);
        let one = self.iconst(ty, 1);
        let divisor = self.b.ins().select(bad, one, b);
        let (narrow, wide) = (cl_ty(ty), Self::div_ty(ty));
        let wa = self.ext(a, (narrow, wide), true);
        let wb = self.ext(divisor, (narrow, wide), true);
        let r = if quotient {
            self.b.ins().sdiv(wa, wb)
        } else {
            self.b.ins().srem(wa, wb)
        };
        let r = self.narrow(r, wide, narrow);
        let at_overflow = match (s.overflow, quotient) {
            (DivOverflow::Wrap, true) => min,
            (DivOverflow::Wrap, false) => self.iconst(ty, 0),
            (DivOverflow::Saturate, true) => self.signed_max(ty),
            (DivOverflow::Saturate, false) => all_ones,
        };
        let r = self.b.ins().select(overflow, at_overflow, r);
        let special = self.by_zero(ty, s.by_zero, a);
        self.b.ins().select(zero, special, r)
    }

    /// `I1` operands as signed `i8` (0 / -1) for signed operations.
    fn signed_view(&mut self, x: Value, ty: Ty) -> Value {
        if ty == Ty::I1 {
            self.b.ins().ineg(x)
        } else {
            x
        }
    }

    fn cmp(&mut self, op: CmpOp, ty: Ty, a: Value, b: Value) -> Value {
        let cc = match op {
            CmpOp::Eq => IntCC::Equal,
            CmpOp::Ne => IntCC::NotEqual,
            CmpOp::LtSigned => IntCC::SignedLessThan,
            CmpOp::LeSigned => IntCC::SignedLessThanOrEqual,
            CmpOp::GtSigned => IntCC::SignedGreaterThan,
            CmpOp::GeSigned => IntCC::SignedGreaterThanOrEqual,
            CmpOp::LtUnsigned => IntCC::UnsignedLessThan,
            CmpOp::LeUnsigned => IntCC::UnsignedLessThanOrEqual,
            CmpOp::GtUnsigned => IntCC::UnsignedGreaterThan,
            CmpOp::GeUnsigned => IntCC::UnsignedGreaterThanOrEqual,
        };
        let (a, b) = (self.signed_view(a, ty), self.signed_view(b, ty));
        self.b.ins().icmp(cc, a, b)
    }

    /// `op a` with operand and result types `(from, to)`.
    fn un(&mut self, op: UnOp, (from, to): (Ty, Ty), a: Value) -> Value {
        match op {
            UnOp::Not if from == Ty::I1 => self.b.ins().bxor_imm_u(a, 1),
            UnOp::Not => self.b.ins().bnot(a),
            UnOp::Neg => self.b.ins().ineg(a),
            UnOp::Clz => self.clz(from, a),
            UnOp::ByteSwap => self.b.ins().bswap(a),
            UnOp::BitReverse => self.b.ins().bitrev(a),
            UnOp::ZeroExtend => self.widen(a, cl_ty(from), cl_ty(to)),
            UnOp::SignExtend => {
                let x = self.signed_view(a, from);
                if cl_ty(to) == cl_ty(from) {
                    x
                } else {
                    self.b.ins().sextend(cl_ty(to), x)
                }
            }
            UnOp::Truncate => self.fit(a, cl_ty(from), to),
            UnOp::SatSigned(n) => self.sat_signed_n(from, u32::from(n), a),
            UnOp::SatUnsigned(n) => {
                let lo = self.iconst(from, 0);
                let hi = self.iconst(from, (1u64 << n) - 1);
                self.clamp(a, lo, hi)
            }
        }
    }

    fn clz(&mut self, ty: Ty, a: Value) -> Value {
        let w = ty.bits();
        if w >= 32 {
            return self.b.ins().clz(a);
        }
        let x = self.b.ins().uextend(types::I32, a);
        let n = self.b.ins().clz(x);
        let n = self.b.ins().iadd_imm_s(n, -i64::from(32 - w));
        self.b.ins().ireduce(cl_ty(ty), n)
    }

    /// Clamp to the signed `n`-bit range (`n == width`: unchanged).
    fn sat_signed_n(&mut self, ty: Ty, n: u32, a: Value) -> Value {
        if n >= ty.bits() {
            return a;
        }
        let lim = 1u64 << (n - 1);
        let lo = self.iconst(ty, lim.wrapping_neg());
        let hi = self.iconst(ty, lim - 1);
        self.clamp(a, lo, hi)
    }

    /// Signed clamp of `x` to `lo ..= hi`.
    fn clamp(&mut self, x: Value, lo: Value, hi: Value) -> Value {
        let below = self.b.ins().icmp(IntCC::SignedLessThan, x, lo);
        let x = self.b.ins().select(below, lo, x);
        let above = self.b.ins().icmp(IntCC::SignedGreaterThan, x, hi);
        self.b.ins().select(above, hi, x)
    }

    /// `AddCarry` (`add`) / `SubBorrow`, computed at the operand width.
    pub(super) fn carry(&mut self, add: bool, op: &CarryArith) {
        if self.consts.get(&op.cin) == Some(&0) {
            return self.carry_without_input(add, op);
        }
        let ty = cl_ty(op.a.ty());
        let (lhs, rhs, cin) = (self.val(op.a), self.val(op.b), self.val(op.cin));
        let cin = self.widen(cin, types::I8, ty);
        // add: t = lhs + rhs, res = t + cin, carry = t < lhs | res < t
        // sub: t = lhs - rhs, res = t - cin, borrow = lhs < rhs | t < cin
        let (res, first, second) = if add {
            let t = self.b.ins().iadd(lhs, rhs);
            let res = self.b.ins().iadd(t, cin);
            let first = self.b.ins().icmp(IntCC::UnsignedLessThan, t, lhs);
            (
                res,
                first,
                self.b.ins().icmp(IntCC::UnsignedLessThan, res, t),
            )
        } else {
            let t = self.b.ins().isub(lhs, rhs);
            let res = self.b.ins().isub(t, cin);
            let first = self.b.ins().icmp(IntCC::UnsignedLessThan, lhs, rhs);
            (
                res,
                first,
                self.b.ins().icmp(IntCC::UnsignedLessThan, t, cin),
            )
        };
        self.set(op.res, res);
        if let Some(carry) = op.carry {
            let out = self.b.ins().bor(first, second);
            self.set(carry, out);
        }
        if let Some(overflow) = op.overflow {
            let v = self.overflowed(add, lhs, rhs, res);
            self.set(overflow, v);
        }
    }

    /// [`Self::carry`] with a constant carry (borrow) input of 0, computing only the outputs in use:
    /// `res = lhs ± rhs`, carry / borrow from `uadd_overflow` / `usub_overflow` (borrow = `lhs < rhs`), signed
    /// overflow from `sadd_overflow` / `ssub_overflow`.
    fn carry_without_input(&mut self, add: bool, op: &CarryArith) {
        let (lhs, rhs) = (self.val(op.a), self.val(op.b));
        let mut res = None;
        if let Some(carry) = op.carry {
            let (r, c) = if add {
                self.b.ins().uadd_overflow(lhs, rhs)
            } else {
                self.b.ins().usub_overflow(lhs, rhs)
            };
            self.set(carry, c);
            res = Some(r);
        }
        if let Some(overflow) = op.overflow {
            let (r, v) = self.signed_overflow(add, lhs, rhs);
            self.set(overflow, v);
            res = res.or(Some(r));
        }
        let res = match res {
            Some(r) => r,
            None if add => self.b.ins().iadd(lhs, rhs),
            None => self.b.ins().isub(lhs, rhs),
        };
        self.set(op.res, res);
    }

    /// Wrapped `lhs ± rhs` and its signed overflow.
    fn signed_overflow(&mut self, add: bool, lhs: Value, rhs: Value) -> (Value, Value) {
        if add {
            self.b.ins().sadd_overflow(lhs, rhs)
        } else {
            self.b.ins().ssub_overflow(lhs, rhs)
        }
    }
}

const fn is_shift(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::Shl | BinOp::LShr | BinOp::AShr | BinOp::RotR | BinOp::RotL
    )
}

/// Operands and results of `AddCarry` / `SubBorrow` (carry = borrow for subtraction).
pub(super) struct CarryArith {
    pub res: Val,
    pub carry: Option<Val>,
    pub overflow: Option<Val>,
    pub a: Val,
    pub b: Val,
    pub cin: Val,
}
