//! Time: world instants and durations in picoseconds, a core's cycle line, frequencies, and the clock that converts
//! between them.
//!
//! A point minus a point is an amount and a point plus an amount is a point; nothing else compiles. The operators
//! saturate at the ends of the `u64` range: an instant or a cycle past the end is the last one, which never comes.
//!
//! ```
//! use sim::time::{Clock, CycleAt, CycleCount, Freq, Instant};
//!
//! let start = CycleAt::new(10);
//! assert_eq!(start + CycleCount::new(5) - start, CycleCount::new(5));
//! let clock = Clock::new(Freq::from_hz(4).expect("4 Hz is a frequency")).expect("a clock of 4 Hz");
//! assert_eq!(clock.after(Instant::from_ps(0), CycleCount::new(1)), Some(Instant::from_ps(250_000_000_000)));
//! assert_eq!(clock.cycle_at_or_after(Instant::from_ps(1)), CycleAt::new(1));
//! ```

use core::num::NonZeroU64;
use core::ops::{Add, Sub};

/// World ticks per second: a tick is 1 ps.
const TICKS_PER_SECOND: u64 = 1_000_000_000_000;

/// A point in world time, in ticks of 1 ps since the machine started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(u64);

/// An amount of world time, in ticks of 1 ps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimDuration(u64);

/// A point on a core's cycle line: the number of cycles since the core started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CycleAt(u64);

/// An amount of cycles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CycleCount(u64);

/// A nonzero amount of cycles: the static cost of an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cycles1(NonZeroU64);

impl Instant {
    /// The last instant, where the operators saturate: it never comes.
    pub const MAX: Self = Self(u64::MAX);

    /// The instant `ps` ticks after the machine started.
    #[must_use]
    pub const fn from_ps(ps: u64) -> Self {
        Self(ps)
    }

    /// The ticks since the machine started.
    #[must_use]
    pub const fn as_ps(self) -> u64 {
        self.0
    }
}

impl SimDuration {
    /// The duration of `ps` ticks.
    #[must_use]
    pub const fn from_ps(ps: u64) -> Self {
        Self(ps)
    }

    /// The ticks of the duration.
    #[must_use]
    pub const fn as_ps(self) -> u64 {
        self.0
    }
}

impl CycleAt {
    /// The start of the cycle line.
    pub const ZERO: Self = Self(0);

    /// The point `cycles` cycles after the core started.
    #[must_use]
    pub const fn new(cycles: u64) -> Self {
        Self(cycles)
    }

    /// The cycles since the core started.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl CycleCount {
    /// No cycles.
    pub const ZERO: Self = Self(0);

    /// The amount of `cycles` cycles.
    #[must_use]
    pub const fn new(cycles: u64) -> Self {
        Self(cycles)
    }

    /// The number of cycles.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl Cycles1 {
    /// One cycle.
    pub const ONE: Self = Self(NonZeroU64::MIN);

    /// The amount of `cycles` cycles, or `None` for 0.
    #[must_use]
    pub const fn new(cycles: u64) -> Option<Self> {
        match NonZeroU64::new(cycles) {
            Some(n) => Some(Self(n)),
            None => None,
        }
    }

    /// The number of cycles, at least 1.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

impl From<Instant> for u64 {
    fn from(instant: Instant) -> Self {
        instant.as_ps()
    }
}

impl From<SimDuration> for u64 {
    fn from(duration: SimDuration) -> Self {
        duration.as_ps()
    }
}

impl From<CycleAt> for u64 {
    fn from(cycle: CycleAt) -> Self {
        cycle.get()
    }
}

impl From<CycleCount> for u64 {
    fn from(count: CycleCount) -> Self {
        count.get()
    }
}

impl From<Cycles1> for u64 {
    fn from(count: Cycles1) -> Self {
        count.get()
    }
}

impl From<NonZeroU64> for Cycles1 {
    fn from(cycles: NonZeroU64) -> Self {
        Self(cycles)
    }
}

impl From<Cycles1> for CycleCount {
    fn from(count: Cycles1) -> Self {
        Self(count.get())
    }
}

/// `self + d`, saturating at the last instant.
impl Add<SimDuration> for Instant {
    type Output = Self;

    fn add(self, d: SimDuration) -> Self {
        Self(self.0.saturating_add(d.0))
    }
}

/// The duration from `earlier` to `self`, 0 if `earlier` is later.
impl Sub for Instant {
    type Output = SimDuration;

    fn sub(self, earlier: Self) -> SimDuration {
        SimDuration(self.0.saturating_sub(earlier.0))
    }
}

/// `self + n`, saturating at the last cycle.
impl Add<CycleCount> for CycleAt {
    type Output = Self;

    fn add(self, n: CycleCount) -> Self {
        Self(self.0.saturating_add(n.0))
    }
}

/// The cycles from `earlier` to `self`, 0 if `earlier` is later.
impl Sub for CycleAt {
    type Output = CycleCount;

    fn sub(self, earlier: Self) -> CycleCount {
        CycleCount(self.0.saturating_sub(earlier.0))
    }
}

/// The sum, saturating at the largest amount.
impl Add for CycleCount {
    type Output = Self;

    fn add(self, n: Self) -> Self {
        Self(self.0.saturating_add(n.0))
    }
}

/// A clock frequency: 1 Hz to 10^12 Hz, one cycle per world tick at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Freq(u64);

impl Freq {
    /// The lowest frequency, 1 Hz.
    pub const MIN: Self = Self(1);
    /// The highest frequency, 10^12 Hz: one cycle per world tick.
    pub const MAX: Self = Self(TICKS_PER_SECOND);

    /// The frequency of `hz` hertz.
    ///
    /// # Errors
    /// [`FreqOutOfRange`] for 0 Hz and above 10^12 Hz.
    pub const fn from_hz(hz: u64) -> Result<Self, FreqOutOfRange> {
        if hz >= Self::MIN.0 && hz <= Self::MAX.0 {
            Ok(Self(hz))
        } else {
            Err(FreqOutOfRange(hz))
        }
    }

    /// The frequency in hertz.
    #[must_use]
    pub const fn hz(self) -> u64 {
        self.0
    }
}

impl From<Freq> for u64 {
    fn from(freq: Freq) -> Self {
        freq.hz()
    }
}

/// A frequency outside 1 Hz to 10^12 Hz, in hertz.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} Hz is outside 1 Hz to 10^12 Hz")]
pub struct FreqOutOfRange(pub u64);

/// A core's clock: the instant `n` cycles after a start is `n` periods after it, a period a whole number of
/// picoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Clock {
    /// The picoseconds of a cycle, at least 1.
    period: u64,
}

impl Clock {
    /// The clock of frequency `freq`.
    ///
    /// ```
    /// use sim::time::{Clock, CycleCount, Freq, Instant, PeriodNotWhole};
    ///
    /// let clock = Clock::new(Freq::from_hz(160_000_000)?)?;
    /// assert_eq!(clock.after(Instant::from_ps(0), CycleCount::new(2)), Some(Instant::from_ps(12_500)));
    /// let f = Freq::from_hz(48_000_000)?;
    /// assert_eq!(Clock::new(f), Err(PeriodNotWhole(f)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`PeriodNotWhole`] for a frequency whose period isn't a whole number of picoseconds (48 MHz, 120 MHz): until
    /// such a clock is defined, a machine refuses it.
    pub const fn new(freq: Freq) -> Result<Self, PeriodNotWhole> {
        if TICKS_PER_SECOND.is_multiple_of(freq.0) {
            Ok(Self {
                period: TICKS_PER_SECOND / freq.0,
            })
        } else {
            Err(PeriodNotWhole(freq))
        }
    }

    /// The instant `cycles` periods after `start`; `None` past the last instant.
    #[must_use]
    pub fn after(self, start: Instant, cycles: CycleCount) -> Option<Instant> {
        cycles
            .0
            .checked_mul(self.period)
            .and_then(|ticks| start.0.checked_add(ticks))
            .map(Instant)
    }

    /// The first cycle whose edge is at or after `instant`, `ceil(t / period)`: at most `t`, since a period is at least
    /// one tick.
    #[must_use]
    pub const fn cycle_at_or_after(self, instant: Instant) -> CycleAt {
        CycleAt(instant.0.div_ceil(self.period))
    }
}

/// A frequency whose period isn't a whole number of picoseconds, which a [`Clock`] refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the period of {0:?} isn't a whole number of picoseconds")]
pub struct PeriodNotWhole(pub Freq);
