//! The digital signal: high and low over time, in a closed form that answers its level at any instant and its next edge
//! without a step per tick (specs/architecture/signals.md, "Digital signals").

use core::num::{NonZeroU32, NonZeroU64};

use super::Level;
use crate::time::{Clock, CycleAt, Freq, Instant};

/// High and low over time, known ahead as far as its producer knows it: one level, a clock, a number of periods, or the
/// bits of a word.
///
/// Its edges are no changes: a producer sets it once, and a consumer asks it for its level at an instant and for its
/// next edge. Where two ticks round up to one instant, the level from it on is the later one's, and nothing is an edge
/// that the line doesn't show for a picosecond.
///
/// ```
/// use core::num::NonZeroU32;
/// use sim::signal::{Digital, Level};
/// use sim::time::{Clock, Freq, Instant};
///
/// let ps = Instant::from_ps;
/// let ghz = Clock::new(Freq::from_hz(1_000_000_000)?, ps(0));
/// // Two periods of 3 ticks from low, high for the first: high from 0 to 1 000 ps and from 3 000 to 4 000 ps.
/// let (one, two) = (NonZeroU32::MIN, NonZeroU32::MIN.saturating_add(1));
/// let line = Digital::periodic(ghz, one, two, Some(two), Level::Low);
/// assert_eq!((line.level_before(ps(3_000)), line.level_from(ps(3_000))), (Level::Low, Level::High));
/// assert_eq!(line.next_edge(ps(3_000)), Some((ps(4_000), Level::Low)));
/// assert_eq!(line.next_edge(ps(4_000)), None);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Digital(Form);

/// The two forms of a signal; the compiler folds their tags into one, so that a signal is 64 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Form {
    /// One level.
    Hold(Level),
    /// A line that moves by itself.
    Moving(Moving),
}

/// The forms of a signal that moves on the ticks of a clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Moving {
    /// The endless clock that rises at each edge of this one and falls half a period later.
    Clock(Clock),
    /// Periods of `active` and `rest` ticks, `periods` of them, endless for `None`, from and to `idle`.
    Periodic {
        ticks: Clock,
        active: NonZeroU32,
        rest: NonZeroU32,
        periods: Option<NonZeroU32>,
        idle: Level,
    },
    /// The lowest `len` bits of `bits`, bit 0 first, `per_bit` ticks each, between the levels `before` and `then`.
    Bits {
        ticks: Clock,
        bits: u64,
        per_bit: NonZeroU32,
        len: u8,
        before: Level,
        then: Level,
    },
}

/// 1 to 64 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Word {
    /// The bits; those from `len` on are 0.
    bits: u64,
    len: u8,
}

impl Word {
    /// The lowest `len` bits of `bits`; `None` for a `len` outside 1 to 64.
    #[must_use]
    pub const fn new(bits: u64, len: u8) -> Option<Self> {
        if len == 0 || len > 64 {
            return None;
        }
        Some(Self {
            bits: bits & (u64::MAX >> (64 - len)),
            len,
        })
    }
}

/// The rising edges of a signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rises {
    /// None: one level.
    None,
    /// The edges of `clock` from its edge 0 on, `count` of them, endless for `None`.
    Clock {
        /// The clock whose edges the rises are.
        clock: Clock,
        /// How many of them, from edge 0 on; endless for `None`.
        count: Option<NonZeroU32>,
    },
    /// The bits of a word: no clock has them.
    Irregular,
}

impl Digital {
    /// Low until the next change.
    pub const LOW: Self = Self::hold(Level::Low);
    /// High until the next change.
    pub const HIGH: Self = Self::hold(Level::High);

    /// `level` until the next change.
    #[must_use]
    pub const fn hold(level: Level) -> Self {
        Self(Form::Hold(level))
    }

    /// The level of a signal that is one; `None` for a line that moves by itself.
    #[inline]
    pub(super) const fn held(&self) -> Option<Level> {
        match self.0 {
            Form::Hold(level) => Some(level),
            Form::Moving(_) => None,
        }
    }

    /// The endless clock that rises at each edge of `rises`, high for half of each period.
    #[must_use]
    pub const fn clock(rises: Clock) -> Self {
        Self(Form::Moving(Moving::Clock(rises)))
    }

    /// High for the one cycle of `clock` that starts at its edge `n`, low before and after: a trigger.
    #[must_use]
    pub fn pulse(clock: Clock, n: CycleAt) -> Self {
        let one = NonZeroU32::MIN;
        Self::periodic(clock.renumbered(n), one, one, Some(one), Level::Low)
    }

    /// `periods` periods, endless for `None`: period `k` leaves `idle` at tick `k * (active + rest)` and returns to it
    /// `active` ticks later.
    #[must_use]
    pub const fn periodic(
        ticks: Clock,
        active: NonZeroU32,
        rest: NonZeroU32,
        periods: Option<NonZeroU32>,
        idle: Level,
    ) -> Self {
        Self(Form::Moving(Moving::Periodic {
            ticks,
            active,
            rest,
            periods,
            idle,
        }))
    }

    /// The bits of `word`, bit 0 first: bit `i` starts at tick `i * per_bit`; `before` holds until bit 0, `then` after
    /// the last.
    #[must_use]
    pub const fn bits(
        ticks: Clock,
        per_bit: NonZeroU32,
        word: Word,
        before: Level,
        then: Level,
    ) -> Self {
        Self(Form::Moving(Moving::Bits {
            ticks,
            bits: word.bits,
            per_bit,
            len: word.len,
            before,
            then,
        }))
    }

    /// `level` from `at` on, the other level before: the one bit of a word.
    pub(super) fn step(at: Instant, level: Level) -> Self {
        let word = Word {
            bits: u64::from(level == Level::High),
            len: 1,
        };
        // Every tick after the first one starts `level` too, so the ticks' rate decides nothing.
        Self::bits(
            Clock::new(Freq::MAX, at),
            NonZeroU32::MIN,
            word,
            !level,
            level,
        )
    }

    /// The level just before `t`: an edge at `t` isn't in it.
    #[must_use]
    #[inline]
    pub fn level_before(&self, t: Instant) -> Level {
        match &self.0 {
            Form::Hold(level) => *level,
            Form::Moving(moving) => moving.before(t),
        }
    }

    /// The level from `t` on: an edge at `t` is in it.
    #[must_use]
    #[inline]
    pub fn level_from(&self, t: Instant) -> Level {
        match &self.0 {
            Form::Hold(level) => *level,
            Form::Moving(moving) => moving.from(t),
        }
    }

    /// The first edge after `t`, and the level from it on; `None` where the line keeps its level to the last instant.
    #[must_use]
    #[inline]
    pub fn next_edge(&self, t: Instant) -> Option<(Instant, Level)> {
        match &self.0 {
            Form::Hold(_) => None,
            Form::Moving(moving) => moving.next_edge(t),
        }
    }

    /// Its rising edges as a clock, for a core's budget.
    #[must_use]
    pub fn rises(&self) -> Rises {
        match self.0 {
            Form::Hold(_) => Rises::None,
            Form::Moving(Moving::Clock(clock)) => Rises::Clock { clock, count: None },
            Form::Moving(Moving::Periodic {
                ticks,
                active,
                rest,
                periods,
                idle,
            }) => {
                // From low, a period starts with its rise; from high, it rises where it returns.
                let first = match idle {
                    Level::Low => 0,
                    Level::High => u64::from(active.get()),
                };
                Rises::Clock {
                    clock: ticks.divided(period(active, rest), CycleAt::new(first)),
                    count: periods,
                }
            }
            Form::Moving(Moving::Bits { .. }) => Rises::Irregular,
        }
    }
}

impl Moving {
    /// [`Digital::level_before`]: out of its callers' line, as the two below, so that a level's answer is one test
    /// there.
    #[inline(never)]
    fn before(&self, t: Instant) -> Level {
        t.as_ps().checked_sub(1).map_or_else(
            || self.first(),
            |before| self.from(Instant::from_ps(before)),
        )
    }

    /// The level before the first tick.
    const fn first(&self) -> Level {
        match *self {
            Self::Clock(_) => Level::Low,
            Self::Periodic { idle: level, .. } | Self::Bits { before: level, .. } => level,
        }
    }

    /// [`Digital::level_from`].
    #[inline(never)]
    fn from(&self, t: Instant) -> Level {
        let (Self::Clock(ticks) | Self::Periodic { ticks, .. } | Self::Bits { ticks, .. }) = *self;
        last_through(ticks, t).map_or_else(|| self.first(), |tick| self.after_tick(tick, t))
    }

    /// The level from `t` on, whose last tick at or before it is `tick`.
    fn after_tick(&self, tick: u64, t: Instant) -> Level {
        match *self {
            Self::Clock(clock) => {
                let fall = clock.half_after(CycleAt::new(tick));
                Level::from(fall.is_none_or(|fall| fall > t))
            }
            Self::Periodic {
                active,
                rest,
                periods,
                idle,
                ..
            } => {
                let period = period(active, rest);
                let left = periods.is_none_or(|n| tick / period < u64::from(n.get()));
                if left && tick % period < u64::from(active.get()) {
                    !idle
                } else {
                    idle
                }
            }
            Self::Bits {
                bits,
                per_bit,
                len,
                then,
                ..
            } => {
                let bit = tick / u64::from(per_bit.get());
                if bit < u64::from(len) {
                    Level::from(bits >> bit & 1 == 1)
                } else {
                    then
                }
            }
        }
    }

    /// [`Digital::next_edge`].
    #[inline(never)]
    fn next_edge(&self, t: Instant) -> Option<(Instant, Level)> {
        let level = self.from(t);
        let at = match *self {
            Self::Clock(clock) => match (level, last_through(clock, t)) {
                (Level::High, Some(rise)) => {
                    clock.half_after(clock.shown_fall(CycleAt::new(rise))?)
                }
                _ => clock.edge(clock.shown_rise(first_after(clock, t))),
            },
            Self::Periodic {
                ticks,
                active,
                rest,
                periods,
                ..
            } => {
                let tick = last_through(ticks, t);
                let tick = next_turn(tick, active, period(active, rest), periods)?;
                ticks.edge(CycleAt::new(tick))
            }
            Self::Bits {
                ticks,
                bits,
                per_bit,
                len,
                then,
                ..
            } => {
                // #[gamma::skip(arith.add_to_mul, literal.int_decrement, reason = "the bit at the instant has the level, so the search for another one passes it")]
                let next = last_through(ticks, t).map_or(0, |k| k / u64::from(per_bit.get()) + 1);
                let bit = next_other(level, next, (bits, len), then)?;
                ticks.edge(CycleAt::new(bit * u64::from(per_bit.get())))
            }
        }?;
        Some((at, !level))
    }
}

/// [`Digital::hold`].
impl From<Level> for Digital {
    fn from(level: Level) -> Self {
        Self::hold(level)
    }
}

/// The ticks of a period of `active` and `rest`.
fn period(active: NonZeroU32, rest: NonZeroU32) -> NonZeroU64 {
    NonZeroU64::from(active).saturating_add(rest.get().into())
}

/// The tick after `tick`, the last one, at which a signal of `periods` periods of `period` ticks, `active` of them
/// first, leaves or returns to its idle level: tick 0 for no last one, `None` after the last period's return.
fn next_turn(
    tick: Option<u64>,
    active: NonZeroU32,
    period: NonZeroU64,
    periods: Option<NonZeroU32>,
) -> Option<u64> {
    let Some(tick) = tick else {
        return Some(0);
    };
    let (k, part) = (tick / period, tick % period);
    let left = |k| periods.is_none_or(|n| k < u64::from(n.get()));
    let active = u64::from(active.get());
    if part < active && left(k) {
        (tick - part).checked_add(active)
    } else {
        (tick - part)
            .checked_add(period.get())
            .filter(|_| left(k + 1))
    }
}

/// The first bit of the word `(bits, len)` from bit `next` on whose level isn't `level`; `len` where only the level
/// `then` after the word is another; `None` where none is.
fn next_other(level: Level, next: u64, (bits, len): (u64, u8), then: Level) -> Option<u64> {
    let len = u32::from(len);
    let next = u32::try_from(next).ok().filter(|&next| next <= len)?;
    let others = match level {
        Level::Low => bits,
        Level::High => !bits & (u64::MAX >> (64 - len)),
    };
    let ahead = others.checked_shr(next).unwrap_or(0);
    if ahead != 0 {
        Some(u64::from(next + ahead.trailing_zeros()))
    } else {
        (then != level).then_some(len.into())
    }
}

/// The number on `clock` of its first edge whose instant lies after `t`: how many lie at or before it.
fn first_after(clock: Clock, t: Instant) -> CycleAt {
    t.as_ps().checked_add(1).map_or_else(
        // At the last instant: every edge that has an instant.
        || {
            let zero = u64::from(clock.edge(CycleAt::ZERO).is_some());
            CycleAt::new(clock.edges_through(t).get() + zero)
        },
        |after| clock.first_at_or_after(Instant::from_ps(after)),
    )
}

/// The number on `clock` of its last edge at or before `t`; `None` before edge 0.
fn last_through(clock: Clock, t: Instant) -> Option<u64> {
    first_after(clock, t).get().checked_sub(1)
}

/// The rises of a signal, numbered from 0, as [`Edges`](super::Edges) counts them: their count through an instant, and
/// the instant of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Counted {
    /// None: a level.
    None,
    /// The edges of a clock, as many as `count`, endless for `None`.
    Clock {
        clock: Clock,
        count: Option<NonZeroU32>,
    },
    /// The rises at the starts of the bits of a word, `per_bit` ticks each, and at its end: bit `i` of the lower word
    /// and then of the upper one is set where bit `i`, or the level after the last bit, starts with a rise.
    Bits {
        ticks: Clock,
        rises: [u64; 2],
        per_bit: NonZeroU32,
    },
}

impl Counted {
    /// The rises of `signal`.
    pub(super) fn of(signal: &Digital) -> Self {
        if let Rises::Clock { clock, count } = signal.rises() {
            return Self::Clock { clock, count };
        }
        let Form::Moving(Moving::Bits {
            ticks,
            bits,
            per_bit,
            len,
            before,
            then,
        }) = signal.0
        else {
            return Self::None;
        };
        let high = |level| u128::from(level == Level::High);
        let levels = u128::from(bits) | high(then) << len;
        let rises = levels & !(levels << 1 | high(before));
        #[expect(clippy::cast_possible_truncation, reason = "the lower word")]
        let rises = [rises as u64, (rises >> 64) as u64];
        Self::Bits {
            ticks,
            rises,
            per_bit,
        }
    }

    /// The clock whose edges they are, where they never end.
    pub(super) const fn endless(&self) -> Option<Clock> {
        match *self {
            Self::Clock { clock, count: None } => Some(clock),
            _ => None,
        }
    }

    /// How many lie at or before `t`.
    pub(super) fn through(&self, t: Instant) -> u64 {
        match *self {
            // #[gamma::skip(literal.int_increment, reason = "a count is the difference of two")]
            Self::None => 0,
            Self::Clock { clock, count } => {
                let edges = first_after(clock, t).get();
                count.map_or(edges, |count| edges.min(count.get().into()))
            }
            Self::Bits {
                ticks,
                rises,
                per_bit,
            } => last_through(ticks, t).map_or(0, |tick| {
                let past = tick / u64::from(per_bit.get()) + 1;
                // #[gamma::skip(literal.int_decrement, reason = "either is past the highest bit, 64")]
                let past = past.min(127);
                (joined(rises) & ((1 << past) - 1)).count_ones().into()
            }),
        }
    }

    /// The instant of rise `n`; `None` past the last one, or past the last instant.
    pub(super) fn at(&self, n: u64) -> Option<Instant> {
        match *self {
            Self::None => None,
            Self::Clock { clock, count } => count
                .is_none_or(|count| n < count.get().into())
                .then(|| clock.edge(CycleAt::new(n)))
                .flatten(),
            Self::Bits {
                ticks,
                rises,
                per_bit,
            } => {
                let mut left = joined(rises);
                // At most 33 rises: 64 bits, and the level after them.
                // #[gamma::skip(literal.int_increment, reason = "the last rise is gone already")]
                let gone = n.min(33);
                for _ in 0..gone {
                    left &= left.saturating_sub(1);
                }
                let bit = (left != 0).then(|| u64::from(left.trailing_zeros()))?;
                ticks.edge(CycleAt::new(bit * u64::from(per_bit.get())))
            }
        }
    }
}

/// The two words as one, `low` the lower.
fn joined([low, high]: [u64; 2]) -> u128 {
    u128::from(low) | u128::from(high) << 64
}
