//! The view of a change pending on a clock: a model keeps the edge count a change is due at, and its action
//! triggers on this timeline.

use sim_periph::time::{Anchored, Clock, Step, Timeline, TimelineExt};

/// False until `clock` reaches edge `count`, true from it on; false forever while nothing is pending (`None`).
pub(crate) fn due(clock: Anchored<Clock>, count: Option<u64>) -> impl Timeline<Value = bool> {
    match count {
        Some(count) => Step::now(false).then_at_count(clock, count, true).left(),
        None => Step::now(false).right(),
    }
}
