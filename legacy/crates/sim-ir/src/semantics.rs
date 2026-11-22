//! Reference semantics of the pure operations, shared by constant folding and the evaluator.
//!
//! Values are bit patterns kept zero-extended in a `u64` (`value & !ty.mask() == 0`). Every function takes
//! operands in that form and returns results in that form; signed operations read operands as two's
//! complement of the type's width. All functions are total: no panics, no traps.

use crate::op::{BinOp, CmpOp, DivByZero, DivOverflow, DivSemantics, UnOp};
use crate::types::Ty;

/// Reads `x` (the low `bits` bits) as a signed number.
///
/// ```
/// assert_eq!(sim_ir::semantics::sign_extend(0x80, 8), -128);
/// assert_eq!(sim_ir::semantics::sign_extend(0x7F, 8), 127);
/// ```
#[must_use]
#[expect(
    clippy::cast_possible_wrap,
    reason = "reinterpreting the bit pattern is the point"
)]
pub const fn sign_extend(x: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((x << shift) as i64) >> shift
}

/// The low `ty` bits of a signed number.
#[expect(
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    reason = "two's-complement truncation"
)]
const fn wrap_signed(x: i128, ty: Ty) -> u64 {
    (x as u64) & ty.mask()
}

const fn signed_min(ty: Ty) -> i128 {
    -(1i128 << (ty.bits() - 1))
}

const fn signed_max(ty: Ty) -> i128 {
    (1i128 << (ty.bits() - 1)) - 1
}

const fn clamp(x: i128, lo: i128, hi: i128) -> i128 {
    if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}

const fn signed(x: u64, ty: Ty) -> i128 {
    sign_extend(x, ty.bits()) as i128
}

/// `a op b` for operands of type `ty` (see [`BinOp`] for the meaning of each operation).
///
/// ```
/// use sim_ir::{semantics::bin, BinOp, Ty};
/// assert_eq!(bin(BinOp::Add, Ty::I8, 0xFF, 2), 1);
/// assert_eq!(bin(BinOp::Shl, Ty::I32, 1, 32), 0);
/// assert_eq!(bin(BinOp::SatAddSigned, Ty::I8, 0x7F, 1), 0x7F);
/// ```
#[must_use]
pub fn bin(op: BinOp, ty: Ty, a: u64, b: u64) -> u64 {
    let width = ty.bits();
    let mask = ty.mask();
    let (sa, sb) = (signed(a, ty), signed(b, ty));
    let (ua, ub) = (u128::from(a), u128::from(b));
    match op {
        BinOp::Add => a.wrapping_add(b) & mask,
        BinOp::Sub => a.wrapping_sub(b) & mask,
        BinOp::Mul => a.wrapping_mul(b) & mask,
        BinOp::MulHiSigned => wrap_signed((sa * sb) >> width, ty),
        BinOp::MulHiUnsigned => wrap_signed(((ua * ub) >> width).cast_signed(), ty),
        BinOp::MulHiSignedUnsigned => wrap_signed((sa * ub.cast_signed()) >> width, ty),
        BinOp::DivUnsigned(z) => a.checked_div(b).unwrap_or_else(|| by_zero(z, a, mask)),
        BinOp::RemUnsigned(z) => a.checked_rem(b).unwrap_or_else(|| by_zero(z, a, mask)),
        BinOp::DivSigned(s) => div_signed(s, ty, a, b, true),
        BinOp::RemSigned(s) => div_signed(s, ty, a, b, false),
        BinOp::And => a & b,
        BinOp::Or => a | b,
        BinOp::Xor => a ^ b,
        BinOp::Shl => {
            if b >= u64::from(width) {
                0
            } else {
                (a << b) & mask
            }
        }
        BinOp::LShr => {
            if b >= u64::from(width) {
                0
            } else {
                a >> b
            }
        }
        BinOp::AShr => wrap_signed(sa >> b.min(u64::from(width - 1)), ty),
        BinOp::RotR => rotate_right(a, b % u64::from(width), width, mask),
        BinOp::RotL => rotate_right(
            a,
            (u64::from(width) - b % u64::from(width)) % u64::from(width),
            width,
            mask,
        ),
        BinOp::SatAddSigned => wrap_signed(clamp(sa + sb, signed_min(ty), signed_max(ty)), ty),
        BinOp::SatSubSigned => wrap_signed(clamp(sa - sb, signed_min(ty), signed_max(ty)), ty),
        BinOp::SatAddUnsigned => a.saturating_add(b).min(mask),
        BinOp::SatSubUnsigned => a.saturating_sub(b),
    }
}

/// Rotates the low `w` bits right by `r < w`.
fn rotate_right(a: u64, r: u64, w: u32, m: u64) -> u64 {
    if r == 0 {
        a
    } else {
        ((a >> r) | (a << (u64::from(w) - r))) & m
    }
}

const fn by_zero(z: DivByZero, dividend: u64, m: u64) -> u64 {
    match z {
        DivByZero::Zero => 0,
        DivByZero::AllOnes => m,
        DivByZero::Dividend => dividend,
    }
}

/// Signed quotient (`quotient`) or remainder of `a / b` under the division semantics `s`.
fn div_signed(s: DivSemantics, ty: Ty, a: u64, b: u64, quotient: bool) -> u64 {
    let (sa, sb) = (signed(a, ty), signed(b, ty));
    if sb == 0 {
        return by_zero(s.by_zero, a, ty.mask());
    }
    let exact = if quotient { sa / sb } else { sa % sb };
    match (sa == signed_min(ty) && sb == -1, s.overflow, quotient) {
        (true, DivOverflow::Saturate, true) => wrap_signed(signed_max(ty), ty),
        (true, DivOverflow::Saturate, false) => ty.mask(),
        _ => wrap_signed(exact, ty),
    }
}

/// `op a` with operand type `from` and result type `to` (equal except for the conversions).
///
/// ```
/// use sim_ir::{semantics::un, Ty, UnOp};
/// assert_eq!(un(UnOp::SignExtend, Ty::I8, Ty::I32, 0x80), 0xFFFF_FF80);
/// assert_eq!(un(UnOp::Clz, Ty::I32, Ty::I32, 1), 31);
/// assert_eq!(un(UnOp::SatSigned(8), Ty::I32, Ty::I32, 300), 127);
/// ```
#[must_use]
pub fn un(op: UnOp, from: Ty, to: Ty, a: u64) -> u64 {
    let w = from.bits();
    let m = from.mask();
    match op {
        UnOp::Not => !a & m,
        UnOp::Neg => a.wrapping_neg() & m,
        UnOp::Clz => u64::from(a.leading_zeros() - (64 - w)),
        UnOp::ByteSwap => a.swap_bytes() >> (64 - w),
        UnOp::BitReverse => a.reverse_bits() >> (64 - w),
        UnOp::ZeroExtend => a,
        UnOp::SignExtend | UnOp::Truncate => wrap_signed(signed(a, from), to),
        UnOp::SatSigned(n) => {
            let lim = 1i128 << (u32::from(n).clamp(1, w) - 1);
            wrap_signed(clamp(signed(a, from), -lim, lim - 1), from)
        }
        UnOp::SatUnsigned(n) => {
            let max = (1i128 << u32::from(n).min(w)) - 1;
            wrap_signed(clamp(signed(a, from), 0, max), from)
        }
    }
}

/// `a op b` for operands of type `ty`; 1 or 0.
///
/// ```
/// use sim_ir::{semantics::cmp, CmpOp, Ty};
/// assert_eq!(cmp(CmpOp::LtSigned, Ty::I8, 0xFF, 0), 1);
/// assert_eq!(cmp(CmpOp::LtUnsigned, Ty::I8, 0xFF, 0), 0);
/// ```
#[must_use]
pub fn cmp(op: CmpOp, ty: Ty, a: u64, b: u64) -> u64 {
    let (sa, sb) = (signed(a, ty), signed(b, ty));
    u64::from(match op {
        CmpOp::Eq => a == b,
        CmpOp::Ne => a != b,
        CmpOp::LtSigned => sa < sb,
        CmpOp::LeSigned => sa <= sb,
        CmpOp::GtSigned => sa > sb,
        CmpOp::GeSigned => sa >= sb,
        CmpOp::LtUnsigned => a < b,
        CmpOp::LeUnsigned => a <= b,
        CmpOp::GtUnsigned => a > b,
        CmpOp::GeUnsigned => a >= b,
    })
}

/// Result of [`add_carry`] / [`sub_borrow`]: the wrapped value and two `I1` flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WithFlags {
    /// Wrapped result.
    pub res: u64,
    /// Unsigned carry out (addition) or borrow (subtraction).
    pub carry: u64,
    /// Signed overflow.
    pub overflow: u64,
}

fn flags(ty: Ty, res_unsigned: i128, res_signed: i128) -> WithFlags {
    let out_of_range = res_signed < signed_min(ty) || res_signed > signed_max(ty);
    WithFlags {
        res: wrap_signed(res_unsigned, ty),
        carry: u64::from(res_unsigned < 0 || res_unsigned > i128::from(ty.mask())),
        overflow: u64::from(out_of_range),
    }
}

/// `a + b + carry_in` with carry out and signed overflow.
///
/// ```
/// use sim_ir::{semantics::add_carry, Ty};
/// let r = add_carry(Ty::I8, 0x7F, 0x80, 1);
/// assert_eq!((r.res, r.carry, r.overflow), (0, 1, 0));
/// ```
#[must_use]
pub fn add_carry(ty: Ty, a: u64, b: u64, carry_in: u64) -> WithFlags {
    let c = i128::from(carry_in);
    flags(
        ty,
        i128::from(a) + i128::from(b) + c,
        signed(a, ty) + signed(b, ty) + c,
    )
}

/// `a - b - borrow_in` with borrow (`a < b + borrow_in`, unsigned) and signed overflow.
///
/// ```
/// use sim_ir::{semantics::sub_borrow, Ty};
/// let r = sub_borrow(Ty::I8, 0x80, 1, 0);
/// assert_eq!((r.res, r.carry, r.overflow), (0x7F, 0, 1));
/// ```
#[must_use]
pub fn sub_borrow(ty: Ty, a: u64, b: u64, borrow_in: u64) -> WithFlags {
    let c = i128::from(borrow_in);
    flags(
        ty,
        i128::from(a) - i128::from(b) - c,
        signed(a, ty) - signed(b, ty) - c,
    )
}
