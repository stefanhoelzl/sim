//! Single-precision floating point in integer arithmetic (specs/planned/floating-point/soft-float.md, "How"): each
//! operation is a function of [`Operation`]'s type, whose address the generated code calls.
//!
//! Transcribed from the pseudocode of DDI0553 rB.z with its names (`FPUnpack`, `FPRound`, `FPProcessNaNs`, `FPAdd`, ...)
//! [DDI0553 rB.z §E2.1.140-181 p.1982-2000]. No host floating point is used: the pseudocode's real arithmetic is exact
//! here, a significand times a power of two, with a sticky bit for an inexact quotient, root, or far addend ([`Real`]).
//! The module knows nothing of the core's state or of an instruction.
//!
//! ```text
//!  operands ──► FPUnpack ──► FPProcessNaNs ──► exact arithmetic ──► FPRoundBase ──► result : new FPSCR
//!                  │ IDC           │ IOC            │ IOC, DZC           │ OFC, UFC, IXC
//!                  └───────────────┴────────────────┴────────────────────┴──► Fpscr::raise
//! ```
//!
//! An operation reads AHP, DN, FZ, and `RMode` of FPSCR and returns the new FPSCR: the old one with the cumulative flags
//! it raised, and with N, Z, C, and V replaced for a compare. The Cortex-M33 has no trapped FP exceptions
//! [100230 r1p0-08 §6.2.4 p.51], so `FPProcessException` only sets flags.
//!
//! # Invariants not enforced by types
//! - **`real-significand`** ([`Real`], `fp_round_base`, `shift_right`): a sticky [`Real`] has 25 significant bits or
//!   more, `F` + 2 of single precision, so that its rest lies below the bit of 0.5 of every format; and every significand
//!   that `shift_right` shifts lies below 2^127, so that it has room for one place more. No type carries it: both are
//!   bounds of a `u128`'s magnitude, which follow from how `quotient`, `square_root`, and `exact_sum` scale their operands:
//!   a sticky quotient has 41 bits or more, a root 41, and a sum 64, and the largest significand, a sum's, lies below
//!   2^113. Exit: a significand normalized to a fixed top bit with the sticky bit as its lowest one, if an operation
//!   ever yields fewer bits. Tests: `TestFloat`'s `divide`, `square_root`, `add`, `subtract`, and `multiply_add`;
//!   `a_far_smaller_operand_is_a_sticky_bit`; `shifts_past_the_significand_keep_only_sticky_information`.

use core::cmp::Ordering;
use core::num::{NonZeroU64, NonZeroU128};

/// An operation: up to three arguments, an operand or what the instruction fixes, 0 where it has fewer, then FPSCR;
/// its result in the low word, 0 for a compare, and the new FPSCR in the high one.
pub(crate) type Operation = extern "C" fn(u32, u32, u32, u32) -> u64;

/// FPSCR's cumulative flags [DDI0553 rB.z §D1.2.101 p.1639-1640].
const IOC: u32 = 1 << 0;
const DZC: u32 = 1 << 1;
const OFC: u32 = 1 << 2;
const UFC: u32 = 1 << 3;
pub(crate) const IXC: u32 = 1 << 4;
const IDC: u32 = 1 << 7;
/// FPSCR.FZ, DN, and AHP, the alternative half precision, and the lowest bit of `RMode`.
pub(crate) const FZ: u32 = 1 << 24;
const DN: u32 = 1 << 25;
pub(crate) const AHP: u32 = 1 << 26;
pub(crate) const RMODE: u32 = 22;

/// The sign bit of a single-precision value: `FPNeg` inverts it, also a NaN's [DDI0553 rB.z §E2.1.163 p.1991].
pub(crate) const SIGN: u32 = 1 << 31;
/// `FPDefaultNaN(32)` [DDI0553 rB.z §E2.1.148 p.1985].
const DEFAULT_NAN: u32 = 0x7FC0_0000;
/// The top fraction bit, 1 in a quiet NaN.
const QUIET: u32 = 1 << 22;

// ---- FPSCR ----

/// The FPSCR an operation reads, and the flags it raises.
struct Fpscr(u32);

impl Fpscr {
    /// Whether one of `bits` is set.
    const fn has(&self, bits: u32) -> bool {
        self.0 & bits != 0
    }

    /// `FPProcessException(exception, fpscr)`: sets the cumulative flag [DDI0553 rB.z §E2.1.164 p.1991].
    const fn raise(&mut self, flag: u32) {
        self.0 |= flag;
    }

    /// The rounding of FPSCR.RMode.
    const fn rounding(&self) -> Rounding {
        match self.0 >> RMODE & 0b11 {
            0 => Rounding::TieEven,
            1 => Rounding::PosInf,
            2 => Rounding::NegInf,
            _ => Rounding::Zero,
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The operations that ran on this thread: the read-only seam of the tests that the code of an instruction calls
    /// one, or not (`translate::tests::native`).
    pub(crate) static CALLS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// Counts an operation ([`CALLS`]).
#[cfg(test)]
fn called() {
    CALLS.set(CALLS.get() + 1);
}

/// Nothing outside the tests.
#[cfg(not(test))]
#[inline]
const fn called() {}

/// The result of `operation` with FPSCR `fpscr`, as [`Operation`] returns it: every operation's, once.
fn with_fpscr(fpscr: u32, operation: impl FnOnce(&mut Fpscr) -> u32) -> u64 {
    called();
    let mut fpscr = Fpscr(fpscr);
    let result = operation(&mut fpscr);
    u64::from(result) | u64::from(fpscr.0) << 32
}

// ---- rounding ----

/// The four modes of FPSCR.RMode, the only ones `FPRound` has [DDI0553 rB.z §E2.1.169 p.1994].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rounding {
    /// To nearest, ties to even (RN).
    TieEven,
    /// Towards plus infinity (RP).
    PosInf,
    /// Towards minus infinity (RM).
    NegInf,
    /// Towards zero (RZ).
    Zero,
}

impl Rounding {
    /// Whether a magnitude, odd if `odd` and `error` above it, rounds up, and whether an overflow gives infinity
    /// [DDI0553 rB.z §E2.1.169 p.1994].
    const fn of_magnitude(self, sign: bool, odd: bool, error: Error) -> (bool, bool) {
        match self {
            Self::TieEven => (error.above_tie(odd), true),
            Self::PosInf => (error.inexact() && !sign, !sign),
            Self::NegInf => (error.inexact() && sign, sign),
            Self::Zero => (false, false),
        }
    }
}

/// The rounding to an integer: a mode of [`Rounding`], or to nearest with ties away from zero, which `RMode` doesn't
/// have (VCVTA, VRINTA).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IntRounding {
    TieAway,
    By(Rounding),
}

/// The number of the rounding towards zero as an argument of [`fp_to_fixed_directed`] and [`fp_round_int_directed`]; 0
/// to 3 are the instructions' `RM`: ties away, ties to even, plus infinity, minus infinity [DDI0553 rB.z §E2.1.177
/// p.1998].
pub(crate) const TOWARDS_ZERO: u32 = 4;

impl IntRounding {
    /// The rounding of the number `n`: `RM`, else [`TOWARDS_ZERO`].
    const fn directed(n: u32) -> Self {
        match n {
            0 => Self::TieAway,
            1 => Self::By(Rounding::TieEven),
            2 => Self::By(Rounding::PosInf),
            3 => Self::By(Rounding::NegInf),
            _ => Self::By(Rounding::Zero),
        }
    }

    /// Whether `int_result`, the value rounded down with `error` above it, rounds up [DDI0553 rB.z §E2.1.171 p.1995,
    /// §E2.1.176 p.1998].
    const fn round_up(self, int_result: i128, error: Error) -> bool {
        match self {
            Self::TieAway => error.above_tie(int_result >= 0),
            Self::By(Rounding::TieEven) => error.above_tie(int_result & 1 == 1),
            Self::By(Rounding::PosInf) => error.inexact(),
            Self::By(Rounding::NegInf) => false,
            Self::By(Rounding::Zero) => error.inexact() && int_result < 0,
        }
    }
}

/// The part of a value below its rounding point, `error` of the pseudocode, 0 or more and below 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Error {
    /// Whether it is 0.5 or more.
    half: bool,
    /// Whether it is neither 0 nor 0.5.
    rest: bool,
}

impl Error {
    /// `error == 0.0`.
    const NONE: Self = Self {
        half: false,
        rest: false,
    };

    /// `error != 0.0`.
    const fn inexact(self) -> bool {
        self.half || self.rest
    }

    /// `error > 0.5 || (error == 0.5 && up)`.
    const fn above_tie(self, up: bool) -> bool {
        self.half && (self.rest || up)
    }
}

/// `sig >> shift`, `sig` below 2^127 (invariant-not-enforced: real-significand), and the [`Error`] of the bits shifted
/// out, with a nonzero remainder below them if `sticky`.
fn shift_right(sig: u128, shift: u32, sticky: bool) -> (u128, Error) {
    // One place up, so that the bit of 0.5 is there for a shift of 0 too.
    let doubled = sig << 1;
    let kept = doubled.unbounded_shr(shift);
    let error = Error {
        half: kept & 1 == 1,
        rest: doubled != kept.unbounded_shl(shift) || sticky,
    };
    (kept >> 1, error)
}

// ---- values ----

/// A finite value other than 0, `(-1)^sign * sig * 2^exp`: an operand, or a product of two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Finite {
    sign: bool,
    sig: NonZeroU64,
    exp: i32,
}

/// An operand that is no NaN.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Number {
    Zero { sign: bool },
    Nonzero(Finite),
    Infinity { sign: bool },
}

impl Number {
    const fn sign(self) -> bool {
        match self {
            Self::Zero { sign } | Self::Infinity { sign } | Self::Nonzero(Finite { sign, .. }) => {
                sign
            }
        }
    }

    const fn is_zero(self) -> bool {
        matches!(self, Self::Zero { .. })
    }

    const fn is_infinity(self) -> bool {
        matches!(self, Self::Infinity { .. })
    }

    /// The number as a term of a sum, which an infinity never reaches: none for a zero.
    const fn term(self) -> Option<Finite> {
        match self {
            Self::Nonzero(value) => Some(value),
            Self::Zero { .. } | Self::Infinity { .. } => None,
        }
    }

    /// The number with its sign inverted if `negate`.
    const fn negated(self, negate: bool) -> Self {
        match self {
            Self::Zero { sign } => Self::Zero {
                sign: sign != negate,
            },
            Self::Nonzero(value) => Self::Nonzero(Finite {
                sign: value.sign != negate,
                ..value
            }),
            Self::Infinity { sign } => Self::Infinity {
                sign: sign != negate,
            },
        }
    }
}

/// An operand after `FPUnpack`: `FPType` [DDI0553 rB.z §E2.1.178 p.1999] with a number's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unpacked {
    Number(Number),
    QNaN,
    SNaN,
}

/// The exact value that `FPRoundBase` rounds, which is never 0: `(-1)^sign * (sig + s) * 2^exp`, `s` more than 0 and
/// below 1 if `sticky`, else 0, which lies below the rounding point (invariant-not-enforced: real-significand).
#[derive(Clone, Copy, Debug)]
struct Real {
    sign: bool,
    sig: NonZeroU128,
    exp: i32,
    sticky: bool,
}

impl From<Finite> for Real {
    fn from(Finite { sign, sig, exp }: Finite) -> Self {
        Self {
            sign,
            sig: sig.into(),
            exp,
            sticky: false,
        }
    }
}

/// `2^n`, `n` below 128.
const fn power_of_two(n: u32) -> NonZeroU128 {
    NonZeroU128::MIN.saturating_add((1 << n) - 1)
}

/// `FPZero(sign, 32)` [DDI0553 rB.z §E2.1.182 p.2000].
fn fp_zero(sign: bool) -> u32 {
    u32::from(sign) << 31
}

/// `FPInfinity(sign, 32)` [DDI0553 rB.z §E2.1.155 p.1987].
fn fp_infinity(sign: bool) -> u32 {
    Single::infinity(sign)
}

const fn sign_of(op: u32) -> bool {
    op & SIGN != 0
}

/// `x`, or `FPNeg(x)` if `negate`.
fn negated_if(negate: bool, x: u32) -> u32 {
    x ^ u32::from(negate) << 31
}

/// The low word of `x`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the low word is what it takes"
)]
const fn low_word(x: u128) -> u32 {
    x as u32
}

// ---- formats ----

/// A format that `FPRoundBase` rounds to, by its `E` exponent and `F` fraction bits [DDI0553 rB.z §E2.1.169 p.1993].
trait Format {
    const E: u32;
    const F: u32;
    /// The bit of FPSCR that flushes a subnormal result to zero, 0 for none.
    const FLUSH: u32;
    /// `minimum_exp`.
    const MIN_EXP: i32 = 2 - (1 << (Self::E - 1));
    /// The biased exponent from which on a result overflows: the one that infinity and the NaNs have.
    const OVERFLOW_EXP: i32 = (1 << Self::E) - 1;

    /// `FPInfinity(sign, N)`.
    fn infinity(sign: bool) -> u32 {
        u32::from(sign) << (Self::E + Self::F) | ((1 << Self::E) - 1) << Self::F
    }

    /// The result of a rounding that overflows, infinity if `to_inf`, else `FPMaxNormal`, and whether it is inexact.
    fn overflow(sign: bool, to_inf: bool, fpscr: &mut Fpscr) -> (u32, bool) {
        fpscr.raise(OFC);
        (Self::infinity(sign) - u32::from(!to_inf), true)
    }
}

/// Single precision.
struct Single;

impl Format for Single {
    const E: u32 = 8;
    const F: u32 = 23;
    const FLUSH: u32 = FZ;
}

/// IEEE half precision. `FPRoundCV` clears FZ16, the only flush of a half-precision result [DDI0553 rB.z §E2.1.170
/// p.1994].
struct Half;

impl Format for Half {
    const E: u32 = 5;
    const F: u32 = 10;
    const FLUSH: u32 = 0;
}

/// The alternative half precision, without infinity and NaN: the largest exponent holds normal numbers.
struct AlternativeHalf;

impl Format for AlternativeHalf {
    const E: u32 = Half::E;
    const F: u32 = Half::F;
    const FLUSH: u32 = 0;
    const OVERFLOW_EXP: i32 = 1 << Self::E;

    /// The largest magnitude with IOC, in every rounding mode, and not inexact.
    fn overflow(sign: bool, _: bool, fpscr: &mut Fpscr) -> (u32, bool) {
        fpscr.raise(IOC);
        (u32::from(sign) << (Self::E + Self::F) | 0x7FFF, false)
    }
}

/// `FPRoundBase(value, N, fpscr)` to the format `T` [DDI0553 rB.z §E2.1.169 p.1993-1994]: the flush to zero and the
/// underflow go by the exponent before rounding.
fn fp_round_base<T: Format>(value: Real, rounding: Rounding, fpscr: &mut Fpscr) -> u32 {
    let sig = value.sig.get();
    let exponent = sig.ilog2().cast_signed() + value.exp;
    if fpscr.has(T::FLUSH) && exponent < T::MIN_EXP {
        fpscr.raise(UFC);
        return u32::from(value.sign) << (T::E + T::F);
    }
    let mut biased_exp = (exponent - T::MIN_EXP + 1).max(0);
    // The shift that makes the last place of the result the units of the integer mantissa, below 2^(F + 1).
    let shift = exponent.max(T::MIN_EXP) - T::F.cast_signed() - value.exp;
    // #[gamma::skip(relational.gt_to_ge, reason = "a shift of 0 without a sticky bit gives the same by either way")]
    let (int_mant, error) = if shift > 0 {
        shift_right(sig, shift.unsigned_abs(), value.sticky)
    } else {
        // invariant-not-enforced: real-significand (the module's docs): no sticky value comes here.
        (sig << shift.unsigned_abs(), Error::NONE)
    };
    if biased_exp == 0 && error.inexact() {
        fpscr.raise(UFC);
    }
    let odd = int_mant & 1 == 1;
    let (round_up, overflow_to_inf) = rounding.of_magnitude(value.sign, odd, error);
    let int_mant = int_mant + u128::from(round_up);
    if biased_exp == 0 && int_mant == 1 << T::F {
        biased_exp = 1;
    }
    if int_mant == 1 << (T::F + 1) {
        // The fraction is 0, shifted or not.
        biased_exp += 1;
    }
    let (result, inexact) = if biased_exp >= T::OVERFLOW_EXP {
        T::overflow(value.sign, overflow_to_inf, fpscr)
    } else {
        let sign = u32::from(value.sign) << (T::E + T::F);
        let frac = low_word(int_mant) & ((1 << T::F) - 1);
        let bits = sign | biased_exp.unsigned_abs() << T::F | frac;
        (bits, error.inexact())
    };
    if inexact {
        fpscr.raise(IXC);
    }
    result
}

/// `FPRound(value, 32, fpscr)` in the mode `rounding` [DDI0553 rB.z §E2.1.168 p.1993].
fn fp_round(value: Real, rounding: Rounding, fpscr: &mut Fpscr) -> u32 {
    fp_round_base::<Single>(value, rounding, fpscr)
}

// ---- the operands ----

/// `FPUnpack(op, fpscr)` for single precision: FZ flushes a subnormal operand to zero with IDC [DDI0553 rB.z §E2.1.180
/// p.1999-2000].
fn fp_unpack(op: u32, fpscr: &mut Fpscr) -> Unpacked {
    let sign = sign_of(op);
    let (exp, frac) = (op >> 23 & 0xFF, op & 0x7F_FFFF);
    let number = match (exp, NonZeroU64::new(frac.into())) {
        (0xFF, Some(_)) if frac & QUIET != 0 => return Unpacked::QNaN,
        (0xFF, Some(_)) => return Unpacked::SNaN,
        (0xFF, None) => Number::Infinity { sign },
        (0, Some(_)) if fpscr.has(FZ) => {
            fpscr.raise(IDC);
            Number::Zero { sign }
        }
        (0, Some(sig)) => Number::Nonzero(Finite {
            sign,
            sig,
            exp: Single::MIN_EXP - 23,
        }),
        (0, None) => Number::Zero { sign },
        _ => Number::Nonzero(Finite {
            sign,
            sig: NonZeroU64::MIN.saturating_add(u64::from(frac | 1 << 23) - 1),
            exp: exp.cast_signed() - 127 - 23,
        }),
    };
    Unpacked::Number(number)
}

/// `FPUnpackCV(op, fpscr)` for half precision, `op` below 2^16: no subnormal operand is flushed, and with AHP, `ahp`,
/// the largest exponent holds normal numbers [DDI0553 rB.z §E2.1.180 p.1999, §E2.1.181 p.2000].
fn fp_unpack_half(op: u32, ahp: bool) -> Unpacked {
    let sign = op >> 15 & 1 == 1;
    let (exp, frac) = (op >> 10 & 0x1F, op & 0x3FF);
    let number = match (exp, NonZeroU64::new(frac.into())) {
        (0x1F, Some(_)) if !ahp && frac & 0x200 != 0 => return Unpacked::QNaN,
        (0x1F, Some(_)) if !ahp => return Unpacked::SNaN,
        (0x1F, None) if !ahp => Number::Infinity { sign },
        (0, Some(sig)) => Number::Nonzero(Finite {
            sign,
            sig,
            exp: Half::MIN_EXP - 10,
        }),
        (0, None) => Number::Zero { sign },
        _ => Number::Nonzero(Finite {
            sign,
            sig: NonZeroU64::MIN.saturating_add(u64::from(frac | 1 << 10) - 1),
            exp: exp.cast_signed() - 15 - 10,
        }),
    };
    Unpacked::Number(number)
}

/// `FPProcessNaN(type, op, fpscr)`: the quiet NaN of `op`, with IOC if it is `signaling`; the default NaN with DN
/// [DDI0553 rB.z §E2.1.165 p.1991-1992].
fn fp_process_nan(signaling: bool, op: u32, fpscr: &mut Fpscr) -> u32 {
    if signaling {
        fpscr.raise(IOC);
    }
    if fpscr.has(DN) {
        DEFAULT_NAN
    } else {
        op | QUIET
    }
}

/// `FPProcessNaNs(type1, type2, op1, op2, fpscr)`: both numbers, or the result of the first signaling NaN, else of the
/// first quiet one [DDI0553 rB.z §E2.1.166 p.1992].
fn fp_process_nans(
    types: (Unpacked, Unpacked),
    (op1, op2): (u32, u32),
    fpscr: &mut Fpscr,
) -> Result<(Number, Number), u32> {
    let (signaling, op) = match types {
        (Unpacked::Number(a), Unpacked::Number(b)) => return Ok((a, b)),
        (Unpacked::SNaN, _) => (true, op1),
        (_, Unpacked::SNaN) => (true, op2),
        (Unpacked::QNaN, _) => (false, op1),
        (_, Unpacked::QNaN) => (false, op2),
    };
    Err(fp_process_nan(signaling, op, fpscr))
}

/// `FPProcessNaNs3`, as [`fp_process_nans`] of three operands [DDI0553 rB.z §E2.1.167 p.1992-1993].
fn fp_process_nans3(
    types: [Unpacked; 3],
    [op1, op2, op3]: [u32; 3],
    fpscr: &mut Fpscr,
) -> Result<[Number; 3], u32> {
    let (signaling, op) = match types {
        [
            Unpacked::Number(a),
            Unpacked::Number(b),
            Unpacked::Number(c),
        ] => return Ok([a, b, c]),
        [Unpacked::SNaN, _, _] => (true, op1),
        [_, Unpacked::SNaN, _] => (true, op2),
        [_, _, Unpacked::SNaN] => (true, op3),
        [Unpacked::QNaN, _, _] => (false, op1),
        [_, Unpacked::QNaN, _] => (false, op2),
        [_, _, Unpacked::QNaN] => (false, op3),
    };
    Err(fp_process_nan(signaling, op, fpscr))
}

/// Both operands unpacked, or the result of a NaN among them.
fn unpack_both(op1: u32, op2: u32, fpscr: &mut Fpscr) -> Result<(Number, Number), u32> {
    let types = (fp_unpack(op1, fpscr), fp_unpack(op2, fpscr));
    fp_process_nans(types, (op1, op2), fpscr)
}

/// The default NaN of an operation that is invalid, with IOC.
const fn invalid(fpscr: &mut Fpscr) -> u32 {
    fpscr.raise(IOC);
    DEFAULT_NAN
}

// ---- add, subtract, multiply, divide, square root ----

/// The sum of two terms, none for a zero, rounded once by FPSCR.RMode, which also gives an exact zero its sign: minus
/// towards minus infinity, else plus [DDI0553 rB.z §E2.1.142 p.1983].
fn rounded_sum(a: Option<Finite>, b: Option<Finite>, fpscr: &mut Fpscr) -> u32 {
    let sum = match (a, b) {
        (Some(a), Some(b)) => exact_sum(a, b),
        (one, other) => one.or(other).map(Real::from),
    };
    let rounding = fpscr.rounding();
    sum.map_or_else(
        || fp_zero(rounding == Rounding::NegInf),
        |sum| fp_round(sum, rounding, fpscr),
    )
}

/// `a + b`, none where it is 0. The significand of the larger exponent, below 2^48, moves up by the difference of the
/// exponents, at most 64; the other one moves down by the rest, whose bits are sticky.
fn exact_sum(a: Finite, b: Finite) -> Option<Real> {
    // #[gamma::skip(relational.gt_to_ge, reason = "of equal exponents either term may be the higher one")]
    let (high, low) = if b.exp > a.exp { (b, a) } else { (a, b) };
    let difference = high.exp.abs_diff(low.exp);
    // #[gamma::skip(literal.int_decrement, reason = "a place more or less lies as far below the rounding's")]
    // #[gamma::skip(literal.int_increment, reason = "a place more or less lies as far below the rounding's")]
    let up = difference.min(64);
    let high_sig = u128::from(high.sig.get()) << up;
    let (low_sig, error) = shift_right(low.sig.get().into(), difference - up, false);
    let sticky = error.inexact();
    // #[gamma::skip(relational.ge_to_gt, reason = "of equal significands, which have no sticky rest, the difference is 0 either way")]
    let (sign, sig) = if high.sign == low.sign {
        (high.sign, high_sig + low_sig)
    } else if high_sig >= low_sig {
        // high - (low + s) is (high - low - 1) + (1 - s), whose rest is sticky too.
        (high.sign, high_sig - low_sig - u128::from(sticky))
    } else {
        (low.sign, low_sig - high_sig)
    };
    NonZeroU128::new(sig).map(|sig| Real {
        sign,
        sig,
        exp: high.exp - up.cast_signed(),
        sticky,
    })
}

/// `FPAdd(op1, op2, fpscr)`, or `FPSub` if `subtract`, which inverts the sign of a number alone, not of a NaN
/// [DDI0553 rB.z §E2.1.142 p.1983, §E2.1.175 p.1997].
fn fp_add_base(op1: u32, op2: u32, subtract: bool, fpscr: &mut Fpscr) -> u32 {
    let (a, b) = match unpack_both(op1, op2, fpscr) {
        Ok((a, b)) => (a, b.negated(subtract)),
        Err(nan) => return nan,
    };
    match (a, b) {
        (Number::Infinity { sign: s1 }, Number::Infinity { sign: s2 }) if s1 != s2 => {
            invalid(fpscr)
        }
        (Number::Infinity { sign }, _) | (_, Number::Infinity { sign }) => fp_infinity(sign),
        (Number::Zero { sign: s1 }, Number::Zero { sign: s2 }) if s1 == s2 => fp_zero(s1),
        _ => rounded_sum(a.term(), b.term(), fpscr),
    }
}

/// VADD: `FPAdd(op1, op2)`.
pub(crate) extern "C" fn fp_add(op1: u32, op2: u32, _: u32, fpscr: u32) -> u64 {
    with_fpscr(fpscr, |fpscr| fp_add_base(op1, op2, false, fpscr))
}

/// VSUB: `FPSub(op1, op2)`.
pub(crate) extern "C" fn fp_sub(op1: u32, op2: u32, _: u32, fpscr: u32) -> u64 {
    with_fpscr(fpscr, |fpscr| fp_add_base(op1, op2, true, fpscr))
}

/// The exact product of two finite values, below 2^48.
fn product(a: Finite, b: Finite) -> Finite {
    Finite {
        sign: a.sign != b.sign,
        sig: a.sig.saturating_mul(b.sig),
        exp: a.exp + b.exp,
    }
}

/// `FPMul(op1, op2, fpscr)` [DDI0553 rB.z §E2.1.161 p.1989-1990].
fn fp_mul_base(op1: u32, op2: u32, fpscr: &mut Fpscr) -> u32 {
    let (a, b) = match unpack_both(op1, op2, fpscr) {
        Ok(numbers) => numbers,
        Err(nan) => return nan,
    };
    let sign = a.sign() != b.sign();
    match (a, b) {
        (Number::Nonzero(a), Number::Nonzero(b)) => {
            fp_round(product(a, b).into(), fpscr.rounding(), fpscr)
        }
        (Number::Infinity { .. }, Number::Zero { .. })
        | (Number::Zero { .. }, Number::Infinity { .. }) => invalid(fpscr),
        (Number::Infinity { .. }, _) | (_, Number::Infinity { .. }) => fp_infinity(sign),
        _ => fp_zero(sign),
    }
}

/// VMUL: `FPMul(op1, op2)`.
pub(crate) extern "C" fn fp_mul(op1: u32, op2: u32, _: u32, fpscr: u32) -> u64 {
    with_fpscr(fpscr, |fpscr| fp_mul_base(op1, op2, fpscr))
}

/// VNMUL: `FPNeg(FPMul(op1, op2))`, which inverts the sign of a NaN too.
pub(crate) extern "C" fn fp_neg_mul(op1: u32, op2: u32, _: u32, fpscr: u32) -> u64 {
    with_fpscr(fpscr, |fpscr| fp_mul_base(op1, op2, fpscr) ^ SIGN)
}

/// VDIV: `FPDiv(op1, op2)` [DDI0553 rB.z §E2.1.149 p.1985-1986].
pub(crate) extern "C" fn fp_div(op1: u32, op2: u32, _: u32, fpscr: u32) -> u64 {
    with_fpscr(fpscr, |fpscr| {
        let (a, b) = match unpack_both(op1, op2, fpscr) {
            Ok(numbers) => numbers,
            Err(nan) => return nan,
        };
        let sign = a.sign() != b.sign();
        match (a, b) {
            (Number::Nonzero(a), Number::Nonzero(b)) => {
                fp_round(quotient(a, b), fpscr.rounding(), fpscr)
            }
            (Number::Infinity { .. }, Number::Infinity { .. })
            | (Number::Zero { .. }, Number::Zero { .. }) => invalid(fpscr),
            (Number::Infinity { .. }, _) => fp_infinity(sign),
            (_, Number::Zero { .. }) => {
                fpscr.raise(DZC);
                fp_infinity(sign)
            }
            _ => fp_zero(sign),
        }
    })
}

/// `a / b` of two operands, whose significands lie below 2^24: 64 places more of `a` give 40 bits or more.
fn quotient(a: Finite, b: Finite) -> Real {
    let (dividend, divisor) = (u128::from(a.sig.get()) << 64, u128::from(b.sig.get()));
    // The dividend is the larger one, so the quotient is 1 or more.
    let above_one = (dividend - divisor) / divisor;
    Real {
        sign: a.sign != b.sign,
        sig: NonZeroU128::MIN.saturating_add(above_one),
        exp: a.exp - b.exp - 64,
        sticky: !dividend.is_multiple_of(divisor),
    }
}

/// VSQRT: `FPSqrt(op)` [DDI0553 rB.z §E2.1.174 p.1996].
pub(crate) extern "C" fn fp_sqrt(op: u32, _: u32, _: u32, fpscr: u32) -> u64 {
    with_fpscr(fpscr, |fpscr| match fp_unpack(op, fpscr) {
        Unpacked::SNaN => fp_process_nan(true, op, fpscr),
        Unpacked::QNaN => fp_process_nan(false, op, fpscr),
        Unpacked::Number(Number::Zero { sign }) => fp_zero(sign),
        Unpacked::Number(number) if number.sign() => invalid(fpscr),
        Unpacked::Number(Number::Infinity { sign }) => fp_infinity(sign),
        Unpacked::Number(Number::Nonzero(value)) => {
            fp_round(square_root(value), fpscr.rounding(), fpscr)
        }
    })
}

/// The root of a positive value: of its significand moved up by 80 places, or 81 where its exponent is odd, which gives
/// 40 bits or more.
fn square_root(value: Finite) -> Real {
    let odd = value.exp & 1;
    let scale = power_of_two(80 + odd.unsigned_abs());
    let radicand = NonZeroU128::from(value.sig).saturating_mul(scale);
    let root = radicand.isqrt();
    Real {
        sign: false,
        sig: root,
        exp: (value.exp - odd) / 2 - 40,
        sticky: root.saturating_mul(root) != radicand,
    }
}

// ---- multiply-accumulate ----

/// `FPMulAdd(addend, op1, op2, fpscr)`: `addend + op1 * op2`, rounded once [DDI0553 rB.z §E2.1.162 p.1990-1991].
fn fp_mul_add_base(operands: [u32; 3], fpscr: &mut Fpscr) -> u32 {
    let types = operands.map(|op| fp_unpack(op, fpscr));
    let [addend, op1, op2] = match fp_process_nans3(types, operands, fpscr) {
        Ok(numbers) => numbers,
        // A quiet NaN as the addend doesn't hide the invalid product of an infinity and a zero.
        Err(_) if types[0] == Unpacked::QNaN && infinity_by_zero(types[1], types[2]) => {
            return invalid(fpscr);
        }
        Err(nan) => return nan,
    };
    let sign_p = op1.sign() != op2.sign();
    let (inf_a, inf_p) = (addend.is_infinity(), op1.is_infinity() || op2.is_infinity());
    if infinity_by_zero(types[1], types[2]) || (inf_a && inf_p && addend.sign() != sign_p) {
        return invalid(fpscr);
    }
    if inf_a || inf_p {
        return fp_infinity(if inf_a { addend.sign() } else { sign_p });
    }
    let product = op1.term().zip(op2.term()).map(|(a, b)| product(a, b));
    if addend.is_zero() && product.is_none() && addend.sign() == sign_p {
        return fp_zero(sign_p);
    }
    rounded_sum(addend.term(), product, fpscr)
}

/// Whether the operands are an infinity and a zero.
const fn infinity_by_zero(op1: Unpacked, op2: Unpacked) -> bool {
    let (Unpacked::Number(op1), Unpacked::Number(op2)) = (op1, op2) else {
        return false;
    };
    (op1.is_infinity() && op2.is_zero()) || (op1.is_zero() && op2.is_infinity())
}

/// VFMA, VFMS, VFNMA, and VFNMS: `FPMulAdd(addend, op1, op2)`, with `op1` negated if `NEG_OP1` and the addend if
/// `NEG_ADDEND`, NaNs too [DDI0553 rB.z §C2.4.348 p.1126, §C2.4.353 p.1136].
pub(crate) extern "C" fn fp_mul_add<const NEG_OP1: bool, const NEG_ADDEND: bool>(
    addend: u32,
    op1: u32,
    op2: u32,
    fpscr: u32,
) -> u64 {
    let operands = [
        negated_if(NEG_ADDEND, addend),
        negated_if(NEG_OP1, op1),
        op2,
    ];
    with_fpscr(fpscr, |fpscr| fp_mul_add_base(operands, fpscr))
}

/// VMLA, VMLS, VNMLA, and VNMLS: `FPAdd(addend, FPMul(op1, op2))`, rounded twice, with the product negated if
/// `NEG_PRODUCT` and the addend if `NEG_ADDEND`, NaNs too [DDI0553 rB.z §C2.4.379 p.1203, §C2.4.419 p.1278].
pub(crate) extern "C" fn fp_mul_then_add<const NEG_PRODUCT: bool, const NEG_ADDEND: bool>(
    addend: u32,
    op1: u32,
    op2: u32,
    fpscr: u32,
) -> u64 {
    with_fpscr(fpscr, |fpscr| {
        let product = negated_if(NEG_PRODUCT, fp_mul_base(op1, op2, fpscr));
        fp_add_base(negated_if(NEG_ADDEND, addend), product, false, fpscr)
    })
}

// ---- compare, maximum, minimum ----

/// A key in the order of the value of `number`, unpacked from `op`: its magnitude's bits, which are in order, with its
/// sign, and 0 for each zero, a flushed subnormal among them.
fn ordered(number: Number, op: u32) -> i64 {
    let magnitude = i64::from(op & !SIGN);
    // #[gamma::skip(expr.increment, reason = "one more in each key keeps their order")]
    // #[gamma::skip(expr.decrement, reason = "one less in each key keeps their order")]
    match number {
        Number::Zero { .. } => 0,
        _ if number.sign() => -magnitude,
        _ => magnitude,
    }
}

/// VCMP, and VCMPE with `quiet_nan_exc` 1: `FPCompare(op1, op2, quiet_nan_exc)` into FPSCR's N, Z, C, and V, 0011
/// unordered, 0110 equal, 1000 less, and 0010 greater [DDI0553 rB.z §E2.1.145 p.1984].
pub(crate) extern "C" fn fp_compare(op1: u32, op2: u32, quiet_nan_exc: u32, fpscr: u32) -> u64 {
    with_fpscr(fpscr, |fpscr| {
        let types = (fp_unpack(op1, fpscr), fp_unpack(op2, fpscr));
        let nzcv = if let (Unpacked::Number(a), Unpacked::Number(b)) = types {
            match ordered(a, op1).cmp(&ordered(b, op2)) {
                Ordering::Equal => 0b0110,
                Ordering::Less => 0b1000,
                Ordering::Greater => 0b0010,
            }
        } else {
            let signaling = types.0 == Unpacked::SNaN || types.1 == Unpacked::SNaN;
            if signaling || quiet_nan_exc != 0 {
                fpscr.raise(IOC);
            }
            0b0011
        };
        fpscr.0 = fpscr.0 & 0x0FFF_FFFF | nzcv << 28;
        0
    })
}

/// `FPMaxNum(op1, op2, fpscr)`, or `FPMinNum` if `min`: a single quiet NaN stands for the infinity that loses
/// [DDI0553 rB.z §E2.1.158 p.1988, §E2.1.160 p.1989].
fn fp_max_min_num(op1: u32, op2: u32, min: bool, fpscr: &mut Fpscr) -> u32 {
    let quiet = [op1, op2].map(|op| fp_unpack(op, fpscr) == Unpacked::QNaN);
    let loser = fp_infinity(!min);
    match quiet {
        [true, false] => fp_max_min(loser, op2, min, fpscr),
        [false, true] => fp_max_min(op1, loser, min, fpscr),
        _ => fp_max_min(op1, op2, min, fpscr),
    }
}

/// `FPMax(op1, op2, fpscr)`, or `FPMin` if `min`; of two zeros the more positive one, or the more negative one
/// [DDI0553 rB.z §E2.1.156 p.1988, §E2.1.159 p.1989].
fn fp_max_min(op1: u32, op2: u32, min: bool, fpscr: &mut Fpscr) -> u32 {
    let (a, b) = match unpack_both(op1, op2, fpscr) {
        Ok(numbers) => numbers,
        Err(nan) => return nan,
    };
    let (key1, key2) = (ordered(a, op1), ordered(b, op2));
    // #[gamma::skip(relational.lt_to_le, reason = "equal keys are of one value, or of two zeros, whose sign goes by both")]
    // #[gamma::skip(relational.gt_to_ge, reason = "equal keys are of one value, or of two zeros, whose sign goes by both")]
    let first = if min { key1 < key2 } else { key1 > key2 };
    let (number, op) = if first { (a, op1) } else { (b, op2) };
    if number.is_zero() {
        let signs = (a.sign(), b.sign());
        fp_zero(if min {
            signs.0 || signs.1
        } else {
            signs.0 && signs.1
        })
    } else {
        // The value is an operand, which FPRound gives back.
        op
    }
}

/// VMAXNM: `FPMaxNum(op1, op2)`.
pub(crate) extern "C" fn fp_max_num(op1: u32, op2: u32, _: u32, fpscr: u32) -> u64 {
    with_fpscr(fpscr, |fpscr| fp_max_min_num(op1, op2, false, fpscr))
}

/// VMINNM: `FPMinNum(op1, op2)`.
pub(crate) extern "C" fn fp_min_num(op1: u32, op2: u32, _: u32, fpscr: u32) -> u64 {
    with_fpscr(fpscr, |fpscr| fp_max_min_num(op1, op2, true, fpscr))
}

// ---- integers and fixed point ----

/// `RoundDown(value * 2^fbits)` and the [`Error`] above it. A magnitude of 2^100 or more stands for every larger one,
/// which no result holds.
fn round_down(value: Finite, fbits: u32) -> (i128, Error) {
    let (sig, exp) = (u128::from(value.sig.get()), value.exp + fbits.cast_signed());
    // #[gamma::skip(relational.ge_to_gt, reason = "a shift by 0 gives the same by either way")]
    // #[gamma::skip(literal.int_increment, reason = "a shift by 0 gives the same by either way")]
    let (magnitude, error) = if exp >= 0 {
        // #[gamma::skip(literal.int_decrement, reason = "a cap past every result, and within 128 bits")]
        // #[gamma::skip(literal.int_increment, reason = "a cap past every result, and within 128 bits")]
        (sig << exp.min(100), Error::NONE)
    } else {
        shift_right(sig, exp.unsigned_abs(), false)
    };
    let magnitude = magnitude.cast_signed();
    match (value.sign, error.inexact()) {
        (false, _) => (magnitude, error),
        (true, false) => (-magnitude, error),
        // -(m + e) is -(m + 1) + (1 - e): 1 - e is above 0.5 where e is below it, which is `rest` alone, and 0.5 where e
        // is.
        (true, true) => (
            -magnitude - 1,
            Error {
                half: !(error.half && error.rest),
                rest: error.rest,
            },
        ),
    }
}

/// The integers of `M` bits, 16 or 32, that a conversion has as its operand or its result.
#[derive(Clone, Copy, Debug)]
struct Integers {
    m: u32,
    min: i128,
    max: i128,
}

impl Integers {
    const fn new(m: u32, unsigned: bool) -> Self {
        // The bits of a magnitude: all, or all but the sign.
        let bits = m - !unsigned as u32;
        let count = 1 << bits;
        Self {
            m,
            min: if unsigned { 0 } else { -count },
            max: count - 1,
        }
    }
}

/// `FPToFixed(op, M, fbits, unsigned, fpscr)` and `FPToFixedDirected`: the value times `2^fbits`, rounded and
/// saturated (`SatQ`), extended to 32 bits by its sign [DDI0553 rB.z §E2.1.176 p.1997-1998, §E2.1.177 p.1998-1999].
fn fp_to_fixed_base(
    op: u32,
    fbits: u32,
    to: Integers,
    rounding: IntRounding,
    fpscr: &mut Fpscr,
) -> u32 {
    let (int_result, error) = match fp_unpack(op, fpscr) {
        Unpacked::QNaN | Unpacked::SNaN => {
            fpscr.raise(IOC);
            (0, Error::NONE)
        }
        Unpacked::Number(Number::Zero { .. }) => (0, Error::NONE),
        // Past every result.
        // #[gamma::skip(literal.int_increment, reason = "any value past the results saturates")]
        Unpacked::Number(Number::Infinity { sign: true }) => (to.min - 1, Error::NONE),
        // #[gamma::skip(literal.int_increment, reason = "any value past the results saturates")]
        Unpacked::Number(Number::Infinity { sign: false }) => (to.max + 1, Error::NONE),
        Unpacked::Number(Number::Nonzero(value)) => round_down(value, fbits),
    };
    let int_result = int_result + i128::from(rounding.round_up(int_result, error));
    let result = int_result.clamp(to.min, to.max);
    if result != int_result {
        fpscr.raise(IOC);
    } else if error.inexact() {
        fpscr.raise(IXC);
    }
    low_word(result.cast_unsigned())
}

/// VCVTR: `FPToFixed(op, 32, 0, UNSIGNED)`, rounded by FPSCR.RMode.
pub(crate) extern "C" fn fp_to_int<const UNSIGNED: bool>(
    op: u32,
    _: u32,
    _: u32,
    fpscr: u32,
) -> u64 {
    with_fpscr(fpscr, |fpscr| {
        let rounding = IntRounding::By(fpscr.rounding());
        fp_to_fixed_base(op, 0, Integers::new(32, UNSIGNED), rounding, fpscr)
    })
}

/// VCVT to an integer and to fixed point, VCVTA, VCVTN, VCVTP, and VCVTM: `FPToFixed(op, M, fbits, UNSIGNED)`, rounded
/// as the number `rounding` says ([`TOWARDS_ZERO`]).
pub(crate) extern "C" fn fp_to_fixed_directed<const M: u32, const UNSIGNED: bool>(
    op: u32,
    fbits: u32,
    rounding: u32,
    fpscr: u32,
) -> u64 {
    let rounding = IntRounding::directed(rounding);
    with_fpscr(fpscr, |fpscr| {
        fp_to_fixed_base(op, fbits, Integers::new(M, UNSIGNED), rounding, fpscr)
    })
}

/// `FixedToFP(op<M-1:0>, 32, fbits, unsigned, fpscr)` in the mode `rounding` [DDI0553 rB.z §E2.1.140 p.1982].
fn fixed_to_fp_base(
    op: u32,
    fbits: u32,
    from: Integers,
    rounding: Rounding,
    fpscr: &mut Fpscr,
) -> u32 {
    let modulus = 1 << from.m;
    let bits = i128::from(op) & (modulus - 1);
    let operand = if bits > from.max {
        bits - modulus
    } else {
        bits
    };
    // #[gamma::skip(call.replace_with_default, reason = "+0 is 0")]
    // #[gamma::skip(call_result.default, reason = "+0 is 0")]
    let zero = fp_zero(false);
    // #[gamma::skip(fallback.map_or_to_default, reason = "+0 is 0")]
    NonZeroU128::new(operand.unsigned_abs()).map_or(zero, |sig| {
        let value = Real {
            // #[gamma::skip(relational.lt_to_le, reason = "the operand isn't 0 here")]
            // #[gamma::skip(literal.int_increment, reason = "the operand isn't 0 here")]
            sign: operand < 0,
            sig,
            exp: -fbits.cast_signed(),
            sticky: false,
        };
        fp_round(value, rounding, fpscr)
    })
}

/// VCVT from an integer: `FixedToFP(op, 32, 0, UNSIGNED)`, rounded by FPSCR.RMode.
pub(crate) extern "C" fn int_to_fp<const UNSIGNED: bool>(
    op: u32,
    _: u32,
    _: u32,
    fpscr: u32,
) -> u64 {
    with_fpscr(fpscr, |fpscr| {
        let from = Integers::new(32, UNSIGNED);
        fixed_to_fp_base(op, 0, from, fpscr.rounding(), fpscr)
    })
}

/// VCVT from fixed point: `FixedToFP(op<M-1:0>, 32, fbits, UNSIGNED)`, rounded to nearest whatever FPSCR.RMode says.
pub(crate) extern "C" fn fixed_to_fp<const M: u32, const UNSIGNED: bool>(
    op: u32,
    fbits: u32,
    _: u32,
    fpscr: u32,
) -> u64 {
    with_fpscr(fpscr, |fpscr| {
        let from = Integers::new(M, UNSIGNED);
        fixed_to_fp_base(op, fbits, from, Rounding::TieEven, fpscr)
    })
}

/// `FPRoundInt(op, fpscr, rounding, exact)`: the integral value, with IXC where it differs if `exact`
/// [DDI0553 rB.z §E2.1.171 p.1994-1995].
fn fp_round_int_base(op: u32, rounding: IntRounding, exact: bool, fpscr: &mut Fpscr) -> u32 {
    let value = match fp_unpack(op, fpscr) {
        Unpacked::SNaN => return fp_process_nan(true, op, fpscr),
        Unpacked::QNaN => return fp_process_nan(false, op, fpscr),
        Unpacked::Number(Number::Zero { sign }) => return fp_zero(sign),
        // An infinity, and a value with no bit below 1, stay.
        Unpacked::Number(Number::Infinity { .. } | Number::Nonzero(Finite { exp: 0.., .. })) => {
            return op;
        }
        Unpacked::Number(Number::Nonzero(value)) => value,
    };
    let (int_result, error) = round_down(value, 0);
    let int_result = int_result + i128::from(rounding.round_up(int_result, error));
    if exact && error.inexact() {
        fpscr.raise(IXC);
    }
    NonZeroU128::new(int_result.unsigned_abs()).map_or(fp_zero(value.sign), |sig| {
        let integral = Real {
            sign: value.sign,
            sig,
            exp: 0,
            // #[gamma::skip(literal.bool_flip, reason = "the integral value of one with a fraction is below 2^24, so no bit is shifted out, where alone the rounding reads it")]
            sticky: false,
        };
        // Exact in every mode.
        fp_round(integral, Rounding::Zero, fpscr)
    })
}

/// VRINTR, and VRINTX with `exact` 1: `FPRoundInt(op, exact)`, rounded by FPSCR.RMode.
pub(crate) extern "C" fn fp_round_int(op: u32, exact: u32, _: u32, fpscr: u32) -> u64 {
    with_fpscr(fpscr, |fpscr| {
        let rounding = IntRounding::By(fpscr.rounding());
        fp_round_int_base(op, rounding, exact != 0, fpscr)
    })
}

/// VRINTA, VRINTN, VRINTP, VRINTM, and VRINTZ: `FPRoundInt(op)`, rounded as the number `rounding` says
/// ([`TOWARDS_ZERO`]).
pub(crate) extern "C" fn fp_round_int_directed(op: u32, rounding: u32, _: u32, fpscr: u32) -> u64 {
    let rounding = IntRounding::directed(rounding);
    with_fpscr(fpscr, |fpscr| fp_round_int_base(op, rounding, false, fpscr))
}

// ---- half precision ----

/// The lowest bit of the half of a register that VCVTB, `top` 0, or VCVTT, 1, means.
const fn low_bit(top: u32) -> u32 {
    16 * top
}

/// VCVTB and VCVTT from half precision: `FPHalfToSingle(op<lowbit+15:lowbit>)`, exact, a NaN quiet with its payload
/// [DDI0553 rB.z §E2.1.154 p.1987].
pub(crate) extern "C" fn fp_half_to_single(op: u32, top: u32, _: u32, fpscr: u32) -> u64 {
    let half = op >> low_bit(top) & 0xFFFF;
    with_fpscr(fpscr, |fpscr| {
        // sign : '11111111 1' : half<8:0> : Zeros(13); its quiet bit is the half's, set by FPProcessNaN.
        let nan = half >> 15 << 31 | 0x7F80_0000 | (half & 0x1FF) << 13;
        match fp_unpack_half(half, fpscr.has(AHP)) {
            Unpacked::SNaN => fp_process_nan(true, nan, fpscr),
            Unpacked::QNaN => fp_process_nan(false, nan, fpscr),
            Unpacked::Number(Number::Infinity { sign }) => fp_infinity(sign),
            Unpacked::Number(Number::Zero { sign }) => fp_zero(sign),
            Unpacked::Number(Number::Nonzero(value)) => {
                fp_round(value.into(), Rounding::Zero, fpscr)
            }
        }
    })
}

/// VCVTB and VCVTT to half precision: `old` with `FPSingleToHalf(op)` as the half that `top` says.
pub(crate) extern "C" fn fp_single_to_half(old: u32, op: u32, top: u32, fpscr: u32) -> u64 {
    let low = low_bit(top);
    with_fpscr(fpscr, |fpscr| {
        let half = if fpscr.has(AHP) {
            to_alternative_half(op, fpscr)
        } else {
            to_half(op, fpscr)
        };
        old & !(0xFFFF << low) | half << low
    })
}

/// `FPSingleToHalf(op)` with AHP 0 [DDI0553 rB.z §E2.1.173 p.1996].
fn to_half(op: u32, fpscr: &mut Fpscr) -> u32 {
    let sign = u32::from(sign_of(op)) << 15;
    match fp_unpack(op, fpscr) {
        unpacked @ (Unpacked::SNaN | Unpacked::QNaN) => {
            let nan = fp_process_nan(unpacked == Unpacked::SNaN, op, fpscr);
            // sign : '11111 1' : nan<21:13>, of the default NaN too.
            nan >> 31 << 15 | 0x7E00 | nan >> 13 & 0x1FF
        }
        Unpacked::Number(Number::Infinity { sign }) => Half::infinity(sign),
        Unpacked::Number(Number::Zero { .. }) => sign,
        Unpacked::Number(Number::Nonzero(value)) => {
            fp_round_base::<Half>(value.into(), fpscr.rounding(), fpscr)
        }
    }
}

/// `FPSingleToHalf(op)` with AHP 1: a NaN is a zero, and an infinity the largest magnitude, with IOC [DDI0553 rB.z
/// §E2.1.173 p.1996].
fn to_alternative_half(op: u32, fpscr: &mut Fpscr) -> u32 {
    let sign = u32::from(sign_of(op)) << 15;
    match fp_unpack(op, fpscr) {
        Unpacked::SNaN | Unpacked::QNaN => {
            fpscr.raise(IOC);
            sign
        }
        Unpacked::Number(Number::Infinity { .. }) => {
            fpscr.raise(IOC);
            sign | 0x7FFF
        }
        Unpacked::Number(Number::Zero { .. }) => sign,
        Unpacked::Number(Number::Nonzero(value)) => {
            fp_round_base::<AlternativeHalf>(value.into(), fpscr.rounding(), fpscr)
        }
    }
}

#[cfg(test)]
mod tests;
