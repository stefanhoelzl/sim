//! Exact clock frequencies.

use core::num::NonZeroU64;

/// A clock frequency as an exact, reduced fraction `num / den` Hz with 64-bit numerator and denominator.
///
/// Exact fractions keep tick/time conversions drift-free, including fractional PLL outputs
/// (`in × (N + FRACN/8192) / (M × R)` is represented exactly).
///
/// ```
/// use std::num::NonZeroU64;
/// use sim_types::Freq;
/// // 16 MHz × (80 + 1234/8192) / (1 × 2): a fractional PLL output, exact.
/// let pll = Freq::hz(16_000_000)
///     .and_then(|f| f.checked_mul(80 * 8_192 + 1_234))
///     .and_then(|f| f.checked_div(NonZeroU64::new(8_192 * 2).unwrap()))
///     .unwrap();
/// assert_eq!((pll.num(), pll.den()), (5_129_640_625, 8));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "Fraction")]
pub struct Freq {
    num: u64,
    den: u64,
}

/// The serialized form of a [`Freq`]: deserializing goes through [`Freq::new`], so a snapshot cannot
/// create a zero or unreduced frequency.
#[derive(serde::Deserialize)]
struct Fraction {
    num: u64,
    den: u64,
}

impl TryFrom<Fraction> for Freq {
    type Error = FreqError;

    fn try_from(f: Fraction) -> Result<Self, FreqError> {
        Self::new(f.num, f.den)
    }
}

/// Why a frequency could not be constructed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FreqError {
    /// The frequency would be zero.
    #[error("frequency must be non-zero")]
    Zero,
    /// The denominator is zero.
    #[error("frequency denominator must be non-zero")]
    ZeroDenominator,
    /// The reduced fraction does not fit 64-bit numerator and denominator.
    #[error("frequency fraction exceeds 64 bits")]
    Overflow,
}

impl Freq {
    /// A whole-number frequency in Hz.
    ///
    /// # Errors
    /// [`FreqError::Zero`] if `hz` is zero.
    pub const fn hz(hz: u64) -> Result<Self, FreqError> {
        Self::new(hz, 1)
    }

    /// The frequency `num / den` Hz, reduced to lowest terms.
    ///
    /// # Errors
    /// [`FreqError::ZeroDenominator`] if `den` is zero, [`FreqError::Zero`] if `num` is zero.
    pub const fn new(num: u64, den: u64) -> Result<Self, FreqError> {
        Self::reduced(num as u128, den as u128)
    }

    /// Numerator of the reduced fraction (Hz × denominator).
    #[must_use]
    pub const fn num(self) -> u64 {
        self.num
    }

    /// Denominator of the reduced fraction.
    #[must_use]
    pub const fn den(self) -> u64 {
        self.den
    }

    /// The frequency multiplied by `factor` (a PLL multiplier), exact.
    ///
    /// # Errors
    /// [`FreqError::Zero`] if `factor` is zero, [`FreqError::Overflow`] if the reduced result does not fit.
    pub const fn checked_mul(self, factor: u64) -> Result<Self, FreqError> {
        Self::reduced(self.num as u128 * factor as u128, self.den as u128)
    }

    /// The frequency divided by `divisor` (a prescaler), exact.
    ///
    /// # Errors
    /// [`FreqError::Overflow`] if the reduced result does not fit.
    pub const fn checked_div(self, divisor: NonZeroU64) -> Result<Self, FreqError> {
        Self::reduced(self.num as u128, self.den as u128 * divisor.get() as u128)
    }

    /// `num / den` reduced to lowest terms, if both fit 64 bits.
    const fn reduced(num: u128, den: u128) -> Result<Self, FreqError> {
        if den == 0 {
            return Err(FreqError::ZeroDenominator);
        }
        if num == 0 {
            return Err(FreqError::Zero);
        }
        let g = gcd(num, den);
        let (num, den) = (num / g, den / g);
        if num > u64::MAX as u128 || den > u64::MAX as u128 {
            return Err(FreqError::Overflow);
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "both checked to fit 64 bits above"
        )]
        Ok(Self {
            num: num as u64,
            den: den as u64,
        })
    }
}

const fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nz(n: u64) -> NonZeroU64 {
        NonZeroU64::new(n).unwrap()
    }

    #[test]
    fn clock_trees_multiply_and_divide_exactly() {
        let f = Freq::hz(48).unwrap();
        assert_eq!(f.checked_div(nz(3)), Freq::hz(16));
        let back = f.checked_div(nz(5)).and_then(|f| f.checked_mul(5));
        assert_eq!(back, Ok(f), "exact");
    }

    #[test]
    fn whole_hertz_has_denominator_one() {
        let f = Freq::hz(160_000_000).unwrap();
        assert_eq!((f.num(), f.den()), (160_000_000, 1));
    }

    #[test]
    fn fractions_are_reduced() {
        let f = Freq::new(65_536, 2).unwrap();
        assert_eq!((f.num(), f.den()), (32_768, 1));
        let pll = Freq::new(1_310_719_999, 8_192).unwrap();
        assert_eq!((pll.num(), pll.den()), (1_310_719_999, 8_192));
        let wide = Freq::new(u64::MAX, u64::MAX - 1).unwrap();
        assert_eq!((wide.num(), wide.den()), (u64::MAX, u64::MAX - 1));
    }

    #[test]
    fn zero_is_rejected() {
        assert_eq!(Freq::hz(0), Err(FreqError::Zero));
        assert_eq!(Freq::new(1, 0), Err(FreqError::ZeroDenominator));
    }

    #[test]
    fn fractional_pll_outputs_are_exact() {
        // in × (N + FRACN/8192) / (M × R) with in = 16 MHz, N = 80, FRACN = 4097, M = 2, R = 3.
        let hse = Freq::hz(16_000_000).unwrap();
        let pll = hse.checked_mul(80 * 8_192 + 4_097).unwrap();
        let pll = pll.checked_div(nz(8_192 * 2 * 3)).unwrap();
        let (n, d) = (16_000_000u128 * (80 * 8_192 + 4_097), 8_192u128 * 6);
        assert_eq!(
            u128::from(pll.num()) * d,
            n * u128::from(pll.den()),
            "same value"
        );
        assert_eq!((pll.num(), pll.den()), (3_434_671_875, 16));
        assert_eq!(pll.checked_div(nz(2)).unwrap().checked_mul(2), Ok(pll));
    }

    #[test]
    fn products_out_of_range_are_errors() {
        let max = Freq::hz(u64::MAX).unwrap();
        assert_eq!(max.checked_mul(2), Err(FreqError::Overflow));
        let tiny = Freq::new(1, u64::MAX).unwrap();
        assert_eq!(tiny.checked_div(nz(2)), Err(FreqError::Overflow));
        assert_eq!(max.checked_mul(0), Err(FreqError::Zero));
        assert_eq!(max.checked_div(NonZeroU64::MAX), Ok(Freq::hz(1).unwrap()));
    }

    #[test]
    fn deserializing_validates_and_reduces() {
        let f: Freq = serde_json::from_str(r#"{"num":65536,"den":2}"#).unwrap();
        assert_eq!((f.num(), f.den()), (32_768, 1));
        let pll = Freq::new(1_310_719_999, 8_192).unwrap();
        let json = serde_json::to_string(&pll).unwrap();
        assert_eq!(serde_json::from_str::<Freq>(&json).unwrap(), pll);
        for bad in [r#"{"num":0,"den":1}"#, r#"{"num":1,"den":0}"#] {
            let err = serde_json::from_str::<Freq>(bad).unwrap_err().to_string();
            assert!(err.contains("must be non-zero"), "{err}");
        }
    }

    #[test]
    fn errors_describe_themselves() {
        assert_eq!(FreqError::Zero.to_string(), "frequency must be non-zero");
        assert_eq!(
            FreqError::ZeroDenominator.to_string(),
            "frequency denominator must be non-zero"
        );
        assert_eq!(
            FreqError::Overflow.to_string(),
            "frequency fraction exceeds 64 bits"
        );
    }
}
