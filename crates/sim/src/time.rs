//! Time: world instants and durations in picoseconds, frequencies, and clocks: their edges, the cycles between them,
//! and every conversion between an instant and an edge.
//!
//! A point minus a point is an amount and a point plus an amount is a point; nothing else compiles. The operators
//! saturate at the ends of the `u64` range: an instant or a cycle past the end is the last one, which never comes.
//!
//! ```
//! use sim::time::{Clock, CycleAt, CycleCount, Freq, Instant};
//!
//! let start = CycleAt::new(10);
//! assert_eq!(start + CycleCount::new(5) - start, CycleCount::new(5));
//! let clock = Clock::new(Freq::from_hz(4).expect("4 Hz is a frequency"), Instant::from_ps(0));
//! assert_eq!(clock.edge(CycleAt::new(1)), Some(Instant::from_ps(250_000_000_000)));
//! assert_eq!(clock.first_at_or_after(Instant::from_ps(1)), CycleAt::new(1));
//! ```
//!
//! # How a clock is exact
//! - **The period** of a frequency `f` is `10^12 / f` ps, a fraction reduced by `gcd(10^12, f)`: 160 MHz is
//!   6 250 / 1, 48 MHz 62 500 / 3, 120 MHz 25 000 / 3, 32.768 kHz 244 140 625 / 8.
//! - **Edge `n`**, from 0, falls exactly at edge 0 plus `n` periods, a rational number of picoseconds; edge 0 of
//!   [`Clock::new`] falls at its anchor.
//! - **An edge is at its instant**: its exact value rounded up to a whole picosecond, once, never a rounded edge plus a
//!   rounded period. Every comparison of an instant with an edge compares instants, on one integer time line:
//!   [`Clock::first_at_or_after`] is the first edge whose instant is at or after `t` (a run's end),
//!   [`Clock::edges_through`] the edges after edge 0 whose instants are at or before `t` (a count up to `t`). So the
//!   functions agree with each other: an edge's instant leads back to the edge, and nothing scheduled on an edge
//!   happens before it has fallen. A comparison is off by less than a picosecond from the exact edge, which no firmware
//!   observes: counted at or before a whole `t`, rounding up is exact; at or after `t`, an edge between two picoseconds
//!   counts at its instant, up to a picosecond after it falls. 48 MHz from 0, in ps:
//!
//! ```text
//!  edge n                   0      1              2              3
//!  falls at                 0      20 833 + 1/3   41 666 + 2/3   62 500
//!  edge(n)                  0      20 834         41 667         62 500
//!
//!  t                        20 833   20 834   41 666   41 667   62 499   62 500
//!  first_at_or_after(t)     1        1        2        2        3        3
//!  edges_through(t)         0        1        1        2        2        3
//! ```
//!
//! - **A divided clock** ([`Clock::divided`]) keeps its source's grid: its edge `m` is its source's edge
//!   `phase + m × k`, the same exact fraction, so a divider started at any edge stays on its source's phase.
//! - **Renumbering** ([`Clock::renumbered`]) a clock from its edge `j` gives the same edges with `j` as 0, exactly:
//!   with edge `j` at `q + r / den` (`q` whole picoseconds, `r < den`), the renumbered clock's anchor is `q` and its
//!   offset `r / den`, so its numbers stay small however far `j` lies. The core's segment, its cycles since its
//!   clock's last change, so starts at the segment's first cycle ([`Budget`](crate::Budget)). From an edge past the
//!   last instant, the renumbered clock has no edge with an instant.
//! - **The fields.** The anchor is an [`Instant`]; the offset lies below the denominator; the period is its whole
//!   picoseconds and a remainder below the denominator; the denominator is at most 10^12, below 2^40.
//!   [`Clock::divided`] reduces the period and the offset by their gcd with the denominator, and [`Clock::renumbered`]
//!   keeps them reduced (a divisor of the period's numerator and the denominator divides the new offset where it
//!   divided the old), so equal edges with equal numbering are equal fields, which the derived `PartialEq` and `Hash`
//!   compare. A period past `2^64` ps, from a divided clock's product past the range, keeps only edge 0's instant:
//!   such clocks are equal where their edge 0's instants are.
//! - **No division per edge.** At denominator 1, as at 160 MHz, an edge's instant is a multiplication and an addition,
//!   after one comparison of the denominator. At another, the clock holds the reciprocal of its denominator, computed
//!   where the denominator is made and kept by [`Clock::renumbered`]: the part of a picosecond is a multiplication, a
//!   multiply-high by the reciprocal, one correction, and the rounding up, exact. A 128-bit division remains only
//!   where `n × rem` passes 2^64, the remainder's product. [`Clock::first_at_or_after`] and [`Clock::edges_through`]
//!   divide by the period's numerator once per call, a run's end or a model's wake-up, never per access.
//! - **Saturation:** an edge past the last instant is `None`, and the operators of [`Instant`] and [`CycleAt`]
//!   saturate.
//!
//! # Decisions
//! - Clocks have a rational period and an anchor. Why: exact derived clocks that keep their source's phase; a clock mux
//!   over unanchored clocks restarted their grids (`FAILED_APPROACHES.md`, "A clock mux over unanchored helper forms").
//! - An edge is at its instant, its exact value rounded up, and every comparison is between instants, or gives what one
//!   between instants does. Why: one integer time line, whose functions agree with each other; exact comparisons broke
//!   the round trip (`first_at_or_after(edge(n))` was `n + 1` for an edge between two picoseconds); the error is under a
//!   picosecond. A count at a core's cycle compares exact values (`Ratio`), only for the pairs of clocks where that is
//!   the same (specs/architecture/signals.md, "A count at an access").
//! - The constants of a conversion are computed once per clock, the reciprocal with the denominator, not per
//!   conversion. Why: a `u128` division per conversion (`FAILED_APPROACHES.md`, "A u128 division per clock
//!   conversion").
//! - `renumbered` and `divided(k, phase)`, which can't fail. Why: Rust's naming, `from_` names a constructor; a divider
//!   with a nonzero `k` has a clock for every phase.
//! - Every conversion between an instant and an edge is a function of this module, integer, the same on every host.
//!   Why: the previous implementation's clock bugs were time arithmetic spread over its models.

use core::num::NonZeroU64;
use core::ops::{Add, Sub};

mod access;

pub(crate) use access::Ratio;
pub use access::{AccessInstant, CoreClock};

/// World ticks per second: a tick is 1 ps.
const TICKS_PER_SECOND: u64 = 1_000_000_000_000;

/// A point in world time, in ticks of 1 ps since the machine started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(u64);

/// An amount of world time, in ticks of 1 ps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimDuration(u64);

/// An edge of a clock, by its number: edge `n` is `n` cycles after the clock's edge 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CycleAt(u64);

/// An amount of a clock's cycles, from one of its edges to a later one.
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
    /// A clock's edge 0.
    pub const ZERO: Self = Self(0);

    /// The edge `cycles` cycles after edge 0.
    #[must_use]
    pub const fn new(cycles: u64) -> Self {
        Self(cycles)
    }

    /// The cycles from edge 0 to this edge: its number.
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

/// A clock: its edges in world time, an exact rational period apart.
///
/// Edge `n`, from 0, falls exactly at edge 0 plus `n` periods; edge 0 of [`Clock::new`] falls at its anchor. An edge
/// is at its instant, its exact value rounded up to a whole picosecond, and every comparison of an instant with an
/// edge compares instants: an edge's instant leads back to the edge, and nothing scheduled on an edge happens before
/// the edge has fallen. The period of a
/// frequency `f` is `10^12 / f` picoseconds as an exact fraction: 48 MHz has a period of 62 500 / 3 ps, so its edge 1
/// falls at 20 833 + 1/3 ps and its instant is 20 834 ps. A divided clock keeps its source's grid: its edges are every
/// `k`-th edge of the source. Two clocks are equal where their edges and their numbering are. Every conversion
/// between an instant and an edge goes through a clock.
///
/// ```
/// use core::num::NonZeroU64;
/// use sim::time::{Clock, CycleAt, CycleCount, Freq, Instant};
///
/// let clock = Clock::new(Freq::from_hz(48_000_000)?, Instant::from_ps(0));
/// assert_eq!(clock.edge(CycleAt::new(1)), Some(Instant::from_ps(20_834)));
/// assert_eq!(clock.edge(CycleAt::new(3)), Some(Instant::from_ps(62_500)));
/// // Edge 1 falls at 20 833 + 1/3 ps, and is at its instant, 20 834 ps.
/// assert_eq!(clock.first_at_or_after(Instant::from_ps(20_834)), CycleAt::new(1));
/// assert_eq!(clock.first_at_or_after(Instant::from_ps(20_835)), CycleAt::new(2));
/// assert_eq!(clock.edges_through(Instant::from_ps(62_499)), CycleCount::new(2));
/// assert_eq!(clock.edges_through(Instant::from_ps(62_500)), CycleCount::new(3));
/// let half = clock.divided(NonZeroU64::new(2).ok_or("2 is not 0")?, CycleAt::new(1));
/// assert_eq!(half.edge(CycleAt::new(1)), clock.edge(CycleAt::new(3)));
/// let run = clock.renumbered(CycleAt::new(3));
/// assert_eq!(run.edge(CycleAt::new(1)), clock.edge(CycleAt::new(4)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Clock {
    /// Edge 0's whole picoseconds: where it falls, less `offset / den` ps.
    anchor: Instant,
    /// Edge 0's part of a picosecond past `anchor`, in `den`ths: below `den`.
    offset: u64,
    /// The period's whole picoseconds, at least 1.
    whole: u64,
    /// The period's part of a picosecond past `whole`, in `den`ths: below `den`.
    rem: u64,
    /// The denominator of `offset` and `rem`, 1 to 10^12. The period's numerator, `whole × den + rem`, `den`, and
    /// `offset` have no common divisor above 1, so that equal edges with equal numbering are equal fields.
    den: u64,
    /// `floor((2^64 - 1) / den)`, by which a multiply-high divides by `den` ([`Clock::quotient`]).
    reciprocal: u64,
}

impl Clock {
    /// The clock of no edge with an instant, the one value of every clock whose edge 0 lies past the last instant, since
    /// their edges' instants are equal, none: edge 0 at `2^64 - 1/2` ps, its period that of [`Clock::saturated`].
    const PAST: Self = Self::of(Instant::MAX, 1, (u64::MAX, 1), 2);

    /// The whole picoseconds, the part, and the denominator of a period past the range ([`Clock::saturated`]).
    const SATURATED: (u64, u64, u64) = (u64::MAX, 1, 2);

    /// The clock of frequency `freq` whose edge 0 falls at `anchor`.
    #[must_use]
    pub const fn new(freq: Freq, anchor: Instant) -> Self {
        // The period 10^12 / f ps, reduced.
        let divisor = gcd(TICKS_PER_SECOND, freq.0);
        let (num, den) = (TICKS_PER_SECOND / divisor, freq.0 / divisor);
        Self::of(anchor, 0, (num / den, num % den), den)
    }

    /// The instant of edge `n`: edge 0 plus `n` periods, exactly, rounded up to a whole picosecond; `None` past the
    /// last instant.
    #[must_use]
    #[inline]
    pub fn edge(self, n: CycleAt) -> Option<Instant> {
        // anchor + n × whole + ceil((offset + n × rem) / den); at denominator 1, offset and rem are 0.
        let whole = n.0.checked_mul(self.whole)?;
        // #[gamma::skip(cond.always_false, reason = "the fast path at denominator 1, whose general path gives the same")]
        // #[gamma::skip(literal.int_decrement, reason = "the fast path at denominator 1, whose general path gives the same")]
        let ps = if self.den == 1 {
            whole
        } else {
            whole.checked_add(self.part(n.0))?
        };
        self.anchor.0.checked_add(ps).map(Instant)
    }

    /// The first edge whose instant is at or after `t`: edge 0 for an instant at or before edge 0's.
    #[must_use]
    pub fn first_at_or_after(self, t: Instant) -> CycleAt {
        // The edges whose instants lie before `t`: edge 0 where its instant does, and the edges after it through t - 1.
        match (t.0.checked_sub(1), self.edge(CycleAt::ZERO)) {
            (Some(before), Some(zero)) if zero.0 <= before => {
                CycleAt(self.edges_through(Instant(before)).0 + 1)
            }
            _ => CycleAt::ZERO,
        }
    }

    /// The edges after edge 0 whose instants are at or before `t`: the clock's cycles up to `t`.
    #[must_use]
    pub fn edges_through(self, t: Instant) -> CycleCount {
        // An instant rounded up is at or before a whole `t` exactly where the edge's exact value is: the edges `n` from
        // 1 with `offset + n × num` at or below `(t - anchor) × den`, one division by the numerator.
        let Some(after) = t.0.checked_sub(self.anchor.0) else {
            // #[gamma::skip(return_value.default, reason = "CycleCount::ZERO is the default")]
            return CycleCount::ZERO;
        };
        // #[gamma::skip(cond.always_false, reason = "the fast path at denominator 1, whose general path gives the same")]
        // #[gamma::skip(literal.int_decrement, reason = "the fast path at denominator 1, whose general path gives the same")]
        if self.den == 1 {
            return CycleCount(after / self.whole);
        }
        let num = u128::from(self.whole) * u128::from(self.den) + u128::from(self.rem);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "at most `after`: a period is at least 1 ps"
        )]
        let edges = (u128::from(after) * u128::from(self.den))
            .checked_sub(u128::from(self.offset))
            .map_or(0, |span| span / num) as u64;
        CycleCount(edges)
    }

    /// The clock of every `k`-th edge of this one from its edge `phase`: its edge `m` is this one's edge
    /// `phase + m × k`.
    #[must_use]
    pub fn divided(self, k: NonZeroU64, phase: CycleAt) -> Self {
        let start = self.renumbered(phase);
        let num = (u128::from(start.whole) * u128::from(start.den) + u128::from(start.rem))
            .checked_mul(u128::from(k.get()));
        Self::reduced(start.anchor, start.offset, num, start.den)
    }

    /// The same edges, numbered from edge `n` as edge 0.
    #[must_use]
    pub fn renumbered(self, n: CycleAt) -> Self {
        // Edge `n` falls at anchor + n × whole + (offset + n × rem) / den. The period stays, so does its reduction: a
        // divisor of the numerator and the denominator divides the new offset exactly where it divided the old.
        let (part, offset) =
            self.div_rem(u128::from(n.0) * u128::from(self.rem) + u128::from(self.offset));
        let anchor = (u128::from(n.0) * u128::from(self.whole) + u128::from(self.anchor.0))
            .checked_add(part)
            .and_then(|ps| u64::try_from(ps).ok());
        match anchor {
            Some(anchor) if anchor < u64::MAX || offset == 0 => Self {
                anchor: Instant(anchor),
                offset,
                ..self
            },
            _ => Self::PAST,
        }
    }

    /// The instant half a period after edge `n`, the exact value rounded up: where a signal that rises at each edge
    /// falls again. `None` past the last instant, and for a period past the range, whose length [`Clock::saturated`]
    /// dropped.
    pub(crate) fn half_after(self, n: CycleAt) -> Option<Instant> {
        if (self.whole, self.rem, self.den) == Self::SATURATED {
            return None;
        }
        // anchor + (offset + num / 2) / den, over the denominator 2 × den.
        let start = self.renumbered(n);
        let num = u128::from(self.whole) * u128::from(self.den) + u128::from(self.rem);
        let ps = (num + 2 * u128::from(start.offset)).div_ceil(2 * u128::from(self.den));
        u64::try_from(u128::from(start.anchor.0) + ps)
            .ok()
            .map(Instant)
    }

    /// The first edge from edge `n` on after which the signal that rises at each edge and falls half a period later is
    /// low for a picosecond, where it is high from edge `n` on; `None` where it stays high for ever.
    ///
    /// From 2 ps on, each period shows its fall. Below, with a period of `1 + rem / den` ps, an edge `u / den` ps
    /// before the instant it rounds up to is followed by a fall 1 ps after that instant, where the next edge rounds up
    /// to the same one unless `u < rem`; and each edge has `rem` less to its instant than the one before it.
    pub(crate) fn shown_fall(self, n: CycleAt) -> Option<CycleAt> {
        if self.whole > 1 {
            return Some(n);
        }
        let skipped = self
            .renumbered(n)
            .short_of_instant()
            .checked_div(self.rem)?;
        n.0.checked_add(skipped).map(CycleAt)
    }

    /// The first edge from edge `n` on from which that signal is high, where it is low before edge `n`; past the last
    /// number, that one, which has no instant. Below a period of 2 ps, a fall rounds up to its edge's own instant where
    /// `u` is half a period or more; each edge of a period of 1 ps falls at its instant, so `u` is 0.
    pub(crate) fn shown_rise(self, n: CycleAt) -> CycleAt {
        // #[gamma::skip(logical.or_remove_right, reason = "with a period of 1 ps, no edge is short of its instant, so the count below is 0")]
        if self.whole > 1 || self.rem == 0 {
            return n;
        }
        let past = 2 * self.renumbered(n).short_of_instant();
        let skipped = past
            .checked_sub(self.den + self.rem)
            .map_or(0, |past| past / (2 * self.rem) + 1);
        CycleAt(n.0.saturating_add(skipped))
    }

    /// The time from edge 0's exact value to its instant, in `den`ths of a picosecond.
    const fn short_of_instant(self) -> u64 {
        (self.den - self.offset) % self.den
    }

    /// The clock of edge 0 at `anchor + offset / den` ps and a period of `whole + rem / den` ps, with the reciprocal
    /// of `den`.
    const fn of(anchor: Instant, offset: u64, (whole, rem): (u64, u64), den: u64) -> Self {
        Self {
            anchor,
            offset,
            whole,
            rem,
            den,
            reciprocal: u64::MAX / den,
        }
    }

    /// The clock of edge 0 at `anchor + offset / den` ps and a period of `num / den` ps (`None` past `u128`), the three
    /// divided by their gcd; a period past the range, [`Clock::saturated`]. From [`Clock::PAST`]'s edge 0 it is
    /// [`Clock::PAST`]: `k` of its periods are `2^64 - 1/2` ps or more, which saturate to that.
    fn reduced(anchor: Instant, offset: u64, num: Option<u128>, den: u64) -> Self {
        let Some((whole, rem)) = num.map(|num| wide_div_rem(num, den)) else {
            return Self::saturated(anchor, offset);
        };
        // gcd(num, den) is gcd(rem, den), and dividing both keeps the whole picoseconds.
        let divisor = gcd(gcd(rem, den), offset);
        match u64::try_from(whole) {
            Ok(whole) => Self::of(
                anchor,
                offset / divisor,
                (whole, rem / divisor),
                den / divisor,
            ),
            Err(_) => Self::saturated(anchor, offset),
        }
    }

    /// The clock whose edge 0 falls at `anchor` and a part of a picosecond, `offset` above 0 where it has one, and whose
    /// period passes the range, 2^64 ps or more: no edge after edge 0 has an instant from any edge 0. Such clocks compare
    /// equal where their edges' instants do (the human's decision), so it keeps only edge 0's instant, the rounded-up
    /// value, at an offset of 0, and a period saturated at `2^64 - 1/2` ps; [`Clock::PAST`] where edge 0 has no instant.
    fn saturated(anchor: Instant, offset: u64) -> Self {
        match anchor.0.checked_add(u64::from(offset != 0)) {
            // #[gamma::skip(literal.int_increment, reason = "the saturated period's constants, which no edge reads")]
            Some(edge) => Self::of(Instant(edge), 0, (u64::MAX, 1), 2),
            None => Self::PAST,
        }
    }

    /// `ceil((offset + n × rem) / den)`, edge `n`'s picoseconds past its whole periods at a denominator above 1, as
    /// `floor((offset + n × rem + den - 1) / den)`: by the reciprocal below 2^64, else by a 128-bit division.
    #[inline]
    fn part(self, n: u64) -> u64 {
        let up = self.offset + (self.den - 1);
        match n.checked_mul(self.rem).and_then(|ps| ps.checked_add(up)) {
            Some(y) => self.quotient(y),
            None => wide_quotient(
                u128::from(n) * u128::from(self.rem) + u128::from(up),
                self.den,
            ),
        }
    }

    /// `floor(y / den)` by the reciprocal ([`quotient`]).
    #[inline]
    fn quotient(self, y: u64) -> u64 {
        quotient(y, self.den, self.reciprocal)
    }

    /// The period in `den`ths of a picosecond, below 2^104.
    fn numerator(self) -> i128 {
        i128::from(self.whole) * i128::from(self.den) + i128::from(self.rem)
    }

    /// `y / den` and `y % den`: by the reciprocal below 2^64, else by a 128-bit division.
    fn div_rem(self, y: u128) -> (u128, u64) {
        match u64::try_from(y) {
            Ok(y) => {
                let q = self.quotient(y);
                (u128::from(q), y - q * self.den)
            }
            Err(_) => wide_div_rem(y, self.den),
        }
    }
}

/// The greatest common divisor of `a` and `b`; `a` for a `b` of 0.
const fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

/// `floor(y / den)` by a 128-bit division, saturating at `u64::MAX`: [`Clock::part`] past 2^64, where `n` is at least
/// 1, so that the edge, a whole period more, has no instant; and [`Ratio::through`] past 2^64, whose quotient, the
/// clock's edges in the core's `n` cycles, fits up to the last instant, since a period is at least 1 ps. Its division is checked, though `den` is never 0, so that
/// it can't panic: a model computes instants in its callbacks, and a panic reachable from an access gives it a frame.
#[inline]
fn wide_quotient(y: u128, den: u64) -> u64 {
    y.checked_div(u128::from(den))
        .and_then(|q| u64::try_from(q).ok())
        // #[gamma::skip(expr.decrement, reason = "a quotient past the range: an edge or a core's cycle past the last instant, whose value nothing reads")]
        .unwrap_or(u64::MAX)
}

/// `floor(y / den)` by `reciprocal`, `floor((2^64 - 1) / den)`: the multiply-high of `y` by it is the quotient or one
/// less, since the reciprocal is at least `2^64 / den - 1` and `y` below 2^64; one correction.
#[inline]
fn quotient(y: u64, den: u64, reciprocal: u64) -> u64 {
    let q = mul_high(y, reciprocal);
    q + u64::from(y - q * den >= den)
}

/// The upper 64 bits of the 128-bit product `a × b`.
#[inline]
fn mul_high(a: u64, b: u64) -> u64 {
    ((u128::from(a) * u128::from(b)) >> 64) as u64
}

/// `y / den` and `y % den` by a 128-bit division.
#[cold]
#[inline(never)]
#[expect(
    clippy::cast_possible_truncation,
    reason = "a remainder is below the denominator, a u64"
)]
fn wide_div_rem(y: u128, den: u64) -> (u128, u64) {
    let den = u128::from(den);
    (y / den, (y % den) as u64)
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;

    use super::{Clock, CycleAt, Freq, Instant};

    /// The instant of edge `n` of a clock of `hz` anchored at 0, exactly: `ceil(n × 10^12 / hz)` ps.
    fn exact(hz: u64, n: u64) -> Option<Instant> {
        let ps = (u128::from(n) * 1_000_000_000_000).div_ceil(u128::from(hz));
        u64::try_from(ps).ok().map(Instant::from_ps)
    }

    /// A clock of 700 GHz, a period of 10/7 ps: at an edge number whose product with the period's 3/7 passes 2^64, the
    /// edge and the renumbering take the 128-bit paths and are exact.
    #[test]
    fn an_edge_and_a_renumbering_past_2_to_the_64_are_exact() {
        let hz = 700_000_000_000;
        let clock = Clock::new(Freq::from_hz(hz).expect("700 GHz"), Instant::from_ps(0));
        for n in [
            6_000_000_000_000_000_000,
            7_000_000_000_000_000_001,
            9_999_999_999_999_999_999,
        ] {
            assert_eq!(clock.edge(CycleAt::new(n)), exact(hz, n), "{n}");
            let renumbered = clock.renumbered(CycleAt::new(n));
            for m in 1..8 {
                assert_eq!(
                    renumbered.edge(CycleAt::new(m)),
                    exact(hz, n + m),
                    "{n} {m}"
                );
            }
        }
    }

    /// A clock of 320 GHz, a period of 25/8 ps, renumbered from edge 6 (6/8 ps past a whole picosecond) and divided by
    /// 8: its offset and period reduce by 2, and its edges are every 8th from edge 6, exactly.
    #[test]
    fn a_divided_clock_with_a_reduced_offset_keeps_its_edges() {
        let hz = 320_000_000_000;
        let clock = Clock::new(Freq::from_hz(hz).expect("320 GHz"), Instant::from_ps(0));
        let eight = NonZeroU64::new(8).expect("8 is not 0");
        let divided = clock
            .renumbered(CycleAt::new(6))
            .divided(eight, CycleAt::ZERO);
        for m in [0, 1, 2, 3, 1_000] {
            assert_eq!(divided.edge(CycleAt::new(m)), exact(hz, 6 + 8 * m), "{m}");
        }
    }
}
