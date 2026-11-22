//! The soft float against the host's IEEE arithmetic (fp-and-stack-limit.md "Guarantees", the host-native check): in
//! round to nearest without flush to zero or default NaN, every result that is not a NaN is the correctly
//! rounded IEEE result, which host `f32` arithmetic computes on every supported host. NaN payloads and the
//! cumulative flags differ between hosts and Arm (§4.4), so a NaN result is only checked to be a NaN.
#![expect(
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    reason = "the host's `as` conversions are the reference"
)]

use proptest::prelude::*;
use sim_isa_thumb::fp::{FpOp, Rounding};

/// The result word of `op` on `args` with FPSCR = 0.
fn soft(op: FpOp, args: &[u32]) -> u32 {
    let mut words: Vec<u64> = args.iter().copied().map(u64::from).collect();
    words.push(0);
    (op.eval(&words) & 0xFFFF_FFFF) as u32
}

/// `FPSCR.IOC` and `IXC`.
const IOC: u32 = 1;
const IXC: u32 = 1 << 4;

/// The result word and the new FPSCR of a fixed-point conversion with `bits` fraction bits.
fn run_fixed(op: FpOp, operand: u32, bits: u32, fpscr: u32) -> (u32, u32) {
    let packed = op.eval(&[operand.into(), bits.into(), fpscr.into()]);
    (packed as u32, (packed >> 32) as u32)
}

fn same(soft: u32, native: f32) -> Result<(), TestCaseError> {
    if native.is_nan() {
        prop_assert!(f32::from_bits(soft).is_nan(), "{soft:#x} is not a NaN");
    } else {
        prop_assert_eq!(soft, native.to_bits());
    }
    Ok(())
}

/// Operand words: any bit pattern, biased towards the interesting exponents (denormal, near 1, huge).
fn word() -> impl Strategy<Value = u32> {
    prop_oneof![
        any::<u32>(),
        (any::<bool>(), 0u32..3, any::<u32>())
            .prop_map(|(s, e, f)| u32::from(s) << 31 | e << 23 | f & 0x7F_FFFF),
        (any::<bool>(), 120u32..135, any::<u32>())
            .prop_map(|(s, e, f)| u32::from(s) << 31 | e << 23 | f & 0x7F_FFFF),
        (any::<bool>(), 250u32..256, any::<u32>())
            .prop_map(|(s, e, f)| u32::from(s) << 31 | e << 23 | f & 0x7F_FFFF),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: crate::cases::cases(20_000),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn arithmetic_matches_the_host_in_round_to_nearest(a in word(), b in word()) {
        let (x, y) = (f32::from_bits(a), f32::from_bits(b));
        same(soft(FpOp::Add, &[a, b]), x + y)?;
        same(soft(FpOp::Sub, &[a, b]), x - y)?;
        same(soft(FpOp::Mul, &[a, b]), x * y)?;
        same(soft(FpOp::Div, &[a, b]), x / y)?;
    }

    #[test]
    fn square_root_and_negated_multiply_match_the_host(a in word(), b in word()) {
        let (x, y) = (f32::from_bits(a), f32::from_bits(b));
        same(soft(FpOp::Sqrt, &[a]), x.sqrt())?;
        same(soft(FpOp::Nmul, &[a, b]), -(x * y))?;
    }

    #[test]
    fn multiply_accumulates_match_the_host(acc in word(), a in word(), b in word()) {
        let (c, x, y) = (f32::from_bits(acc), f32::from_bits(a), f32::from_bits(b));
        let mac = |fused, negate_product, negate_addend| {
            soft(FpOp::MulAdd { fused, negate_product, negate_addend }, &[acc, a, b])
        };
        // Two roundings: the host's `*` and `+`.
        same(mac(false, false, false), c + x * y)?;
        same(mac(false, true, false), c - x * y)?;
        same(mac(false, false, true), -c + x * y)?;
        same(mac(false, true, true), -c - x * y)?;
        // One rounding: the host's fused multiply-add.
        same(mac(true, false, false), x.mul_add(y, c))?;
        same(mac(true, true, false), (-x).mul_add(y, c))?;
        same(mac(true, false, true), x.mul_add(y, -c))?;
        same(mac(true, true, true), (-x).mul_add(y, -c))?;
    }

    #[test]
    fn max_and_min_match_the_host_unless_a_nan_signals(a in word(), b in word()) {
        let snan = |w: u32| w & 0x7F80_0000 == 0x7F80_0000 && w & 0x7F_FFFF != 0 && w & 0x40_0000 == 0;
        prop_assume!(!snan(a) && !snan(b));
        let (x, y) = (f32::from_bits(a), f32::from_bits(b));
        for (op, native) in [(FpOp::MaxNum, x.max(y)), (FpOp::MinNum, x.min(y))] {
            let soft = f32::from_bits(soft(op, &[a, b]));
            if native.is_nan() {
                prop_assert!(soft.is_nan());
            } else if native == 0.0 {
                // The sign of a zero result is the host's choice.
                prop_assert!(soft == 0.0);
            } else {
                prop_assert_eq!(soft.to_bits(), native.to_bits());
            }
        }
    }

    #[test]
    fn rounding_to_integral_and_directed_conversions_match_the_host(a in word()) {
        let x = f32::from_bits(a);
        let modes = [
            (Rounding::TieEven, x.round_ties_even()),
            (Rounding::TieAway, x.round()),
            (Rounding::PosInf, x.ceil()),
            (Rounding::NegInf, x.floor()),
            (Rounding::Zero, x.trunc()),
        ];
        for (mode, rounded) in modes {
            same(soft(FpOp::round_int(Some(mode), false), &[a]), rounded)?;
            // `as` saturates and maps NaN to 0, like the conversion.
            let to = |signed| soft(FpOp::to_int(signed, Some(mode)), &[a]);
            prop_assert_eq!(to(true), rounded as i32 as u32);
            prop_assert_eq!(to(false), rounded as u32);
        }
    }

    #[test]
    fn compares_match_the_host(a in word(), b in word()) {
        let (x, y) = (f32::from_bits(a), f32::from_bits(b));
        let nzcv = (FpOp::Compare { signal_nans: false }.eval(&[a.into(), b.into(), 0]) >> 60) as u32;
        let expected = match x.partial_cmp(&y) {
            None => 0b0011,
            Some(std::cmp::Ordering::Equal) => 0b0110,
            Some(std::cmp::Ordering::Less) => 0b1000,
            Some(std::cmp::Ordering::Greater) => 0b0010,
        };
        prop_assert_eq!(nzcv, expected);
    }

    #[test]
    fn conversions_match_the_host(a in word(), i in any::<u32>()) {
        let x = f32::from_bits(a);
        let to = |signed| soft(FpOp::ToInt { signed, rounding: Some(Rounding::Zero) }, &[a]);
        // Rust's `as` truncates toward zero and saturates, with NaN to 0: VCVT's toward-zero result.
        prop_assert_eq!(to(true), x as i32 as u32);
        prop_assert_eq!(to(false), x as u32);
        prop_assert_eq!(soft(FpOp::FromInt { signed: true }, &[i]), (i as i32 as f32).to_bits());
        prop_assert_eq!(soft(FpOp::FromInt { signed: false }, &[i]), (i as f32).to_bits());
    }

    #[test]
    fn fixed_point_conversions_match_the_host_scaled_by_a_power_of_two(
        a in word(), i in any::<u32>(), fbits in 0u32..=16, wide_fbits in 1u32..=32,
    ) {
        let x = f32::from_bits(a);
        // Scaling by a power of two is exact (an overflow to infinity saturates just as well).
        let up = |bits: u32| x * 2f32.powi(bits as i32);
        let down = |bits: u32, v: f32| v / 2f32.powi(bits as i32);
        let to = |signed, half, bits| soft(FpOp::to_fixed(signed, half), &[a, bits]);
        // Rust's `as` truncates toward zero and saturates, with NaN to 0; the halfword results are clamped
        // and then sign- or zero-extended.
        prop_assert_eq!(to(true, false, wide_fbits), up(wide_fbits) as i32 as u32);
        prop_assert_eq!(to(false, false, wide_fbits), up(wide_fbits) as u32);
        prop_assert_eq!(to(true, true, fbits), (up(fbits) as i32).clamp(-0x8000, 0x7FFF) as u32);
        prop_assert_eq!(to(false, true, fbits), (up(fbits) as u32).min(0xFFFF));
        // The conversion from fixed point rounds to nearest even in the integer conversion, then divides.
        let from = |signed, half, bits| soft(FpOp::from_fixed(signed, half), &[i, bits]);
        prop_assert_eq!(from(true, false, wide_fbits), down(wide_fbits, i as i32 as f32).to_bits());
        prop_assert_eq!(from(false, false, wide_fbits), down(wide_fbits, i as f32).to_bits());
        prop_assert_eq!(from(true, true, fbits), down(fbits, f32::from(i as u16 as i16)).to_bits());
        prop_assert_eq!(from(false, true, fbits), down(fbits, f32::from(i as u16)).to_bits());
    }

    /// `VCVT` from fixed point rounds to nearest even whatever `FPSCR.RMode` says (Unicorn follows RMode, QEMU 11
    /// does not, design §9.1; TestFloat covers fbits = 0), raising IXC and no other flag. The reference is the
    /// exact quotient in the host's `f64` rounded once to `f32`.
    #[test]
    fn conversions_from_fixed_point_round_to_nearest_whatever_rmode_says(
        i in any::<u32>(), fbits in 0u32..=32, (rmode, flags) in (0u32..4, 0u32..0x20),
    ) {
        let fpscr = rmode << 22 | flags;
        for (signed, half) in [(true, false), (false, false), (true, true), (false, true)] {
            let bits = if half { fbits.min(16) } else { fbits };
            let value = match (signed, half) {
                (true, false) => f64::from(i as i32),
                (false, false) => f64::from(i),
                (true, true) => f64::from(i as u16 as i16),
                (false, true) => f64::from(i as u16),
            };
            let exact = value / 2f64.powi(bits as i32);
            let want = exact as f32;
            let ixc = if f64::from(want).to_bits() == exact.to_bits() { 0 } else { IXC };
            let got = run_fixed(FpOp::from_fixed(signed, half), i, bits, fpscr);
            prop_assert_eq!(got, (want.to_bits(), fpscr | ixc), "{} {}", signed, half);
        }
    }

    /// `VCVT` to fixed point truncates whatever RMode says: IXC for a discarded fraction, IOC and the saturated
    /// value out of range (no IXC), 0 and IOC for a NaN.
    #[test]
    fn conversions_to_fixed_point_truncate_whatever_rmode_says(
        a in word(), fbits in 0u32..=32, (rmode, flags) in (0u32..4, 0u32..0x20),
    ) {
        let fpscr = rmode << 22 | flags;
        let x = f64::from(f32::from_bits(a));
        let ranges = [
            (true, false, -(2f64.powi(31)), 2f64.powi(31) - 1.0),
            (false, false, 0.0, 2f64.powi(32) - 1.0),
            (true, true, -32768.0, 32767.0),
            (false, true, 0.0, 65535.0),
        ];
        for (signed, half, lo, hi) in ranges {
            let bits = if half { fbits.min(16) } else { fbits };
            let scaled = x * 2f64.powi(bits as i32);
            let truncated = scaled.trunc();
            let (value, extra) = if scaled.is_nan() {
                (0.0, IOC)
            } else if truncated < lo || truncated > hi {
                (truncated.clamp(lo, hi), IOC)
            } else {
                (truncated, if truncated.to_bits() == scaled.to_bits() { 0 } else { IXC })
            };
            let want = if signed { value as i64 as u32 } else { value as u32 };
            let got = run_fixed(FpOp::to_fixed(signed, half), a, bits, fpscr);
            prop_assert_eq!(got, (want, fpscr | extra), "{} {}", signed, half);
        }
    }

    #[test]
    fn half_precision_round_trips_and_narrows_to_the_nearest(
        h in any::<u16>(), (sign, exp, frac) in (any::<bool>(), 90u32..142, any::<u32>()),
    ) {
        let a = u32::from(sign) << 31 | exp << 23 | frac & 0x7F_FFFF;
        let widen = |h: u16| f32::from_bits(soft(FpOp::HalfToSingle, &[h.into()]));
        let narrow = |a: u32| soft(FpOp::SingleToHalf, &[a]);
        let is_nan = |h: u16| h & 0x7C00 == 0x7C00 && h & 0x3FF != 0;
        // Widening is exact, so narrowing it again gives the halfword back.
        if !is_nan(h) {
            prop_assert_eq!(narrow(widen(h).to_bits()), u32::from(h));
        }
        // A finite single in range narrows to the closest half; the neighbors are no closer.
        let x = f64::from(f32::from_bits(a));
        let n = narrow(a) as u16;
        let distance = |h: u16| (f64::from(widen(h)) - x).abs();
        let magnitude = n & 0x7FFF;
        prop_assert!(distance(n) <= distance(n ^ magnitude ^ magnitude.saturating_sub(1)));
        prop_assert!(distance(n) <= distance(n ^ magnitude ^ (magnitude + 1)));
    }
}
