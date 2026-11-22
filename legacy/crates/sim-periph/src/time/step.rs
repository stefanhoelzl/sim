//! Steps: timelines built from known changes, chained without a limit, and `Step::events`.

use sim_types::Instant;

use super::clock::{Anchored, Clock};
use super::stamp::{Moment, Stamp};
use super::timeline::{Seek, Timeline};

/// A value with no change: the start of a chain of known changes.
///
/// ```
/// use sim_periph::time::{Step, Timeline};
/// use sim_types::Instant;
///
/// let s = Step::now(0u8).then_at(Instant::from_ps(10), 1).then_at(Instant::from_ps(20), 2);
/// assert_eq!(s.value_at(Instant::from_ps(15)), 1);
/// assert_eq!(s.next_change(Instant::from_ps(15)), Some(Instant::from_ps(20)));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step<V>(V);

impl<V: PartialEq + Clone> Step<V> {
    /// The value `v`, with no change.
    #[must_use]
    pub const fn now(v: V) -> Self {
        Self(v)
    }

    /// `w` from `at` on.
    #[must_use]
    pub fn then_at(self, at: Instant, w: V) -> Then<Self, V> {
        Then::at(self, Some(at), w)
    }

    /// `w` from the instant `clock` reaches the edge count `count`. A count at or below the clock's count at its
    /// anchor holds `w` from the start (the edge is past); a count a stopped clock never reaches never comes.
    #[must_use]
    pub fn then_at_count(self, clock: Anchored<Clock>, count: u64, w: V) -> Then<Self, V> {
        Then::at_count(self, &clock, count, w)
    }
}

impl Step<bool> {
    /// A timeline that is `false` before the instant `stamp` recorded and `true` from it on; while the stamp holds
    /// `None` or `Instant::MAX`, `false` forever. It reads the stamp, so a result built on it depends on the stamp's
    /// cell. As a latch source it also sets at the event the stamp held at the instant of its last record
    /// ([`Stamp`]).
    #[must_use]
    pub fn events(stamp: &Stamp) -> Events {
        Events {
            at: stamp.moment(),
            kept: stamp.kept(),
        }
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl<V: PartialEq + Clone> Timeline for Step<V> {
    type Value = V;

    fn value_at(&self, _t: Instant) -> V {
        self.0.clone()
    }

    fn next_change(&self, _t: Instant) -> Option<Instant> {
        None
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_seek in tests/props
impl<V: PartialEq + Clone> Seek for Step<V> {
    fn seek_from(&self, t: Instant, value: V) -> Option<Instant> {
        (self.0 == value).then_some(t)
    }
}

/// The step before it until an instant, `w` from it on (`None`: an instant that never comes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Then<S, V> {
    inner: S,
    at: Option<Instant>,
    w: V,
}

impl<S: Timeline<Value = V>, V: PartialEq + Clone> Then<S, V> {
    const fn at(inner: S, at: Option<Instant>, w: V) -> Self {
        Self { inner, at, w }
    }

    /// `w` from the instant `clock` reaches the edge count `count`, as [`Step::then_at_count`] states it.
    fn at_count(inner: S, clock: &Anchored<Clock>, count: u64, w: V) -> Self {
        let at = match clock.edge_instant(count) {
            Ok(edge) if edge == Instant::MAX => None,
            Ok(edge) if count > clock.value_at(Instant::ZERO) => Some(edge),
            _ => Some(Instant::ZERO),
        };
        Self { inner, at, w }
    }

    /// `w` from `at` on.
    #[must_use]
    pub fn then_at(self, at: Instant, w: V) -> Then<Self, V> {
        Then::at(self, Some(at), w)
    }

    /// `w` from the instant `clock` reaches the edge count `count`. A count at or below the clock's count at its
    /// anchor holds `w` from the start (the edge is past); a count a stopped clock never reaches never comes.
    #[must_use]
    pub fn then_at_count(self, clock: Anchored<Clock>, count: u64, w: V) -> Then<Self, V> {
        Then::at_count(self, &clock, count, w)
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_seek in tests/props
impl<S: Seek<Value = V>, V: PartialEq + Clone> Seek for Then<S, V> {
    /// The step before it up to its instant, `w` from it on.
    fn seek_from(&self, t: Instant, value: V) -> Option<Instant> {
        let Some(at) = self.at else {
            return self.inner.seek_from(t, value);
        };
        if t >= at {
            return (self.w == value).then_some(t);
        }
        match self.inner.seek_from(t, value.clone()) {
            Some(found) if found < at => Some(found),
            _ => (self.w == value).then_some(at),
        }
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl<S: Timeline<Value = V>, V: PartialEq + Clone> Timeline for Then<S, V> {
    type Value = V;

    fn value_at(&self, t: Instant) -> V {
        match self.at {
            Some(at) if t >= at => self.w.clone(),
            _ => self.inner.value_at(t),
        }
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        let Some(at) = self.at else {
            return self.inner.next_change(t);
        };
        if t >= at {
            return None;
        }
        match self.inner.next_change(t) {
            Some(c) if c < at => Some(c),
            _ => Some(at),
        }
    }
}

/// `false` before an event's instant, `true` from it on ([`Step::events`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Events {
    at: Option<Moment>,
    /// The event the stamp held at the instant of its last record: a latch source's set, not a change.
    kept: Option<Moment>,
}

impl Events {
    /// The event's moment, its instant with its place in the order of the instant, if it comes.
    pub(super) fn moment(&self) -> Option<Moment> {
        self.at.filter(|at| at.instant() != Instant::MAX)
    }

    /// The event the stamp held at the instant of its last record, a set for a latch.
    pub(super) const fn kept(&self) -> Option<Moment> {
        self.kept
    }

    fn instant(&self) -> Option<Instant> {
        self.moment().map(Moment::instant)
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl Timeline for Events {
    type Value = bool;

    fn value_at(&self, t: Instant) -> bool {
        self.instant().is_some_and(|at| at <= t)
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        self.instant().filter(|&at| at > t)
    }
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;
