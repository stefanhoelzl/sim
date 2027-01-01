//! The core's clock as an access carries it ([`CoreClock`]), the instant of an access ([`AccessInstant`]), and the ratio
//! of a clock's edges to a core's cycles ([`Ratio`]), by which a count of the clock is asked at an access with no
//! instant between (specs/architecture/signals.md, "A count at an access").

use core::ops::Add;

use super::{Clock, CycleAt, Freq, Instant, SimDuration, quotient, wide_quotient};

/// The core's clock since its last change, a stretch of the core's cycles: the clock, numbered from the core's first
/// cycle on it.
///
/// Its value is its identity: edge 0's exact instant, at or after the change, and the exact period. What is computed for
/// a stretch depends on these alone, so it holds for every stretch of an equal value, on whatever core, machine, or copy
/// of one, and the same in every run. A crate interface.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CoreClock {
    clock: Clock,
    /// The period in picoseconds where it is whole, and with it edge 0's instant: then edge 0's picoseconds and this are
    /// the clock. 0 for any other clock, which no period is, and for the longest period, [`CoreClock::NO_PERIOD`].
    period: u64,
}

impl CoreClock {
    /// The clock whose cycle `n` is at `n` ps: that of an instant with no core's cycle.
    pub const PICOSECONDS: Self = Self::new(Clock::new(Freq::MAX, Instant(0)));

    /// A value that [`CoreClock::period`] never answers.
    pub(crate) const NO_PERIOD: u64 = u64::MAX;

    /// The clock `clock`, whose edge 0 is the core's first cycle on it.
    #[must_use]
    pub const fn new(clock: Clock) -> Self {
        let whole = clock.den == 1 && clock.whole != Self::NO_PERIOD;
        Self {
            clock,
            period: if whole { clock.whole } else { 0 },
        }
    }

    /// Whether `other` is this stretch: by the two words where they are the clock, else by every field.
    #[inline]
    pub(crate) fn is(&self, other: &Self) -> bool {
        self.period == other.period
            && self.edge_0() == other.edge_0()
            // #[gamma::skip(relational.gt_to_lt, reason = "a shortcut: where the period is above 0, the two words are the clock, and every field is equal where they are")]
            // #[gamma::skip(logical.or_remove_left, reason = "a shortcut: where the period is above 0, the two words are the clock, and every field is equal where they are")]
            // #[gamma::skip(literal.int_increment, reason = "a shortcut: where the period is above 0, the two words are the clock, and every field is equal where they are")]
            && (self.period > 0 || self == other)
    }

    /// The clock.
    #[must_use]
    pub const fn clock(&self) -> Clock {
        self.clock
    }

    /// The whole picoseconds of edge 0.
    #[inline]
    pub(crate) const fn edge_0(&self) -> u64 {
        self.clock.anchor.0
    }

    /// The period in picoseconds where the clock is it and [`CoreClock::edge_0`], else 0.
    #[inline]
    pub(crate) const fn period(&self) -> u64 {
        self.period
    }
}

/// The instant of an access, not computed yet: the core's cycle at which the access is made, on the core's clock.
///
/// A count takes it as it is, [`Edges::count`](crate::signal::Edges::count), and answers from the cycle. It becomes an
/// [`Instant`] by `Instant::from`, or by adding a duration to it, as for a wake-up; each computes it anew, so a model
/// that needs it twice keeps the [`Instant`].
#[derive(Clone, Copy, Debug)]
pub struct AccessInstant<'a> {
    core: &'a CoreClock,
    cycle: CycleAt,
}

impl<'a> AccessInstant<'a> {
    /// The instant of the cycle `cycle` of `core`. A crate interface.
    #[doc(hidden)]
    #[must_use]
    #[inline]
    pub const fn new(core: &'a CoreClock, cycle: CycleAt) -> Self {
        Self { core, cycle }
    }

    /// The instant `at`, a cycle of [`CoreClock::PICOSECONDS`].
    #[inline]
    pub(crate) const fn at(at: Instant) -> Self {
        Self::new(&CoreClock::PICOSECONDS, CycleAt(at.0))
    }

    /// The core's clock.
    #[inline]
    pub(crate) const fn core(self) -> &'a CoreClock {
        self.core
    }

    /// The core's cycle on it.
    #[inline]
    pub(crate) const fn cycle(self) -> CycleAt {
        self.cycle
    }
}

impl AccessInstant<'_> {
    /// The ticks since the machine started.
    #[must_use]
    #[inline]
    pub fn as_ps(self) -> u64 {
        Instant::from(self).as_ps()
    }
}

/// The edge of the access's cycle; past the last instant, the last one.
impl From<AccessInstant<'_>> for Instant {
    #[inline]
    fn from(at: AccessInstant<'_>) -> Self {
        at.core.clock.edge(at.cycle).unwrap_or(Self::MAX)
    }
}

/// The instant with no core's cycle: host code outside a run has one.
impl From<Instant> for AccessInstant<'_> {
    #[inline]
    fn from(at: Instant) -> Self {
        Self::at(at)
    }
}

/// `self + d`, saturating at the last instant.
impl Add<SimDuration> for AccessInstant<'_> {
    type Output = Instant;

    #[inline]
    fn add(self, d: SimDuration) -> Instant {
        Instant::from(self) + d
    }
}

/// Whether the access is at `other`.
impl PartialEq<Instant> for AccessInstant<'_> {
    fn eq(&self, other: &Instant) -> bool {
        Instant::from(*self) == *other
    }
}

/// Whether the instants are equal, on whatever clocks.
impl PartialEq for AccessInstant<'_> {
    fn eq(&self, other: &Self) -> bool {
        *self == Instant::from(*other)
    }
}

impl Eq for AccessInstant<'_> {}

/// A clock's edges through a core's cycles, by the ratio of the two periods: at or before the core's cycle `n` lie the
/// clock's edges up to number `whole + floor((n × p + r) / q)`, `whole` beside it ([`Ratio::of`]).
///
/// With the core's period `Nc / Dc` ps and the clock's `Nb / Db`, `p / q` is `Nc Db / (Nb Dc)`, reduced, and
/// `whole + r / q` the distance of the core's edge 0 after the clock's, in the clock's periods, `r` from 0 to below `q`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ratio {
    p: u64,
    r: u64,
    q: u64,
    /// `floor((2^64 - 1) / q)`, by which [`quotient`] divides.
    reciprocal: u64,
}

impl Ratio {
    /// The ratio of a clock to itself.
    pub(crate) const ONE_TO_ONE: Self = Self {
        p: 1,
        r: 0,
        q: 1,
        reciprocal: u64::MAX,
    };

    /// The ratio of `clock` to `core`, and the clock's whole edges from its edge 0 to the core's, modulo 2^64; `None`
    /// where the count goes by the instants: where a constant passes its range, or the two disagree.
    ///
    /// The ratio compares exact values, the instants the core's edge rounded up to a picosecond, so they disagree only
    /// where an edge of the clock lies after the core's exact edge and at or before its rounded one. Where the core's
    /// edges lie on whole picoseconds, none does. Else the distances from the core's edges to the clock's repeat in
    /// steps of the greatest common divisor of the periods, and none does where the smallest above 0 is a picosecond or
    /// more.
    pub(crate) fn of(core: Clock, clock: Clock) -> Option<(Self, u64)> {
        // Every length in 1 / (Dc Db) ps: the periods, and the distance of the two edges 0.
        let (dc, db) = (i128::from(core.den), i128::from(clock.den));
        let picosecond = dc * db;
        let p = core.numerator().checked_mul(db)?;
        let q = clock.numerator().checked_mul(dc)?;
        let parts = i128::from(core.offset) * db - i128::from(clock.offset) * dc;
        let distance = (i128::from(core.anchor.0) - i128::from(clock.anchor.0))
            .checked_mul(picosecond)
            .and_then(|whole| whole.checked_add(parts))?;
        let step = wide_gcd(p, q);
        if core.den != 1 && step - distance.rem_euclid(step) < picosecond {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the whole edges modulo 2^64: the count they enter is modulo 2^64 too"
        )]
        let whole = distance.div_euclid(q) as u64;
        // The rest of the distance in q-ths, a part of one dropped: a quotient of whole numbers doesn't see it.
        let reduced = |length: i128| u64::try_from(length / step).ok();
        let (p, r, q) = (reduced(p)?, reduced(distance.rem_euclid(q))?, reduced(q)?);
        let ratio = Self {
            p,
            r,
            q,
            reciprocal: u64::MAX / q,
        };
        Some((ratio, whole))
    }

    /// Whether the clock has an edge at each of the core's cycles and no other: `n` edges in `n` cycles.
    pub(crate) const fn is_one_to_one(self) -> bool {
        self.p == 1 && self.q == 1
    }

    /// `floor((n × p + r) / q)`: by the reciprocal below 2^64, else by a 128-bit division.
    pub(crate) fn through(self, n: CycleAt) -> u64 {
        match n.0.checked_mul(self.p).and_then(|y| y.checked_add(self.r)) {
            Some(y) => quotient(y, self.q, self.reciprocal),
            None => wide_quotient(
                u128::from(n.0) * u128::from(self.p) + u128::from(self.r),
                self.q,
            ),
        }
    }
}

/// The greatest common divisor of `a` and `b`, both above 0.
const fn wide_gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[cfg(test)]
mod stretches;

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;

    use super::{Clock, CycleAt, Freq, Instant, Ratio};

    /// The clock of `hz` anchored at `anchor` ps.
    fn clock(hz: u64, anchor: u64) -> Clock {
        Clock::new(
            Freq::from_hz(hz).expect("a frequency"),
            Instant::from_ps(anchor),
        )
    }

    /// The constants of `clock` for `core`: `p`, `r`, `q`, and the whole edges.
    fn constants(core: Clock, clock: Clock) -> Option<(u64, u64, u64, u64)> {
        Ratio::of(core, clock).map(|(ratio, whole)| (ratio.p, ratio.r, ratio.q, whole))
    }

    /// The constants by hand: 48 MHz at 160 MHz's cycles, 3 edges in 10 cycles; with the core's edge 0 at 48 MHz's edge
    /// 3 and at a fifth past its edge 1; and with 48 MHz anchored 62 500 ps, 3 edges, and 6 250 ps, 3/10 of one, later.
    #[test]
    fn a_ratio_has_the_constants_of_its_clocks() {
        let (fast, slow) = (clock(160_000_000, 0), clock(48_000_000, 0));
        assert_eq!(constants(fast, slow), Some((3, 0, 10, 0)));
        let from = |n| fast.renumbered(CycleAt::new(n));
        assert_eq!(constants(from(10), slow), Some((3, 0, 10, 3)));
        assert_eq!(constants(from(4), slow), Some((3, 2, 10, 1)));
        assert_eq!(
            constants(fast, clock(48_000_000, 62_500)),
            Some((3, 0, 10, 0_u64.wrapping_sub(3)))
        );
        assert_eq!(
            constants(fast, clock(48_000_000, 6_250)),
            Some((3, 7, 10, u64::MAX))
        );
    }

    /// One to one: a clock and itself, from any edge; not twice as fast, nor half.
    #[test]
    fn a_clock_is_one_to_one_with_itself_alone() {
        let one = clock(48_000_000, 0);
        let is = |core, clock| Ratio::of(core, clock).map(|(ratio, _)| ratio.is_one_to_one());
        assert_eq!(is(one, one), Some(true));
        assert_eq!(is(one.renumbered(CycleAt::new(7)), one), Some(true));
        assert_eq!(is(one, clock(96_000_000, 0)), Some(false));
        assert_eq!(is(one, clock(24_000_000, 0)), Some(false));
    }

    /// The pairs that have a ratio: a core on whole picoseconds with any clock; a core between picoseconds with a clock
    /// whose edges fall a picosecond or more from its own, not with one whose edges fall closer.
    #[test]
    fn a_pair_whose_edges_fall_within_a_picosecond_has_no_ratio() {
        let has = |core, other| Ratio::of(clock(core, 0), clock(other, 0)).is_some();
        assert!(has(160_000_000, 999_999_937));
        assert!(has(120_000_000, 48_000_000));
        assert!(has(48_000_000, 32_768));
        assert!(!has(120_000_000, 999_999_937));
        // 700 GHz against 1 THz: edges a seventh of a picosecond apart, the least common multiple 7 THz.
        assert!(!has(700_000_000_000, 1_000_000_000_000));
        // 48 MHz against itself a picosecond later: each edge a picosecond after the core's.
        assert!(Ratio::of(clock(48_000_000, 0), clock(48_000_000, 1)).is_some());
        // The core's edge 0 at a third of a picosecond, the other clock's edge 0 at the picosecond after it.
        let third = clock(48_000_000, 0).renumbered(CycleAt::new(1));
        assert!(Ratio::of(third, clock(48_000_000, 20_834)).is_none());
    }

    /// A constant past its range leaves no ratio: a product or the distance past `i128`, a reduced period past `u64`.
    #[test]
    fn a_constant_past_its_range_has_no_ratio() {
        let huge = NonZeroU64::new(1 << 50).expect("2^50 is not 0");
        let slowest = |hz| clock(hz, 0).divided(huge, CycleAt::ZERO);
        let (one, other) = (999_999_999_989, 999_999_999_961);
        assert!(Ratio::of(slowest(one), clock(other, 0)).is_none());
        assert!(Ratio::of(clock(one, 0), slowest(other)).is_none());
        assert!(Ratio::of(clock(one, u64::MAX / 2), clock(other, 0)).is_none());
        // On whole picoseconds: a core's period 2^50 times 160 MHz's against 999 999 937 Hz, and the reverse, the
        // edges 0 at one instant and a picosecond apart.
        assert!(Ratio::of(slowest(160_000_000), clock(999_999_937, 0)).is_none());
        for anchor in [0, 1] {
            let slow = clock(999_999_937, anchor).divided(huge, CycleAt::ZERO);
            assert!(Ratio::of(clock(160_000_000, 0), slow).is_none());
        }
    }
}
