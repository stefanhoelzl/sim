//! Clock forms, anchored values, and `Continuous`.
//!
//! A form is `source -> ratio -> (gate, divide) x 2`, each stage optional, folded from the operations as a chain
//! applies them. The source is the root clock or an anchored clock, copied in, or the identity of a counting
//! clock's input and what it read of the input. The anchor's parameters live in the form (`anchor`), so
//! `Anchored<Clock>` is a typed view without state of its own, and an operation on an anchored form starts a new
//! form whose source is that anchored clock (the anchored mark). A counting clock's edges come at continuations,
//! never from a grid: a continuation feeds the edges its source gained at its instant through the pairs, and the
//! anchor keeps how many of its count came at its own instant, so a form on it takes them there too.

use std::cmp::Ordering;
use std::num::NonZeroU64;
use std::ops::Deref;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sim_time::Ratio;
use sim_types::{Freq, Instant, Ticks};

use super::timeline::{Seek, Timeline};
use crate::Countable;

/// What a continuation of a `#[continuous]` result carries from the value before.
pub trait Continuous: Sized {
    /// What a continuation needs of the value before: for a clock or a counter its anchored value, for a latch
    /// the instant it is set.
    type Carried: Clone + PartialEq + Serialize + DeserializeOwned;
    /// The carried part of `self` at instant `at`.
    fn carried(&self, at: Instant) -> Self::Carried;
    /// The value that continues the value before, whose carried part at `at` is `previous`.
    #[must_use]
    fn continue_from(self, previous: &Self::Carried, at: Instant) -> Self;
}

/// An anchored value: a typed view of a form ([`Clock`], [`super::Counter`], [`super::Latch`]) whose anchor the
/// framework set. Only an anchored value is a timeline.
///
/// Only the framework makes one: the accessor of a `#[continuous]` method and a clock input give it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchored<T>(pub(super) T);

impl<T> Deref for Anchored<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

/// The anchorings of the tests and of the `check` helpers; the framework anchors a `#[continuous]` result through
/// [`super::anchors::Anchorable`].
#[cfg(any(test, feature = "check"))]
impl<T: Continuous> Anchored<T> {
    /// The first anchoring of `form`: its grid starts at `Instant::ZERO`.
    pub(crate) fn first(form: T) -> Self {
        let fresh = form.carried(Instant::ZERO);
        Self(form.continue_from(&fresh, Instant::ZERO))
    }
}

/// The continuation of the tests, the `check` helpers, and the harness's driven clocks.
impl<T: Continuous> Anchored<T> {
    /// `form` continued at `at` from the value before, whose carried part is `previous`.
    pub(crate) fn continued(form: T, previous: &T::Carried, at: Instant) -> Self {
        Self(form.continue_from(previous, at))
    }
}

/// Whether a gate passes the edges of its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ClockEnable {
    /// The gate passes the edges.
    Enabled,
    /// The gate holds the count.
    Disabled,
}

impl From<bool> for ClockEnable {
    fn from(bit: bool) -> Self {
        if bit { Self::Enabled } else { Self::Disabled }
    }
}

/// What a counting clock ([`Clock::counting`]) counts of its input, as an evaluation read it. Each kind holds the
/// input's identity, `input`: the id of its cell as the visit of the model's cells gave it
/// ([`crate::track::CellId::index`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Counted {
    /// A finite value, its own bit `value` among the values of its type (a [`crate::Finite`] value's bit); `passes`
    /// holds the bits of the values whose change into it passes the predicate.
    Value { input: u32, value: u32, passes: u32 },
    /// A stream that has counted `seen` items: each item is an edge.
    Items { input: u32, seen: u64 },
}

impl Counted {
    /// The edges of the change from `before`, what an evaluation read before: one for a changed value of the same
    /// input whose change passes, one per new item of the same stream; none after another input, or after another
    /// kind.
    fn edges_since(self, before: Self) -> u64 {
        match (self, before) {
            (
                Self::Value {
                    input,
                    value,
                    passes,
                },
                Self::Value {
                    input: was,
                    value: from,
                    ..
                },
            ) if input == was => u64::from(value != from && passes & from != 0),
            (
                Self::Items { input, seen },
                Self::Items {
                    input: was,
                    seen: before,
                },
            ) if input == was => seen.saturating_sub(before),
            _ => 0,
        }
    }
}

/// An anchored clock's identity and its steps: `id`, the `#[continuous]` method whose slot anchors it
/// ([`super::anchors::AnchorId`]; `u32::MAX`, which no id is, for a clock no placed slot anchors), and
/// `stepped`, the edges among its count that came at its anchor's instant from a counting clock before it, as many
/// as the count can hold. Packed to 4-byte alignment, so a source's [`Kind`] stays 16 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C, packed(4))]
struct Tag {
    id: u32,
    stepped: u64,
}

impl Tag {
    /// No identity, no step.
    const NONE: Self = Self {
        id: u32::MAX,
        stepped: 0,
    };
}

/// What gives a source its edges: a grid of its own, with the anchor's [`Tag`] of an anchored clock, or the changes
/// of an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    Edges { tag: Tag },
    Counted(Counted),
}

/// The source of a form: the root clock, an anchored clock (its count at its anchor, its steps there, and its
/// edges after it), or a counting input (no grid, count 0: its edges enter only at a continuation).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Source {
    at: Instant,
    count: u64,
    grid: Option<Ratio>,
    kind: Kind,
}

impl Source {
    const ROOT: Self = Self {
        at: Instant::ZERO,
        count: 0,
        grid: Some(Ratio::ROOT),
        kind: Kind::Edges { tag: Tag::NONE },
    };

    /// Whether this source continues `before`: the same anchored clock ([`Tag::id`]; its steps may differ), or a
    /// counting clock of the same input that read the same.
    fn follows(&self, before: &Self) -> bool {
        match (self.kind, before.kind) {
            (Kind::Edges { tag }, Kind::Edges { tag: was }) => tag.id == was.id,
            (now, then) => now == then,
        }
    }

    /// The edges this source gained at `at` over `before`, the source of the value before. Of a counting input,
    /// the edges of its change since `before` read it ([`Counted::edges_since`]). Of an anchored clock, the steps
    /// of an anchor at `at` that `before`, the same clock (the same [`Tag::id`]) before or during its steps, has
    /// not counted yet; none for another clock (a mux that switched arms: the steps came before it followed the
    /// new arm), one anchored earlier, or one without steps.
    fn gained_since(&self, before: &Self, at: Instant) -> u64 {
        match (self.kind, before.kind) {
            (Kind::Counted(now), Kind::Counted(then)) => now.edges_since(then),
            (Kind::Edges { tag }, Kind::Edges { tag: was }) if tag.id == was.id => {
                let then = before.count_at(at);
                let steps_from = self.count.saturating_sub(tag.stepped);
                if self.at == at && (steps_from..=self.count).contains(&then) {
                    self.count - then
                } else {
                    0
                }
            }
            _ => 0,
        }
    }

    fn count_at(&self, t: Instant) -> u64 {
        match self.grid {
            Some(g) if t > self.at => self.count.saturating_add(g.edges_through(t)),
            _ => self.count,
        }
    }

    fn grid_after(&self, t: Instant) -> Option<Ratio> {
        Some(self.grid?.after(t.max(self.at)))
    }

    /// The exact instant of the first edge at or after `t`, as a numerator over the grid's denominator. Instant 0
    /// is an edge of every clock: its count 0.
    fn origin_at(&self, t: Instant) -> Origin {
        Origin::from(match self.grid {
            Some(g) if t > Instant::ZERO => g.first_at_or_after(t),
            _ => 0,
        })
    }
}

/// One gate and the prescaler behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pair {
    enable: bool,
    div: u64,
}

/// How many of the two pairs a form uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Stages {
    Zero,
    One,
    Two,
}

/// The pairs of a form, the first `len` of them in use; held as columns, so the flags pack into one word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Pairs {
    div: [u64; 2],
    enable: [bool; 2],
    len: Stages,
}

impl Pairs {
    const NONE: Self = Self {
        div: [1; 2],
        enable: [true; 2],
        len: Stages::Zero,
    };

    const fn len(&self) -> usize {
        match self.len {
            Stages::Zero => 0,
            Stages::One => 1,
            Stages::Two => 2,
        }
    }

    const fn get(&self, i: usize) -> Pair {
        Pair {
            enable: self.enable[i],
            div: self.div[i],
        }
    }

    fn iter(&self) -> impl Iterator<Item = Pair> + '_ {
        (0..self.len()).map(|i| self.get(i))
    }

    /// The index of the last pair in use.
    const fn last(&self) -> Option<usize> {
        self.len().checked_sub(1)
    }

    fn set(&mut self, i: usize, pair: Pair) {
        self.div[i] = pair.div;
        self.enable[i] = pair.enable;
    }

    /// Adds a pair; past two, the pair folds into the second.
    fn push(&mut self, pair: Pair) {
        let (i, len, pair) = match self.len {
            Stages::Zero => (0, Stages::One, pair),
            Stages::One => (1, Stages::Two, pair),
            Stages::Two => {
                let b = self.get(1);
                let folded = Pair {
                    enable: b.enable && pair.enable,
                    div: times(b.div, pair.div),
                };
                (1, Stages::Two, folded)
            }
        };
        self.set(i, pair);
        self.len = len;
    }
}

/// A ratio's grid origin, a numerator over the source grid's denominator, held as two 64-bit halves so that a
/// form needs no 16-byte alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Origin {
    lo: u64,
    hi: u64,
}

impl From<u128> for Origin {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the two halves of the value: its low and its high 64 bits"
    )]
    fn from(v: u128) -> Self {
        Self {
            lo: v as u64,
            hi: (v >> 64) as u64,
        }
    }
}

impl From<Origin> for u128 {
    fn from(o: Origin) -> Self {
        (Self::from(o.hi) << 64) | Self::from(o.lo)
    }
}

/// The anchor of a clock: the instant and count where its form began, its [`Tag`] (its identity, and the edges
/// among that count that came at that instant from a counting source), the ratio's grid origin, each divide's
/// phase there, and the output edges after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Anchor {
    at: Instant,
    count: u64,
    tag: Tag,
    origin: Origin,
    phases: [u64; 2],
    out: Option<Ratio>,
}

/// The output edges of an anchored clock after its anchor, at `at` (`out`: `None` while it stops): all that counting
/// edges from an instant on needs, so a latency keeps this, not the whole clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EdgeGrid {
    at: Instant,
    out: Option<Ratio>,
}

impl EdgeGrid {
    /// The instant of the `n`-th edge after `t` (`t` itself for no edge); `None` if it never comes (a stopped clock,
    /// or past the end of time). An edge at `t` is not after it, and no edge comes before the anchor's grid.
    #[inline]
    pub(super) fn nth_after(self, t: Instant, n: u64) -> Option<Instant> {
        let Some(before) = n.checked_sub(1) else {
            return Some(t);
        };
        let out = self.out?;
        let passed = if t > self.at { out.edges_through(t) } else { 0 };
        out.edge_instant(passed.checked_add(before)?)
    }
}

/// Where a form is anchored: its instant, its count, and its [`Tag`].
#[derive(Clone, Copy, Debug)]
struct Start {
    at: Instant,
    count: u64,
    tag: Tag,
}

impl Start {
    /// Count 0 at `Instant::ZERO`.
    const ZERO: Self = Self::at(Instant::ZERO, 0);

    /// Count `count` at `at`, no identity and no edge of it at `at`.
    const fn at(at: Instant, count: u64) -> Self {
        Self {
            at,
            count,
            tag: Tag::NONE,
        }
    }
}

impl Anchor {
    /// The output edges after the anchor.
    const fn grid(&self) -> EdgeGrid {
        EdgeGrid {
            at: self.at,
            out: self.out,
        }
    }

    #[inline]
    fn count_at(&self, t: Instant) -> u64 {
        match self.out {
            Some(g) if t > self.at => self.count.saturating_add(g.edges_through(t)),
            _ => self.count,
        }
    }

    fn next_edge(&self, t: Instant) -> Option<Instant> {
        let g = self.out?;
        g.edge_instant(g.edges_through(t.max(self.at)))
    }

    /// The first instant at or after `t` with count `n`, where `now` is the count at `t`.
    #[inline]
    fn seek_count(&self, t: Instant, n: u64, now: u64) -> Option<Instant> {
        match n.cmp(&now) {
            Ordering::Equal => Some(t),
            Ordering::Less => None,
            Ordering::Greater => self.edge_after(n - self.count - 1),
        }
    }

    /// The instant of the `j`-th edge after the anchor (from 0): edge `count + 1 + j`.
    fn edge_after(&self, j: u64) -> Option<Instant> {
        self.out?.edge_instant(j)
    }

    /// [`Anchored::edge_instant`] of a clock with this anchor.
    #[inline]
    fn edge_instant(&self, n: u64) -> Result<Instant, BeforeAnchor> {
        match n.cmp(&self.count) {
            Ordering::Less => Err(BeforeAnchor),
            Ordering::Equal => Ok(self.at),
            Ordering::Greater => Ok(self.edge_after(n - self.count - 1).unwrap_or(Instant::MAX)),
        }
    }
}

/// A clock form: a chain of operations from the root clock or an anchored clock. A form has no count; the
/// framework anchors it ([`Anchored`]).
///
/// A form holds up to two pairs of a gate and a prescaler after its ratio. A longer chain folds its extra
/// prescaler into the one before the gate, which changes only the phase across that gate's restart. A `ratio`
/// after a `divide` folds the divide into the ratio. A `divide(0)`, a `ratio` with a 0, a period below 1 ps, and
/// a division past 64 bits give a clock that never ticks.
///
/// ```
/// use sim_periph::time::{Clock, ClockEnable};
///
/// let hsi16 = Clock::root().divide(62_500).gate(ClockEnable::Enabled); // 1 THz / 62 500
/// let pll = Clock::root().ratio(10, 62_500);                            // the same edges x 10
/// assert_ne!(hsi16, pll);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clock {
    source: Source,
    ratio: Option<(u64, NonZeroU64)>,
    pairs: Pairs,
    anchor: Option<Anchor>,
}

impl Clock {
    /// The root clock: one edge per picosecond, never stopped.
    #[must_use]
    pub const fn root() -> Self {
        Self {
            source: Source::ROOT,
            ratio: None,
            pairs: Pairs::NONE,
            anchor: None,
        }
    }

    /// Edges only while `e` is [`ClockEnable::Enabled`]. In front of a prescaler a closed gate stops it; behind
    /// it, the gate hides its edges.
    #[inline]
    #[must_use]
    pub fn gate(self, e: ClockEnable) -> Self {
        let mut s = self.sealed();
        let on = e == ClockEnable::Enabled;
        match s.pairs.last() {
            Some(i) if s.pairs.div[i] == 1 => s.pairs.enable[i] &= on,
            _ => s.pairs.push(Pair { enable: on, div: 1 }),
        }
        s
    }

    /// One edge for every `n` edges.
    #[inline]
    #[must_use]
    pub fn divide(self, n: u32) -> Self {
        let mut s = self.sealed();
        match s.pairs.last() {
            Some(i) => s.pairs.div[i] = times(s.pairs.div[i], n.into()),
            None => s.pairs.push(Pair {
                enable: true,
                div: n.into(),
            }),
        }
        s
    }

    /// `n` edges for every `m` edges (a phase-locked loop: x N / M). The gates before it join the gate after it,
    /// and the prescalers before it multiply `m`.
    #[must_use]
    pub fn ratio(self, n: u64, m: u64) -> Self {
        let s = self.sealed();
        let (div, enable) = s
            .pairs
            .iter()
            .fold((1, true), |(d, e), p| (times(d, p.div), e && p.enable));
        let (n0, m0) = s.ratio.unwrap_or((1, NonZeroU64::MIN));
        let m = (u128::from(m0.get()) * u128::from(m)).checked_mul(u128::from(div));
        let ratio = m.map_or(NEVER, |m| reduced(u128::from(n0) * u128::from(n), m));
        Self {
            source: s.source,
            ratio: Some(ratio),
            ..Self::root()
        }
        .gate(ClockEnable::from(enable))
    }

    /// One edge for every change of `input` that passes `predicate` over its [`Change`](super::Change); for a
    /// stream input, one edge per item, every item (its predicate over `Change<()>` isn't asked). The clock keeps
    /// the input's identity and what it read of the input, not the borrow, and the framework counts its edges where
    /// it anchors it: a counting clock in a `#[continuous]` method moves at each passing change of `input`, at the
    /// instant the input delivers it. A switch to the counting clock of another input counts no edge. A counting
    /// clock has no edges ahead (`freq()` is `None`); gates and prescalers after it count its edges, and a `ratio`
    /// after it never ticks.
    ///
    /// ```
    /// use sim_periph::time::{Change, Clock, LevelChange};
    /// use sim_periph::{Level, Sampled};
    ///
    /// let etr: Sampled<Level> = Sampled::default();
    /// let rising = Clock::counting(&etr, |change| change.is_rising());
    /// let falling = Clock::counting(&etr, |change: Change<Level>| change.is_falling());
    /// assert_ne!(rising, falling);
    /// ```
    #[must_use]
    pub fn counting<I: Countable>(input: &I, predicate: fn(I::Change) -> bool) -> Self {
        input.counting_clock(predicate)
    }

    /// The counting clock of what an evaluation read of its input ([`Countable::counting_clock`]).
    pub(crate) const fn of_counted(counted: Counted) -> Self {
        Self {
            source: Source {
                grid: None,
                kind: Kind::Counted(counted),
                ..Source::ROOT
            },
            ..Self::root()
        }
    }

    /// A form whose source is this clock, if it is anchored; else the form itself.
    #[inline]
    pub(super) fn sealed(self) -> Self {
        match self.anchor {
            Some(a) => Self {
                source: Source {
                    at: a.at,
                    count: a.count,
                    grid: a.out,
                    kind: Kind::Edges { tag: a.tag },
                },
                ..Self::root()
            },
            None => self,
        }
    }

    /// `freq` edges per second of the root clock: `Clock::root().ratio(f, 10^12)` with the frequency's exact
    /// fraction (a clock the harness drives by its frequency).
    pub(crate) fn per_second(freq: Freq) -> Self {
        let ratio = reduced(u128::from(freq.num()), u128::from(freq.den()) * PS_PER_S);
        Self {
            ratio: Some(ratio),
            ..Self::root()
        }
        .gate(ClockEnable::Enabled)
    }

    fn unmarked(self) -> Self {
        Self {
            anchor: None,
            ..self
        }
    }

    /// The edges entering the pairs from `at` on: the ratio's grid from `origin`, or the source's.
    fn input(&self, at: Instant, origin: Origin) -> Option<Ratio> {
        match self.ratio {
            Some((n, m)) => {
                Some(Ratio::ratio_from(origin.into(), self.source.grid?, n, m.get())?.after(at))
            }
            None => self.source.grid_after(at),
        }
    }

    fn anchor_at(&self, start: Start, origin: Origin, phases: [u64; 2]) -> Anchor {
        let Start { at, count, tag } = start;
        let out = self
            .pairs
            .iter()
            .zip(phases)
            .fold(self.input(at, origin), |g, (p, phase)| {
                g.filter(|_| p.enable).and_then(|g| g.divided(p.div, phase))
            });
        Anchor {
            at,
            count,
            tag,
            origin,
            phases,
            out,
        }
    }

    /// `edges` input edges at one instant through the pairs whose phases are `phases`: each open gate passes them,
    /// each prescaler counts them on from its phase. The phases after them, and the output edges.
    fn feed(&self, mut phases: [u64; 2], edges: u64) -> ([u64; 2], u64) {
        let mut n = edges;
        for (p, phase) in self.pairs.iter().zip(&mut phases) {
            if !p.enable {
                return (phases, 0);
            }
            let total = phase.saturating_add(n);
            n = total.checked_div(p.div).unwrap_or(0);
            *phase = total.checked_rem(p.div).unwrap_or(0);
        }
        (phases, n)
    }

    /// The anchor of a form, or of an unanchored form its first anchoring at `Instant::ZERO`.
    #[inline]
    fn anchor(&self) -> Anchor {
        match self.anchor {
            Some(a) => a,
            None => self.first_anchor(),
        }
    }

    /// The first anchoring of an unanchored form at `Instant::ZERO` (out of line: an anchored clock has its
    /// anchor, so the readers of one inline only the copy).
    #[cold]
    #[inline(never)]
    fn first_anchor(&self) -> Anchor {
        self.anchor_at(Start::ZERO, Origin::from(0), [0; 2])
    }

    fn marked(self) -> Self {
        Self {
            anchor: Some(self.anchor()),
            ..self
        }
    }

    fn with_anchor(self, start: Start, origin: Origin, phases: [u64; 2]) -> Self {
        Self {
            anchor: Some(self.anchor_at(start, origin, phases)),
            ..self
        }
    }

    /// The tag of an anchor at `at` that keeps the count there: the anchor's identity, and its steps if it lies at
    /// `at`.
    fn tag_at(&self, at: Instant) -> Tag {
        self.on_anchor(|a| Tag {
            id: a.tag.id,
            stepped: if a.at == at { a.tag.stepped } else { 0 },
        })
    }

    /// `f` of the anchor, read where an anchored form holds it.
    #[inline]
    fn on_anchor<R>(&self, f: impl FnOnce(&Anchor) -> R) -> R {
        match &self.anchor {
            Some(a) => f(a),
            None => f(&self.first_anchor()),
        }
    }

    #[inline]
    pub(super) fn count_at(&self, t: Instant) -> u64 {
        self.on_anchor(|a| a.count_at(t))
    }

    /// The anchor's count and its output edges as a whole-picosecond grid `(first, period)` (`None`
    /// while stopped); `None` for edges at fractional picoseconds. The formula of a counter on this clock
    /// (`Anchored<Counter>::formula`).
    pub(super) fn whole_grid(&self) -> Option<(u64, Option<(u64, NonZeroU64)>)> {
        // The grid's first edge lies after the anchor: `count_at` counts edges only after it.
        self.on_anchor(|a| {
            let grid = match a.out {
                None => None,
                Some(g) => {
                    let (period, den) = g.spacing();
                    let first = (g.edge_exact(0).filter(|_| den.get() == 1))
                        .and_then(|first| u64::try_from(first).ok())?;
                    Some((first, period))
                }
            };
            Some((a.count, grid))
        })
    }

    pub(super) fn next_edge(&self, t: Instant) -> Option<Instant> {
        self.on_anchor(|a| a.next_edge(t))
    }

    /// The first instant at or after `t` with count `n`.
    pub(super) fn seek_count(&self, t: Instant, n: u64) -> Option<Instant> {
        self.on_anchor(|a| a.seek_count(t, n, a.count_at(t)))
    }

    /// The output edges after the anchor, which a latency counts.
    pub(super) fn edges_after_anchor(&self) -> EdgeGrid {
        self.on_anchor(Anchor::grid)
    }

    /// The instant of the `n`-th edge after `t`: [`Clock::seek_count`] of the count at `t` plus `n` ([`EdgeGrid`]).
    #[inline]
    pub(super) fn seek_edges_after(&self, t: Instant, n: u64) -> Option<Instant> {
        self.on_anchor(|a| a.grid().nth_after(t, n))
    }

    /// The phase of each divide at `t`: its input edges counted since its last output edge.
    fn phases_at(&self, t: Instant) -> [u64; 2] {
        let a = self.anchor();
        let mut out = a.phases;
        let mut g = self.input(a.at, a.origin);
        for ((p, phase), slot) in self.pairs.iter().zip(a.phases).zip(&mut out) {
            let entering = g.filter(|_| p.enable);
            if let Some(e) = entering {
                *slot = phase
                    .saturating_add(e.edges_through(t.max(a.at)))
                    .checked_rem(p.div)
                    .unwrap_or(0);
            }
            g = entering.and_then(|e| e.divided(p.div, phase));
        }
        out
    }

    /// Whether this form is the form of the anchored clock `other` unchanged: the same operations on the same
    /// source (the common case of a continuation: the input's anchored clock unchanged), so `other` continues as
    /// itself, without the copies of a continuation.
    #[expect(
        clippy::inline_always,
        reason = "systick_isr_at_400_ticks callgrind: with `#[inline]` the comparison of the source's kind left it \
                  out of line (23 924 193 Ir/iter with `#[inline]`, 23 872 327 always inlined)"
    )]
    #[inline(always)]
    pub(super) fn continues_as(&self, other: &Self) -> bool {
        other.anchor.is_some()
            && self.source == other.source
            && self.ratio == other.ratio
            && self.pairs == other.pairs
    }

    /// The same operations on sources with the same edges from `t` on; an identical source (the common case: the
    /// input's anchored clock unchanged) needs no grid arithmetic.
    fn same_form(&self, other: &Self, t: Instant) -> bool {
        self.ratio == other.ratio
            && self.pairs == other.pairs
            && (self.source == other.source
                || (self.source.grid_after(t) == other.source.grid_after(t)
                    && self.source.count_at(t) == other.source.count_at(t)))
    }

    /// Whether the form keeps no state that its source moves while it has no edge: no ratio (whose grid origin
    /// follows its parent's edges) and no prescaler in front of its first closed gate (which counts on while the
    /// output holds). Such a form without edges is the same timeline whatever its source does.
    fn holds_still(&self) -> bool {
        self.ratio.is_none()
            && self
                .pairs
                .iter()
                .take_while(|p| p.enable)
                .all(|p| p.div == 1)
    }
}

/// `a * b`, or 0 (a clock that never ticks) past 64 bits.
fn times(a: u64, b: u64) -> u64 {
    a.checked_mul(b).unwrap_or(0)
}

/// The ratio of a clock that never ticks.
const NEVER: (u64, NonZeroU64) = (0, NonZeroU64::MIN);

/// `n / m` reduced; [`NEVER`] for `m == 0` and past 64 bits.
fn reduced(n: u128, m: u128) -> (u64, NonZeroU64) {
    let g = gcd(n, m).max(1);
    match (
        u64::try_from(n / g),
        u64::try_from(m / g).map(NonZeroU64::new),
    ) {
        (Ok(n), Ok(Some(m))) => (n, m),
        _ => NEVER,
    }
}

const fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

/// An instant of an edge before the anchor of a clock, which the anchored clock no longer knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the edge lies before the anchor of the clock")]
pub struct BeforeAnchor;

/// Picoseconds per second.
const PS_PER_S: u128 = 1_000_000_000_000;

impl Anchor {
    /// The frequency of the edges after the anchor, `None` while stopped.
    ///
    /// `den * 10^12 / period` Hz for edges `period / den` ps apart. A grid's period is at least 1 ps and its
    /// denominator at least 1 ([`Ratio`]), so the rate lies between `1 / period` Hz and 10^12 Hz, and every value
    /// below fits 64 bits except the reduced numerator.
    ///
    /// # Panics
    /// If a term of the rate is 0 (`anchor-freq-terms`, sim-periph README "Invariants not enforced by types").
    fn freq(&self) -> Option<Freq> {
        let (period, den) = self.out?.spacing();
        let (n, d) = (u128::from(den.get()) * PS_PER_S, u128::from(period.get()));
        let g = gcd(n, d);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the reduced period divides the grid's period, a 64-bit value"
        )]
        let (n, d) = (n / g, (d / g) as u64);
        let (num, den) = match u64::try_from(n) {
            Ok(n) => (n, d),
            Err(_) => nearest_fit(n, d),
        };
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: anchor-freq-terms (a grid's period and denominator are at least 1, so \
                      neither term of its rate is 0)"
        )]
        let freq = Freq::new(num, den).expect("the rate of a running grid");
        Some(freq)
    }
}

/// The fraction near `n / d` with a 64-bit numerator, for `n` past 64 bits and `n / d` at most 10^12: the
/// denominator `u64::MAX / (n / d + 1)`, so the numerator, the rounded `n / d` times it, fits. Its error is at most
/// half a step of that denominator.
fn nearest_fit(n: u128, d: u64) -> (u64, u64) {
    let d_wide = u128::from(d);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the whole part of a rate of at most 10^12 Hz, and a remainder below d"
    )]
    let (whole, rest) = ((n / d_wide) as u64, (n % d_wide) as u64);
    let den = u64::MAX / (whole + 1);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the rounded rest / d of one step of den: at most den"
    )]
    let part = ((u128::from(rest) * u128::from(den) + d_wide / 2) / d_wide) as u64;
    (whole * den + part, den)
}

impl Anchored<Clock> {
    /// The frequency of the clock's edges after its anchor, `None` while it is stopped (gated off, or a stopped
    /// source): the rate a model derives a physical duration from, such as the bit time of a character it sends.
    /// A frequency whose numerator does not fit 64 bits is rounded to the denominator `u64::MAX / (h + 1)`, for `h`
    /// its whole hertz: it lies within half a step of that denominator.
    ///
    /// ```
    /// use sim_periph::time::{Clock, ClockEnable, check};
    /// use sim_periph::Freq;
    ///
    /// let hsi16 = check::anchor(Clock::root().divide(62_500));
    /// assert_eq!(hsi16.freq(), Freq::hz(16_000_000).ok());
    /// let off = check::anchor(Clock::root().gate(ClockEnable::Disabled));
    /// assert_eq!(off.freq(), None);
    /// ```
    ///
    /// # Panics
    /// If a term of the rate is 0 (`anchor-freq-terms`, sim-periph README "Invariants not enforced by types").
    #[must_use]
    pub fn freq(&self) -> Option<Freq> {
        self.0.on_anchor(Anchor::freq)
    }

    /// The clock a producer of `freq` edges per second of the root clock drives at `at` after this one, the one rule
    /// of driving a clock input by its frequency (`__private::driven_clock`, `time::check::driven`):
    /// [`Clock::per_second`] continued from this clock (unchanged if it is that clock); `None` gates the running
    /// form off with the count held (a stopped clock stays as it is); `Some` after a stopped clock restarts at `at`,
    /// its next edge one period later, as a gate that opens does.
    pub(crate) fn driven(&self, freq: Option<Freq>, at: Instant) -> Self {
        let running = self.freq();
        let form = match (freq, running) {
            (Some(f), _) => Clock::per_second(f),
            (None, Some(f)) => Clock::per_second(f).gate(ClockEnable::Disabled),
            (None, None) => return *self,
        };
        let clock = Self::continued(form, &self.carried(at), at);
        if running.is_none() {
            clock.restart(at)
        } else {
            clock
        }
    }

    /// Whether the clock has edges after its anchor (not gated off, not stopped by its source): whether
    /// [`Anchored::freq`] is `Some`, without computing the frequency.
    ///
    /// A framework query, hidden and banned in the model crates, where a model asks `freq().is_some()`. Its users:
    /// the run loop's processor clock (`sim-machine` `cpu_clock.rs`, once per plan), the slot's and the harness's
    /// stopped-clock checks. Exit: none planned; it stays the framework's form of the question.
    #[doc(hidden)]
    #[inline]
    #[must_use]
    pub fn runs(&self) -> bool {
        self.0.on_anchor(|a| a.out.is_some())
    }

    /// The instant of edge `n`: for `n` above the anchor's count its exact instant rounded up once
    /// (`Instant::MAX` if it never comes), for `n` equal to it the anchor's instant.
    ///
    /// A framework query, hidden: a model seeks a count instead (`seek_from`). Its users: the run loop's processor
    /// clock (`sim-machine` `cpu_clock.rs`: the start of a cycle), [`super::Step::then_at_count`], and GPDMA's kept
    /// beat engine (`gpdma/transfer.rs`, `gpdma/batch.rs`). Exit: GPDMA's use goes with its kept engine in the
    /// rewrite of GPDMA's transfers; the other two stay.
    ///
    /// # Errors
    /// [`BeforeAnchor`] for `n` below the anchor's count.
    #[doc(hidden)]
    pub fn edge_instant(&self, n: u64) -> Result<Instant, BeforeAnchor> {
        self.0.on_anchor(|a| a.edge_instant(n))
    }

    /// A clock that is stopped and has counted no edge: the value of an unconnected clock input (and of a clock
    /// net before its producer's first commit). The machine's start reaches it as
    /// [`crate::__private::stopped_clock`].
    #[must_use]
    pub(crate) fn stopped() -> Self {
        Self::fresh(Clock::root().gate(ClockEnable::Disabled), Instant::ZERO)
    }

    /// Whether `other` is the same timeline as this clock from `at` on: the same value, or both without an edge
    /// after `at` and with the same count there (a closed gate, whatever its source; the stopped clock).
    pub(crate) fn same_timeline(&self, other: &Self, at: Instant) -> bool {
        self == other
            || (self.next_change(at).is_none()
                && other.next_change(at).is_none()
                && self.value_at(at) == other.value_at(at))
    }

    /// The edges from edge `first` on as one grid, for many conversions without 128-bit arithmetic (the
    /// processor clock's cycle times): the exact instant of edge `first` as a numerator over the grid's
    /// denominator and the spacing `(period, den)` ([`sim_time::Ratio::spacing`]), so edge `first + n` is at
    /// [`Anchored::edge_instant`]`(first + n)`. `None` while the clock is stopped, for `first` below the anchor's
    /// count, and for `first` at it where the anchor is not one period before the next edge (then `edge_instant`
    /// answers).
    ///
    /// A framework query, hidden and banned in the model crates. Its one user: the run loop's cycle times
    /// (`sim-machine` `cpu_clock.rs` `CpuTimes::renew`). Exit: none planned.
    #[doc(hidden)]
    #[must_use]
    pub fn edge_grid(&self, first: Ticks) -> Option<(u128, (NonZeroU64, NonZeroU64))> {
        let a = self.0.anchor();
        let grid = a.out?;
        let exact = match first.get().checked_sub(a.count)? {
            0 => grid.exact_before_first(a.at),
            n => grid.edge_exact(n - 1),
        };
        exact.map(|exact| (exact, grid.spacing()))
    }

    /// `form` anchored at `at` with nothing before it: count 0 at `at`, every divide's period starting there, and
    /// a ratio's grid origin its parent's first edge at or after `at`.
    pub(super) fn fresh(form: Clock, at: Instant) -> Self {
        let form = form.unmarked();
        Self(form.with_anchor(Start::at(at, 0), form.source.origin_at(at), [0; 2]))
    }

    /// `restart()`: the count kept (with the identity, and the edges among the count that came at `at`), every
    /// divide's period starts over at `at`, and a ratio's grid origin is its parent's first edge at or after `at`.
    pub(crate) fn restart(&self, at: Instant) -> Self {
        let form = self.0.unmarked();
        let start = Start {
            tag: self.0.tag_at(at),
            ..Start::at(at, self.0.count_at(at))
        };
        Self(form.with_anchor(start, form.source.origin_at(at), [0; 2]))
    }

    /// This clock as the one the `#[continuous]` method of `id` anchors ([`super::anchors::AnchorId`]): a form on
    /// it takes its steps only while it follows this clock.
    pub(super) fn identified(&self, id: u32) -> Self {
        let a = self.0.anchor();
        Self(Clock {
            anchor: Some(Anchor {
                tag: Tag { id, ..a.tag },
                ..a
            }),
            ..self.0
        })
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl Timeline for Anchored<Clock> {
    type Value = u64;

    #[inline]
    fn value_at(&self, t: Instant) -> u64 {
        self.0.count_at(t)
    }

    #[inline]
    fn next_change(&self, t: Instant) -> Option<Instant> {
        self.0.next_edge(t)
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_seek in tests/props
impl Seek for Anchored<Clock> {
    fn seek_from(&self, t: Instant, n: u64) -> Option<Instant> {
        self.0.seek_count(t, n)
    }
}

/// A form whose source is the anchored clock: a mux arm, the clock of a counter.
impl From<Anchored<Clock>> for Clock {
    fn from(a: Anchored<Clock>) -> Self {
        a.0.sealed()
    }
}

impl Continuous for Clock {
    type Carried = Anchored<Self>;

    fn carried(&self, _at: Instant) -> Anchored<Self> {
        Anchored(self.marked())
    }

    /// The count at `at` is kept; a ratio over the same source grid keeps its origin, a changed one starts at its
    /// parent's first edge at or after `at`; each divide keeps its group position (clamped into the new group),
    /// or starts over below a ratio that took a new origin. An unchanged form gives the value before itself. The
    /// edges a counting source or an anchored source gained at `at` enter the pairs at `at`.
    #[inline]
    fn continue_from(self, previous: &Anchored<Self>, at: Instant) -> Self {
        if self.continues_as(&previous.0) {
            return previous.0;
        }
        self.continue_changed(previous, at)
    }
}

impl Clock {
    /// [`Continuous::continue_from`] of a form that is not the form of `previous` unchanged (out of line: the
    /// readers of an unchanged clock inline only the comparison and the copy).
    #[inline(never)]
    fn continue_changed(self, previous: &Anchored<Self>, at: Instant) -> Self {
        let prev = previous.0.marked();
        let prev_anchor = prev.anchor();
        let form = self.unmarked();
        // A ratio's grid has no place for edges at one instant: over a counting source it never ticks.
        let gained = match form.ratio {
            None => form.source.gained_since(&prev.source, at),
            Some(_) => 0,
        };
        // A counting source that read another value keeps it, and a form that switched to another anchored clock
        // follows it, even with no edge: the next change, or the next step of the new clock, starts from it.
        let moved = gained > 0 || !form.source.follows(&prev.source);
        if !moved && form.same_form(&prev.unmarked(), prev_anchor.at.max(at)) {
            return prev;
        }
        let keep_ratio = form.ratio.is_some()
            && form.ratio == prev.ratio
            && form.source.grid_after(at) == prev.source.grid_after(at);
        let origin = if keep_ratio {
            prev_anchor.origin
        } else {
            form.source.origin_at(at)
        };
        let phases = form.kept_phases(&prev, at, form.ratio.is_none() || keep_ratio);
        let (phases, out) = form.feed(phases, gained);
        let tag = prev.tag_at(at);
        let start = Start {
            at,
            count: prev.count_at(at).saturating_add(out),
            tag: Tag {
                stepped: tag.stepped.saturating_add(out),
                ..tag
            },
        };
        let next = form.with_anchor(start, origin, phases);
        // The canonical rule for a clock without edges: a closed gate holds its count and has no next edge whatever
        // its source does, so the timeline is unchanged and the value before stays.
        let still = |c: &Self| c.holds_still() && c.next_edge(at).is_none();
        if !moved && still(&prev) && still(&next) {
            return prev;
        }
        next
    }

    /// The phases of this form's divides at `at` after `prev`: if `keep`, each divide that `prev` has keeps its
    /// phase there, clamped into its new period; every other starts over.
    fn kept_phases(&self, prev: &Self, at: Instant, keep: bool) -> [u64; 2] {
        let mut phases = [0; 2];
        if keep {
            let old = prev.phases_at(at);
            let kept = prev.pairs.len();
            for ((p, slot), old) in self.pairs.iter().zip(&mut phases).zip(old).take(kept) {
                *slot = old.min(p.div.saturating_sub(1));
            }
        }
        phases
    }
}

#[cfg(test)]
#[path = "clock_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "counting_tests.rs"]
mod counting_tests;
