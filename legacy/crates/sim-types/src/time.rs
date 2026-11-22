//! Simulated time: absolute instants and durations in picoseconds.
//!
//! An [`Instant`] is a point and a [`SimDuration`] a span. The operators saturate past the range: a sum past
//! [`Instant::MAX`] is `Instant::MAX`, an instant that never comes, and a difference below zero is
//! [`Instant::ZERO`] or [`SimDuration::ZERO`]. The `checked_*` methods return `None` there instead.
//!
//! ```
//! use sim_types::{Instant, SimDuration};
//!
//! let start = Instant::from_ps(1_000);
//! let end = start + SimDuration::from_ps(500);
//! assert_eq!(end - start, SimDuration::from_ps(500));
//! assert_eq!(Instant::MAX + SimDuration::from_ps(1), Instant::MAX);
//! assert_eq!(Instant::MAX.checked_add(SimDuration::from_ps(1)), None);
//! ```

use core::ops::{Add, Sub};

/// An absolute instant of simulated time in picoseconds since machine start.
///
/// The global ordering axis for events across clock domains. `u64` picoseconds cover about 213 days.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct Instant(u64);

/// A span of simulated time in picoseconds.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct SimDuration(u64);

impl Instant {
    /// Machine start.
    pub const ZERO: Self = Self(0);
    /// The latest representable instant: an instant that never comes.
    pub const MAX: Self = Self(u64::MAX);

    /// Creates an instant from picoseconds since machine start.
    #[must_use]
    pub const fn from_ps(ps: u64) -> Self {
        Self(ps)
    }

    /// Picoseconds since machine start.
    #[must_use]
    pub const fn as_ps(self) -> u64 {
        self.0
    }

    /// `self + d`, or `None` if the result is not representable.
    #[must_use]
    pub const fn checked_add(self, d: SimDuration) -> Option<Self> {
        match self.0.checked_add(d.0) {
            Some(ps) => Some(Self(ps)),
            None => None,
        }
    }

    /// `self - d`, or `None` if the result lies before machine start.
    #[must_use]
    pub const fn checked_sub(self, d: SimDuration) -> Option<Self> {
        match self.0.checked_sub(d.0) {
            Some(ps) => Some(Self(ps)),
            None => None,
        }
    }

    /// The duration from `earlier` to `self`, or `None` if `earlier` is later than `self`.
    #[must_use]
    pub const fn checked_since(self, earlier: Self) -> Option<SimDuration> {
        match self.0.checked_sub(earlier.0) {
            Some(ps) => Some(SimDuration(ps)),
            None => None,
        }
    }
}

/// `self + d`, saturating at [`Instant::MAX`].
impl Add<SimDuration> for Instant {
    type Output = Self;

    fn add(self, d: SimDuration) -> Self {
        Self(self.0.saturating_add(d.0))
    }
}

/// `self - d`, saturating at [`Instant::ZERO`].
impl Sub<SimDuration> for Instant {
    type Output = Self;

    fn sub(self, d: SimDuration) -> Self {
        Self(self.0.saturating_sub(d.0))
    }
}

/// The duration from `earlier` to `self`, saturating at [`SimDuration::ZERO`] when `earlier` is later.
impl Sub for Instant {
    type Output = SimDuration;

    fn sub(self, earlier: Self) -> SimDuration {
        SimDuration(self.0.saturating_sub(earlier.0))
    }
}

impl SimDuration {
    /// No time.
    pub const ZERO: Self = Self(0);

    /// Creates a duration from picoseconds.
    #[must_use]
    pub const fn from_ps(ps: u64) -> Self {
        Self(ps)
    }

    /// Creates a duration from nanoseconds, or `None` if not representable.
    #[must_use]
    pub const fn from_ns(ns: u64) -> Option<Self> {
        match ns.checked_mul(1_000) {
            Some(ps) => Some(Self(ps)),
            None => None,
        }
    }

    /// Length in picoseconds.
    #[must_use]
    pub const fn as_ps(self) -> u64 {
        self.0
    }

    /// `self + other`, or `None` if not representable.
    #[must_use]
    pub const fn checked_add(self, other: Self) -> Option<Self> {
        match self.0.checked_add(other.0) {
            Some(ps) => Some(Self(ps)),
            None => None,
        }
    }

    /// `self - other`, or `None` if `other` is longer than `self`.
    #[must_use]
    pub const fn checked_sub(self, other: Self) -> Option<Self> {
        match self.0.checked_sub(other.0) {
            Some(ps) => Some(Self(ps)),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONGEST: SimDuration = SimDuration::from_ps(u64::MAX);

    #[test]
    fn instant_round_trips_picoseconds() {
        assert_eq!(Instant::from_ps(42).as_ps(), 42);
        assert_eq!(Instant::ZERO.as_ps(), 0);
        assert_eq!(Instant::MAX.as_ps(), u64::MAX);
    }

    #[test]
    fn adding_a_duration_moves_the_instant() {
        let t = Instant::from_ps(10).checked_add(SimDuration::from_ps(5));
        assert_eq!(t, Some(Instant::from_ps(15)));
    }

    #[test]
    fn adding_past_the_end_is_none() {
        assert_eq!(Instant::MAX.checked_add(SimDuration::from_ps(1)), None);
    }

    #[test]
    fn subtracting_a_duration_moves_the_instant_back() {
        let t = Instant::from_ps(15).checked_sub(SimDuration::from_ps(5));
        assert_eq!(t, Some(Instant::from_ps(10)));
        assert_eq!(
            Instant::from_ps(5).checked_sub(SimDuration::from_ps(5)),
            Some(Instant::ZERO)
        );
    }

    #[test]
    fn subtracting_before_machine_start_is_none() {
        assert_eq!(Instant::ZERO.checked_sub(SimDuration::from_ps(1)), None);
        assert_eq!(
            Instant::from_ps(3).checked_sub(SimDuration::from_ps(4)),
            None
        );
    }

    #[test]
    fn since_gives_the_duration_between_instants() {
        let d = Instant::from_ps(15).checked_since(Instant::from_ps(10));
        assert_eq!(d, Some(SimDuration::from_ps(5)));
    }

    #[test]
    fn since_a_later_instant_is_none() {
        assert_eq!(Instant::from_ps(1).checked_since(Instant::from_ps(2)), None);
    }

    #[test]
    fn adding_a_duration_is_exact_in_range() {
        assert_eq!(
            Instant::from_ps(10) + SimDuration::from_ps(5),
            Instant::from_ps(15)
        );
        assert_eq!(
            Instant::from_ps(u64::MAX - 1) + SimDuration::from_ps(1),
            Instant::MAX
        );
    }

    #[test]
    fn adding_past_the_end_saturates_at_max() {
        assert_eq!(Instant::MAX + SimDuration::from_ps(1), Instant::MAX);
        assert_eq!(Instant::from_ps(2) + LONGEST, Instant::MAX);
    }

    #[test]
    fn subtracting_a_duration_is_exact_in_range() {
        assert_eq!(
            Instant::from_ps(15) - SimDuration::from_ps(5),
            Instant::from_ps(10)
        );
        assert_eq!(Instant::from_ps(5) - SimDuration::from_ps(5), Instant::ZERO);
    }

    #[test]
    fn subtracting_before_machine_start_saturates_at_zero() {
        assert_eq!(Instant::ZERO - SimDuration::from_ps(1), Instant::ZERO);
        assert_eq!(Instant::from_ps(3) - LONGEST, Instant::ZERO);
    }

    #[test]
    fn the_difference_of_instants_is_exact_in_range() {
        assert_eq!(
            Instant::from_ps(15) - Instant::from_ps(10),
            SimDuration::from_ps(5)
        );
        assert_eq!(Instant::MAX - Instant::ZERO, LONGEST);
    }

    #[test]
    fn the_difference_to_a_later_instant_saturates_at_zero() {
        assert_eq!(Instant::from_ps(1) - Instant::from_ps(2), SimDuration::ZERO);
        assert_eq!(Instant::ZERO - Instant::MAX, SimDuration::ZERO);
    }

    #[test]
    fn durations_from_nanoseconds_are_exact() {
        assert_eq!(SimDuration::from_ns(3), Some(SimDuration::from_ps(3_000)));
        assert_eq!(SimDuration::from_ns(u64::MAX), None);
    }

    #[test]
    fn durations_add_with_overflow_check() {
        let one = SimDuration::from_ps(1);
        assert_eq!(one.checked_add(one), Some(SimDuration::from_ps(2)));
        assert_eq!(LONGEST.checked_add(one), None);
        assert_eq!(SimDuration::ZERO.as_ps(), 0);
    }

    #[test]
    fn durations_subtract_with_underflow_check() {
        let two = SimDuration::from_ps(2);
        assert_eq!(
            two.checked_sub(SimDuration::from_ps(1)),
            Some(SimDuration::from_ps(1))
        );
        assert_eq!(two.checked_sub(two), Some(SimDuration::ZERO));
        assert_eq!(SimDuration::ZERO.checked_sub(SimDuration::from_ps(1)), None);
    }
}
