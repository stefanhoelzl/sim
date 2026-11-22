//! The `Timeline` and `Seek` traits, `map`, `zip`, `Either`, and `Change`.

use std::fmt;

use sim_types::{Instant, Level};

/// A value over time.
///
/// The contract (the named exception `timeline-value-and-next-change-agree`): the value is constant from `t` up
/// to, not including, `next_change(t)`, which is after `t`; with `None`, it never changes after `t`. A reported
/// change at which the value stays the same is allowed: the framework compares values before it acts on a change.
pub trait Timeline {
    /// The value type.
    type Value: PartialEq + Clone;
    /// The value at instant `t`.
    fn value_at(&self, t: Instant) -> Self::Value;
    /// The first instant after `t` at which the value may change; the value is constant before it. `None` when it
    /// never changes after `t`.
    fn next_change(&self, t: Instant) -> Option<Instant>;
}

/// A timeline that finds a value ahead of time.
pub trait Seek: Timeline {
    /// The first instant at or after `t` at which the timeline has `value`; `None` if it never has it again.
    fn seek_from(&self, t: Instant, value: Self::Value) -> Option<Instant>;
}

/// The combinators of every timeline.
///
/// ```
/// use sim_periph::time::{Step, Timeline, TimelineExt};
/// use sim_types::Instant;
///
/// let uif = Step::now(false).then_at(Instant::from_ps(100), true);
/// let uie = false;
/// let irq = uif.map(move |uif| uie && uif);
/// assert!(!irq.value_at(Instant::from_ps(100)));
/// // map reports the change of its source, also where its own value stays
/// assert_eq!(irq.next_change(Instant::ZERO), Some(Instant::from_ps(100)));
/// ```
pub trait TimelineExt: Timeline + Sized {
    /// The value of `self` passed through `f`. It changes at most where `self` changes, and it reports every
    /// change of `self`, also one that `f` maps to the same value.
    fn map<U, F>(self, f: F) -> Map<Self, F>
    where
        F: Fn(Self::Value) -> U,
        U: PartialEq + Clone,
    {
        Map { inner: self, f }
    }

    /// The pair of both values; its next change is the earlier of the two.
    fn zip<B: Timeline>(self, other: B) -> Zip<Self, B> {
        Zip { a: self, b: other }
    }

    /// `self` as the left arm of an [`Either`], to join the arms of a `match` that build different timelines.
    fn left<B: Timeline<Value = Self::Value>>(self) -> Either<Self, B> {
        Either::Left(self)
    }

    /// `self` as the right arm of an [`Either`].
    fn right<A: Timeline<Value = Self::Value>>(self) -> Either<A, Self> {
        Either::Right(self)
    }
}

impl<T: Timeline> TimelineExt for T {}

/// A timeline passed through a function ([`TimelineExt::map`]).
#[derive(Clone, Copy)]
pub struct Map<T, F> {
    inner: T,
    f: F,
}

impl<T: fmt::Debug, F> fmt::Debug for Map<T, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Map")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl<T: Timeline, U, F> Timeline for Map<T, F>
where
    F: Fn(T::Value) -> U,
    U: PartialEq + Clone,
{
    type Value = U;

    fn value_at(&self, t: Instant) -> U {
        (self.f)(self.inner.value_at(t))
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        self.inner.next_change(t)
    }
}

/// The pair of two timelines ([`TimelineExt::zip`]).
#[derive(Clone, Copy, Debug)]
pub struct Zip<A, B> {
    a: A,
    b: B,
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl<A: Timeline, B: Timeline> Timeline for Zip<A, B> {
    type Value = (A::Value, B::Value);

    fn value_at(&self, t: Instant) -> Self::Value {
        (self.a.value_at(t), self.b.value_at(t))
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        earlier(self.a.next_change(t), self.b.next_change(t))
    }
}

/// One of two timelines with the same value type: the arms of a `match` as one type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Either<A, B> {
    /// The left arm.
    Left(A),
    /// The right arm.
    Right(B),
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl<A: Timeline, B: Timeline<Value = A::Value>> Timeline for Either<A, B> {
    type Value = A::Value;

    fn value_at(&self, t: Instant) -> A::Value {
        match self {
            Self::Left(a) => a.value_at(t),
            Self::Right(b) => b.value_at(t),
        }
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        match self {
            Self::Left(a) => a.next_change(t),
            Self::Right(b) => b.next_change(t),
        }
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_seek in tests/props
impl<A: Seek, B: Seek<Value = A::Value>> Seek for Either<A, B> {
    fn seek_from(&self, t: Instant, value: A::Value) -> Option<Instant> {
        match self {
            Self::Left(a) => a.seek_from(t, value),
            Self::Right(b) => b.seek_from(t, value),
        }
    }
}

/// The instant before `t` (`Instant::ZERO` itself at `Instant::ZERO`), so that `next_change` of it is the first
/// change at or after `t`; no timeline changes at `Instant::ZERO`.
pub(super) fn before(t: Instant) -> Instant {
    Instant::from_ps(t.as_ps().saturating_sub(1))
}

/// The earlier of two instants (or moments) that may not come.
pub(super) fn earlier<T: Ord>(a: Option<T>, b: Option<T>) -> Option<T> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// A change of a value: the value before and the value after.
///
/// ```
/// use sim_periph::time::{Change, LevelChange};
/// use sim_types::Level;
///
/// let change = Change::new(Level::Low, Level::High);
/// assert_eq!((change.from(), change.to()), (Level::Low, Level::High));
/// assert!(change.is_rising());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change<T> {
    from: T,
    to: T,
}

impl<T: Copy> Change<T> {
    /// The change from `from` to `to`.
    #[must_use]
    pub const fn new(from: T, to: T) -> Self {
        Self { from, to }
    }

    /// The value before the change.
    #[must_use]
    pub const fn from(&self) -> T {
        self.from
    }

    /// The value after the change.
    #[must_use]
    pub const fn to(&self) -> T {
        self.to
    }
}

/// The helpers of a change of a [`Level`].
pub trait LevelChange {
    /// From low to high.
    fn is_rising(&self) -> bool;
    /// From high to low.
    fn is_falling(&self) -> bool;
}

impl LevelChange for Change<Level> {
    fn is_rising(&self) -> bool {
        (self.from, self.to) == (Level::Low, Level::High)
    }

    fn is_falling(&self) -> bool {
        (self.from, self.to) == (Level::High, Level::Low)
    }
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
