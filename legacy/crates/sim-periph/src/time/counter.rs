//! Counter forms, anchored counters, and their queries in closed form.

use std::cmp::Ordering;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use sim_types::Instant;
use sim_types::image::FormulaRecord;

use super::clock::{Anchored, Clock, Continuous};
use super::timeline::{Seek, Timeline, before};

/// The counting direction of a counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Direction {
    /// Up: the value after `top` is 0.
    Up,
    /// Down: the value after 0 is `top`.
    Down,
}

/// The anchor of a counter: the instant, the clock's count, and the counter's value where its form began, and the
/// step the motion before took at that instant, if it took one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CounterAnchor {
    at: Instant,
    c0: u64,
    v0: u32,
    entry: Option<Entry>,
}

/// The step the motion before an anchor took at the anchor's instant: the value before it, the value it reached,
/// and whether it wrapped. A re-anchor makes no change of the counter's timelines at its own instant, but the
/// hardware's event happened by the motion before, so a latch over the counter counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    before: u32,
    reached: u32,
    wrapped: bool,
}

/// A counter form: the edges of a clock mapped through a wrap, a direction, and a width. A form has no value;
/// the framework anchors it ([`Anchored`]).
///
/// ```
/// use sim_periph::time::{Clock, Counter, Direction};
///
/// let cvr = Counter::on(Clock::root().divide(10_000)).wrap(4).direction(Direction::Down).width(24);
/// # let _ = cvr;
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counter {
    clock: Clock,
    top: u32,
    max: u32,
    dir: Direction,
    anchor: Option<CounterAnchor>,
}

impl Counter {
    /// Counts the edges of `clock`, a [`Clock`] or an [`Anchored<Clock>`]: up, wrapping after `u32::MAX`, 32 bits
    /// wide. Of an anchored clock, the counter counts its own edges (its form's source is the anchored clock).
    #[inline]
    #[must_use]
    pub fn on(clock: impl Into<Clock>) -> Self {
        Self {
            clock: clock.into().sealed(),
            top: u32::MAX,
            max: u32::MAX,
            dir: Direction::Up,
            anchor: None,
        }
    }

    /// The wrap value: up, the value after `top` is 0; down, the value after 0 is `top`.
    #[inline]
    #[must_use]
    pub const fn wrap(self, top: u32) -> Self {
        Self { top, ..self }
    }

    /// The counting direction.
    #[inline]
    #[must_use]
    pub const fn direction(self, dir: Direction) -> Self {
        Self { dir, ..self }
    }

    /// The register's width in bits, 32 when not given (a width above 32 is 32). Counting up, a value above the
    /// wrap value counts on to `2^bits - 1` and rolls over to 0; the roll-over is no wrap.
    #[inline]
    #[must_use]
    pub fn width(self, bits: u32) -> Self {
        Self {
            max: u32::MAX
                .checked_shr(32u32.saturating_sub(bits))
                .unwrap_or(0),
            ..self
        }
    }

    fn anchor(&self) -> CounterAnchor {
        match self.anchor {
            Some(a) => a,
            None => CounterAnchor {
                at: Instant::ZERO,
                c0: self.clock.count_at(Instant::ZERO),
                v0: 0,
                entry: None,
            },
        }
    }

    /// Whether this form is the form of the anchored counter `other` unchanged ([`Clock::continues_as`]): its
    /// continuation is `other` itself.
    #[inline]
    fn continues_as(&self, other: &Self) -> bool {
        other.anchor.is_some()
            && self.top == other.top
            && self.dir == other.dir
            && self.max == other.max
            && self.clock.continues_as(&other.clock)
    }

    fn marked(self) -> Self {
        let clock = self.clock.carried(Instant::ZERO).0;
        Self {
            clock,
            anchor: Some(self.anchor()),
            ..self
        }
    }

    /// The counting of this form from its anchor.
    fn walk(&self) -> Walk {
        let top = self.top.min(self.max);
        let v0 = self.anchor().v0 & self.max;
        Walk {
            v0: v0.into(),
            top: top.into(),
            max: self.max.into(),
            dir: self.dir,
        }
    }
}

/// The values of a counter by the clock edges `k` since its anchor.
struct Walk {
    v0: u64,
    top: u64,
    max: u64,
    dir: Direction,
}

impl Walk {
    /// The cycle length `top + 1`, nonzero: `top` is a 32-bit value, so the sum never saturates.
    const fn len(&self) -> NonZeroU64 {
        NonZeroU64::MIN.saturating_add(self.top)
    }

    /// The steps from the anchor to the first step onto the wrap value (0 up, `top` down): a wrap, or counting
    /// up from above `top`, the roll-over.
    fn s0(&self) -> u64 {
        match self.dir {
            Direction::Up if self.v0 <= self.top => self.top - self.v0 + 1,
            Direction::Up => self.max.saturating_sub(self.v0) + 1,
            Direction::Down => self.v0 + 1,
        }
    }

    /// The steps from the anchor to the first wrap.
    fn w0(&self) -> u64 {
        match self.dir {
            Direction::Up if self.v0 > self.top => self.s0() + self.len().get(),
            _ => self.s0(),
        }
    }

    fn val(&self, k: u64) -> u64 {
        let s0 = self.s0();
        match (k.checked_sub(s0), self.dir) {
            (None, Direction::Up) => self.v0 + k,
            (None, Direction::Down) => self.v0 - k,
            (Some(i), Direction::Up) => i % self.len(),
            (Some(i), Direction::Down) => self.top - i % self.len(),
        }
    }

    /// The first step at or after `kmin` at which the value is `v`.
    fn first_k(&self, kmin: u64, v: u64) -> Option<u64> {
        let s0 = self.s0();
        let before = match self.dir {
            Direction::Up => v.checked_sub(self.v0).filter(|&k| k < s0),
            Direction::Down => self.v0.checked_sub(v),
        };
        if let Some(k) = before.filter(|&k| k >= kmin) {
            return Some(k);
        }
        let i = match self.dir {
            Direction::Up => v,
            Direction::Down => self.top.checked_sub(v)?,
        };
        (v <= self.top).then(|| self.next_in_cycle(kmin, s0 + i))
    }

    /// The first step at or after `kmin` of the form `base + j * len`.
    fn next_in_cycle(&self, kmin: u64, base: u64) -> u64 {
        match kmin.checked_sub(base) {
            Some(d) => base.saturating_add(
                d.div_ceil(self.len().get())
                    .saturating_mul(self.len().get()),
            ),
            None => base,
        }
    }

    fn wraps_through(&self, k: u64) -> u64 {
        k.checked_sub(self.w0()).map_or(0, |d| d / self.len() + 1)
    }
}

/// The value as the register holds it: never above the width's maximum, a `u32`.
fn narrow(v: u64) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

impl Anchored<Counter> {
    /// This counter's steps, one per edge of its clock after its anchor, which a latency counts.
    pub(super) fn steps(&self) -> super::clock::EdgeGrid {
        self.0.clock.edges_after_anchor()
    }

    /// Clock edges since the anchor at `t`.
    #[inline]
    fn k(&self, t: Instant) -> u64 {
        let a = self.0.anchor();
        self.0.clock.count_at(t.max(a.at)).saturating_sub(a.c0)
    }

    /// The instant of step `k` after the anchor.
    fn instant_of(&self, k: u64) -> Option<Instant> {
        let a = self.0.anchor();
        self.0.clock.seek_count(a.at, a.c0.checked_add(k)?)
    }

    /// `form` anchored at `at` with nothing before it: value 0 at `at`, counting the edges of its clock anchored
    /// afresh there.
    pub(super) fn fresh(form: &Counter, at: Instant) -> Self {
        let clock = Anchored::<Clock>::fresh(form.clock, at).0;
        Self(Counter {
            clock,
            anchor: Some(CounterAnchor {
                at,
                c0: clock.count_at(at),
                v0: 0,
                entry: None,
            }),
            ..*form
        })
    }

    /// `load(v)`: the value `v` (cut to the width) from `at` on.
    pub(crate) fn load(&self, at: Instant, v: u32) -> Self {
        let c0 = self.0.clock.count_at(at);
        Self(Counter {
            anchor: Some(CounterAnchor {
                at,
                c0,
                v0: v & self.0.max,
                entry: self.entry_at(at),
            }),
            ..self.0
        })
    }

    /// The step this counter's motion takes at `at`, for an anchor at `at`: the entry of its own anchor if that
    /// lies at `at` (a second re-anchor in one instant), else its step from the instant before, if it steps.
    fn entry_at(&self, at: Instant) -> Option<Entry> {
        let a = self.0.anchor();
        if a.at == at {
            return a.entry;
        }
        let w = self.0.walk();
        let (k, before) = (self.k(at), self.k(before(at)));
        (k > before).then(|| Entry {
            before: narrow(w.val(before)),
            reached: narrow(w.val(k)),
            wrapped: w.wraps_through(k) > w.wraps_through(before),
        })
    }

    /// The value after `n` more edges at `at`, edges of a counting clock that come at the instant, and the step
    /// the motion takes there: from where the instant's motion started ([`Anchored::entry_at`], or the value at
    /// `at`) to that value, wrapped if the instant's motion wrapped before or the `n` edges wrap.
    fn stepped_at(&self, at: Instant, n: u64) -> (u32, Option<Entry>) {
        let w = self.0.walk();
        let k = self.k(at);
        let (value, earlier) = (narrow(w.val(k)), self.entry_at(at));
        let reached = narrow(w.val(k.saturating_add(n)));
        let wraps = w.wraps_through(k.saturating_add(n)) > w.wraps_through(k);
        let entry = Entry {
            before: earlier.map_or(value, |e| e.before),
            reached,
            wrapped: wraps || earlier.is_some_and(|e| e.wrapped),
        };
        (reached, Some(entry))
    }

    /// The anchor's instant, if it lies at or after `t`, with the step the motion before took there.
    fn entry_from(&self, t: Instant) -> Option<(Instant, Entry)> {
        let a = self.0.anchor();
        (a.at >= t).then_some(a.at).zip(a.entry)
    }

    /// The value as a formula of the instant `t` in whole picoseconds, exact at every `t` at or after `from`: the
    /// record `[first, period, kbase, s0, len, v0, base2, neg]` that `sim_types::image::formula_value` evaluates
    /// (`value_at` with its terms precomputed, so no term accumulates), as the whole register (a field's read method
    /// places it in its field, `FormulaRecord::in_field`). `k(t)` is the clock's count since the
    /// counter's anchor: `kbase` until the first edge of the clock's grid after its anchor at `first`, one more
    /// every `period` from it (a stopped clock: `first` at the end of time); `s0` steps from `v0` to the first wrap
    /// or roll-over, then cycles of `len = top + 1` from `base2`, counting up (`neg` 0) or down (`neg` all ones).
    /// `None` for a clock whose edges lie at fractional picoseconds, or a `from` before the counter's anchor. The
    /// period (the grid's) and the cycle length `top + 1` are nonzero by their types.
    pub(crate) fn formula(&self, from: Instant) -> Option<FormulaRecord> {
        let a = self.0.anchor();
        let (count, grid) = self.0.clock.whole_grid()?;
        if from < a.at {
            return None;
        }
        let (first, period) = grid.unwrap_or((u64::MAX, NonZeroU64::MIN));
        let w = self.0.walk();
        let (base2, neg) = match w.dir {
            Direction::Up => (0, 0),
            Direction::Down => (w.top, u64::MAX),
        };
        let terms = [first, count.wrapping_sub(a.c0), w.s0(), w.v0, base2, neg];
        Some(FormulaRecord::of_terms(period, w.len(), terms))
    }

    /// Whether every value the counter takes from its anchor on lies in the bits `mask`: every value up to its
    /// highest, which is the larger of its start and its top, or its width's maximum counting up from above its
    /// top (the roll-over).
    pub(crate) fn fits(&self, mask: u32) -> bool {
        let w = self.0.walk();
        let highest = match w.dir {
            Direction::Up if w.v0 > w.top => w.max,
            _ => w.v0.max(w.top),
        };
        // The bits below and at the highest value's top bit: all the values up to it.
        let span = match highest {
            0 => 0,
            _ => u64::MAX >> highest.leading_zeros(),
        };
        span & !u64::from(mask) == 0
    }

    /// The wrap count since the anchor: it changes at each wrap.
    #[must_use]
    pub const fn wraps(&self) -> Wraps {
        Wraps(*self)
    }

    /// True while the count is `v`.
    #[must_use]
    pub const fn reaches(&self, v: u32) -> Reaches {
        Reaches(*self, v)
    }

    /// True while the count is below `v`.
    #[must_use]
    pub const fn below(&self, v: u32) -> Below {
        Below(*self, v)
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl Timeline for Anchored<Counter> {
    type Value = u32;

    #[inline]
    fn value_at(&self, t: Instant) -> u32 {
        narrow(self.0.walk().val(self.k(t)))
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        let (w, k) = (self.0.walk(), self.k(t));
        // the step into a cycle of one value is the last change
        if w.val(k.saturating_add(1)) == w.val(k) {
            return None;
        }
        self.instant_of(k.saturating_add(1))
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_seek in tests/props
impl Seek for Anchored<Counter> {
    fn seek_from(&self, t: Instant, v: u32) -> Option<Instant> {
        let (w, k) = (self.0.walk(), self.k(t));
        if w.val(k) == u64::from(v) {
            return Some(t);
        }
        self.instant_of(w.first_k(k.saturating_add(1), v.into())?)
    }
}

impl Continuous for Counter {
    type Carried = Anchored<Self>;

    fn carried(&self, _at: Instant) -> Anchored<Self> {
        Anchored(self.marked())
    }

    /// The value at `at` is kept, and the clock continues. An unchanged form gives the value before itself.
    #[inline]
    fn continue_from(self, previous: &Anchored<Self>, at: Instant) -> Self {
        if self.continues_as(&previous.0) {
            return previous.0;
        }
        self.continue_changed(previous, at)
    }
}

impl Counter {
    /// [`Continuous::continue_from`] of a form that is not the form of `previous` unchanged (out of line: the
    /// readers of an unchanged counter inline only the comparison and the copy).
    #[inline(never)]
    fn continue_changed(self, previous: &Anchored<Self>, at: Instant) -> Self {
        let prev = previous.0.marked();
        let clock = self.clock.continue_from(&Anchored(prev.clock), at);
        if clock == prev.clock
            && self.top == prev.top
            && self.dir == prev.dir
            && self.max == prev.max
        {
            return prev;
        }
        let before = Anchored(prev);
        // The edges the clock gained at `at` (a counting clock's): the counter steps by them at `at`.
        let (v0, entry) = match clock.count_at(at).saturating_sub(prev.clock.count_at(at)) {
            0 => (before.value_at(at), before.entry_at(at)),
            n => before.stepped_at(at, n),
        };
        Self {
            clock,
            anchor: Some(CounterAnchor {
                at,
                c0: clock.count_at(at),
                v0: v0 & self.max,
                entry,
            }),
            ..self
        }
    }
}

/// The wrap count of an anchored counter since its anchor ([`Anchored::wraps`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wraps(Anchored<Counter>);

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl Timeline for Wraps {
    type Value = u64;

    fn value_at(&self, t: Instant) -> u64 {
        self.0.0.walk().wraps_through(self.0.k(t))
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        let w = self.0.0.walk();
        self.0
            .instant_of(w.next_in_cycle(self.0.k(t).saturating_add(1), w.w0()))
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_seek in tests/props
impl Seek for Wraps {
    fn seek_from(&self, t: Instant, n: u64) -> Option<Instant> {
        let w = self.0.0.walk();
        match n.cmp(&self.value_at(t)) {
            Ordering::Equal => Some(t),
            Ordering::Less => None,
            Ordering::Greater => self
                .0
                .instant_of(w.w0().saturating_add((n - 1).saturating_mul(w.len().get()))),
        }
    }
}

impl Wraps {
    /// The anchor's instant, if it lies at or after `t` and the motion before wrapped there.
    pub(super) fn entered_from(&self, t: Instant) -> Option<Instant> {
        self.0
            .entry_from(t)
            .filter(|(_, e)| e.wrapped)
            .map(|(at, _)| at)
    }
}

/// True while an anchored counter's count is `v` ([`Anchored::reaches`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reaches(Anchored<Counter>, u32);

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl Timeline for Reaches {
    type Value = bool;

    fn value_at(&self, t: Instant) -> bool {
        self.0.value_at(t) == self.1
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        let (w, k, v) = (self.0.0.walk(), self.0.k(t), u64::from(self.1));
        if w.val(k) != v {
            return self.0.instant_of(w.first_k(k.saturating_add(1), v)?);
        }
        if w.val(k.saturating_add(1)) == v {
            return None;
        }
        self.0.instant_of(k.saturating_add(1))
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_seek in tests/props
impl Seek for Reaches {
    fn seek_from(&self, t: Instant, v: bool) -> Option<Instant> {
        if self.value_at(t) == v {
            Some(t)
        } else {
            self.next_change(t)
        }
    }
}

impl Reaches {
    /// The anchor's instant, if it lies at or after `t` and the motion before stepped onto `v` there.
    pub(super) fn entered_from(&self, t: Instant) -> Option<Instant> {
        let v = self.1;
        self.0
            .entry_from(t)
            .filter(|(_, e)| e.before != v && e.reached == v)
            .map(|(at, _)| at)
    }
}

/// True while an anchored counter's count is below `v` ([`Anchored::below`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Below(Anchored<Counter>, u32);

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl Timeline for Below {
    type Value = bool;

    fn value_at(&self, t: Instant) -> bool {
        self.0.value_at(t) < self.1
    }

    /// Up: false at `v`, true at the step onto 0. Down: true at `v - 1`, false at the wrap onto `top`.
    fn next_change(&self, t: Instant) -> Option<Instant> {
        let (w, k, v) = (self.0.0.walk(), self.0.k(t), u64::from(self.1));
        let below = w.val(k) < v;
        let target = match (w.dir, below) {
            (Direction::Up, true) => Some(v),
            (Direction::Down, false) => v.checked_sub(1),
            _ => None,
        };
        let by_value = target.and_then(|target| w.first_k(k.saturating_add(1), target));
        let onto = match w.dir {
            Direction::Up => 0,
            Direction::Down => w.top,
        };
        let by_wrap = ((onto < v) != below).then(|| w.next_in_cycle(k.saturating_add(1), w.s0()));
        self.0
            .instant_of(by_value.into_iter().chain(by_wrap).min()?)
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_seek in tests/props
impl Seek for Below {
    fn seek_from(&self, t: Instant, v: bool) -> Option<Instant> {
        if self.value_at(t) == v {
            Some(t)
        } else {
            self.next_change(t)
        }
    }
}

impl Below {
    /// The anchor's instant, if it lies at or after `t` and the motion before stepped below `v` there.
    pub(super) fn entered_from(&self, t: Instant) -> Option<Instant> {
        let v = self.1;
        self.0
            .entry_from(t)
            .filter(|(_, e)| e.before >= v && e.reached < v)
            .map(|(at, _)| at)
    }
}

#[cfg(test)]
#[path = "counter_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "counter_counting_tests.rs"]
mod counting_tests;
