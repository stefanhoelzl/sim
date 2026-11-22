//! Single-precision floating point in integer arithmetic.
//!
//! Transcribed from the Armv8-M pseudocode with its names
//! kept (`FPUnpack`, `FPRound`, `FPProcessNaNs`, `FPAdd`, ...) [DDI0553 rB.z §E2.1.140-179 p.1982-1999]
//! (crates/sim-isa-thumb/README.md "Floating point"). No host floating point is used: the pseudocode's real
//! arithmetic is exact here, as a significand times a power of two plus a sticky bit for an inexact quotient.
//!
//! Every operation reads `FPSCR` (`AHP`, `DN`, `FZ`, `RMode`) and returns the new `FPSCR`: the old value with
//! the cumulative flags it raised OR'ed in (and NZCV replaced for a compare). The Cortex-M33 has no FP
//! exception traps [100230 r1p0-08 §6.2.4 p.51], so `FPProcessException` only sets flags.

/// `FPSCR.IOC`, `DZC`, `OFC`, `UFC`, `IXC`, `IDC` [DDI0553 rB.z §D1.2.101 p.1639-1640].
const IOC: u32 = 1 << 0;
const DZC: u32 = 1 << 1;
const OFC: u32 = 1 << 2;
const UFC: u32 = 1 << 3;
const IXC: u32 = 1 << 4;
const IDC: u32 = 1 << 7;
/// `FPSCR.FZ`, `DN` [DDI0553 rB.z §D1.2.101 p.1639].
const FZ: u32 = 1 << 24;
const DN: u32 = 1 << 25;
/// `FPSCR.AHP`, the alternative half-precision format [DDI0553 rB.z §D1.2.101 p.1639].
const AHP: u32 = 1 << 26;

/// The FPSCR bits an implementation without MVE and without FP exception traps holds: N, Z, C, V, AHP, DN, FZ,
/// `RMode`, IDC, IXC, UFC, OFC, DZC, IOC [DDI0553 rB.z §D1.2.101 p.1639-1640] [100230 r1p0-08 §6.2.4 p.51].
pub(crate) const FPSCR_BITS: u32 = 0xF7C0_009F;

/// `F`, `E` and the minimum exponent of single precision.
const F: i32 = 23;
const MIN_EXP: i32 = -126;
/// The exponent of the least significant bit of a single-precision denormal.
const DENORM_EXP: i32 = MIN_EXP - F;

/// The format `FPRoundBase` rounds to: `E` exponent bits and `F` fraction bits
/// [DDI0553 rB.z §E2.1.169 p.1993].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Single,
    /// IEEE half precision (`E` = 5, `F` = 10), or with `ahp` the alternative format, which has no infinity or
    /// NaN: the exponent field of all ones holds normal numbers [DDI0553 rB.z §D1.2.101 p.1639].
    Half {
        ahp: bool,
    },
}

impl Format {
    /// `F`.
    const fn frac_bits(self) -> i32 {
        match self {
            Self::Single => F,
            Self::Half { .. } => 10,
        }
    }

    /// `minimum_exp = 2 - 2^(E-1)`.
    const fn min_exp(self) -> i32 {
        match self {
            Self::Single => MIN_EXP,
            Self::Half { .. } => -14,
        }
    }

    /// The exponent field of an infinity or NaN, `2^E - 1`.
    const fn exp_ones(self) -> u32 {
        match self {
            Self::Single => 0xFF,
            Self::Half { .. } => 0x1F,
        }
    }

    /// The biased exponent from which a result overflows: the IEEE formats reserve `exp_ones`, the alternative
    /// half precision format does not.
    const fn overflow_exp(self) -> i32 {
        match self {
            Self::Half { ahp: true } => 0x20,
            _ => self.exp_ones().cast_signed(),
        }
    }

    /// The position of the sign bit.
    const fn sign_shift(self) -> u32 {
        match self {
            Self::Single => 31,
            Self::Half { .. } => 15,
        }
    }

    /// `FPInfinity(sign, N)` (an IEEE format).
    const fn infinity(self, sign: bool) -> u32 {
        (sign as u32) << self.sign_shift() | self.exp_ones() << self.frac_bits()
    }
}

/// `FPRounding` [DDI0553 rB.z §E2.1.169 p.1994].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rounding {
    /// To nearest, ties to even (`RN`).
    TieEven,
    /// Toward plus infinity (`RP`).
    PosInf,
    /// Toward minus infinity (`RM`).
    NegInf,
    /// Toward zero (`RZ`).
    Zero,
    /// To nearest, ties away from zero (`VRINTA`, `VCVTA`; never an `FPSCR` mode).
    TieAway,
}

impl Rounding {
    /// Whether the integer `int_result` (the value rounded down, `error` = value - `int_result`) is incremented
    /// [DDI0553 rB.z §E2.1.171 p.1994] [DDI0553 rB.z §E2.1.176 p.1997].
    const fn rounds_up(self, int_result: i128, error: Error) -> bool {
        match self {
            Self::TieEven => error.round_nearest_up(int_result & 1 == 1),
            Self::PosInf => error.inexact(),
            Self::NegInf => false,
            Self::Zero => error.inexact() && int_result < 0,
            Self::TieAway => error.half && (error.rest || int_result >= 0),
        }
    }

    /// `FPRoundingMode(fpscr)`: `FPSCR.RMode` [DDI0553 rB.z §E2.1.170 p.1994].
    const fn of(fpscr: u32) -> Self {
        match fpscr >> 22 & 3 {
            0 => Self::TieEven,
            1 => Self::PosInf,
            2 => Self::NegInf,
            _ => Self::Zero,
        }
    }
}

/// An operand after `FPUnpack`: its type, and for a number its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unpacked {
    Num(Num),
    QNaN,
    SNaN,
}

/// A non-NaN operand: for `Nonzero` the exact value `(-1)^sign * sig * 2^exp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Num {
    Zero { sign: bool },
    Nonzero { sign: bool, sig: u32, exp: i32 },
    Infinity { sign: bool },
}

impl Num {
    /// The sign of the number.
    const fn sign(self) -> bool {
        match self {
            Self::Zero { sign } | Self::Nonzero { sign, .. } | Self::Infinity { sign } => sign,
        }
    }

    /// The number as a term of a sum: `None` for a zero (an infinity is dealt with before any sum).
    fn term(self) -> Option<Term> {
        match self {
            Self::Nonzero { sign, sig, exp } => Some((sign, u64::from(sig), exp)),
            Self::Zero { .. } | Self::Infinity { .. } => None,
        }
    }

    /// The number with its sign inverted (`FPSub` negates the second operand after NaN processing).
    const fn negated(self) -> Self {
        match self {
            Self::Zero { sign } => Self::Zero { sign: !sign },
            Self::Nonzero { sign, sig, exp } => Self::Nonzero {
                sign: !sign,
                sig,
                exp,
            },
            Self::Infinity { sign } => Self::Infinity { sign: !sign },
        }
    }
}

/// The FPSCR an operation reads and the cumulative flags it raises.
struct Fpscr {
    value: u32,
}

impl Fpscr {
    const fn flag(&self, bit: u32) -> bool {
        self.value & bit != 0
    }

    /// `FPProcessException(exception, fpscr)`: sets the cumulative flag (no traps on the M33)
    /// [DDI0553 rB.z §E2.1.164 p.1991].
    const fn raise(&mut self, bit: u32) {
        self.value |= bit;
    }
}

/// The value of an operation's result and the new FPSCR, packed as the helpers return them:
/// `result | fpscr << 32` (crates/sim-isa-thumb/README.md "Floating point").
fn pack(result: u32, fpscr: u32) -> u64 {
    u64::from(result) | u64::from(fpscr) << 32
}

/// The low word of argument `i` of a soft-float helper call.
fn arg_word(args: &[u64], i: usize) -> u32 {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: helper-arity (the front-end calls a soft-float helper with its operands \
                  and FPSCR)"
    )]
    let arg = args.get(i).expect("an argument the helper's layout lists");
    let [b0, b1, b2, b3, ..] = arg.to_le_bytes();
    u32::from_le_bytes([b0, b1, b2, b3])
}

const fn sign_of(x: u32) -> bool {
    x >> 31 == 1
}

/// `FPZero(sign)`, `FPInfinity(sign)`, `FPDefaultNaN()` [DDI0553 rB.z §E2.1.180 p.1999]
/// [DDI0553 rB.z §E2.1.155 p.1987] [DDI0553 rB.z §E2.1.148 p.1985].
const fn fp_zero(sign: bool) -> u32 {
    (sign as u32) << 31
}

const fn fp_infinity(sign: bool) -> u32 {
    Format::Single.infinity(sign)
}

const DEFAULT_NAN: u32 = 0x7FC0_0000;

/// The sign bit: `FPNeg` flips it, also of a NaN.
const SIGN: u32 = 1 << 31;

/// `FPUnpack(fpval, fpscr)` for single precision: a denormal is flushed to zero with `FZ` (IDC)
/// [DDI0553 rB.z §E2.1.179 p.1999].
fn fp_unpack(x: u32, fpscr: &mut Fpscr) -> Unpacked {
    let sign = sign_of(x);
    let exp = x >> 23 & 0xFF;
    let frac = x & 0x7F_FFFF;
    match exp {
        0 if frac == 0 || fpscr.flag(FZ) => {
            if frac != 0 {
                fpscr.raise(IDC);
            }
            Unpacked::Num(Num::Zero { sign })
        }
        0 => Unpacked::Num(Num::Nonzero {
            sign,
            sig: frac,
            exp: DENORM_EXP,
        }),
        0xFF if frac == 0 => Unpacked::Num(Num::Infinity { sign }),
        0xFF if frac & 0x40_0000 != 0 => Unpacked::QNaN,
        0xFF => Unpacked::SNaN,
        #[expect(clippy::cast_possible_wrap, reason = "an 8-bit exponent")]
        _ => Unpacked::Num(Num::Nonzero {
            sign,
            sig: frac | 1 << 23,
            exp: exp as i32 - 127 - F,
        }),
    }
}

/// `FPProcessNaN(type, op, fpscr)`: a signaling NaN is quietened (IOC), `DN` gives the default NaN
/// [DDI0553 rB.z §E2.1.165 p.1991].
fn fp_process_nan(snan: bool, op: u32, fpscr: &mut Fpscr) -> u32 {
    let mut result = op;
    if snan {
        result |= 0x40_0000;
        fpscr.raise(IOC);
    }
    if fpscr.flag(DN) { DEFAULT_NAN } else { result }
}

/// `FPProcessNaNs(type1, type2, op1, op2, fpscr)`: a signaling NaN before a quiet one, the first operand
/// before the second [DDI0553 rB.z §E2.1.166 p.1992]. `Ok`: both operands are numbers; `Err`: the NaN result.
fn fp_process_nans(
    (type1, op1): (Unpacked, u32),
    (type2, op2): (Unpacked, u32),
    fpscr: &mut Fpscr,
) -> Result<(Num, Num), u32> {
    match (type1, type2) {
        (Unpacked::Num(a), Unpacked::Num(b)) => Ok((a, b)),
        (Unpacked::SNaN, _) => Err(fp_process_nan(true, op1, fpscr)),
        (_, Unpacked::SNaN) => Err(fp_process_nan(true, op2, fpscr)),
        (Unpacked::QNaN, _) => Err(fp_process_nan(false, op1, fpscr)),
        (_, Unpacked::QNaN) => Err(fp_process_nan(false, op2, fpscr)),
    }
}

/// The two operands of a binary operation unpacked, or the result of NaN processing.
fn unpack_both(op1: u32, op2: u32, fpscr: &mut Fpscr) -> Result<(Num, Num), u32> {
    let a = fp_unpack(op1, fpscr);
    let b = fp_unpack(op2, fpscr);
    fp_process_nans((a, op1), (b, op2), fpscr)
}

/// How the bits below the rounding point of an exact value compare with half a unit in the last place.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Error {
    /// The bit just below the rounding point.
    half: bool,
    /// Any bit below that one (or the sticky bit).
    rest: bool,
}

impl Error {
    const fn inexact(self) -> bool {
        self.half || self.rest
    }

    /// `error > 0.5 || (error == 0.5 && odd)`: round to nearest, ties to even.
    const fn round_nearest_up(self, odd: bool) -> bool {
        self.half && (self.rest || odd)
    }
}

/// `sig >> shift` with the [`Error`] of the bits shifted out (`sticky`: a nonzero remainder below `sig`).
fn shift_right(sig: u128, shift: u32, sticky: bool) -> (u128, Error) {
    match shift {
        0 => (
            sig,
            Error {
                half: false,
                rest: sticky,
            },
        ),
        1..=127 => {
            let below = sig & ((1 << shift) - 1);
            let half_bit = 1 << (shift - 1);
            (
                sig >> shift,
                Error {
                    half: below & half_bit != 0,
                    rest: below & (half_bit - 1) != 0 || sticky,
                },
            )
        }
        128 => (
            0,
            Error {
                half: sig >> 127 != 0,
                rest: sig & (u128::MAX >> 1) != 0 || sticky,
            },
        ),
        _ => (
            0,
            Error {
                half: false,
                rest: sig != 0 || sticky,
            },
        ),
    }
}

/// `FPRound(op, fpscr, rounding)` for single precision: `op = (-1)^sign * (sig + s) * 2^exp` with `s` in
/// `(0, 1)` if `sticky`, else 0; `sig != 0`, and with `sticky` `sig` has at least 32 significant bits so that the
/// remainder lies below the rounding point. Flush to zero and the underflow flag use the exponent before rounding
/// (tininess before rounding) [DDI0553 rB.z §E2.1.168 p.1993].
fn fp_round(sign: bool, parts: (u128, i32, bool), fpscr: &mut Fpscr, rounding: Rounding) -> u32 {
    fp_round_base(Format::Single, sign, parts, fpscr, rounding)
}

/// `FPRoundBase(op, N, fpscr)` [DDI0553 rB.z §E2.1.169 p.1993]: [`fp_round`] to `format`. `FZ` flushes only the
/// single-precision format (`FZ16` does not exist on the M33 and `FPRoundCV` clears it).
fn fp_round_base(
    format: Format,
    sign: bool,
    (sig, exp, sticky): (u128, i32, bool),
    fpscr: &mut Fpscr,
    rounding: Rounding,
) -> u32 {
    // invariant-not-enforced: fp-round-operand
    debug_assert!(sig != 0 && (!sticky || sig >> 31 != 0));
    #[expect(clippy::cast_possible_wrap, reason = "a bit index below 128")]
    let exponent = sig.ilog2() as i32 + exp;
    let min_exp = format.min_exp();
    if format == Format::Single && fpscr.flag(FZ) && exponent < min_exp {
        fpscr.raise(UFC);
        return fp_zero(sign);
    }
    let biased_exp = (exponent - min_exp + 1).max(0);
    // int_mant = RoundDown(mantissa * 2^F): the value in units of the result's last place.
    let shift = exp + format.frac_bits() - exponent.max(min_exp);
    let (int_mant, error) = if shift >= 0 {
        (
            sig << shift.unsigned_abs(),
            Error {
                half: false,
                rest: false,
            },
        )
    } else {
        shift_right(sig, shift.unsigned_abs(), sticky)
    };
    if biased_exp == 0 && error.inexact() {
        fpscr.raise(UFC);
    }
    let int_mant = u32::try_from(int_mant).unwrap_or(u32::MAX);
    fp_round_tail(format, sign, (biased_exp, int_mant, error), fpscr, rounding)
}

/// The second half of `FPRoundBase`: rounding of `int_mant` with its [`Error`], overflow and the inexact flag.
fn fp_round_tail(
    format: Format,
    sign: bool,
    (mut biased_exp, mut int_mant, error): (i32, u32, Error),
    fpscr: &mut Fpscr,
    rounding: Rounding,
) -> u32 {
    let (round_up, overflow_to_inf) = match rounding {
        Rounding::TieEven => (error.round_nearest_up(int_mant & 1 == 1), true),
        Rounding::PosInf => (error.inexact() && !sign, !sign),
        Rounding::NegInf => (error.inexact() && sign, sign),
        Rounding::Zero => (false, false),
        Rounding::TieAway => (error.half, true),
    };
    if round_up {
        int_mant += 1;
        if int_mant == 1 << format.frac_bits() {
            biased_exp = 1;
        }
        if int_mant == 1 << (format.frac_bits() + 1) {
            biased_exp += 1;
            int_mant >>= 1;
        }
    }
    let mut inexact = error.inexact();
    let result = if biased_exp >= format.overflow_exp() {
        let overflow = fp_overflow(format, (sign, overflow_to_inf), fpscr);
        inexact = overflow.1;
        overflow.0
    } else {
        let frac_mask = (1 << format.frac_bits()) - 1;
        u32::from(sign) << format.sign_shift()
            | biased_exp.unsigned_abs() << format.frac_bits()
            | int_mant & frac_mask
    };
    if inexact {
        fpscr.raise(IXC);
    }
    result
}

/// The result of a rounding that overflows, and whether it is inexact: infinity or the largest normal number
/// with OFC, or in the alternative half precision format the saturated value with IOC (and no IXC)
/// [DDI0553 rB.z §E2.1.169 p.1994].
fn fp_overflow(format: Format, (sign, to_inf): (bool, bool), fpscr: &mut Fpscr) -> (u32, bool) {
    if format == (Format::Half { ahp: true }) {
        fpscr.raise(IOC);
        return (u32::from(sign) << format.sign_shift() | 0x7FFF, false);
    }
    fpscr.raise(OFC);
    let infinity = format.infinity(sign);
    (if to_inf { infinity } else { infinity - 1 }, true)
}

/// `FPAdd(op1, op2, fpscr)`, and `FPSub` with `negate` (the second operand's sign inverted after NaN
/// processing) [DDI0553 rB.z §E2.1.142 p.1983] [DDI0553 rB.z §E2.1.175 p.1996].
fn fp_add(op1: u32, op2: u32, negate: bool, fpscr: &mut Fpscr) -> u32 {
    let rounding = Rounding::of(fpscr.value);
    let (a, b) = match unpack_both(op1, op2, fpscr) {
        Ok((a, b)) => (a, if negate { b.negated() } else { b }),
        Err(nan) => return nan,
    };
    match (a, b) {
        (Num::Infinity { sign: s1 }, Num::Infinity { sign: s2 }) if s1 != s2 => {
            fpscr.raise(IOC);
            DEFAULT_NAN
        }
        (Num::Infinity { sign }, _) | (_, Num::Infinity { sign }) => fp_infinity(sign),
        // An exact zero sum takes its sign from the rounding mode unless both zeros have the same sign.
        (Num::Zero { sign: s1 }, Num::Zero { sign: s2 }) => fp_zero(if s1 == s2 {
            s1
        } else {
            rounding == Rounding::NegInf
        }),
        _ => round_sum(a.term(), b.term(), fpscr),
    }
}

/// A nonzero finite term of a sum: `(sign, sig, exp)` for the value `(-1)^sign * sig * 2^exp`.
type Term = (bool, u64, i32);

/// The correctly rounded sum of two finite terms (`None`: a zero). An exact zero sum takes its sign from the
/// rounding mode [DDI0553 rB.z §E2.1.142 p.1983].
fn round_sum(a: Option<Term>, b: Option<Term>, fpscr: &mut Fpscr) -> u32 {
    let rounding = Rounding::of(fpscr.value);
    let (sign, sum) = match (a, b) {
        (Some((sign, sig, exp)), None) | (None, Some((sign, sig, exp))) => {
            (sign, (u128::from(sig), exp, false))
        }
        (Some(a), Some(b)) => exact_sum(a, b),
        (None, None) => (false, (0, 0, false)),
    };
    if sum.0 == 0 {
        fp_zero(rounding == Rounding::NegInf)
    } else {
        fp_round(sign, sum, fpscr, rounding)
    }
}

/// The exact sum of two nonzero finite values as `(sign, (sig, exp, sticky))`. The operand with the larger exponent
/// is shifted left by up to 64 bits; a smaller one further below contributes only a sticky bit.
fn exact_sum(a: Term, b: Term) -> (bool, (u128, i32, bool)) {
    let (big, small) = if b.2 > a.2 { (b, a) } else { (a, b) };
    let diff = (big.2 - small.2).unsigned_abs();
    let up = diff.min(64);
    let big_sig = u128::from(big.1) << up;
    let exp = big.2 - up.cast_signed();
    let (small_sig, err) = shift_right(u128::from(small.1), diff - up, false);
    let sticky = err.inexact();
    if big.0 == small.0 {
        return (big.0, (big_sig + small_sig, exp, sticky));
    }
    // big - (small + s): with a sticky remainder s in (0, 1), (big - small - 1) + (1 - s).
    let borrow = u128::from(sticky);
    match big_sig.checked_sub(small_sig + borrow) {
        Some(d) => (big.0, (d, exp, sticky)),
        None => (small.0, (small_sig - big_sig, exp, false)),
    }
}

/// `FPMul(op1, op2, fpscr)` [DDI0553 rB.z §E2.1.161 p.1989].
fn fp_mul(op1: u32, op2: u32, fpscr: &mut Fpscr) -> u32 {
    let (a, b) = match unpack_both(op1, op2, fpscr) {
        Ok(numbers) => numbers,
        Err(nan) => return nan,
    };
    let sign = sign_of(op1) != sign_of(op2);
    match (a, b) {
        (Num::Infinity { .. }, Num::Zero { .. }) | (Num::Zero { .. }, Num::Infinity { .. }) => {
            fpscr.raise(IOC);
            DEFAULT_NAN
        }
        (Num::Infinity { .. }, _) | (_, Num::Infinity { .. }) => fp_infinity(sign),
        (Num::Zero { .. }, _) | (_, Num::Zero { .. }) => fp_zero(sign),
        (
            Num::Nonzero {
                sig: s1, exp: e1, ..
            },
            Num::Nonzero {
                sig: s2, exp: e2, ..
            },
        ) => {
            let product = u128::from(s1) * u128::from(s2);
            fp_round(
                sign,
                (product, e1 + e2, false),
                fpscr,
                Rounding::of(fpscr.value),
            )
        }
    }
}

/// `FPDiv(op1, op2, fpscr)` [DDI0553 rB.z §E2.1.149 p.1985].
fn fp_div(op1: u32, op2: u32, fpscr: &mut Fpscr) -> u32 {
    let (a, b) = match unpack_both(op1, op2, fpscr) {
        Ok(numbers) => numbers,
        Err(nan) => return nan,
    };
    let sign = sign_of(op1) != sign_of(op2);
    match (a, b) {
        (Num::Infinity { .. }, Num::Infinity { .. }) | (Num::Zero { .. }, Num::Zero { .. }) => {
            fpscr.raise(IOC);
            DEFAULT_NAN
        }
        (Num::Infinity { .. }, _) => fp_infinity(sign),
        (_, Num::Zero { .. }) => {
            fpscr.raise(DZC);
            fp_infinity(sign)
        }
        (Num::Zero { .. }, _) | (_, Num::Infinity { .. }) => fp_zero(sign),
        (
            Num::Nonzero {
                sig: s1, exp: e1, ..
            },
            Num::Nonzero {
                sig: s2, exp: e2, ..
            },
        ) => {
            let num = u128::from(s1) << 64;
            let den = u128::from(s2);
            let sticky = num % den != 0;
            fp_round(
                sign,
                (num / den, e1 - e2 - 64, sticky),
                fpscr,
                Rounding::of(fpscr.value),
            )
        }
    }
}

/// `FPSqrt(op, fpscr)` [DDI0553 rB.z §E2.1.174 p.1996].
fn fp_sqrt(op: u32, fpscr: &mut Fpscr) -> u32 {
    match fp_unpack(op, fpscr) {
        Unpacked::SNaN => fp_process_nan(true, op, fpscr),
        Unpacked::QNaN => fp_process_nan(false, op, fpscr),
        Unpacked::Num(Num::Zero { sign }) => fp_zero(sign),
        Unpacked::Num(Num::Infinity { sign: false }) => fp_infinity(false),
        Unpacked::Num(Num::Nonzero {
            sign: false,
            sig,
            exp,
        }) => {
            // sqrt(sig * 2^exp) with an even exponent, and the significand scaled by 2^80 so that the root has
            // at least 40 bits: the bits below it are the sticky bit.
            let (sig, exp) = if exp & 1 == 0 {
                (u128::from(sig), exp)
            } else {
                (u128::from(sig) << 1, exp - 1)
            };
            let radicand = sig << 80;
            let root = radicand.isqrt();
            fp_round(
                false,
                (root, exp / 2 - 40, root * root != radicand),
                fpscr,
                Rounding::of(fpscr.value),
            )
        }
        // A negative nonzero number or -infinity.
        Unpacked::Num(_) => {
            fpscr.raise(IOC);
            DEFAULT_NAN
        }
    }
}

/// `FPMulAdd(addend, op1, op2, fpscr)`: `addend + op1 * op2` rounded once [DDI0553 rB.z §E2.1.162 p.1990].
fn fp_mul_add(addend: u32, op1: u32, op2: u32, fpscr: &mut Fpscr) -> u32 {
    let operands = [addend, op1, op2].map(|op| (fp_unpack(op, fpscr), op));
    let [(ta, _), (t1, _), (t2, _)] = operands;
    let (Unpacked::Num(a), Unpacked::Num(x), Unpacked::Num(y)) = (ta, t1, t2) else {
        // FPProcessNaNs3: the first signaling NaN, else the first quiet NaN, in the order addend, op1, op2.
        let rank = |t: Unpacked| match t {
            Unpacked::SNaN => 0,
            Unpacked::QNaN => 1,
            Unpacked::Num(_) => 2,
        };
        let (kind, op) = operands.into_iter().fold(operands[0], |best, next| {
            if rank(next.0) < rank(best.0) {
                next
            } else {
                best
            }
        });
        let nan = fp_process_nan(kind == Unpacked::SNaN, op, fpscr);
        // A quiet NaN addend does not hide the invalid multiplication of zero by infinity.
        return if ta == Unpacked::QNaN && infinity_by_zero(t1, t2) {
            fpscr.raise(IOC);
            DEFAULT_NAN
        } else {
            nan
        };
    };
    let sign_p = x.sign() != y.sign();
    let is_inf = |n: Num| matches!(n, Num::Infinity { .. });
    let is_zero = |n: Num| matches!(n, Num::Zero { .. });
    let (inf_a, inf_p) = (is_inf(a), is_inf(x) || is_inf(y));
    if infinity_by_zero(t1, t2) || (inf_a && inf_p && a.sign() != sign_p) {
        fpscr.raise(IOC);
        DEFAULT_NAN
    } else if inf_a {
        fp_infinity(a.sign())
    } else if inf_p {
        fp_infinity(sign_p)
    } else if is_zero(a) && (is_zero(x) || is_zero(y)) && a.sign() == sign_p {
        fp_zero(sign_p)
    } else {
        let product = match (x.term(), y.term()) {
            (Some((_, s1, e1)), Some((_, s2, e2))) => Some((sign_p, s1 * s2, e1 + e2)),
            _ => None,
        };
        round_sum(a.term(), product, fpscr)
    }
}

/// An infinity multiplied by a zero (in either order).
const fn infinity_by_zero(x: Unpacked, y: Unpacked) -> bool {
    matches!(
        (x, y),
        (
            Unpacked::Num(Num::Infinity { .. }),
            Unpacked::Num(Num::Zero { .. })
        ) | (
            Unpacked::Num(Num::Zero { .. }),
            Unpacked::Num(Num::Infinity { .. })
        )
    )
}

/// `FPMaxNum`/`FPMinNum(op1, op2, fpscr)`: a quiet NaN against a number is replaced by the infinity that loses
/// [DDI0553 rB.z §E2.1.158 p.1988] [DDI0553 rB.z §E2.1.160 p.1989].
fn fp_max_min_num(mut op1: u32, mut op2: u32, max: bool, fpscr: &mut Fpscr) -> u32 {
    let (t1, t2) = (fp_unpack(op1, fpscr), fp_unpack(op2, fpscr));
    let loser = fp_infinity(max);
    if t1 == Unpacked::QNaN && t2 != Unpacked::QNaN {
        op1 = loser;
    } else if t1 != Unpacked::QNaN && t2 == Unpacked::QNaN {
        op2 = loser;
    }
    fp_max_min(op1, op2, max, fpscr)
}

/// `FPMax`/`FPMin(op1, op2, fpscr)`: the larger (smaller) value; of two zeros the most positive (negative)
/// [DDI0553 rB.z §E2.1.157 p.1988] [DDI0553 rB.z §E2.1.159 p.1989].
fn fp_max_min(op1: u32, op2: u32, max: bool, fpscr: &mut Fpscr) -> u32 {
    let (a, b) = match unpack_both(op1, op2, fpscr) {
        Ok(numbers) => numbers,
        Err(nan) => return nan,
    };
    let (k1, k2) = (ordered(a, op1), ordered(b, op2));
    let first = if max { k1 > k2 } else { k1 < k2 };
    let (picked, bits) = if first { (a, op1) } else { (b, op2) };
    if matches!(picked, Num::Zero { .. }) {
        let (s1, s2) = (sign_of(op1), sign_of(op2));
        fp_zero(if max { s1 && s2 } else { s1 || s2 })
    } else {
        // `FPRound` of an exactly representable number is the number.
        bits
    }
}

/// `FPCompare(op1, op2, quiet_nan_exc, fpscr)`: the NZCV result `0011` unordered, `0110` equal, `1000` less,
/// `0010` greater; a signaling NaN, or any NaN with `quiet_nan_exc` (`VCMPE`), raises IOC
/// [DDI0553 rB.z §E2.1.145 p.1984].
fn fp_compare(op1: u32, op2: u32, quiet_nan_exc: bool, fpscr: &mut Fpscr) -> u32 {
    let a = fp_unpack(op1, fpscr);
    let b = fp_unpack(op2, fpscr);
    let (Unpacked::Num(x), Unpacked::Num(y)) = (a, b) else {
        if quiet_nan_exc || a == Unpacked::SNaN || b == Unpacked::SNaN {
            fpscr.raise(IOC);
        }
        return 0b0011;
    };
    match ordered(x, op1).cmp(&ordered(y, op2)) {
        std::cmp::Ordering::Equal => 0b0110,
        std::cmp::Ordering::Less => 0b1000,
        std::cmp::Ordering::Greater => 0b0010,
    }
}

/// A key ordered like the value of the number `t` (unpacked from `x`): its magnitude bits, negated for a
/// negative value, with every zero (flushed denormals included) the same.
fn ordered(t: Num, x: u32) -> i64 {
    if matches!(t, Num::Zero { .. }) {
        return 0;
    }
    let magnitude = i64::from(x & 0x7FFF_FFFF);
    if sign_of(x) { -magnitude } else { magnitude }
}

/// A fixed-point format (`S16`, `U32`, ...): `width` bits (16 or 32), signed or unsigned, of which `fbits` are
/// fraction bits. `VCVT` between floating point and a 32-bit integer is the format `Fixed::int`
/// [DDI0553 rB.z §C2.4.324 p.1075].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fixed {
    width: u32,
    fbits: u32,
    signed: bool,
}

impl Fixed {
    /// `S32` or `U32` without fraction bits.
    const fn int(signed: bool) -> Self {
        Self {
            width: 32,
            fbits: 0,
            signed,
        }
    }

    /// The 16-bit (`half`) or 32-bit format with `fbits` fraction bits, as the decoder gives them (at most the
    /// width; a larger count is the width).
    fn new((signed, half): (bool, bool), fbits: u32) -> Self {
        let width = if half { 16 } else { 32 };
        Self {
            width,
            fbits: fbits.min(width),
            signed,
        }
    }

    /// The range `SatQ` saturates to.
    const fn range(self) -> (i128, i128) {
        if self.signed {
            (-(1 << (self.width - 1)), (1 << (self.width - 1)) - 1)
        } else {
            (0, (1 << self.width) - 1)
        }
    }

    /// The `fbits` as an exponent offset.
    const fn exp(self) -> i32 {
        self.fbits.cast_signed()
    }
}

/// `FPToFixed(op, M, fbits, unsigned, fpscr, rounding)` with `fixed` = (M, fbits, signedness): the value times `2^fbits` rounded to an integer and
/// saturated to `fixed`; IOC for a NaN or out of range, IXC when inexact [DDI0553 rB.z §E2.1.176 p.1997]. The
/// result is the two's complement word of the saturated integer, which is `Extend(result, 32, unsigned)` of a
/// 16-bit one.
fn fp_to_fixed(op: u32, fixed: Fixed, fpscr: &mut Fpscr, rounding: Rounding) -> u32 {
    let t = fp_unpack(op, fpscr);
    // (int_result, error) with int_result = RoundDown(value), error = value - int_result.
    let (int_result, error) = match t {
        Unpacked::QNaN | Unpacked::SNaN => {
            fpscr.raise(IOC);
            (
                0,
                Error {
                    half: false,
                    rest: false,
                },
            )
        }
        Unpacked::Num(Num::Zero { .. }) => (
            0,
            Error {
                half: false,
                rest: false,
            },
        ),
        // The pseudocode's value for an infinity is out of every integer range.
        Unpacked::Num(Num::Infinity { sign }) => (
            if sign { i128::MIN } else { i128::MAX },
            Error {
                half: false,
                rest: false,
            },
        ),
        Unpacked::Num(Num::Nonzero { sign, sig, exp }) => round_down(sign, sig, exp + fixed.exp()),
    };
    let int_result = int_result.saturating_add(i128::from(rounding.rounds_up(int_result, error)));
    let (lo, hi) = fixed.range();
    let result = int_result.clamp(lo, hi);
    if result != int_result {
        fpscr.raise(IOC);
    } else if error.inexact() {
        fpscr.raise(IXC);
    }
    // The two's complement word of the clamped result.
    u32::try_from(result & 0xFFFF_FFFF).unwrap_or(0)
}

/// `RoundDown(value)` and the [`Error`] `value - RoundDown(value)` of `(-1)^sign * sig * 2^exp` (`sig` below
/// 2^24): a value of 2^100 or more stands for every larger one (it saturates any 32-bit result). The caller adds the
/// fraction bits of a fixed-point format to `exp`.
fn round_down(sign: bool, sig: u32, exp: i32) -> (i128, Error) {
    let exact = Error {
        half: false,
        rest: false,
    };
    let (magnitude, error) = if exp >= 0 {
        (i128::from(sig) << exp.min(100), exact)
    } else {
        let (m, e) = shift_right(u128::from(sig), exp.unsigned_abs(), false);
        (m.cast_signed(), e)
    };
    if !sign {
        return (magnitude, error);
    }
    if !error.inexact() {
        return (-magnitude, error);
    }
    // -(m + f) = -(m + 1) + (1 - f): 1 - f > 1/2 when f < 1/2, = 1/2 when f = 1/2.
    let complement = Error {
        half: !error.half || !error.rest,
        rest: !error.half || error.rest,
    };
    (-magnitude - 1, complement)
}

/// `FixedToFP(op, 32, fbits, unsigned, fpscr, rounding)`: the low `fixed.width` bits of `op`, as an unsigned or
/// two's complement integer, divided by `2^fbits` [DDI0553 rB.z §E2.1.140 p.1982].
fn fixed_to_fp(op: u32, fixed: Fixed, fpscr: &mut Fpscr, rounding: Rounding) -> u32 {
    let modulus = 1u64 << fixed.width;
    let operand = u64::from(op) & (modulus - 1);
    let negative = fixed.signed && operand >= modulus >> 1;
    let magnitude = if negative { modulus - operand } else { operand };
    if magnitude == 0 {
        return fp_zero(false);
    }
    fp_round(
        negative,
        (u128::from(magnitude), -fixed.exp(), false),
        fpscr,
        rounding,
    )
}

/// `FPRoundInt(op, fpscr, rounding, exact)`: `op` rounded to an integral value in floating point; `exact` raises
/// IXC when the value changed [DDI0553 rB.z §E2.1.171 p.1994].
fn fp_round_int(op: u32, rounding: Rounding, exact: bool, fpscr: &mut Fpscr) -> u32 {
    match fp_unpack(op, fpscr) {
        Unpacked::SNaN => fp_process_nan(true, op, fpscr),
        Unpacked::QNaN => fp_process_nan(false, op, fpscr),
        Unpacked::Num(Num::Infinity { sign }) => fp_infinity(sign),
        Unpacked::Num(Num::Zero { sign }) => fp_zero(sign),
        // An exponent of 0 or more: already integral.
        Unpacked::Num(Num::Nonzero { exp: 0.., .. }) => op,
        Unpacked::Num(Num::Nonzero { sign, sig, exp }) => {
            let (int_result, error) = round_down(sign, sig, exp);
            let int_result = int_result + i128::from(rounding.rounds_up(int_result, error));
            if exact && error.inexact() {
                fpscr.raise(IXC);
            }
            if int_result == 0 {
                fp_zero(sign)
            } else {
                let magnitude = (int_result.unsigned_abs(), 0, false);
                fp_round(int_result < 0, magnitude, fpscr, Rounding::Zero)
            }
        }
    }
}

/// `FPUnpackCV(x, fpscr)` of a half-precision value (`x` below 2^16): `FZ16` is ignored, so a denormal stays a
/// number; with `AHP` the exponent field of all ones holds normal numbers, not infinity and NaN
/// [DDI0553 rB.z §E2.1.180 p.1999] [DDI0553 rB.z §E2.1.181 p.2000].
fn fp_unpack_half(x: u32, ahp: bool) -> Unpacked {
    let sign = x >> 15 & 1 == 1;
    let exp = x >> 10 & 0x1F;
    let frac = x & 0x3FF;
    match exp {
        0 if frac == 0 => Unpacked::Num(Num::Zero { sign }),
        0 => Unpacked::Num(Num::Nonzero {
            sign,
            sig: frac,
            exp: -14 - 10,
        }),
        0x1F if !ahp && frac == 0 => Unpacked::Num(Num::Infinity { sign }),
        0x1F if !ahp && frac & 0x200 != 0 => Unpacked::QNaN,
        0x1F if !ahp => Unpacked::SNaN,
        #[expect(clippy::cast_possible_wrap, reason = "a 5-bit exponent")]
        _ => Unpacked::Num(Num::Nonzero {
            sign,
            sig: frac | 1 << 10,
            exp: exp as i32 - 15 - 10,
        }),
    }
}

/// `FPHalfToSingle(operand, TRUE)` of the low halfword of `operand`: exact, except that a NaN is quietened (IOC
/// for a signaling one) or, with `DN`, replaced by the default NaN [DDI0553 rB.z §E2.1.154 p.1987].
fn fp_half_to_single(operand: u32, fpscr: &mut Fpscr) -> u32 {
    let half = operand & 0xFFFF;
    match fp_unpack_half(half, fpscr.flag(AHP)) {
        t @ (Unpacked::QNaN | Unpacked::SNaN) => {
            if t == Unpacked::SNaN {
                fpscr.raise(IOC);
            }
            if fpscr.flag(DN) {
                DEFAULT_NAN
            } else {
                // sign : '11111111 1' : operand[8:0] : Zeros(13)
                (half >> 15) << 31 | 0x7FC0_0000 | (half & 0x1FF) << 13
            }
        }
        Unpacked::Num(Num::Infinity { sign }) => fp_infinity(sign),
        Unpacked::Num(Num::Zero { sign }) => fp_zero(sign),
        Unpacked::Num(Num::Nonzero { sign, sig, exp }) => fp_round_base(
            Format::Single,
            sign,
            (u128::from(sig), exp, false),
            fpscr,
            Rounding::TieEven,
        ),
    }
}

/// `FPSingleToHalf(operand, TRUE)`: rounded by `FPSCR.RMode`, `FZ` flushes a denormal operand, `AHP` selects
/// the alternative format, where a NaN becomes zero and an infinity or overflow saturates, all with IOC
/// [DDI0553 rB.z §E2.1.173 p.1996].
fn fp_single_to_half(operand: u32, fpscr: &mut Fpscr) -> u32 {
    let ahp = fpscr.flag(AHP);
    let format = Format::Half { ahp };
    // The sign of every unpacked kind is the operand's.
    let sign_bit = operand >> 31 << 15;
    match fp_unpack(operand, fpscr) {
        t @ (Unpacked::QNaN | Unpacked::SNaN) => {
            if ahp || t == Unpacked::SNaN {
                fpscr.raise(IOC);
            }
            if ahp {
                sign_bit
            } else if fpscr.flag(DN) {
                0x7E00
            } else {
                // sign : '11111 1' : operand[21:13]
                sign_bit | 0x7E00 | operand >> 13 & 0x1FF
            }
        }
        Unpacked::Num(Num::Infinity { .. }) if ahp => {
            fpscr.raise(IOC);
            sign_bit | 0x7FFF
        }
        Unpacked::Num(Num::Infinity { sign }) => format.infinity(sign),
        Unpacked::Num(Num::Zero { .. }) => sign_bit,
        Unpacked::Num(Num::Nonzero { sign, sig, exp }) => fp_round_base(
            format,
            sign,
            (u128::from(sig), exp, false),
            fpscr,
            Rounding::of(fpscr.value),
        ),
    }
}

/// A soft-float operation of a pure FP helper (crates/sim-isa-thumb/README.md "Floating point"): one per operation and variant, so
/// nothing is decoded at run time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FpOp {
    /// `VADD.F32`: args `[a, b, fpscr]`.
    Add,
    /// `VSUB.F32`: args `[a, b, fpscr]`.
    Sub,
    /// `VMUL.F32`: args `[a, b, fpscr]`.
    Mul,
    /// `VDIV.F32`: args `[a, b, fpscr]`.
    Div,
    /// `VCMP.F32` or `VCMPE.F32`: args `[a, b, fpscr]`; the result word is 0, the new FPSCR carries NZCV.
    Compare {
        /// `VCMPE`: a quiet NaN raises IOC as well.
        signal_nans: bool,
    },
    /// `VCVT{R}.S32/U32.F32` and `VCVTA/N/P/M`: args `[a, fpscr]`.
    ToInt {
        /// To `S32` (else `U32`).
        signed: bool,
        /// `VCVT` (toward zero) and `VCVTA/N/P/M`; `None`: `VCVTR` (the FPSCR rounding mode).
        rounding: Option<Rounding>,
    },
    /// `VCVT.F32.S32/U32` (the FPSCR rounding mode): args `[a, fpscr]`.
    FromInt {
        /// From `S32` (else `U32`).
        signed: bool,
    },
    /// `VSQRT.F32`: args `[a, fpscr]`.
    Sqrt,
    /// `VNMUL.F32`, `-(a * b)`: args `[a, b, fpscr]`.
    Nmul,
    /// `VMLA`, `VMLS`, `VNMLA`, `VNMLS` (two roundings) and `VFMA`, `VFMS`, `VFNMA`, `VFNMS` (`fused`, one
    /// rounding): `acc + n * m` with the product (unfused) or `n` (fused), and the accumulator, negated
    /// before the operation: args `[acc, n, m, fpscr]`.
    MulAdd {
        /// One rounding of the whole (`FPMulAdd`), else `FPMul` then `FPAdd`.
        fused: bool,
        /// `VMLS`, `VNMLA`, `VFMS`, `VFNMA`.
        negate_product: bool,
        /// `VNMLA`, `VNMLS`, `VFNMA`, `VFNMS`.
        negate_addend: bool,
    },
    /// `VMAXNM.F32`: args `[a, b, fpscr]`.
    MaxNum,
    /// `VMINNM.F32`: args `[a, b, fpscr]`.
    MinNum,
    /// `VRINT{R,X,Z,A,N,P,M}.F32`: args `[a, fpscr]`.
    RoundInt {
        /// `VRINTZ/A/N/P/M`; `None`: `VRINTR` and `VRINTX` (the FPSCR rounding mode).
        rounding: Option<Rounding>,
        /// `VRINTX`: IXC when the value changed.
        exact: bool,
    },
    /// `VCVT.{S,U}{16,32}.F32` (fixed point, toward zero, saturating): args `[a, fbits, fpscr]`; the result is
    /// the integer sign- or zero-extended to 32 bits.
    ToFixed {
        /// To a signed (else unsigned) fixed-point number.
        signed: bool,
        /// A 16-bit (else 32-bit) fixed-point number.
        half: bool,
    },
    /// `VCVT.F32.{S,U}{16,32}` (fixed point, rounded to nearest even, whatever `FPSCR.RMode` says): args
    /// `[a, fbits, fpscr]`; only the low 16 or 32 bits of `a` count.
    FromFixed {
        /// From a signed (else unsigned) fixed-point number.
        signed: bool,
        /// A 16-bit (else 32-bit) fixed-point number.
        half: bool,
    },
    /// `VCVTB.F32.F16`, `VCVTT.F32.F16`: args `[a, fpscr]`, the half-precision value in the low halfword of
    /// `a`.
    HalfToSingle,
    /// `VCVTB.F16.F32`, `VCVTT.F16.F32`: args `[a, fpscr]`; the result is the half-precision value (16 bits).
    SingleToHalf,
}

impl FpOp {
    /// Every operation, in helper id order.
    pub(crate) const ALL: [Self; 49] = [
        Self::Add,
        Self::Sub,
        Self::Mul,
        Self::Div,
        Self::Compare { signal_nans: false },
        Self::Compare { signal_nans: true },
        Self::to_int(false, None),
        Self::to_int(true, None),
        Self::to_int(false, Some(Rounding::Zero)),
        Self::to_int(true, Some(Rounding::Zero)),
        Self::FromInt { signed: false },
        Self::FromInt { signed: true },
        Self::Sqrt,
        Self::Nmul,
        Self::mul_add(false, false, false),
        Self::mul_add(false, true, false),
        Self::mul_add(false, false, true),
        Self::mul_add(false, true, true),
        Self::mul_add(true, false, false),
        Self::mul_add(true, true, false),
        Self::mul_add(true, false, true),
        Self::mul_add(true, true, true),
        Self::MaxNum,
        Self::MinNum,
        Self::to_int(false, Some(Rounding::TieAway)),
        Self::to_int(true, Some(Rounding::TieAway)),
        Self::to_int(false, Some(Rounding::TieEven)),
        Self::to_int(true, Some(Rounding::TieEven)),
        Self::to_int(false, Some(Rounding::PosInf)),
        Self::to_int(true, Some(Rounding::PosInf)),
        Self::to_int(false, Some(Rounding::NegInf)),
        Self::to_int(true, Some(Rounding::NegInf)),
        Self::round_int(None, false),
        Self::round_int(None, true),
        Self::round_int(Some(Rounding::Zero), false),
        Self::round_int(Some(Rounding::TieAway), false),
        Self::round_int(Some(Rounding::TieEven), false),
        Self::round_int(Some(Rounding::PosInf), false),
        Self::round_int(Some(Rounding::NegInf), false),
        Self::to_fixed(false, false),
        Self::to_fixed(true, false),
        Self::to_fixed(false, true),
        Self::to_fixed(true, true),
        Self::from_fixed(false, false),
        Self::from_fixed(true, false),
        Self::from_fixed(false, true),
        Self::from_fixed(true, true),
        Self::HalfToSingle,
        Self::SingleToHalf,
    ];

    /// `ToInt` with its switches.
    #[must_use]
    pub const fn to_int(signed: bool, rounding: Option<Rounding>) -> Self {
        Self::ToInt { signed, rounding }
    }

    /// `RoundInt` with its switches.
    #[must_use]
    pub const fn round_int(rounding: Option<Rounding>, exact: bool) -> Self {
        Self::RoundInt { rounding, exact }
    }

    /// `ToFixed` with its switches (`signed`, `half`).
    #[must_use]
    pub const fn to_fixed(signed: bool, half: bool) -> Self {
        Self::ToFixed { signed, half }
    }

    /// `FromFixed` with its switches (`signed`, `half`).
    #[must_use]
    pub const fn from_fixed(signed: bool, half: bool) -> Self {
        Self::FromFixed { signed, half }
    }

    /// `MulAdd` with its three switches (`fused`, `negate_product`, `negate_addend`).
    const fn mul_add(fused: bool, negate_product: bool, negate_addend: bool) -> Self {
        Self::MulAdd {
            fused,
            negate_product,
            negate_addend,
        }
    }

    /// The number of operand words before the FPSCR argument.
    #[must_use]
    pub(crate) const fn operands(self) -> usize {
        match self {
            Self::ToInt { .. }
            | Self::FromInt { .. }
            | Self::Sqrt
            | Self::RoundInt { .. }
            | Self::HalfToSingle
            | Self::SingleToHalf => 1,
            Self::MulAdd { .. } => 3,
            _ => 2,
        }
    }

    /// Runs the operation on `args` (the operand words, then FPSCR, each in the low word of its argument) and
    /// returns `result | new_fpscr << 32` ([`pack`]).
    ///
    /// # Panics
    /// If `args` holds fewer than [`Self::operands`] operands and FPSCR (the front-end passes both).
    #[must_use]
    pub fn eval(self, args: &[u64]) -> u64 {
        let word = |i: usize| arg_word(args, i);
        let (a, b) = (word(0), word(1));
        let mut fpscr = Fpscr {
            value: word(self.operands()),
        };
        let rounding = Rounding::of(fpscr.value);
        let result = match self {
            Self::Add => fp_add(a, b, false, &mut fpscr),
            Self::Sub => fp_add(a, b, true, &mut fpscr),
            Self::Mul => fp_mul(a, b, &mut fpscr),
            Self::Div => fp_div(a, b, &mut fpscr),
            Self::Compare { signal_nans } => {
                let nzcv = fp_compare(a, b, signal_nans, &mut fpscr);
                fpscr.value = fpscr.value & 0x0FFF_FFFF | nzcv << 28;
                0
            }
            Self::ToInt {
                signed,
                rounding: mode,
            } => fp_to_fixed(a, Fixed::int(signed), &mut fpscr, mode.unwrap_or(rounding)),
            Self::ToFixed { signed, half } => {
                fp_to_fixed(a, Fixed::new((signed, half), b), &mut fpscr, Rounding::Zero)
            }
            Self::FromFixed { signed, half } => {
                let fixed = Fixed::new((signed, half), b);
                fixed_to_fp(a, fixed, &mut fpscr, Rounding::TieEven)
            }
            Self::HalfToSingle => fp_half_to_single(a, &mut fpscr),
            Self::SingleToHalf => fp_single_to_half(a, &mut fpscr),
            Self::RoundInt {
                rounding: mode,
                exact,
            } => fp_round_int(a, mode.unwrap_or(rounding), exact, &mut fpscr),
            Self::FromInt { signed } => fixed_to_fp(a, Fixed::int(signed), &mut fpscr, rounding),
            Self::Sqrt => fp_sqrt(a, &mut fpscr),
            // `FPNeg` of the product: the sign of a NaN flips too.
            Self::Nmul => fp_mul(a, b, &mut fpscr) ^ SIGN,
            Self::MulAdd {
                fused,
                negate_product,
                negate_addend,
            } => {
                let flip = |x: u32, negate: bool| if negate { x ^ SIGN } else { x };
                let acc = flip(a, negate_addend);
                if fused {
                    fp_mul_add(acc, flip(b, negate_product), word(2), &mut fpscr)
                } else {
                    let product = flip(fp_mul(b, word(2), &mut fpscr), negate_product);
                    fp_add(acc, product, false, &mut fpscr)
                }
            }
            Self::MaxNum => fp_max_min_num(a, b, true, &mut fpscr),
            Self::MinNum => fp_max_min_num(a, b, false, &mut fpscr),
        };
        pack(result, fpscr.value)
    }
}

#[cfg(test)]
mod tests;
