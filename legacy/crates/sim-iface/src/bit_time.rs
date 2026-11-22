//! Exact bit time (specs/planned/interface-nets.md "Shared types").

use serde::{Deserialize, Serialize};
use sim_types::{Freq, FreqError, Instant, SimDuration};
use std::cmp::Ordering;
use std::num::{NonZeroU32, NonZeroU64};

const PS_PER_S: u128 = 1_000_000_000_000;

/// Exact duration of one bit or pattern quantum: the reciprocal of an exact rate ([`Freq`]).
///
/// Positions are computed from the exact fraction and rounded once, up to whole picoseconds (as
/// `sim_time::Ratio::edge_instant` rounds the instant of an edge), so they never accumulate rounding and every
/// party computing the same position gets the same instant.
///
/// ```
/// use std::num::{NonZeroU32, NonZeroU64};
/// use sim_iface::BitTime;
/// use sim_types::{Freq, SimDuration, Instant};
/// // USART kernel clock 16 MHz, BRR = 139: 115 107.9… baud.
/// let bt = BitTime::of_clock(Freq::hz(16_000_000).unwrap(), NonZeroU32::new(139).unwrap()).unwrap();
/// assert_eq!(bt.span(1), Some(SimDuration::from_ps(8_687_500)));
/// // ½ bit after t0, exact (never half of a rounded value).
/// let half = bt.at_fraction(Instant::ZERO, 0, 1, NonZeroU64::new(2).unwrap());
/// assert_eq!(half, Some(Instant::from_ps(4_343_750)));
/// ```
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct BitTime {
    rate: Freq,
}

impl BitTime {
    /// Two parts per bit, the denominator of half bits: `at_fraction(t0, n, 1, BitTime::HALVES)` is `t0` + n½ bit
    /// times.
    pub const HALVES: NonZeroU64 = NonZeroU64::MIN.saturating_add(1);

    /// The bit time of `rate` bits per second (for example 16 MHz / 139 for a UART with BRR = 139).
    #[must_use]
    pub const fn from_rate(rate: Freq) -> Self {
        Self { rate }
    }

    /// `cycles` periods of `clock` per bit (dividers, prescalers).
    ///
    /// # Errors
    /// [`FreqError::Overflow`] if the exact rate no longer fits 64-bit numerator and denominator (see
    /// [`Freq::checked_div`]).
    pub fn of_clock(clock: Freq, cycles: NonZeroU32) -> Result<Self, FreqError> {
        clock
            .checked_div(NonZeroU64::from(cycles))
            .map(|rate| Self { rate })
    }

    /// `bits` × the bit time, 128-bit, rounded once; `None` if it exceeds the `SimDuration` range.
    #[must_use]
    pub fn span(&self, bits: u64) -> Option<SimDuration> {
        self.span_parts(u128::from(bits), NonZeroU64::MIN)
    }

    /// `t0 + span(bit)`: positions never accumulate rounding; `None` if the instant exceeds the `Instant` range.
    #[must_use]
    pub fn at(&self, t0: Instant, bit: u64) -> Option<Instant> {
        self.at_fraction(t0, bit, 0, NonZeroU64::MIN)
    }

    /// `t0 + (n + num/den)` bit times (½ bit: `num` = 1, `den` = 2), exact as a fraction and rounded once like
    /// [`BitTime::span`], so a receiver computing t0 = now − ½ bit reproduces the sender's rounding; `None` if the
    /// instant exceeds the `Instant` range.
    #[must_use]
    pub fn at_fraction(&self, t0: Instant, n: u64, num: u64, den: NonZeroU64) -> Option<Instant> {
        // n × den ≤ (2^64 − 1)^2, so adding a 64-bit `num` cannot overflow.
        let parts = u128::from(n) * u128::from(den.get()) + u128::from(num);
        t0.checked_add(self.span_parts(parts, den)?)
    }

    /// `parts / per_bit` bit times, rounded up to whole picoseconds; `None` past the `SimDuration` range.
    pub(crate) fn span_parts(&self, parts: u128, per_bit: NonZeroU64) -> Option<SimDuration> {
        // Not zero: `per_bit` and the numerator of a frequency are not.
        let divisor = u128::from(per_bit.get()) * u128::from(self.rate.num());
        parts
            .checked_mul(u128::from(self.rate.den()))
            .and_then(|x| x.checked_mul(PS_PER_S))
            .map(|x| x.div_ceil(divisor))
            .and_then(|ps| u64::try_from(ps).ok())
            .map(SimDuration::from_ps)
    }

    /// The index of the half bit that contains the instant `elapsed` after the first bit's start: the largest
    /// `h` with `span_parts(h, 2) ≤ elapsed`. Exact: `span_parts` rounds up, so `elapsed ≥ ⌈x⌉` exactly when
    /// `elapsed ≥ x`, that is `h = ⌊2 × num × elapsed / (10^12 × den)⌋`.
    pub(crate) fn half_at(&self, elapsed: SimDuration) -> u128 {
        // num × elapsed < 2^128; 10^12 / 2 is a whole number.
        u128::from(self.rate.num()) * u128::from(elapsed.as_ps())
            / (PS_PER_S / 2 * u128::from(self.rate.den()))
    }
}

/// By duration, exact: `a.den × b.num` vs `b.den × a.num` (the duration is `den / num` seconds).
impl Ord for BitTime {
    fn cmp(&self, other: &Self) -> Ordering {
        let a = u128::from(self.rate.den()) * u128::from(other.rate.num());
        let b = u128::from(other.rate.den()) * u128::from(self.rate.num());
        a.cmp(&b)
    }
}

impl PartialOrd for BitTime {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Equal durations, consistent with [`Ord`].
impl PartialEq for BitTime {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for BitTime {}

#[cfg(test)]
#[path = "bit_time_tests.rs"]
mod tests;
