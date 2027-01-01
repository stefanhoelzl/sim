//! Signals: the values that one model of a chip produces and others consume.
//!
//! A signal is a value that changes at instants, of one of three value types ([`Value`]): a [`Level`], such as an
//! interrupt line, an enable, or a reset; [`Pulses`], the running count of a trigger's pulses; or a
//! [`Clock`]. Its producer holds it in an [`Output`] and sets its value during one of its
//! operations: a bus callback, its wake-up at the instant of its slot in the chip's agenda
//! ([`Model`](crate::memory::Model)), or its reaction to a change of one of its inputs. The value the output holds when
//! the operation ends is what the chip's connections deliver, at the operation's instant, to the [`Input`] of each
//! consumer and to its reaction, as a [`Change`]: the instant, the value before, and the value after
//! ([`Connect`](crate::memory::Connect)). A value equal to the input's is no change, and no reaction runs. A clock's
//! edges are no changes; only another clock is. A reaction is an operation too: the values it sets are delivered at
//! the same instant, once every reaction to the changes before them has run.
//!
//! A consumer of a clock counts its edges with [`Edges`], and wakes at them through its slot in the chip's agenda.
//!
//! A sample at an instant sees the value from just before it, as a flop samples the value from before its edge: a
//! change at `t` is seen from `t + 1 ps` on, so that the order in which models run at one instant changes no result.
//! Every value is `Copy` and of a fixed size, so that a delivery allocates nothing.
//!
//! ```
//! use sim::signal::{Change, Input, Level, Output, Pulses};
//! use sim::time::Instant;
//!
//! // A producer sets its output during an operation; the value at the operation's end is the one delivered.
//! let mut line = Output::new(Level::Low);
//! line.set(Level::High);
//! line.set(!line.value());
//! assert_eq!(Level::from(line), Level::Low);
//! // An input that took no change holds its value from instant 0.
//! let input = Input::new(Level::Low);
//! let reset = Change { at: Instant::from_ps(0), before: Level::Low, after: Level::Low };
//! assert_eq!((input.value(), input.last()), (Level::Low, reset));
//! // Two pulses in one operation are one change, which carries both.
//! let mut trigger = Output::new(Pulses::ZERO);
//! trigger.pulse();
//! trigger.pulse();
//! let change = Change { at: Instant::from_ps(0), before: Pulses::ZERO, after: trigger.value() };
//! assert_eq!(change.pulses(), 2);
//! ```

use core::fmt::Debug;
use core::hash::{Hash, Hasher};
use core::ops::Not;

use core::num::NonZeroU64;

use crate::time::{AccessInstant, Clock, CoreClock, CycleAt, Instant, Ratio};

/// A value type of a signal: [`Level`], [`Pulses`], or [`Clock`], the three this trait is
/// implemented for.
pub trait Value: Copy + Debug + PartialEq + 'static + sealed::Sealed {}

/// The seals of [`Value`] and [`When`]: traits no other crate can name.
mod sealed {
    /// Implemented by the three value types alone.
    pub trait Sealed {}

    /// Implemented by [`Instant`](super::Instant) and [`AccessInstant`](super::AccessInstant) alone.
    pub trait When: Copy + Into<super::Instant> {
        /// The count of `edges` then.
        fn count(self, edges: &super::Edges) -> u64;
    }
}

/// A digital level: a line's between two models, such as an interrupt line, an enable, or a reset; a trigger is
/// [`Pulses`]. `!` gives the other; `From<bool>` gives `High` for `true`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// Low, 0.
    Low,
    /// High, 1.
    High,
}

/// A trigger's pulses, as a running count: a timer's update into another timer or into a converter, for example.
///
/// A pulse is no level set and cleared, which within one operation would be no change: the producer adds each pulse to
/// its output's count ([`Output::pulse`]), and a change carries how many came since the input's last change
/// ([`Change::pulses`]), two in one operation included. The count wraps at 2^32; fewer pulses than that come between
/// two changes, since each operation that adds one delivers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pulses {
    /// The pulses since reset, wrapping.
    count: u32,
}

impl Pulses {
    /// No pulse: the count at reset.
    pub const ZERO: Self = Self { count: 0 };

    /// The count `n` pulses later, wrapping.
    #[must_use]
    pub const fn after(self, n: u32) -> Self {
        Self {
            count: self.count.wrapping_add(n),
        }
    }

    /// The pulses from `earlier` to this count, wrapping.
    #[must_use]
    pub const fn since(self, earlier: Self) -> u32 {
        self.count.wrapping_sub(earlier.count)
    }
}

/// A change of a signal: its instant, the value before it, and the value after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Change<T> {
    /// The instant of the producer's operation that set the value.
    pub at: Instant,
    /// The value the input held before the change.
    pub before: T,
    /// The value from the change on.
    pub after: T,
}

/// A producer's output: the value of the signal it produces, which it sets during its operations.
///
/// A model holds one per signal it produces, in its state. The value it holds when an operation ends is the one the
/// chip's connections deliver, at the operation's instant: a value set and set back within one operation is no
/// change. Two outputs are equal where their values are.
#[derive(Clone, Copy, Debug)]
pub struct Output<T> {
    value: T,
    /// The sets since reset, wrapping: a callback that made none delivers nothing (specs/architecture/signals.md,
    /// "Decisions").
    sets: u32,
}

impl<T: PartialEq> PartialEq for Output<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl<T: Eq> Eq for Output<T> {}

impl<T: Hash> Hash for Output<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.value.hash(state);
    }
}

impl<T: Value> Output<T> {
    /// The output of `value`, the model's at reset.
    #[must_use]
    pub const fn new(value: T) -> Self {
        Self { value, sets: 0 }
    }

    /// Sets the value, during one of the model's operations.
    pub const fn set(&mut self, value: T) {
        self.value = value;
        self.sets = self.sets.wrapping_add(1);
    }

    /// The sets since reset, wrapping: the bus's, which delivers after a callback only where one came since the last
    /// delivery.
    pub(crate) const fn sets(&self) -> u32 {
        self.sets
    }

    /// The value.
    #[must_use]
    pub const fn value(&self) -> T {
        self.value
    }
}

impl Output<Pulses> {
    /// Adds one pulse to the count, during one of the model's operations.
    pub const fn pulse(&mut self) {
        self.set(self.value.after(1));
    }
}

impl Change<Pulses> {
    /// How many pulses came with the change: `after` since `before`.
    #[must_use]
    pub const fn pulses(&self) -> u32 {
        self.after.since(self.before)
    }
}

/// A consumer's input: its producer's value as the chip's connection delivered it, and the last change it took.
///
/// A model holds one per signal it consumes, in its state; only the chip's connections change it, and an input that no
/// connection reaches keeps the value it was made with. It knows its past back to its last change. Two inputs are
/// equal where their last changes and their values before it are.
#[derive(Clone, Copy, Debug)]
pub struct Input<T> {
    /// The last change.
    last: Change<T>,
    /// The value before every change at the last change's instant.
    earlier: T,
    /// The producer's output's sets at the last delivery along the connection: where they are its sets now, no
    /// operation set it since, and the bus delivers nothing after a callback.
    seen: u32,
}

impl<T: PartialEq> PartialEq for Input<T> {
    fn eq(&self, other: &Self) -> bool {
        self.last == other.last && self.earlier == other.earlier
    }
}

impl<T: Eq> Eq for Input<T> {}

impl<T: Hash> Hash for Input<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.last.hash(state);
        self.earlier.hash(state);
    }
}

impl<T: Value> Input<T> {
    /// The input of `value`, the model's at reset: its last change at instant 0, from `value` to `value`.
    #[must_use]
    pub const fn new(value: T) -> Self {
        Self {
            last: Change {
                at: Instant::from_ps(0),
                before: value,
                after: value,
            },
            earlier: value,
            seen: 0,
        }
    }

    /// The value after the last change.
    #[must_use]
    pub const fn value(&self) -> T {
        self.last.after
    }

    /// The last change the input took; [`Input::new`]'s, where it took none.
    #[must_use]
    pub const fn last(&self) -> Change<T> {
        self.last
    }

    /// The value a sample at `t` sees, the value just before `t`: the value after the last change for a `t` after its
    /// instant, else the value the input held before that instant, before every change at it.
    #[must_use]
    pub fn sample(&self, t: Instant) -> T {
        if t > self.last.at {
            self.last.after
        } else {
            self.earlier
        }
    }

    /// The producer's output's sets at the last delivery.
    pub(crate) const fn seen(&self) -> u32 {
        self.seen
    }

    /// The delivery of the producer's output after its `sets`: the bus's, at each commit.
    pub(crate) const fn saw(&mut self, sets: u32) {
        self.seen = sets;
    }

    /// Takes `value` at `at` where it differs from the input's: whether it did. The bus's, through a connection
    /// (`changes-in-order`: `at` is at or after the last change's instant).
    pub(crate) fn take(&mut self, value: T, at: Instant) -> bool {
        let before = self.last.after;
        if value == before {
            return false;
        }
        if at != self.last.at {
            self.earlier = before;
        }
        self.last = Change {
            at,
            before,
            after: value,
        };
        true
    }
}

impl sealed::Sealed for Level {}
impl sealed::Sealed for Pulses {}
impl sealed::Sealed for Clock {}
impl Value for Level {}
impl Value for Pulses {}
impl Value for Clock {}

impl From<Output<Self>> for Level {
    fn from(output: Output<Self>) -> Self {
        output.value
    }
}

impl From<Output<Self>> for Pulses {
    fn from(output: Output<Self>) -> Self {
        output.value
    }
}

impl From<Output<Self>> for Clock {
    fn from(output: Output<Self>) -> Self {
        output.value
    }
}

/// The other level.
impl Not for Level {
    type Output = Self;

    fn not(self) -> Self {
        match self {
            Self::Low => Self::High,
            Self::High => Self::Low,
        }
    }
}

/// `High` for `true`, `Low` for `false`.
impl From<bool> for Level {
    fn from(high: bool) -> Self {
        if high { Self::High } else { Self::Low }
    }
}

/// The edges of a clock input counted from a start, across the clock's changes: how a consumer of a clock wakes at
/// edge `n` of the count ([`Edges::at`]) or every `k` edges ([`Edges::every`]), through its slot in the chip's agenda.
///
/// The count is of the edges whose instants lie after the start. A change of the clock at `c` ([`Edges::change`])
/// keeps the edges counted at or before `c` on the clock before it, and counts the edges after `c` on the clock after
/// it, on that clock's own grid: a timer on a switched clock counts the old clock's edges up to the switch and the new
/// one's after it. An instant is its edge's instant, the exact value rounded up ([`Clock`]). A
/// change divides once; the instant of an edge of the count multiplies.
///
/// ```
/// use core::num::NonZeroU64;
/// use sim::signal::{Change, Edges};
/// use sim::time::{Clock, Freq, Instant};
///
/// let ps = Instant::from_ps;
/// let mhz48 = Clock::new(Freq::from_hz(48_000_000)?, ps(0));
/// // A timer started at 1 000 ps on 48 MHz, an edge every 20 833 1/3 ps from 0: its first edge at 20 834 ps.
/// let mut edges = Edges::new(mhz48, ps(1_000));
/// assert_eq!((edges.at(1), edges.at(3)), (Some(ps(20_834)), Some(ps(62_500))));
/// assert_eq!((edges.count(ps(62_499)), edges.count(ps(62_500))), (2, 3));
/// // Every 2 edges: the first after 41 667 ps whose number is even, edge 4.
/// let two = NonZeroU64::new(2).ok_or("2 is not 0")?;
/// assert_eq!(edges.every(two, ps(41_667)), Some(ps(83_334)));
/// // At 50 000 ps the clock switches to 120 MHz, an edge every 8 333 1/3 ps from 0: two edges counted on 48 MHz, then
/// // 120 MHz's after 50 000 ps, its edge 6 at 50 000 ps not among them.
/// let mhz120 = Clock::new(Freq::from_hz(120_000_000)?, ps(0));
/// edges.change(Change { at: ps(50_000), before: mhz48, after: mhz120 });
/// assert_eq!((edges.count(ps(50_000)), edges.at(2), edges.at(3)), (2, None, Some(ps(58_334))));
/// assert_eq!(edges.every(two, ps(50_000)), Some(ps(66_667)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[expect(
    clippy::too_long_first_doc_paragraph,
    reason = "the public text the human agreed word for word (specs/planned/connections/agenda-api.md at caefe55d3)"
)]
#[derive(Clone, Copy)]
pub struct Edges {
    /// The clock since the last change, or since the start.
    clock: Clock,
    /// The number on `clock` of its first edge after the last change, or after the start.
    first: CycleAt,
    /// The edges counted at or before the last change.
    counted: u64,
    /// The instant of the last change, or of the start.
    since: Instant,
    /// The constants of the core's clock that asks, which [`Edges::count`] answers from at an access: derived, and no part
    /// of the count's value.
    constants: Constants,
}

/// The constants by which a count is asked at the cycles of one stretch of a core's clock: at cycle `n` it is `base` and
/// the ratio's edges, modulo 2^64.
#[derive(Clone, Copy, Debug)]
struct Constants {
    /// The whole picoseconds of the stretch's edge 0, all that the bus compares; [`Constants::NEVER`] for none.
    edge_0: u64,
    /// The stretch's [`CoreClock::period`], which with `edge_0` is the stretch where it is above 0, for a ratio of one to
    /// one, `n` edges in `n` cycles; [`CoreClock::NO_PERIOD`] where the constants answer no access so.
    period: u64,
    base: u64,
    ratio: Ratio,
    /// The stretch; `None` where the count goes by the instant ([`Edges::follow`]), or for none.
    core: Option<CoreClock>,
}

impl Constants {
    /// The last picosecond: a stretch from there on has no access but at it.
    const NEVER: u64 = u64::MAX;

    /// Those of no stretch.
    const NONE: Self = Self::none(Self::NEVER);

    /// Those of a stretch from `edge_0` whose accesses go by the instant.
    const fn none(edge_0: u64) -> Self {
        Self {
            edge_0,
            period: CoreClock::NO_PERIOD,
            base: 0,
            ratio: Ratio::ONE_TO_ONE,
            core: None,
        }
    }

    /// The count at the stretch's cycle `n`.
    #[inline]
    fn count(&self, n: CycleAt) -> u64 {
        self.base.wrapping_add(self.ratio.through(n))
    }
}

/// When a count is asked for: an [`Instant`], or an access's, [`AccessInstant`]. No other type is one.
pub trait When: sealed::When {}

impl When for Instant {}
impl When for AccessInstant<'_> {}

impl sealed::When for Instant {
    #[inline]
    fn count(self, edges: &Edges) -> u64 {
        edges.count_at(self)
    }
}

impl sealed::When for AccessInstant<'_> {
    #[inline]
    fn count(self, edges: &Edges) -> u64 {
        // #[gamma::skip(cond.always_false, reason = "the fast path, whose general path gives the same")]
        if edges.is_one_to_one_at(self) {
            return edges.constants.base.wrapping_add(self.cycle().get());
        }
        edges.count_by_value(self)
    }
}

/// By the counting alone, the constants of a core's clock apart.
impl PartialEq for Edges {
    fn eq(&self, other: &Self) -> bool {
        self.counting() == other.counting()
    }
}

impl Eq for Edges {}

/// As the equality, so that equal counts show alike.
impl Debug for Edges {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Edges")
            .field("clock", &self.clock)
            .field("first", &self.first)
            .field("counted", &self.counted)
            .field("since", &self.since)
            .finish_non_exhaustive()
    }
}

/// As the equality.
impl Hash for Edges {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.counting().hash(state);
    }
}

impl Edges {
    /// The edges of `clock` after `start`, none counted.
    #[must_use]
    pub fn new(clock: Clock, start: Instant) -> Self {
        Self {
            clock,
            first: first_after(clock, start),
            counted: 0,
            since: start,
            constants: Constants::NONE,
        }
    }

    /// The edges counted whose instants lie at or before `t`, a `t` at or after the last change: the count keeps no
    /// edge from before it. A debug build panics for a `t` before it.
    ///
    /// In a callback `t` is the access's instant as it is, `edges.count(access.instant())`.
    #[must_use]
    #[inline]
    pub fn count(&self, t: impl When) -> u64 {
        // invariant-not-enforced: count-after-change (specs/architecture/agenda.md): the count keeps no edge from
        // before the last change.
        debug_assert!(
            Into::<Instant>::into(t) >= self.since,
            "Edges::count takes an instant at or after the last change"
        );
        t.count(self)
    }

    /// The count at the instant `t`.
    fn count_at(&self, t: Instant) -> u64 {
        self.counted + (first_after(self.clock, t) - self.first).get()
    }

    /// The count at an access of any core: by the constants where their stretch is the access's, the whole value
    /// compared, else at its instant.
    #[inline(never)]
    fn count_by_value(&self, at: AccessInstant<'_>) -> u64 {
        // #[gamma::skip(cond.always_false, reason = "the count at the cycle's instant is that by the constants: it only costs")]
        if self
            .constants
            .core
            .as_ref()
            .is_some_and(|core| core.is(at.core()))
        {
            self.constants.count(at.cycle())
        } else {
            // By its instant goes an access before the bus made the constants of its stretch, one where the clocks' pair
            // has none, and one at an `Instant`, a master's transfer or host code's, which never has any. Measured: without the hint, sigbench-periodic +0.2 %, by the registers of a count so.
            // #[gamma::skip(stmt.delete_call, reason = "a hint to the compiler: it only costs")]
            core::hint::cold_path();
            self.count_at(at.into())
        }
    }

    /// Whether the count's constants are of the access's stretch and one to one with it, so that [`Edges::count`] adds the
    /// cycle to `base`, with no call. Two words are the stretch where its period and edge 0 are both whole picoseconds;
    /// for any other the core's `period` is 0, no constants'.
    #[inline]
    pub(crate) fn is_one_to_one_at(&self, at: AccessInstant<'_>) -> bool {
        let (made, core) = (&self.constants, at.core());
        made.period == core.period() && made.edge_0 == core.edge_0()
    }

    /// Before a callback at `at` that asks the count: the constants of the access's stretch, where the count's are of a
    /// stretch from another picosecond, or none. One from the same picosecond keeps them, and [`Edges::count`], which
    /// compares the whole value, answers its accesses by the instant.
    #[inline]
    pub(crate) fn follow_at(&mut self, at: AccessInstant<'_>) {
        if !self.is_followed_at(at) {
            self.reach(at);
        }
    }

    /// Whether the count's constants, or that it has none, are of a stretch from the picosecond of the access's, so that
    /// [`Edges::follow_at`] does nothing.
    #[inline]
    pub(crate) fn is_followed_at(&self, at: AccessInstant<'_>) -> bool {
        self.constants.edge_0 == at.core().edge_0()
    }

    /// [`Edges::follow_at`] at an access of a stretch from another picosecond. None are made at an [`Instant`]'s
    /// access, host code's, which would keep them from a core that starts at instant 0.
    #[cold]
    #[inline(never)]
    fn reach(&mut self, at: AccessInstant<'_>) {
        if *at.core() != CoreClock::PICOSECONDS {
            self.follow(at.core());
        }
    }

    /// Makes the constants of the stretch `core`. A crate interface.
    ///
    /// Before edge 0 of the count's clock the count stands still and the ratio doesn't, so the constants must hold for
    /// every access of the stretch, on whatever core: only a clock whose edge 0 lies at or before the stretch's has any.
    /// A count whose clock starts in the middle of a stretch goes by the instant until the core's clock next changes; on
    /// a chip that starts a peripheral's clock source after the core's last change, for good.
    #[doc(hidden)]
    pub fn follow(&mut self, core: &CoreClock) {
        let zero = self.clock.edge(CycleAt::ZERO);
        let started = zero.is_some_and(|zero| zero.as_ps() <= core.edge_0());
        let ratio = started
            .then(|| Ratio::of(core.clock(), self.clock))
            .flatten();
        self.constants = match ratio {
            None => Constants::none(core.edge_0()),
            Some((ratio, whole)) => Constants {
                edge_0: core.edge_0(),
                period: match core.period() {
                    period if period > 0 && ratio.is_one_to_one() => period,
                    _ => CoreClock::NO_PERIOD,
                },
                // The count at an access is `counted` and the edges from `first` through the last one at or before it,
                // whose number is `whole` and the ratio's; so many, and one.
                base: (self.counted.wrapping_add(whole))
                    .wrapping_add(1)
                    .wrapping_sub(self.first.get()),
                ratio,
                core: Some(*core),
            },
        };
    }

    /// The stretch whose constants the count has: the bus's tests' seam.
    #[cfg(test)]
    pub(crate) const fn stretch(&self) -> Option<CoreClock> {
        self.constants.core
    }

    /// What the count is, without the constants that derive from it and a core's clock.
    const fn counting(&self) -> (Clock, CycleAt, u64, Instant) {
        (self.clock, self.first, self.counted, self.since)
    }

    /// The instant of edge `n` of the count, the `n`-th edge after the start: at edge `n`. `None` for an edge counted
    /// at or before the last change, edge 0 among them, or past the last instant.
    #[must_use]
    pub fn at(&self, n: u64) -> Option<Instant> {
        let after = n.checked_sub(self.counted)?.checked_sub(1)?;
        let edge = self.first.get().checked_add(after)?;
        self.clock.edge(CycleAt::new(edge))
    }

    /// The instant of the first edge after `t` whose number in the count is a multiple of `k`: every `k` edges. `None`
    /// past the last instant.
    #[must_use]
    pub fn every(&self, k: NonZeroU64, t: Instant) -> Option<Instant> {
        let k = k.get();
        self.at((self.count(t) / k).saturating_add(1).saturating_mul(k))
    }

    /// The clock changed as `change` says: the edges at or before its instant stay counted on the clock before it,
    /// and the count goes on with the edges of the clock after it whose instants lie after it.
    pub fn change(&mut self, change: Change<Clock>) {
        *self = Self {
            clock: change.after,
            first: first_after(change.after, change.at),
            counted: self.count(change.at),
            since: change.at,
            constants: Constants::NONE,
        };
    }
}

/// The number on `clock` of its first edge whose instant lies after `t`: at the last instant, the edges at or before it
/// counted past edge 0.
fn first_after(clock: Clock, t: Instant) -> CycleAt {
    t.as_ps().checked_add(1).map_or_else(
        || CycleAt::new(clock.edges_through(t).get().saturating_add(1)),
        |after| clock.first_at_or_after(Instant::from_ps(after)),
    )
}

#[cfg(test)]
mod tests {
    use super::{Input, Level};
    use crate::time::Instant;

    /// Two outputs, and two inputs, are equal where their values are, and hash alike: the count of sets, and of the
    /// sets an input saw, take no part.
    #[test]
    fn equal_values_are_equal_and_hash_alike_whatever_their_sets() {
        use core::hash::{Hash, Hasher};
        fn hash_of(value: &impl Hash) -> u64 {
            let mut hasher = std::hash::DefaultHasher::new();
            value.hash(&mut hasher);
            hasher.finish()
        }
        let mut set = super::Output::new(Level::Low);
        set.set(Level::Low);
        let fresh = super::Output::new(Level::Low);
        assert_eq!((set, hash_of(&set)), (fresh, hash_of(&fresh)));
        let mut seen = Input::new(Level::Low);
        seen.saw(3);
        let new = Input::new(Level::Low);
        assert_eq!((seen, hash_of(&seen)), (new, hash_of(&new)));
    }

    /// The hash of `value` by the standard hasher.
    fn hash_of(value: &impl core::hash::Hash) -> u64 {
        use core::hash::Hasher;
        let mut hasher = std::hash::DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    /// Outputs of other values are unequal and hash apart.
    #[test]
    fn outputs_of_other_values_are_unequal_and_hash_apart() {
        let (low, high) = (
            super::Output::new(Level::Low),
            super::Output::new(Level::High),
        );
        assert_ne!(low, high);
        assert_ne!(hash_of(&low), hash_of(&high));
    }

    /// Inputs whose last change or earlier value differs are unequal and hash apart: equality and hash are by the last
    /// change and the earlier value of an input.
    #[test]
    fn inputs_of_other_changes_are_unequal_and_hash_apart() {
        let ps = Instant::from_ps;
        let new = Input::new(Level::Low);
        let mut changed = Input::new(Level::Low);
        assert!(changed.take(Level::High, ps(10)));
        let mut back = changed;
        assert!(back.take(Level::Low, ps(20)));
        // The same last change, High at 20, after Low and after High: their earlier values differ.
        let mut from_low = Input::new(Level::Low);
        assert!(from_low.take(Level::High, ps(20)));
        let mut from_high = Input::new(Level::High);
        assert!(from_high.take(Level::Low, ps(20)));
        assert!(from_high.take(Level::High, ps(20)));
        let pairs = [
            (new, changed),
            (new, back),
            (changed, back),
            (from_low, from_high),
        ];
        assert!(
            pairs
                .iter()
                .all(|(one, other)| one != other && hash_of(one) != hash_of(other))
        );
    }

    /// A sample at an instant sees the value from before every change at it: after a change at 10, a change at 20
    /// leaves the value before 20 the one of 10, and a second change at 20 keeps it.
    #[test]
    fn a_sample_at_an_instant_of_changes_sees_the_value_before_them() {
        let ps = Instant::from_ps;
        let mut input = Input::new(Level::Low);
        assert!(input.take(Level::High, ps(10)));
        assert_eq!(
            (input.sample(ps(10)), input.sample(ps(11))),
            (Level::Low, Level::High)
        );
        assert!(input.take(Level::Low, ps(20)));
        assert_eq!(
            (input.sample(ps(20)), input.sample(ps(21))),
            (Level::High, Level::Low)
        );
        assert!(input.take(Level::High, ps(20)));
        assert_eq!(
            (input.sample(ps(20)), input.sample(ps(21))),
            (Level::High, Level::High)
        );
    }
}
