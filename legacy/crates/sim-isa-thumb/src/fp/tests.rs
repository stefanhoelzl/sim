use super::*;

const ONE: u32 = 0x3F80_0000;
const TWO: u32 = 0x4000_0000;
const THREE: u32 = 0x4040_0000;
const HALF: u32 = 0x3F00_0000;
const ULP_HALF: u32 = 0x3380_0000; // 2^-24, half an ulp of 1.0
const TINY: u32 = 0x0D80_0000; // 2^-100
const MAX: u32 = 0x7F7F_FFFF;
const INF: u32 = 0x7F80_0000;
const NEG_INF: u32 = 0xFF80_0000;
const NEG_ZERO: u32 = 0x8000_0000;
const QNAN: u32 = 0x7FC0_0001;
const SNAN: u32 = 0x7F80_0001;

/// FPSCR with `RMode` = `mode` (0 RN, 1 RP, 2 RM, 3 RZ).
const fn rmode(mode: u32) -> u32 {
    mode << 22
}

fn run(op: FpOp, a: u32, b: u32, fpscr: u32) -> (u32, u32) {
    let args: Vec<u64> = [a, b]
        .into_iter()
        .take(op.operands())
        .chain([fpscr])
        .map(u64::from)
        .collect();
    let r = op.eval(&args);
    ((r & 0xFFFF_FFFF) as u32, (r >> 32) as u32)
}

fn add(a: u32, b: u32, fpscr: u32) -> (u32, u32) {
    run(FpOp::Add, a, b, fpscr)
}

#[test]
fn exact_sums_raise_nothing() {
    assert_eq!(add(ONE, TWO, 0), (THREE, 0));
    assert_eq!(run(FpOp::Sub, THREE, ONE, 0), (TWO, 0));
    assert_eq!(
        add(0x0040_0000, 0x0040_0000, 0),
        (0x0080_0000, 0),
        "two denormals to the smallest normal"
    );
}

#[test]
fn ties_round_to_even_in_round_to_nearest() {
    assert_eq!(add(ONE, ULP_HALF, 0), (ONE, IXC));
    assert_eq!(add(0x3F80_0001, ULP_HALF, 0), (0x3F80_0002, IXC));
    assert_eq!(
        add(ONE, ULP_HALF + 1, 0),
        (0x3F80_0001, IXC),
        "above the tie"
    );
}

#[test]
fn every_rounding_mode_rounds_its_way() {
    let up = rmode(1);
    let down = rmode(2);
    let zero = rmode(3);
    assert_eq!(add(ONE, ULP_HALF, up), (0x3F80_0001, up | IXC));
    assert_eq!(add(ONE, ULP_HALF, down), (ONE, down | IXC));
    assert_eq!(add(ONE, ULP_HALF, zero), (ONE, zero | IXC));
    assert_eq!(
        add(ONE | NEG_ZERO, ULP_HALF | NEG_ZERO, down),
        (0xBF80_0001, down | IXC)
    );
    assert_eq!(
        add(ONE | NEG_ZERO, ULP_HALF | NEG_ZERO, up),
        (0xBF80_0000, up | IXC)
    );
}

#[test]
fn a_far_smaller_operand_is_a_sticky_bit() {
    assert_eq!(add(ONE, TINY, 0), (ONE, IXC));
    assert_eq!(add(ONE, TINY, rmode(1)), (0x3F80_0001, rmode(1) | IXC));
    assert_eq!(run(FpOp::Sub, ONE, TINY, 0), (ONE, IXC));
    assert_eq!(
        run(FpOp::Sub, ONE, TINY, rmode(3)),
        (0x3F7F_FFFF, rmode(3) | IXC)
    );
    assert_eq!(
        run(FpOp::Sub, ONE, TINY, rmode(2)),
        (0x3F7F_FFFF, rmode(2) | IXC)
    );
    assert_eq!(
        run(FpOp::Sub, TINY, ONE, rmode(3)),
        (0xBF7F_FFFF, rmode(3) | IXC),
        "larger second operand"
    );
    assert_eq!(
        run(FpOp::Sub, ONE, THREE, 0),
        (0xC000_0000, 0),
        "same exponent range, negative result"
    );
}

#[test]
fn a_larger_second_operand_of_the_same_exponent_gives_the_sign() {
    assert_eq!(
        run(FpOp::Sub, ONE, 0x3FC0_0000, 0),
        (0xBF00_0000, 0),
        "1 - 1.5"
    );
}

#[test]
fn rounding_up_can_carry_into_the_exponent() {
    assert_eq!(add(0x3FFF_FFFF, ULP_HALF, 0), (TWO, IXC));
}

#[test]
fn exact_zero_sums_take_their_sign_from_the_rounding_mode() {
    assert_eq!(run(FpOp::Sub, ONE, ONE, 0), (0, 0));
    assert_eq!(run(FpOp::Sub, ONE, ONE, rmode(2)), (NEG_ZERO, rmode(2)));
    assert_eq!(add(NEG_ZERO, NEG_ZERO, 0), (NEG_ZERO, 0));
    assert_eq!(add(0, NEG_ZERO, 0), (0, 0));
    assert_eq!(add(0, NEG_ZERO, rmode(2)), (NEG_ZERO, rmode(2)));
    assert_eq!(run(FpOp::Sub, NEG_ZERO, 0, 0), (NEG_ZERO, 0));
    assert_eq!(add(0, ONE, 0), (ONE, 0), "a zero operand");
}

#[test]
fn infinities_add_unless_opposite() {
    assert_eq!(add(INF, NEG_INF, 0), (DEFAULT_NAN, IOC));
    assert_eq!(run(FpOp::Sub, INF, INF, 0), (DEFAULT_NAN, IOC));
    assert_eq!(run(FpOp::Sub, INF, NEG_INF, 0), (INF, 0));
    assert_eq!(add(ONE, NEG_INF, 0), (NEG_INF, 0));
    assert_eq!(add(INF, ONE, 0), (INF, 0));
}

#[test]
fn nans_propagate_signaling_first_then_the_first_operand() {
    assert_eq!(add(QNAN, ONE, 0), (QNAN, 0));
    assert_eq!(add(ONE, 0xFFC0_0005, 0), (0xFFC0_0005, 0));
    assert_eq!(add(QNAN, 0x7FC0_0002, 0), (QNAN, 0));
    assert_eq!(add(0x7FC0_0002, SNAN, 0), (0x7FC0_0001, IOC));
    assert_eq!(add(SNAN, 0x7F80_0002, 0), (0x7FC0_0001, IOC));
    assert_eq!(add(QNAN, ONE, DN), (DEFAULT_NAN, DN), "default NaN mode");
    assert_eq!(
        run(FpOp::Sub, ONE, 0xFFC0_0005, 0),
        (0xFFC0_0005, 0),
        "a NaN keeps its sign in VSUB"
    );
}

#[test]
fn flush_to_zero_flushes_denormal_inputs_with_idc() {
    assert_eq!(add(1, 0, FZ), (0, FZ | IDC));
    assert_eq!(add(1, 0, 0), (1, 0));
}

#[test]
fn tiny_inexact_results_underflow() {
    let three_denorm = 3;
    assert_eq!(run(FpOp::Mul, three_denorm, HALF, 0), (2, UFC | IXC));
    assert_eq!(
        run(FpOp::Mul, TINY, 0x3080_0000, 0),
        (0x0008_0000, 0),
        "exact denormal: no UFC"
    );
    assert_eq!(
        run(FpOp::Mul, TINY, 0x3080_0000, FZ),
        (0, FZ | UFC),
        "flushed before rounding"
    );
    assert_eq!(run(FpOp::Mul, three_denorm, HALF, FZ), (0, FZ | IDC));
    assert_eq!(
        run(FpOp::Mul, 0x007F_FFFF, 0x3F80_0001, 0),
        (0x0080_0000, UFC | IXC),
        "rounded up from denormal to normal: tiny before rounding"
    );
}

#[test]
fn overflow_gives_infinity_or_the_largest_normal() {
    assert_eq!(run(FpOp::Mul, MAX, TWO, 0), (INF, OFC | IXC));
    assert_eq!(
        run(FpOp::Mul, MAX, TWO, rmode(3)),
        (MAX, rmode(3) | OFC | IXC)
    );
    assert_eq!(
        run(FpOp::Mul, MAX, TWO, rmode(2)),
        (MAX, rmode(2) | OFC | IXC)
    );
    assert_eq!(
        run(FpOp::Mul, MAX | NEG_ZERO, TWO, rmode(2)),
        (NEG_INF, rmode(2) | OFC | IXC)
    );
    assert_eq!(
        run(FpOp::Mul, MAX | NEG_ZERO, TWO, rmode(1)),
        (0xFF7F_FFFF, rmode(1) | OFC | IXC)
    );
}

#[test]
fn products_follow_fpmul() {
    assert_eq!(run(FpOp::Mul, THREE, HALF, 0), (0x3FC0_0000, 0));
    assert_eq!(run(FpOp::Mul, INF, 0, 0), (DEFAULT_NAN, IOC));
    assert_eq!(run(FpOp::Mul, 0, NEG_INF, 0), (DEFAULT_NAN, IOC));
    assert_eq!(run(FpOp::Mul, INF, 0xC000_0000, 0), (NEG_INF, 0));
    assert_eq!(run(FpOp::Mul, 0, 0xC000_0000, 0), (NEG_ZERO, 0));
    assert_eq!(run(FpOp::Mul, SNAN, ONE, 0), (0x7FC0_0001, IOC));
}

#[test]
fn quotients_follow_fpdiv() {
    assert_eq!(run(FpOp::Div, ONE, THREE, 0), (0x3EAA_AAAB, IXC));
    assert_eq!(
        run(FpOp::Div, ONE, THREE, rmode(3)),
        (0x3EAA_AAAA, rmode(3) | IXC)
    );
    assert_eq!(run(FpOp::Div, 0x40C0_0000, THREE, 0), (TWO, 0));
    assert_eq!(run(FpOp::Div, ONE, 0, 0), (INF, DZC));
    assert_eq!(run(FpOp::Div, ONE | NEG_ZERO, 0, 0), (NEG_INF, DZC));
}

#[test]
fn special_quotients_follow_fpdiv() {
    assert_eq!(run(FpOp::Div, 0, 0, 0), (DEFAULT_NAN, IOC));
    assert_eq!(run(FpOp::Div, INF, NEG_INF, 0), (DEFAULT_NAN, IOC));
    assert_eq!(
        run(FpOp::Div, INF, TWO, 0),
        (INF, 0),
        "no DZC for an infinite dividend"
    );
    assert_eq!(run(FpOp::Div, 0, 0x40A0_0000, 0), (0, 0));
    assert_eq!(run(FpOp::Div, 0x40A0_0000, NEG_INF, 0), (NEG_ZERO, 0));
    assert_eq!(run(FpOp::Div, QNAN, 0, 0), (QNAN, 0));
}

fn compare(a: u32, b: u32, signal_nans: bool, fpscr: u32) -> u32 {
    run(FpOp::Compare { signal_nans }, a, b, fpscr).1
}

#[test]
fn compares_set_nzcv_and_keep_the_other_bits() {
    let flags = rmode(1) | IXC;
    assert_eq!(compare(ONE, TWO, false, flags), 0x8000_0000 | flags);
    assert_eq!(
        compare(TWO, ONE, false, 0xF000_0000),
        0x2000_0000,
        "old NZCV replaced"
    );
    assert_eq!(compare(ONE, ONE, false, 0), 0x6000_0000);
    assert_eq!(compare(0, NEG_ZERO, false, 0), 0x6000_0000);
    assert_eq!(compare(ONE | NEG_ZERO, ONE, false, 0), 0x8000_0000);
    assert_eq!(compare(NEG_INF, MAX | NEG_ZERO, false, 0), 0x8000_0000);
    assert_eq!(
        compare(1, 0, false, 0),
        0x2000_0000,
        "a denormal is not zero"
    );
    assert_eq!(
        compare(1, 0, false, FZ),
        0x6000_0000 | FZ | IDC,
        "unless flushed"
    );
    assert_eq!(run(FpOp::Compare { signal_nans: false }, ONE, TWO, 0).0, 0);
}

#[test]
fn unordered_compares_signal_per_vcmp_and_vcmpe() {
    assert_eq!(compare(QNAN, ONE, false, 0), 0x3000_0000);
    assert_eq!(compare(QNAN, ONE, true, 0), 0x3000_0000 | IOC);
    assert_eq!(compare(ONE, SNAN, false, 0), 0x3000_0000 | IOC);
    assert_eq!(compare(SNAN, ONE, false, 0), 0x3000_0000 | IOC);
}

fn to_int(a: u32, signed: bool, round_zero: bool, fpscr: u32) -> (u32, u32) {
    run(
        FpOp::to_int(signed, round_zero.then_some(Rounding::Zero)),
        a,
        0,
        fpscr,
    )
}

#[test]
fn conversions_to_integer_round_per_mode() {
    assert_eq!(
        to_int(0x3FC0_0000, false, true, 0),
        (1, IXC),
        "1.5 toward zero"
    );
    assert_eq!(
        to_int(0x3FC0_0000, false, false, 0),
        (2, IXC),
        "1.5 to nearest"
    );
    assert_eq!(
        to_int(0x4020_0000, false, false, 0),
        (2, IXC),
        "2.5 ties to even"
    );
    assert_eq!(to_int(HALF, false, false, 0), (0, IXC));
    assert_eq!(
        to_int(0xBFC0_0000, true, false, 0),
        (0xFFFF_FFFE, IXC),
        "-1.5 to nearest"
    );
    assert_eq!(
        to_int(0xC020_0000, true, false, 0),
        (0xFFFF_FFFE, IXC),
        "-2.5 ties to even"
    );
    assert_eq!(
        to_int(0xBFC0_0000, true, true, 0),
        (0xFFFF_FFFF, IXC),
        "-1.5 toward zero"
    );
}

#[test]
fn conversions_to_integer_round_negative_values_per_mode() {
    assert_eq!(
        to_int(0xBFC0_0000, true, false, rmode(2)),
        (0xFFFF_FFFE, rmode(2) | IXC)
    );
    assert_eq!(
        to_int(0xBFC0_0000, true, false, rmode(1)),
        (0xFFFF_FFFF, rmode(1) | IXC)
    );
    assert_eq!(
        to_int(0x3FC0_0000, true, false, rmode(1)),
        (2, rmode(1) | IXC)
    );
    assert_eq!(
        to_int(0xBF40_0000, true, false, 0),
        (0xFFFF_FFFF, IXC),
        "-0.75 to nearest"
    );
    assert_eq!(
        to_int(0xBE80_0000, true, false, 0),
        (0, IXC),
        "-0.25 to nearest"
    );
    assert_eq!(
        to_int(0x4B00_0001, false, true, 0),
        (0x0080_0001, 0),
        "exact"
    );
    assert_eq!(to_int(1, false, true, 0), (0, IXC), "a denormal");
    assert_eq!(
        to_int(1, false, true, FZ),
        (0, FZ | IDC),
        "a flushed denormal"
    );
    assert_eq!(to_int(NEG_ZERO, true, true, 0), (0, 0));
}

#[test]
fn conversions_to_integer_saturate_with_ioc() {
    assert_eq!(
        to_int(0xBF00_0000, false, true, 0),
        (0, IXC),
        "-0.5 unsigned rounds to 0"
    );
    assert_eq!(
        to_int(0xBF80_0000, false, true, 0),
        (0, IOC),
        "-1.0 unsigned"
    );
    assert_eq!(
        to_int(0x4F80_0000, false, true, 0),
        (u32::MAX, IOC),
        "2^32 unsigned"
    );
    assert_eq!(
        to_int(0x4F00_0000, true, true, 0),
        (0x7FFF_FFFF, IOC),
        "2^31 signed"
    );
    assert_eq!(
        to_int(0xCF00_0000, true, true, 0),
        (0x8000_0000, 0),
        "-2^31 signed"
    );
    assert_eq!(
        to_int(0x7180_0000, true, true, 0),
        (0x7FFF_FFFF, IOC),
        "2^100"
    );
    assert_eq!(to_int(INF, true, true, 0), (0x7FFF_FFFF, IOC));
    assert_eq!(to_int(NEG_INF, true, true, 0), (0x8000_0000, IOC));
    assert_eq!(to_int(QNAN, true, false, 0), (0, IOC));
}

fn from_int(a: u32, signed: bool, fpscr: u32) -> (u32, u32) {
    run(FpOp::FromInt { signed }, a, 0, fpscr)
}

#[test]
fn conversions_from_integer_round_per_fpscr() {
    assert_eq!(from_int(1, false, 0), (ONE, 0));
    assert_eq!(from_int(0, true, 0), (0, 0));
    assert_eq!(from_int(u32::MAX, true, 0), (0xBF80_0000, 0));
    assert_eq!(from_int(u32::MAX, false, 0), (0x4F80_0000, IXC));
    assert_eq!(
        from_int(u32::MAX, false, rmode(3)),
        (0x4F7F_FFFF, rmode(3) | IXC)
    );
    assert_eq!(from_int(0x8000_0000, true, 0), (0xCF00_0000, 0));
    assert_eq!(
        from_int(0x0100_0001, false, 0),
        (0x4B80_0000, IXC),
        "2^24 + 1 ties to even"
    );
}

/// A soft-float call without its operands and FPSCR is a bug of the front-end, not a call with zeros (the named
/// exception `helper-arity`).
#[test]
#[should_panic(expected = "an argument the helper's layout lists")]
fn a_call_missing_an_argument_panics() {
    let _ = FpOp::Add.eval(&[1]);
}

#[test]
fn the_operations_and_their_operand_counts() {
    assert_eq!(FpOp::ALL.len(), 49);
    assert_eq!(FpOp::FromInt { signed: true }.operands(), 1);
}

#[test]
#[should_panic(expected = "sig != 0")]
fn rounding_a_short_inexact_significand_is_a_bug() {
    let mut fpscr = Fpscr { value: 0 };
    fp_round(false, (3, 0, true), &mut fpscr, Rounding::TieEven);
}

#[test]
fn shifts_past_the_significand_keep_only_sticky_information() {
    let top = 1u128 << 127;
    assert!(shift_right(top, 128, false).1.half);
    assert!(!shift_right(top, 128, false).1.rest);
    assert!(shift_right(top | 1, 128, false).1.rest);
    let far = shift_right(1, 200, false);
    assert_eq!((far.0, far.1.half, far.1.rest), (0, false, true));
    assert!(shift_right(4, 0, true).1.rest);
    assert!(shift_right(0, 200, true).1.rest, "a sticky remainder alone");
}

fn run3(op: FpOp, [a, b, c]: [u32; 3], fpscr: u32) -> (u32, u32) {
    let r = op.eval(&[a, b, c, fpscr].map(u64::from));
    ((r & 0xFFFF_FFFF) as u32, (r >> 32) as u32)
}

fn sqrt(a: u32, fpscr: u32) -> (u32, u32) {
    run(FpOp::Sqrt, a, 0, fpscr)
}

#[test]
fn square_roots_are_correctly_rounded() {
    assert_eq!(sqrt(0x4080_0000, 0), (TWO, 0), "sqrt(4) is exact");
    assert_eq!(sqrt(TWO, 0), (0x3FB5_04F3, IXC));
    assert_eq!(sqrt(TWO, rmode(1)), (0x3FB5_04F4, rmode(1) | IXC));
    assert_eq!(sqrt(TWO, rmode(3)), (0x3FB5_04F3, rmode(3) | IXC));
    assert_eq!(
        sqrt(1, 0),
        (0x1A35_04F3, IXC),
        "the smallest denormal has an odd exponent"
    );
    assert_eq!(sqrt(1, FZ), (0, FZ | IDC), "flushed to zero");
    assert_eq!(sqrt(MAX, 0), (0x5F7F_FFFF, IXC), "just below a tie");
}

#[test]
fn square_roots_of_special_operands() {
    assert_eq!(sqrt(NEG_ZERO, 0), (NEG_ZERO, 0));
    assert_eq!(sqrt(INF, 0), (INF, 0));
    assert_eq!(sqrt(NEG_INF, 0), (0x7FC0_0000, IOC));
    assert_eq!(sqrt(0xBF80_0000, 0), (0x7FC0_0000, IOC));
    assert_eq!(sqrt(QNAN, 0), (QNAN, 0));
    assert_eq!(sqrt(SNAN, 0), (0x7FC0_0001, IOC));
    assert_eq!(sqrt(QNAN, DN), (0x7FC0_0000, DN));
}

#[test]
fn nmul_negates_the_product_and_the_sign_of_a_nan() {
    assert_eq!(run(FpOp::Nmul, TWO, THREE, 0), (0xC0C0_0000, 0));
    assert_eq!(run(FpOp::Nmul, QNAN, ONE, 0), (QNAN | NEG_ZERO, 0));
    assert_eq!(run(FpOp::Nmul, INF, 0, 0), (0xFFC0_0000, IOC));
}

#[test]
fn the_unfused_families_round_the_product_first() {
    // acc, n, m = 1, 2, 3.
    let operands = [ONE, TWO, THREE];
    let seven = 0x40E0_0000;
    assert_eq!(
        run3(FpOp::mul_add(false, false, false), operands, 0),
        (seven, 0)
    );
    assert_eq!(
        run3(FpOp::mul_add(false, true, false), operands, 0),
        (0xC0A0_0000, 0),
        "VMLS: 1 - 6"
    );
    assert_eq!(
        run3(FpOp::mul_add(false, false, true), operands, 0),
        (0x40A0_0000, 0),
        "VNMLS: -1 + 6"
    );
    assert_eq!(
        run3(FpOp::mul_add(false, true, true), operands, 0),
        (seven | NEG_ZERO, 0),
        "VNMLA: -1 - 6"
    );
}

/// The four two-rounding families as `(name, negate_product, negate_addend)`.
const UNFUSED: [(&str, bool, bool); 4] = [
    ("VMLA", false, false),
    ("VMLS", true, false),
    ("VNMLS", false, true),
    ("VNMLA", true, true),
];

/// For each family: `FPAdd(acc', product')` with `acc'` = `FPNeg(acc)` if the addend is negated and `product'` =
/// `FPNeg(FPMul(n, m))` if the product is; the addend is operand 1, `FPNeg` flips the sign of a NaN. `expected`
/// per family in the order of [`UNFUSED`].
fn check_unfused(operands: [u32; 3], fpscr: u32, expected: [(u32, u32); 4]) {
    for ((name, np, na), expected) in UNFUSED.into_iter().zip(expected) {
        assert_eq!(
            run3(FpOp::mul_add(false, np, na), operands, fpscr),
            expected,
            "{name} {operands:x?}"
        );
    }
}

#[test]
fn unfused_nan_addend_beats_a_nan_product_with_the_negated_sign() {
    let (acc, product) = (0x7FC0_0A00, 0x7FC0_0B00);
    // acc, n = the product's NaN, m = 1.0: both quiet, so operand 1 (the addend) is returned, negated or not.
    check_unfused(
        [acc, product, ONE],
        0,
        [(acc, 0), (acc, 0), (acc | NEG_ZERO, 0), (acc | NEG_ZERO, 0)],
    );
}

#[test]
fn unfused_nan_product_with_a_numeric_addend_takes_the_sign_of_its_negation() {
    let product = 0x7FC0_0B00;
    check_unfused(
        [ONE, product, ONE],
        0,
        [
            (product, 0),
            (product | NEG_ZERO, 0),
            (product, 0),
            (product | NEG_ZERO, 0),
        ],
    );
}

#[test]
fn unfused_nan_addend_with_a_numeric_product() {
    let acc = 0x7FC0_0A00;
    check_unfused(
        [acc, TWO, THREE],
        0,
        [(acc, 0), (acc, 0), (acc | NEG_ZERO, 0), (acc | NEG_ZERO, 0)],
    );
}

#[test]
fn unfused_signaling_nans_raise_ioc_and_beat_quiet_ones() {
    // A signaling NaN as a factor is quietened by FPMul (IOC); the quiet result then competes as the product.
    let product = 0x7FC0_0B01;
    check_unfused(
        [ONE, 0x7F80_0B01, ONE],
        0,
        [
            (product, IOC),
            (product | NEG_ZERO, IOC),
            (product, IOC),
            (product | NEG_ZERO, IOC),
        ],
    );
    // A signaling addend is taken before the (already quiet) NaN product.
    let acc = 0x7FC0_0A01;
    check_unfused(
        [0x7F80_0A01, 0x7F80_0B01, ONE],
        0,
        [
            (acc, IOC),
            (acc, IOC),
            (acc | NEG_ZERO, IOC),
            (acc | NEG_ZERO, IOC),
        ],
    );
    // A quiet addend and a signaling product: the product is quiet after FPMul, so the addend wins.
    check_unfused(
        [0x7FC0_0A00, 0x7F80_0B01, ONE],
        0,
        [
            (0x7FC0_0A00, IOC),
            (0x7FC0_0A00, IOC),
            (0xFFC0_0A00, IOC),
            (0xFFC0_0A00, IOC),
        ],
    );
}

#[test]
fn unfused_default_nan_hides_the_payload_and_the_sign() {
    let nan = (0x7FC0_0000, DN);
    check_unfused([ONE, 0x7FC0_0B00, ONE], DN, [nan; 4]);
    check_unfused([0x7FC0_0A00, ONE, ONE], DN, [nan; 4]);
    check_unfused([ONE, 0x7F80_0B01, ONE], DN, [(nan.0, DN | IOC); 4]);
}

#[test]
fn a_fused_multiply_add_rounds_once() {
    // (1 + 2^-23)^2 = 1 + 2^-22 + 2^-46; the addend -(1 + 2^-22) leaves 2^-46 when fused and 0 when not.
    let (x, minus_y) = (0x3F80_0001, 0xBF80_0002);
    assert_eq!(
        run3(FpOp::mul_add(true, false, false), [minus_y, x, x], 0),
        (0x2880_0000, 0)
    );
    assert_eq!(
        run3(FpOp::mul_add(false, false, false), [minus_y, x, x], 0),
        (0, IXC)
    );
    // VFMS and VFNMS/VFNMA change the signs of the product and the addend before the operation.
    assert_eq!(
        run3(FpOp::mul_add(true, true, false), [0x3F80_0002, x, x], 0),
        (0xA880_0000, 0)
    );
    assert_eq!(
        run3(FpOp::mul_add(true, false, true), [0x3F80_0002, x, x], 0),
        (0x2880_0000, 0)
    );
    assert_eq!(
        run3(FpOp::mul_add(true, true, true), [minus_y, x, x], 0),
        (0xA880_0000, 0)
    );
}

/// `[acc, n, m, fpscr]` and the expected `(result, fpscr)` of a `VFMA`.
type FmaCase = ([u32; 4], (u32, u32), &'static str);

fn check_fma(cases: &[FmaCase]) {
    for &([acc, n, m, fpscr], expected, name) in cases {
        assert_eq!(
            run3(FpOp::mul_add(true, false, false), [acc, n, m], fpscr),
            expected,
            "{name}"
        );
    }
}

#[test]
fn fused_invalid_operations_and_infinities() {
    let nan = (0x7FC0_0000, IOC);
    check_fma(&[
        ([ONE, INF, 0, 0], nan, "infinity by zero"),
        ([QNAN, INF, 0, 0], nan, "a quiet addend does not hide it"),
        ([NEG_INF, INF, ONE, 0], nan, "opposite infinities"),
        ([INF, INF, ONE, 0], (INF, 0), "equal infinities"),
        ([NEG_INF, TWO, THREE, 0], (NEG_INF, 0), "addend infinity"),
        ([ONE, NEG_INF, TWO, 0], (NEG_INF, 0), "product infinity"),
    ]);
}

#[test]
fn fused_nan_operands_are_chosen_addend_first() {
    check_fma(&[
        (
            [QNAN, SNAN, ONE, 0],
            (0x7FC0_0001, IOC),
            "a signaling NaN first",
        ),
        (
            [0x7FC0_0002, QNAN, ONE, 0],
            (0x7FC0_0002, 0),
            "the addend first",
        ),
        (
            [ONE, QNAN, 0x7FC0_0003, DN],
            (0x7FC0_0000, DN),
            "default NaN",
        ),
    ]);
}

#[test]
fn fused_zeros_take_the_sign_of_the_rounding_mode_unless_they_agree() {
    check_fma(&[
        ([NEG_ZERO, 0, ONE, 0], (0, 0), "opposite zeros: +0"),
        (
            [NEG_ZERO, 0, ONE, rmode(2)],
            (NEG_ZERO, rmode(2)),
            "toward -inf: -0",
        ),
        (
            [NEG_ZERO, NEG_ZERO, ONE, 0],
            (NEG_ZERO, 0),
            "agreeing zeros",
        ),
        ([ONE, TWO | NEG_ZERO, ONE, 0], (0xBF80_0000, 0), "1 - 2"),
        ([0, 0, 0, 0], (0, 0), "all zero"),
        (
            [ONE, 0, ONE, 0],
            (ONE, 0),
            "a zero product leaves the addend",
        ),
        (
            [0, TWO, THREE, 0],
            (0x40C0_0000, 0),
            "a zero addend leaves the product",
        ),
    ]);
}

/// `max` and `min` of `(a, b, fpscr)` and the expected `(result, fpscr)`.
type MaxMinCase = ((u32, u32, u32), (u32, u32), &'static str);

fn check_max_min(max: bool, cases: &[MaxMinCase]) {
    let op = if max { FpOp::MaxNum } else { FpOp::MinNum };
    for &((a, b, fpscr), expected, name) in cases {
        assert_eq!(run(op, a, b, fpscr), expected, "{name}");
    }
}

#[test]
fn max_and_min_prefer_numbers_over_quiet_nans() {
    let quiet = (0x7FC0_0001, IOC);
    check_max_min(
        true,
        &[
            ((QNAN, ONE, 0), (ONE, 0), "first operand"),
            ((ONE, QNAN, 0), (ONE, 0), "second operand"),
            ((QNAN, NEG_INF, 0), (NEG_INF, 0), "minus infinity"),
            ((QNAN, 0x7FC0_0005, 0), (QNAN, 0), "two quiet NaNs"),
            ((SNAN, ONE, 0), quiet, "a signaling NaN is not a number"),
        ],
    );
    check_max_min(
        false,
        &[
            ((QNAN, NEG_INF, 0), (NEG_INF, 0), "min"),
            ((QNAN, SNAN, 0), quiet, "signaling beats quiet"),
        ],
    );
}

#[test]
fn max_and_min_order_numbers_and_zeros() {
    check_max_min(
        true,
        &[
            ((ONE, TWO, 0), (TWO, 0), "max"),
            ((0xBF80_0000, NEG_INF, 0), (0xBF80_0000, 0), "negative"),
            ((NEG_ZERO, 0, 0), (0, 0), "the most positive zero"),
            ((0, NEG_ZERO, 0), (0, 0), "in either order"),
            ((NEG_ZERO, 0xBF80_0000, 0), (NEG_ZERO, 0), "-0 over -1"),
            ((0xBF80_0000, 0, 0), (0, 0), "+0 over -1"),
            ((1, 0, 0), (1, 0), "a denormal is a number"),
            ((1, 0, FZ), (0, FZ | IDC), "a flushed denormal is a zero"),
        ],
    );
    check_max_min(
        false,
        &[
            ((ONE, TWO, 0), (ONE, 0), "min"),
            ((INF, MAX, 0), (MAX, 0), "infinity"),
            ((0, NEG_ZERO, 0), (NEG_ZERO, 0), "the most negative zero"),
        ],
    );
}

const TWO_AND_A_HALF: u32 = 0x4020_0000;
const THIRD_ISH: u32 = 0x3E99_999A; // 0.3

fn rint(a: u32, rounding: Option<Rounding>, exact: bool, fpscr: u32) -> (u32, u32) {
    run(FpOp::round_int(rounding, exact), a, 0, fpscr)
}

#[test]
fn rounding_to_an_integral_value_follows_the_mode() {
    use Rounding::{NegInf, PosInf, TieAway, TieEven, Zero};
    // (mode, 2.5 rounded, -2.5 rounded).
    let rows = [
        (TieEven, TWO, 0xC000_0000),
        (TieAway, THREE, 0xC040_0000),
        (PosInf, THREE, 0xC000_0000),
        (NegInf, TWO, 0xC040_0000),
        (Zero, TWO, 0xC000_0000),
    ];
    for (mode, up, down) in rows {
        assert_eq!(
            rint(TWO_AND_A_HALF, Some(mode), false, 0),
            (up, 0),
            "{mode:?}"
        );
        assert_eq!(
            rint(TWO_AND_A_HALF | NEG_ZERO, Some(mode), false, 0),
            (down, 0),
            "-2.5 {mode:?}"
        );
    }
    assert_eq!(rint(THIRD_ISH, Some(PosInf), false, 0), (ONE, 0));
    assert_eq!(rint(THIRD_ISH, Some(NegInf), false, 0), (0, 0));
    assert_eq!(
        rint(THIRD_ISH | NEG_ZERO, Some(NegInf), false, 0),
        (0xBF80_0000, 0)
    );
    assert_eq!(
        rint(THIRD_ISH | NEG_ZERO, Some(Zero), false, 0),
        (NEG_ZERO, 0),
        "-0.3 to -0"
    );
    assert_eq!(
        rint(0x3F00_0000, Some(TieAway), false, 0),
        (ONE, 0),
        "0.5 away from zero"
    );
    assert_eq!(
        rint(0x3F00_0000, Some(TieEven), false, 0),
        (0, 0),
        "0.5 to even"
    );
}

#[test]
fn vrintr_and_vrintx_use_the_fpscr_mode_and_only_vrintx_is_inexact() {
    assert_eq!(rint(TWO_AND_A_HALF, None, false, 0), (TWO, 0));
    assert_eq!(
        rint(TWO_AND_A_HALF, None, false, rmode(1)),
        (THREE, rmode(1))
    );
    assert_eq!(
        rint(TWO_AND_A_HALF, None, true, rmode(2)),
        (TWO, rmode(2) | IXC)
    );
    assert_eq!(
        rint(THREE, None, true, 0),
        (THREE, 0),
        "an integer is exact"
    );
}

#[test]
fn rounding_to_integral_special_operands() {
    let to_zero = Some(Rounding::Zero);
    assert_eq!(
        rint(0x4B80_0001, to_zero, true, 0),
        (0x4B80_0001, 0),
        "already integral"
    );
    assert_eq!(rint(INF, to_zero, true, 0), (INF, 0));
    assert_eq!(rint(NEG_ZERO, to_zero, true, 0), (NEG_ZERO, 0));
    assert_eq!(rint(QNAN, to_zero, true, 0), (QNAN, 0));
    assert_eq!(rint(SNAN, to_zero, true, 0), (0x7FC0_0001, IOC));
    assert_eq!(
        rint(1, Some(Rounding::PosInf), true, 0),
        (ONE, IXC),
        "a denormal"
    );
    assert_eq!(
        rint(1 | NEG_ZERO, Some(Rounding::NegInf), true, 0),
        (0xBF80_0000, IXC)
    );
    assert_eq!(
        rint(1, Some(Rounding::PosInf), true, FZ),
        (0, FZ | IDC),
        "flushed first"
    );
}

fn convert(a: u32, signed: bool, rounding: Rounding, fpscr: u32) -> (u32, u32) {
    run(FpOp::to_int(signed, Some(rounding)), a, 0, fpscr)
}

#[test]
fn directed_conversions_to_integer() {
    use Rounding::{NegInf, PosInf, TieAway, TieEven};
    assert_eq!(convert(TWO_AND_A_HALF, true, TieAway, 0), (3, IXC));
    assert_eq!(
        convert(TWO_AND_A_HALF | NEG_ZERO, true, TieAway, 0),
        ((-3_i32).cast_unsigned(), IXC)
    );
    assert_eq!(convert(TWO_AND_A_HALF, true, TieEven, 0), (2, IXC));
    assert_eq!(convert(0x4005_999A, true, PosInf, 0), (3, IXC), "2.09 up");
    assert_eq!(
        convert(0xC005_999A, false, NegInf, 0),
        (0, IOC),
        "-2.09 down is out of range"
    );
    assert_eq!(
        convert(0xC005_999A, true, NegInf, 0),
        ((-3_i32).cast_unsigned(), IXC)
    );
    assert_eq!(
        convert(TWO, true, TieAway, rmode(3)),
        (2, rmode(3)),
        "the FPSCR mode is not used"
    );
    assert_eq!(
        convert(0xBF00_0000, false, TieAway, 0),
        (0, IOC),
        "-0.5 away is -1"
    );
}

#[test]
fn rounding_away_from_zero_in_fp_round() {
    let mut fpscr = Fpscr { value: 0 };
    // 1 + 2^-24 (exactly half an ulp): away from zero rounds up, to even down.
    let sig = (1u128 << 24) | 1;
    let away = fp_round(false, (sig, -24, false), &mut fpscr, Rounding::TieAway);
    let even = fp_round(false, (sig, -24, false), &mut fpscr, Rounding::TieEven);
    assert_eq!((away, even), (0x3F80_0001, ONE));
}

// ---- VCVT between F32 and fixed point; expected values from FPToFixed / FixedToFP [DDI0553 rB.z §E2.1.176,
// §E2.1.140] ----

const NEG_ONE: u32 = 0xBF80_0000;
const TWO_POW_30: u32 = 0x4E80_0000;
const TWO_POW_31: u32 = 0x4F00_0000;

fn to_fixed(a: u32, (signed, half): (bool, bool), fbits: u32, fpscr: u32) -> (u32, u32) {
    run(FpOp::to_fixed(signed, half), a, fbits, fpscr)
}

fn from_fixed(a: u32, (signed, half): (bool, bool), fbits: u32, fpscr: u32) -> (u32, u32) {
    run(FpOp::from_fixed(signed, half), a, fbits, fpscr)
}

const S32: (bool, bool) = (true, false);
const U32: (bool, bool) = (false, false);
const S16: (bool, bool) = (true, true);
const U16: (bool, bool) = (false, true);

#[test]
fn the_fraction_bits_scale_the_value_before_the_conversion() {
    // 1.5 * 2^1 = 3, 1.5 * 2^4 = 24
    assert_eq!(to_fixed(0x3FC0_0000, S32, 1, 0), (3, 0));
    assert_eq!(to_fixed(0x3FC0_0000, S32, 4, 0), (24, 0));
    // 0.25 * 2^32 = 2^30, 0.25 * 2^16 = 2^14
    assert_eq!(to_fixed(0x3E80_0000, S32, 32, 0), (0x4000_0000, 0));
    assert_eq!(to_fixed(0x3E80_0000, U16, 16, 0), (0x4000, 0));
    // 1.0 * 2^15 = 32768: fits an unsigned halfword, zero-extended
    assert_eq!(to_fixed(ONE, U16, 15, 0), (0x8000, 0));
    assert_eq!(to_fixed(ONE, S16, 14, 0), (0x4000, 0));
}

#[test]
fn conversion_to_fixed_point_rounds_toward_zero_whatever_the_fpscr_mode() {
    // 2.75 * 2 = 5.5, and -5.5
    for mode in 0..4 {
        let fpscr = rmode(mode);
        assert_eq!(to_fixed(0x4030_0000, S32, 1, fpscr), (5, fpscr | IXC));
        assert_eq!(
            to_fixed(0xC030_0000, S32, 1, fpscr),
            ((-5_i32).cast_unsigned(), fpscr | IXC)
        );
    }
    assert_eq!(
        to_fixed(0xC030_0000, S16, 1, 0),
        ((-5_i32).cast_unsigned(), IXC),
        "a signed halfword is sign-extended"
    );
    // RoundDown(-0.5) = -1, error 0.5; RZ rounds up to 0, which an unsigned result holds without IOC
    assert_eq!(to_fixed(0xBF00_0000, U16, 0, 0), (0, IXC));
}

#[test]
fn conversion_to_fixed_point_saturates_with_ioc() {
    let cases = [
        (TWO_POW_30, S32, 1, (0x7FFF_FFFF, IOC), "2^31 > S32 max"),
        (TWO_POW_30, U32, 1, (0x8000_0000, 0), "2^31 fits U32"),
        (TWO_POW_31, U32, 1, (u32::MAX, IOC), "2^32 > U32 max"),
        (TWO_POW_30 | NEG_ZERO, S32, 1, (0x8000_0000, 0), "-2^31"),
        (0xCE80_0001, S32, 1, (0x8000_0000, IOC), "-(2^31 + 256)"),
        (NEG_ONE, U32, 1, (0, IOC), "-2 is below U32"),
        // halfwords: -1.0 * 2^15 is the most negative value, * 2^16 is below it
        (NEG_ONE, S16, 15, (0xFFFF_8000, 0), "-2^15"),
        (NEG_ONE, S16, 16, (0xFFFF_8000, IOC), "-2^16"),
        (ONE, S16, 15, (0x7FFF, IOC), "2^15"),
        (ONE, U16, 16, (0xFFFF, IOC), "2^16"),
        // (1 - 2^-24) * 2^16 = 65536 - 2^-8: in range after rounding toward zero, so only inexact
        (0x3F7F_FFFF, U16, 16, (0xFFFF, IXC), "65535.996"),
        // a huge value saturates whatever the width
        (MAX, S32, 32, (0x7FFF_FFFF, IOC), "MAX S32"),
        (MAX, U32, 32, (u32::MAX, IOC), "MAX U32"),
        (MAX, U16, 16, (0xFFFF, IOC), "MAX U16"),
        (MAX | NEG_ZERO, S16, 16, (0xFFFF_8000, IOC), "-MAX S16"),
    ];
    for (a, format, fbits, expected, name) in cases {
        assert_eq!(to_fixed(a, format, fbits, 0), expected, "{name}");
    }
}

#[test]
fn conversion_to_fixed_point_of_special_operands() {
    assert_eq!(to_fixed(QNAN, S32, 1, 0), (0, IOC));
    assert_eq!(to_fixed(SNAN, U16, 3, DN), (0, DN | IOC));
    assert_eq!(to_fixed(INF, S32, 1, 0), (0x7FFF_FFFF, IOC));
    assert_eq!(to_fixed(NEG_INF, S16, 1, 0), (0xFFFF_8000, IOC));
    assert_eq!(to_fixed(NEG_INF, U32, 1, 0), (0, IOC));
    assert_eq!(to_fixed(0, S32, 5, 0), (0, 0));
    assert_eq!(to_fixed(NEG_ZERO, U16, 5, 0), (0, 0));
    // a denormal is flushed with FZ (IDC, nothing inexact), else it only truncates to zero
    assert_eq!(to_fixed(1, S32, 1, FZ), (0, FZ | IDC));
    assert_eq!(to_fixed(1, S32, 1, 0), (0, IXC));
}

#[test]
fn conversion_from_fixed_point_divides_by_the_fraction_bits() {
    assert_eq!(from_fixed(3, S32, 1, 0), (0x3FC0_0000, 0), "3 / 2");
    assert_eq!(
        from_fixed((-3_i32).cast_unsigned(), S32, 1, 0),
        (0xBFC0_0000, 0)
    );
    assert_eq!(
        from_fixed(0x8000_0000, S32, 32, 0),
        (0xBF00_0000, 0),
        "-2^31 / 2^32"
    );
    assert_eq!(from_fixed(1, U32, 32, 0), (0x2F80_0000, 0), "2^-32");
    assert_eq!(from_fixed(0x8000_0000, U32, 1, 0), (0x4E80_0000, 0));
    assert_eq!(
        from_fixed(0x7FFF, S16, 16, 0),
        (0x3EFF_FE00, 0),
        "(2^15 - 1) / 2^16"
    );
    assert_eq!(from_fixed(0xFFFF, U16, 0, 0), (0x477F_FF00, 0));
}

#[test]
fn only_the_low_halfword_of_a_16_bit_fixed_point_operand_counts() {
    assert_eq!(from_fixed(0xABCD_8000, S16, 15, 0), (NEG_ONE, 0));
    assert_eq!(from_fixed(0xABCD_8000, U16, 15, 0), (ONE, 0));
    // zero is +0 whatever the sign of the operand's other bits, and FPSCR keeps its flags
    assert_eq!(from_fixed(0xFFFF_0000, S16, 3, IXC), (0, IXC));
    assert_eq!(from_fixed(0, U32, 3, 0), (0, 0));
}

#[test]
fn conversion_from_fixed_point_rounds_to_nearest_even_whatever_the_fpscr_mode() {
    // (2^32 - 1) / 2 = 2^31 - 0.5 rounds to 2^31 (the integer conversion in RZ gives the value below)
    for mode in 0..4 {
        let fpscr = rmode(mode);
        assert_eq!(
            from_fixed(u32::MAX, U32, 1, fpscr),
            (TWO_POW_31, fpscr | IXC)
        );
        assert_eq!(
            from_fixed(u32::MAX, U32, 0, fpscr),
            (0x4F80_0000, fpscr | IXC)
        );
    }
    // 2^23 + 0.5 ties to the even 2^23, 2^23 + 1.5 to 2^23 + 2
    assert_eq!(from_fixed(0x0100_0001, U32, 1, 0), (0x4B00_0000, IXC));
    assert_eq!(
        from_fixed(0x0100_0003, U32, 1, rmode(1)),
        (0x4B00_0002, rmode(1) | IXC)
    );
    assert_eq!(
        from_fixed(0x8000_0001, S32, 0, rmode(2)),
        (0xCF00_0000, rmode(2) | IXC),
        "-(2^31 - 1) rounds to -2^31"
    );
}

// ---- VCVTB/VCVTT between F32 and F16; expected values from FPHalfToSingle / FPSingleToHalf / FPRoundBase
// [DDI0553 rB.z §E2.1.154, §E2.1.173, §E2.1.169] ----

const AHP_MODE: u32 = AHP;

fn half_to_single(h: u32, fpscr: u32) -> (u32, u32) {
    run(FpOp::HalfToSingle, h, 0, fpscr)
}

fn single_to_half(a: u32, fpscr: u32) -> (u32, u32) {
    run(FpOp::SingleToHalf, a, 0, fpscr)
}

#[test]
fn half_precision_numbers_widen_exactly() {
    assert_eq!(half_to_single(0x3C00, 0), (ONE, 0));
    assert_eq!(half_to_single(0xC000, 0), (0xC000_0000, 0));
    assert_eq!(
        half_to_single(0xFFFF_3C00, 0),
        (ONE, 0),
        "the upper halfword is ignored"
    );
    assert_eq!(half_to_single(0x7BFF, 0), (0x477F_E000, 0), "65504");
    assert_eq!(half_to_single(0x0400, 0), (0x3880_0000, 0), "2^-14");
    assert_eq!(half_to_single(0x0000, 0), (0, 0));
    assert_eq!(half_to_single(0x8000, 0), (NEG_ZERO, 0));
    assert_eq!(half_to_single(0x7C00, 0), (INF, 0));
    assert_eq!(half_to_single(0xFC00, 0), (NEG_INF, 0));
}

#[test]
fn half_precision_denormals_are_not_flushed() {
    // FZ16 is ignored by FPUnpackCV, and the single-precision result is a normal number
    assert_eq!(half_to_single(0x0001, FZ), (0x3380_0000, FZ), "2^-24");
    assert_eq!(half_to_single(0x8001, 0), (0xB380_0000, 0));
    assert_eq!(half_to_single(0x03FF, 0), (0x387F_C000, 0), "1023 * 2^-24");
}

#[test]
fn half_precision_nans_are_quietened_with_their_payload() {
    assert_eq!(half_to_single(0x7E01, 0), (0x7FC0_2000, 0));
    assert_eq!(half_to_single(0xFE01, 0), (0xFFC0_2000, 0));
    // a signaling NaN: bit 9 is set in the result, operand[8:0] kept, IOC
    assert_eq!(half_to_single(0x7C01, 0), (0x7FC0_2000, IOC));
    assert_eq!(half_to_single(0xFD01, 0), (0xFFE0_2000, IOC));
    // DN gives the default NaN, IOC still for a signaling one
    assert_eq!(half_to_single(0xFE01, DN), (DEFAULT_NAN, DN));
    assert_eq!(half_to_single(0x7C01, DN), (DEFAULT_NAN, DN | IOC));
}

#[test]
fn the_alternative_half_precision_format_has_no_infinity_or_nan() {
    assert_eq!(
        half_to_single(0x7C00, AHP_MODE),
        (0x4780_0000, AHP_MODE),
        "2^16"
    );
    assert_eq!(half_to_single(0xFC00, AHP_MODE), (0xC780_0000, AHP_MODE));
    assert_eq!(
        half_to_single(0x7FFF, AHP_MODE),
        (0x47FF_E000, AHP_MODE),
        "131008"
    );
    assert_eq!(half_to_single(0x7E01, AHP_MODE), (0x47C0_2000, AHP_MODE));
    assert_eq!(half_to_single(0x3C00, AHP_MODE), (ONE, AHP_MODE));
}

#[test]
fn single_precision_narrows_exactly_when_it_can() {
    assert_eq!(single_to_half(ONE, 0), (0x3C00, 0));
    assert_eq!(single_to_half(0xC000_0000, 0), (0xC000, 0));
    assert_eq!(single_to_half(0x477F_E000, 0), (0x7BFF, 0));
    assert_eq!(single_to_half(0x3880_0000, 0), (0x0400, 0));
    assert_eq!(
        single_to_half(0x3380_0000, 0),
        (0x0001, 0),
        "2^-24 is exact, not an underflow"
    );
    assert_eq!(single_to_half(0, 0), (0, 0));
    assert_eq!(single_to_half(NEG_ZERO, 0), (0x8000, 0));
    assert_eq!(single_to_half(INF, 0), (0x7C00, 0));
    assert_eq!(single_to_half(NEG_INF, 0), (0xFC00, 0));
}

#[test]
fn narrowing_rounds_per_mode() {
    // 1 + 2^-11 is the tie between 0x3C00 and 0x3C01; 1 + 2^-10 + 2^-11 between 0x3C01 and 0x3C02
    assert_eq!(single_to_half(0x3F80_1000, 0), (0x3C00, IXC));
    assert_eq!(single_to_half(0x3F80_1001, 0), (0x3C01, IXC));
    assert_eq!(single_to_half(0x3F80_3000, 0), (0x3C02, IXC));
    assert_eq!(
        single_to_half(0x3F80_1000, rmode(1)),
        (0x3C01, rmode(1) | IXC)
    );
    assert_eq!(
        single_to_half(0x3F80_1000, rmode(2)),
        (0x3C00, rmode(2) | IXC)
    );
    assert_eq!(
        single_to_half(0x3F80_1000, rmode(3)),
        (0x3C00, rmode(3) | IXC)
    );
    assert_eq!(
        single_to_half(0xBF80_1000, rmode(2)),
        (0xBC01, rmode(2) | IXC)
    );
}

#[test]
fn narrowing_overflows_to_infinity_or_the_largest_normal_number() {
    // 65520 is the tie between 65504 (odd mantissa) and 2^16
    assert_eq!(single_to_half(0x477F_F000, 0), (0x7C00, OFC | IXC));
    assert_eq!(single_to_half(0x477F_EFFF, 0), (0x7BFF, IXC));
    assert_eq!(
        single_to_half(0x477F_F000, rmode(3)),
        (0x7BFF, rmode(3) | IXC)
    );
    assert_eq!(
        single_to_half(0x47C3_5000, 0),
        (0x7C00, OFC | IXC),
        "100000"
    );
    assert_eq!(
        single_to_half(0x47C3_5000, rmode(3)),
        (0x7BFF, rmode(3) | OFC | IXC)
    );
    assert_eq!(
        single_to_half(0xC7C3_5000, rmode(1)),
        (0xFBFF, rmode(1) | OFC | IXC)
    );
    assert_eq!(
        single_to_half(0xC7C3_5000, rmode(2)),
        (0xFC00, rmode(2) | OFC | IXC)
    );
    assert_eq!(
        single_to_half(0x47C3_5000, rmode(1)),
        (0x7C00, rmode(1) | OFC | IXC)
    );
}

#[test]
fn narrowing_underflows_into_denormals_and_zero() {
    // 2^-25 ties between 0 and 2^-24
    assert_eq!(single_to_half(0x3300_0000, 0), (0, UFC | IXC));
    assert_eq!(single_to_half(0x3300_0001, 0), (0x0001, UFC | IXC));
    assert_eq!(
        single_to_half(0x3300_0001, rmode(3)),
        (0, rmode(3) | UFC | IXC)
    );
    assert_eq!(
        single_to_half(0x0000_0001, rmode(1)),
        (0x0001, rmode(1) | UFC | IXC)
    );
    assert_eq!(single_to_half(0x8000_0001, 0), (0x8000, UFC | IXC));
    // just below 2^-14 rounds up to the smallest normal number, but was tiny before rounding
    assert_eq!(single_to_half(0x387F_FFFF, 0), (0x0400, UFC | IXC));
    // FZ flushes a denormal operand, but not a half-precision result (FZ16 is cleared)
    assert_eq!(single_to_half(1, FZ), (0, FZ | IDC));
    assert_eq!(single_to_half(0x3580_0000, FZ), (0x0010, FZ), "2^-20");
}

#[test]
fn narrowing_a_nan_keeps_its_payload_or_gives_the_default_nan() {
    assert_eq!(single_to_half(0x7FC0_2000, 0), (0x7E01, 0));
    assert_eq!(single_to_half(0xFFC0_2000, 0), (0xFE01, 0));
    assert_eq!(
        single_to_half(0x7F80_2000, 0),
        (0x7E01, IOC),
        "a signaling NaN is quietened"
    );
    assert_eq!(single_to_half(0xFFC0_2000, DN), (0x7E00, DN));
    assert_eq!(single_to_half(0x7F80_2000, DN), (0x7E00, DN | IOC));
}

#[test]
fn narrowing_in_the_alternative_format_saturates_with_ioc() {
    // a NaN is zero (with its sign), an infinity and an overflow are the largest value; all IOC, never IXC
    let ahp_rz = AHP_MODE | rmode(3);
    let cases = [
        (QNAN, AHP_MODE, (0, AHP_MODE | IOC), "a NaN is zero"),
        (
            SNAN | NEG_ZERO,
            AHP_MODE,
            (0x8000, AHP_MODE | IOC),
            "with its sign",
        ),
        (INF, AHP_MODE, (0x7FFF, AHP_MODE | IOC), "infinity"),
        (NEG_INF, AHP_MODE, (0xFFFF, AHP_MODE | IOC), "-infinity"),
        (0x4800_0000, AHP_MODE, (0x7FFF, AHP_MODE | IOC), "2^17"),
        (0x4800_0000, ahp_rz, (0x7FFF, ahp_rz | IOC), "2^17, RZ"),
        // 131040 ties between 131008 (odd mantissa) and 2^17
        (
            0x47FF_F000,
            AHP_MODE,
            (0x7FFF, AHP_MODE | IOC),
            "the tie rounds up",
        ),
        (0xC7FF_F000, AHP_MODE, (0xFFFF, AHP_MODE | IOC), "negative"),
        // in range: exact, or rounded, with the exponent field of all ones as a normal number
        (0x47FF_E000, AHP_MODE, (0x7FFF, AHP_MODE), "131008 is exact"),
        (
            0x47C3_5000,
            AHP_MODE,
            (0x7E1A, AHP_MODE | IXC),
            "100000 ties to even",
        ),
        (ONE, AHP_MODE, (0x3C00, AHP_MODE), "1.0"),
        (0, AHP_MODE, (0, AHP_MODE), "zero"),
    ];
    for (a, fpscr, expected, name) in cases {
        assert_eq!(single_to_half(a, fpscr), expected, "{name}");
    }
}
