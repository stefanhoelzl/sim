//! Latches: a form over a source; only `Anchored<Latch<S>>` is a timeline.
//!
//! A latch compares its sets with its clear as moments ([`Moment`]): an instant and a place in its order. A set by
//! the hardware (a wrap, a reach, an event a stamp recorded with `record_after`) sits at the hardware's place of
//! its instant, after every bus access and every hardware action, so a clear in that instant leaves it set; a set
//! an earlier action of the instant recorded (an update generation written before the clearing write) is cleared.
//!
//! ```text
//!  instant t:  bus accesses (1, 2, ..) ──► hardware actions (ACTIONS + 1, ..) ──► hardware's changes (HARDWARE)
//!  a set counts if it lies after the clear
//! ```

use sim_types::Instant;

use super::clock::{Anchored, Continuous};
use super::counter::{Below, Reaches, Wraps};
use super::stamp::{Moment, Stamp};
use super::step::{Events, Step, Then};
use super::timeline::{Either, Seek, Timeline, before, earlier};
use crate::model::noted::NotedStream;

/// What sets a latch.
///
/// A `bool` [`Seek`] timeline sets it at each change to `true` (`reaches(v)`, `below(v)`, a [`Step`], and
/// `left()`/`right()` of them), `wraps()` at each wrap, [`Step::events`] at its moment, and
/// [`LatchSource::either`] at the events of both.
///
/// A `bool` source is a `Seek` timeline, so its first rise is two seeks: following reported changes instead would
/// take one step per change that changes nothing, and never end for a timeline that reports changes forever
/// without a rise (a `map` of a counter to a constant). A source gated by a cell chooses between two sources:
///
/// ```
/// use sim_periph::time::{Anchored, Clock, Counter, Latch, LatchSource, Stamp, Step, TimelineExt};
///
/// fn request(cnt: Anchored<Counter>, ude: bool, cleared: &Stamp) -> Latch<impl LatchSource> {
///     let source = if ude { cnt.reaches(0).left() } else { Step::now(false).right() };
///     Latch::since(source, cleared)
/// }
/// # let cnt = sim_periph::time::check::anchor(Counter::on(Clock::root()));
/// # let _ = request(cnt, true, &Stamp::default());
/// ```
pub trait LatchSource: sealed::Source {
    /// The events of both sources.
    fn either<B: LatchSource>(self, other: B) -> Sources<Self, B>
    where
        Self: Sized,
    {
        Sources(self, other)
    }
}

/// The seal of [`LatchSource`]: only the framework's sources set a latch, as a set needs its place in the order of
/// its instant.
pub(crate) mod sealed {
    use super::Moment;

    /// The sets of a latch source.
    pub trait Source {
        /// The first setting event at or after `from`, with its place in the order of its instant.
        fn first_set_from(&self, from: Moment) -> Option<Moment>;
    }
}

impl<S: sealed::Source> LatchSource for S {}

/// The first change of the hardware at or after `from`: `first` of the first instant whose hardware's place lies
/// at or after `from`, at that place.
fn hardware_set(from: Moment, first: impl FnOnce(Instant) -> Option<Instant>) -> Option<Moment> {
    first(from.first_hardware_instant()).map(Moment::hardware)
}

/// The first change of `tl` to `true` at or after `from`, in two seeks: when `tl` is true before `from`, from its
/// next `false` on.
fn first_rise_from<T: Seek<Value = bool>>(tl: &T, from: Instant) -> Option<Instant> {
    let start = if tl.value_at(before(from)) {
        tl.seek_from(from, false)?
    } else {
        from
    };
    tl.seek_from(start, true)
}

impl sealed::Source for Step<bool> {
    fn first_set_from(&self, from: Moment) -> Option<Moment> {
        hardware_set(from, |t| first_rise_from(self, t))
    }
}

impl<S: Seek<Value = bool>> sealed::Source for Then<S, bool> {
    fn first_set_from(&self, from: Moment) -> Option<Moment> {
        hardware_set(from, |t| first_rise_from(self, t))
    }
}

/// The source of the arm a cell chose.
impl<A: LatchSource, B: LatchSource> sealed::Source for Either<A, B> {
    fn first_set_from(&self, from: Moment) -> Option<Moment> {
        match self {
            Self::Left(a) => a.first_set_from(from),
            Self::Right(b) => b.first_set_from(from),
        }
    }
}

/// A source over a counter also sets at the counter's anchor where the motion before the anchor made its event:
/// a re-anchor (a load, a continuation) makes no change of the counter's timelines at its own instant, but the
/// hardware's count reached that instant by the motion before, and the source, built from the cells after the
/// instant's accesses, decides whether the event sets.
impl sealed::Source for Reaches {
    fn first_set_from(&self, from: Moment) -> Option<Moment> {
        hardware_set(from, |t| {
            self.entered_from(t).or_else(|| first_rise_from(self, t))
        })
    }
}

impl sealed::Source for Below {
    fn first_set_from(&self, from: Moment) -> Option<Moment> {
        hardware_set(from, |t| {
            self.entered_from(t).or_else(|| first_rise_from(self, t))
        })
    }
}

impl sealed::Source for Wraps {
    fn first_set_from(&self, from: Moment) -> Option<Moment> {
        hardware_set(from, |t| {
            self.entered_from(t).or_else(|| self.next_change(before(t)))
        })
    }
}

/// A stamp's event, and the event it held at the instant of its last record: a trigger at an event that records
/// the next one loses no set.
impl sealed::Source for Events {
    fn first_set_from(&self, from: Moment) -> Option<Moment> {
        let from_on = |at: Option<Moment>| at.filter(|&at| at >= from);
        earlier(from_on(self.kept()), from_on(self.moment()))
    }
}

/// The events of two latch sources ([`LatchSource::either`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sources<A, B>(A, B);

impl<A: LatchSource, B: LatchSource> sealed::Source for Sources<A, B> {
    fn first_set_from(&self, from: Moment) -> Option<Moment> {
        earlier(self.0.first_set_from(from), self.1.first_set_from(from))
    }
}

/// A latched flag set by time: true once its source set it after its clear, in the order of the clear's instant.
/// A form; only the anchored latch of a `#[continuous]` method is a timeline.
///
/// ```
/// use sim_periph::time::{Latch, LatchSource, Stamp, Step};
///
/// let (ug, never, cleared) = (Stamp::default(), Stamp::default(), Stamp::default());
/// let uif = Latch::since(Step::events(&ug).either(Step::events(&never)), &cleared);
/// # let _ = uif;
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Latch<S> {
    source: S,
    cleared: Option<Moment>,
    set: FirstSet,
}

/// The first set of a latch after its clear, once the framework anchored it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FirstSet {
    Form,
    Anchored(Option<Moment>),
}

impl<S: LatchSource> Latch<S> {
    /// True once `source` set it after the clear `cleared` recorded, in the order of the clear's instant: a set by
    /// the hardware in that instant counts, a set an earlier action of it recorded doesn't. With no clear recorded,
    /// every event since `Instant::ZERO` counts.
    #[must_use]
    pub fn since(source: S, cleared: &Stamp) -> Self {
        Self {
            source,
            cleared: cleared.moment(),
            set: FirstSet::Form,
        }
    }

    /// The latch cleared also by the acknowledges `acks` holds noted, which the receiver's noted reaction has not
    /// taken yet: from the delivery of an acknowledge on, its clear lies at the open of its instant, where the
    /// reaction's [`Stamp::record_note`] records it later (until the handshake rebuild replaces noted
    /// acknowledges). So the latch drops at the acknowledge, a set by the receiver's own action in that instant
    /// stays, in either order, and the clear doesn't move when the reaction takes the acknowledge.
    ///
    /// ```
    /// use sim_periph::model::noted::NotedStream;
    /// use sim_periph::time::{Latch, Stamp, Step};
    ///
    /// let (set, cleared, acks) = (Stamp::default(), Stamp::default(), NotedStream::<()>::default());
    /// let request = Latch::since(Step::events(&set), &cleared).noted(&acks);
    /// # let _ = request;
    /// ```
    #[doc(hidden)]
    #[must_use]
    pub fn noted<T>(mut self, acks: &NotedStream<T>) -> Self {
        let noted = acks.last_noted().map(Moment::acknowledge);
        self.cleared = self.cleared.max(noted);
        self
    }

    /// The first moment a set counts from: right after the clear; with no clear, the open of `Instant::ZERO`.
    fn from(&self) -> Moment {
        self.cleared
            .map_or(Moment::open(Instant::ZERO), Moment::next)
    }

    /// The first set after the clear; of an unanchored latch, as its first anchoring computes it. Inlined: when LLVM
    /// kept it out of line in `put_timeline`, `s3_timdma` cost +0.30 % (callgrind, gate profile).
    #[inline]
    fn first_set(&self) -> Option<Moment> {
        match self.set {
            FirstSet::Anchored(set) => set,
            FirstSet::Form => self.source.first_set_from(self.from()),
        }
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl<S: LatchSource> Timeline for Anchored<Latch<S>> {
    type Value = bool;

    fn value_at(&self, t: Instant) -> bool {
        self.0.first_set().is_some_and(|set| set.instant() <= t)
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        self.0
            .first_set()
            .map(Moment::instant)
            .filter(|&set| set > t)
    }
}

impl<S: LatchSource> Continuous for Latch<S> {
    type Carried = Option<Moment>;

    /// The first set after the clear, possibly after `at`.
    fn carried(&self, _at: Instant) -> Option<Moment> {
        self.first_set()
    }

    /// The set the value before made after this latch's clear and before the hardware's place of `at`, or else
    /// this latch's first set from the later of its clear and the open of `at` on. The hardware's set at `at` is
    /// this latch's source's to decide: the source is built from the cells after the accesses of `at`, and a
    /// counter re-anchored at `at` keeps the step its motion before took there ([`Wraps`], [`Reaches`], [`Below`]).
    /// A set after `at` was only a forecast of the form before.
    ///
    /// The latch is set in place and moved out once: a latch holds its source, as large as a counter.
    #[inline]
    fn continue_from(mut self, previous: &Option<Moment>, at: Instant) -> Self {
        self.set = FirstSet::Anchored(self.continued_set(*previous, at));
        self
    }
}

impl<S: LatchSource> Latch<S> {
    #[inline]
    fn continued_set(&self, previous: Option<Moment>, at: Instant) -> Option<Moment> {
        let from = self.from();
        let kept = previous.filter(|&set| from <= set && set < Moment::hardware(at));
        let new = self.source.first_set_from(from.max(Moment::open(at)));
        earlier(kept, new)
    }

    /// The latch anchored with `set` as its first set, its source not asked: the stored result of a served
    /// `#[continuous]` latch ([`super::anchors::Anchorable::stored`]).
    #[inline]
    pub(super) fn with_first_set(mut self, set: Option<Moment>) -> Self {
        self.set = FirstSet::Anchored(set);
        self
    }
}

#[cfg(test)]
#[path = "latch_tests.rs"]
mod tests;
