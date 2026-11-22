//! Time as timelines: values over time that the framework evaluates at the instants it needs.
//!
//! A [`Timeline`] answers two questions, its value at an instant and the next instant it may change; a [`Seek`]
//! timeline also finds a value ahead of time. A [`Clock`] or a [`Counter`] built by an expression is a form: it
//! composes, but has no count. The framework anchors a form ([`Anchored`]), and only an anchored clock or
//! counter is a timeline, so every count a model sees continues across each change of its form
//! ([`Continuous`]). A [`Step`] is a timeline from known changes, and a [`Latch`] a flag set by a
//! [`LatchSource`]. A handler asks a timeline for its value at its instant through [`Now`], and records instants in
//! [`Stamp`] cells.
//!
//! ```text
//!  Clock::root() ─► ratio ─► (gate, divide) x 2      a form: one Copy value, no count
//!        │
//!        ▼ the framework anchors it (first, continue_from)
//!  Anchored<Clock> ─► Counter::on(..).wrap(top) ─► Anchored<Counter>
//!        │                                             │ wraps(), reaches(v), below(v)
//!        ▼                                             ▼
//!  Timeline + Seek: value_at(t), next_change(t), seek_from(t, v)
//! ```
//!
//! Edges are exact fractions of root counts ([`sim_time::Ratio`]), rounded up to a whole picosecond once, so
//! edges that coincide in hardware coincide here, and every operation is in closed form, without a loop over
//! edges. Design: `specs/planned/reactive-state/docs/reference/model/time.md`.

pub(crate) mod anchors;
#[cfg(feature = "check")]
pub mod check;
mod clock;
mod counter;
mod latch;
mod latency;
mod now;
mod stamp;
mod step;
mod timeline;

pub use anchors::{AnchorMut, ClockMut, CounterMut};
pub(crate) use clock::Counted;
pub use clock::{Anchored, BeforeAnchor, Clock, ClockEnable, Continuous};
pub use counter::{Below, Counter, Direction, Reaches, Wraps};
pub use latch::{Latch, LatchSource, Sources};
pub use latency::{Counting, Latency};
pub use now::Now;
pub use stamp::Stamp;
pub(crate) use stamp::{ACTIONS, HARDWARE};
pub use step::{Events, Step, Then};
pub use timeline::{Change, Either, LevelChange, Map, Seek, Timeline, TimelineExt, Zip};

/// The framework's part in the unit tests: instants in picoseconds, an entry's instant, and the recompute of a
/// `#[continuous]` result.
#[cfg(test)]
mod testing {
    use sim_types::{Instant, track};

    use super::{Anchored, Continuous};

    pub(super) const fn ps(v: u64) -> Instant {
        Instant::from_ps(v)
    }

    /// Runs `f` at the recorder's instant `at`, as an entry does.
    pub(super) fn at<R>(at: Instant, f: impl FnOnce() -> R) -> R {
        track::at(at, track::order(), f)
    }

    /// The recompute at `at`: `form` continued from the carried part of the value before.
    pub(super) fn recompute<T: Continuous>(
        previous: &Anchored<T>,
        form: T,
        at: Instant,
    ) -> Anchored<T> {
        Anchored::continued(form, &previous.carried(at), at)
    }

    /// A sampled level input that delivered `level`: the input of a counting clock.
    pub(super) fn line(level: crate::Level) -> crate::Sampled<crate::Level> {
        let mut input = crate::Sampled::<crate::Level>::default();
        **input.cell() = level;
        input
    }

    /// A sampled stream input that has counted `count` items: the input of a counting clock.
    pub(super) fn items(count: u64) -> crate::Sampled<crate::Stream<u8>> {
        let mut input = crate::Sampled::<crate::Stream<u8>>::default();
        input.cell().taken(count);
        input
    }

    /// A predicate over a stream's item that passes: a stream's counting clock doesn't ask it.
    pub(super) fn every(_: super::Change<()>) -> bool {
        true
    }

    /// A predicate over a stream's item that fails: a stream's counting clock doesn't ask it.
    pub(super) fn none(_: super::Change<()>) -> bool {
        false
    }
}
