//! Reference semantics checked against Rust's native integer operations for every width, plus edge cases.

use proptest::prelude::*;
use sim_ir::semantics::{add_carry, bin, cmp, sign_extend, sub_borrow, un};
use sim_ir::{BinOp, CmpOp, DivByZero, DivOverflow, DivSemantics, Ty, UnOp};

const WRAP_ZERO: DivSemantics = DivSemantics {
    by_zero: DivByZero::Zero,
    overflow: DivOverflow::Wrap,
};
const SAT_ONES: DivSemantics = DivSemantics {
    by_zero: DivByZero::AllOnes,
    overflow: DivOverflow::Saturate,
};
const SAT_DIVIDEND: DivSemantics = DivSemantics {
    by_zero: DivByZero::Dividend,
    overflow: DivOverflow::Saturate,
};

macro_rules! native {
    ($name:ident, $ty:expr, $u:ty, $i:ty, $wide_u:ty, $wide_i:ty) => {
        proptest! {
            #[test]
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_possible_wrap,
                clippy::cast_sign_loss,
                reason = "the reference formulas are written with native casts"
            )]
            fn $name(a: $u, b: $u, c: bool, amount in 0u64..200) {
                let ty = $ty;
                let w = <$u>::BITS;
                let (x, y) = (u64::from(a), u64::from(b));
                let (sa, sb) = (a as $i, b as $i);
                let f = |op| bin(op, ty, x, y);
                prop_assert_eq!(f(BinOp::Add), u64::from(a.wrapping_add(b)));
                prop_assert_eq!(f(BinOp::Sub), u64::from(a.wrapping_sub(b)));
                prop_assert_eq!(f(BinOp::Mul), u64::from(a.wrapping_mul(b)));
                let hi_u = ((a as $wide_u * b as $wide_u) >> w) as $u;
                prop_assert_eq!(f(BinOp::MulHiUnsigned), u64::from(hi_u));
                let hi_s = ((sa as $wide_i * sb as $wide_i) >> w) as $u;
                prop_assert_eq!(f(BinOp::MulHiSigned), u64::from(hi_s));
                let hi_su = ((sa as $wide_i * b as $wide_i) >> w) as $u;
                prop_assert_eq!(f(BinOp::MulHiSignedUnsigned), u64::from(hi_su));
                prop_assert_eq!(f(BinOp::DivUnsigned(DivByZero::Zero)), u64::from(a.checked_div(b).unwrap_or(0)));
                prop_assert_eq!(f(BinOp::RemUnsigned(DivByZero::Dividend)), u64::from(a.checked_rem(b).unwrap_or(a)));
                let div = if b == 0 { 0 } else { sa.wrapping_div(sb) as $u };
                prop_assert_eq!(f(BinOp::DivSigned(WRAP_ZERO)), u64::from(div));
                let rem = if b == 0 { 0 } else { sa.wrapping_rem(sb) as $u };
                prop_assert_eq!(f(BinOp::RemSigned(WRAP_ZERO)), u64::from(rem));
                prop_assert_eq!(f(BinOp::And), u64::from(a & b));
                prop_assert_eq!(f(BinOp::Or), u64::from(a | b));
                prop_assert_eq!(f(BinOp::Xor), u64::from(a ^ b));
                prop_assert_eq!(f(BinOp::SatAddSigned), u64::from(sa.saturating_add(sb) as $u));
                prop_assert_eq!(f(BinOp::SatSubSigned), u64::from(sa.saturating_sub(sb) as $u));
                prop_assert_eq!(f(BinOp::SatAddUnsigned), u64::from(a.saturating_add(b)));
                prop_assert_eq!(f(BinOp::SatSubUnsigned), u64::from(a.saturating_sub(b)));

                let s = |op| bin(op, ty, x, amount);
                let sh = u32::try_from(amount).unwrap();
                prop_assert_eq!(s(BinOp::Shl), u64::from(a.checked_shl(sh).unwrap_or(0)));
                prop_assert_eq!(s(BinOp::LShr), u64::from(a.checked_shr(sh).unwrap_or(0)));
                prop_assert_eq!(s(BinOp::AShr), u64::from((sa >> sh.min(w - 1)) as $u));
                prop_assert_eq!(s(BinOp::RotR), u64::from(a.rotate_right(sh % w)));
                prop_assert_eq!(s(BinOp::RotL), u64::from(a.rotate_left(sh % w)));

                let g = |op| cmp(op, ty, x, y) == 1;
                prop_assert_eq!(g(CmpOp::Eq), a == b);
                prop_assert_eq!(g(CmpOp::Ne), a != b);
                prop_assert_eq!(g(CmpOp::LtSigned), sa < sb);
                prop_assert_eq!(g(CmpOp::LeSigned), sa <= sb);
                prop_assert_eq!(g(CmpOp::GtSigned), sa > sb);
                prop_assert_eq!(g(CmpOp::GeSigned), sa >= sb);
                prop_assert_eq!(g(CmpOp::LtUnsigned), a < b);
                prop_assert_eq!(g(CmpOp::LeUnsigned), a <= b);
                prop_assert_eq!(g(CmpOp::GtUnsigned), a > b);
                prop_assert_eq!(g(CmpOp::GeUnsigned), a >= b);

                let u = |op| un(op, ty, ty, x);
                prop_assert_eq!(u(UnOp::Not), u64::from(!a));
                prop_assert_eq!(u(UnOp::Neg), u64::from(a.wrapping_neg()));
                prop_assert_eq!(u(UnOp::Clz), u64::from(a.leading_zeros()));
                prop_assert_eq!(u(UnOp::ByteSwap), u64::from(a.swap_bytes()));
                prop_assert_eq!(u(UnOp::BitReverse), u64::from(a.reverse_bits()));

                let cin = u64::from(c);
                let (s1, c1) = a.overflowing_add(b);
                let (s2, c2) = s1.overflowing_add(c as $u);
                let v = (sa as $wide_i + sb as $wide_i + c as $wide_i) != (s2 as $i) as $wide_i;
                let r = add_carry(ty, x, y, cin);
                prop_assert_eq!((r.res, r.carry, r.overflow), (u64::from(s2), u64::from(c1 | c2), u64::from(v)));
                let (d1, b1) = a.overflowing_sub(b);
                let (d2, b2) = d1.overflowing_sub(c as $u);
                let v = (sa as $wide_i - sb as $wide_i - c as $wide_i) != (d2 as $i) as $wide_i;
                let r = sub_borrow(ty, x, y, cin);
                prop_assert_eq!((r.res, r.carry, r.overflow), (u64::from(d2), u64::from(b1 | b2), u64::from(v)));
            }
        }
    };
}

native!(native_i8, Ty::I8, u8, i8, u16, i16);
native!(native_i16, Ty::I16, u16, i16, u32, i32);
native!(native_i32, Ty::I32, u32, i32, u64, i64);
native!(native_i64, Ty::I64, u64, i64, u128, i128);

#[test]
fn division_by_zero_follows_the_parameter() {
    let ty = Ty::I32;
    assert_eq!(bin(BinOp::DivUnsigned(DivByZero::Zero), ty, 7, 0), 0);
    assert_eq!(
        bin(BinOp::DivUnsigned(DivByZero::AllOnes), ty, 7, 0),
        0xFFFF_FFFF
    );
    assert_eq!(bin(BinOp::RemUnsigned(DivByZero::Dividend), ty, 7, 0), 7);
    assert_eq!(bin(BinOp::DivSigned(SAT_ONES), ty, 7, 0), 0xFFFF_FFFF);
    assert_eq!(
        bin(BinOp::RemSigned(SAT_DIVIDEND), ty, 0xFFFF_FFF9, 0),
        0xFFFF_FFF9
    );
}

#[test]
fn signed_division_overflow_follows_the_parameter() {
    for (ty, min) in [(Ty::I8, 0x80), (Ty::I32, 0x8000_0000), (Ty::I64, 1 << 63)] {
        let m1 = ty.mask();
        assert_eq!(bin(BinOp::DivSigned(WRAP_ZERO), ty, min, m1), min);
        assert_eq!(bin(BinOp::RemSigned(WRAP_ZERO), ty, min, m1), 0);
        assert_eq!(bin(BinOp::DivSigned(SAT_ONES), ty, min, m1), min - 1);
        assert_eq!(bin(BinOp::RemSigned(SAT_ONES), ty, min, m1), m1);
    }
    // Not the overflow case: saturating semantics do not change ordinary results.
    assert_eq!(
        bin(BinOp::DivSigned(SAT_ONES), Ty::I32, 0xFFFF_FFF9, 2),
        0xFFFF_FFFD
    );
    assert_eq!(
        bin(BinOp::RemSigned(SAT_ONES), Ty::I32, 0xFFFF_FFF9, 2),
        0xFFFF_FFFF
    );
}

#[test]
fn logical_operations_on_i1() {
    assert_eq!(bin(BinOp::Xor, Ty::I1, 1, 1), 0);
    assert_eq!(un(UnOp::Not, Ty::I1, Ty::I1, 0), 1);
    assert_eq!(un(UnOp::Not, Ty::I1, Ty::I1, 1), 0);
}

#[test]
fn conversions() {
    assert_eq!(un(UnOp::ZeroExtend, Ty::I8, Ty::I32, 0x80), 0x80);
    assert_eq!(un(UnOp::SignExtend, Ty::I1, Ty::I32, 1), 0xFFFF_FFFF);
    assert_eq!(
        un(UnOp::SignExtend, Ty::I16, Ty::I64, 0x8000),
        0xFFFF_FFFF_FFFF_8000
    );
    assert_eq!(un(UnOp::Truncate, Ty::I32, Ty::I8, 0x1234_56F0), 0xF0);
    assert_eq!(un(UnOp::Truncate, Ty::I64, Ty::I1, 3), 1);
    assert_eq!(un(UnOp::ByteSwap, Ty::I16, Ty::I16, 0x12F0), 0xF012);
    assert_eq!(sign_extend(0x8000_0000, 32), -0x8000_0000);
    assert_eq!(sign_extend(u64::MAX, 64), -1);
}

#[test]
fn saturation_to_a_bit_width() {
    // (width, input, expected); out-of-range widths (rejected by the builder) are clamped, never panic.
    let ssat = [
        (8, 300, 127),
        (8, (-300i32).cast_unsigned().into(), 0xFFFF_FF80),
        (8, 5, 5),
        (32, 0x8000_0000, 0x8000_0000),
        (1, 1, 0),
        (1, 0xFFFF_FFFF, 0xFFFF_FFFF),
        (0, 1, 0),
        (200, 0x8000_0000, 0x8000_0000),
    ];
    for (n, x, want) in ssat {
        let got = un(UnOp::SatSigned(n), Ty::I32, Ty::I32, x);
        assert_eq!(got, want, "SatSigned({n}) of {x:#x}");
    }
    let usat = [
        (8, 300, 255),
        (8, 0xFFFF_FFFF, 0),
        (0, 9, 0),
        (31, 0x7FFF_FFFF, 0x7FFF_FFFF),
        (200, 0xFFFF_FFFF, 0),
    ];
    for (n, x, want) in usat {
        let got = un(UnOp::SatUnsigned(n), Ty::I32, Ty::I32, x);
        assert_eq!(got, want, "SatUnsigned({n}) of {x:#x}");
    }
    assert_eq!(un(UnOp::SatUnsigned(64), Ty::I64, Ty::I64, 5), 5);
}

#[test]
fn carry_and_overflow_edges() {
    let r = add_carry(Ty::I32, 0xFFFF_FFFF, 0, 1);
    assert_eq!((r.res, r.carry, r.overflow), (0, 1, 0));
    let r = add_carry(Ty::I32, 0x7FFF_FFFF, 0, 1);
    assert_eq!((r.res, r.carry, r.overflow), (0x8000_0000, 0, 1));
    let r = sub_borrow(Ty::I32, 0, 0, 1);
    assert_eq!((r.res, r.carry, r.overflow), (0xFFFF_FFFF, 1, 0));
    let r = sub_borrow(Ty::I64, 1 << 63, 1, 0);
    assert_eq!((r.res, r.carry, r.overflow), ((1 << 63) - 1, 0, 1));
}

#[test]
fn shifts_at_and_beyond_the_width() {
    assert_eq!(bin(BinOp::Shl, Ty::I64, 1, 63), 1 << 63);
    assert_eq!(bin(BinOp::Shl, Ty::I64, 1, 64), 0);
    assert_eq!(bin(BinOp::LShr, Ty::I32, 0x8000_0000, 255), 0);
    assert_eq!(bin(BinOp::AShr, Ty::I32, 0x8000_0000, 255), 0xFFFF_FFFF);
    assert_eq!(bin(BinOp::AShr, Ty::I32, 0x4000_0000, u64::MAX), 0);
    assert_eq!(bin(BinOp::RotR, Ty::I32, 0x1234_5678, 32), 0x1234_5678);
    assert_eq!(bin(BinOp::RotL, Ty::I32, 0x1234_5678, 4), 0x2345_6781);
}

/// The high half of the double-width product: signed x signed (SMMUL), unsigned x unsigned (UMULL), and
/// signed x unsigned (the first operand sign-extended, the second zero-extended).
#[test]
fn multiply_high_is_the_upper_half_of_the_double_width_product() {
    let hi = |op, a, b| bin(op, Ty::I32, a, b);
    // (-2^31) * (-2^31) = 2^62; (-1) * 2 = -2.
    assert_eq!(
        hi(BinOp::MulHiSigned, 0x8000_0000, 0x8000_0000),
        0x4000_0000
    );
    assert_eq!(hi(BinOp::MulHiSigned, 0xFFFF_FFFF, 2), 0xFFFF_FFFF);
    // (2^32 - 1)^2 = 0xFFFF_FFFE_0000_0001.
    assert_eq!(
        hi(BinOp::MulHiUnsigned, 0xFFFF_FFFF, 0xFFFF_FFFF),
        0xFFFF_FFFE
    );
    // (-1) * (2^32 - 1) = -(2^32 - 1), whose upper half is -1; (2^31 - 1) * (2^32 - 1) = (2^31 - 2) * 2^32 + (2^32 - 2^31 + 1).
    assert_eq!(
        hi(BinOp::MulHiSignedUnsigned, 0xFFFF_FFFF, 0xFFFF_FFFF),
        0xFFFF_FFFF
    );
    assert_eq!(
        hi(BinOp::MulHiSignedUnsigned, 0x7FFF_FFFF, 0xFFFF_FFFF),
        0x7FFF_FFFE
    );
}

/// Saturating signed add and subtract clamp to the signed range of the type and are exact inside it.
#[test]
fn signed_saturating_add_and_subtract_clamp_to_the_range() {
    let sat = |op, a, b| bin(op, Ty::I8, a, b);
    assert_eq!(sat(BinOp::SatAddSigned, 5, 3), 8);
    assert_eq!(sat(BinOp::SatAddSigned, 0x7F, 1), 0x7F);
    assert_eq!(sat(BinOp::SatAddSigned, 0x80, 0xFF), 0x80, "-128 + -1");
    assert_eq!(sat(BinOp::SatSubSigned, 5, 3), 2);
    assert_eq!(sat(BinOp::SatSubSigned, 0x80, 1), 0x80, "-128 - 1");
    assert_eq!(sat(BinOp::SatSubSigned, 0x7F, 0xFF), 0x7F, "127 - -1");
}

/// Every comparison on operands that differ in signed and unsigned order (0xFF is -1 or 255 against 0), and on
/// equal operands.
#[test]
fn comparisons_differ_in_signed_and_unsigned_order() {
    const OPS: [CmpOp; 10] = [
        CmpOp::Eq,
        CmpOp::Ne,
        CmpOp::LtSigned,
        CmpOp::LeSigned,
        CmpOp::GtSigned,
        CmpOp::GeSigned,
        CmpOp::LtUnsigned,
        CmpOp::LeUnsigned,
        CmpOp::GtUnsigned,
        CmpOp::GeUnsigned,
    ];
    let row = |a, b| OPS.map(|op| cmp(op, Ty::I8, a, b));
    assert_eq!(row(0xFF, 0), [0, 1, 1, 1, 0, 0, 0, 0, 1, 1]);
    assert_eq!(row(5, 5), [1, 0, 0, 1, 0, 1, 0, 1, 0, 1]);
}
