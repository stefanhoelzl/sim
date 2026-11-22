//! `Now`: the instant of a handler as model code may use it, the value of a timeline there.

use sim_types::Instant;
use sim_types::track::{self, Place};

use super::timeline::Timeline;

/// The instant of a handler, for the handler: the value of a timeline at that instant ([`Now::value`]).
///
/// It holds no instant of its own. The framework sets the recorder's instant at each entry that runs model code
/// (an operation of the instance, a pure read, a peek: [`sim_types::track::at`]), and `Now` reads it, so
/// a handler sees the instant of its entry and an inner entry's handler the inner one's. Outside every entry, as
/// in a model used without the framework, the instant is `Instant::ZERO`. The framework hands one to every handler
/// through its request (`req.now()`); a test that calls a handler directly makes one with `Now::default()`.
///
/// ```
/// use sim_periph::time::{Now, Step};
/// use sim_types::Instant;
///
/// let now = Now::default();
/// let step = Step::now(1u8).then_at(Instant::from_ps(10), 2);
/// assert_eq!(now.value(&step), 1, "at Instant::ZERO, outside every entry");
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now(());

impl Now {
    /// The value of `timeline` at the handler's instant. A result computed from it holds until the timeline's
    /// next change: that instant is its expiry ([`sim_types::track::expire`]), so a memo that read the value is
    /// green until then.
    pub fn value<T: Timeline>(&self, timeline: &T) -> T::Value {
        let at = track::instant();
        if let Some(next) = timeline.next_change(at) {
            track::expire(next);
        }
        timeline.value_at(at)
    }

    /// The handler's instant itself, an untracked read of the time: a memo that reads it turns direct. Of the
    /// product models, the core (where its instructions resume, through `Effects::instant`) and GPDMA's kept engine,
    /// which still computes with instants, call it; test-only models of the framework's and the machine's tests call
    /// it where they need their access instant. In the attempt of a register access it is a read of a cell without
    /// a place, which a held access can't watch, so a model that stalls reads the time through a timeline's value
    /// ([`Now::value`]).
    #[doc(hidden)]
    #[must_use]
    #[inline]
    pub fn instant(&self) -> Instant {
        track::read(Place::NONE);
        track::instant()
    }
}

#[cfg(test)]
#[path = "now_tests.rs"]
mod tests;
