//! Test-only seam, behind the feature `check`: the timeline the USART implements itself, for the
//! `check_timeline` property tests in `tests/props/usart_timeline.rs`. No product build carries it.

use super::timed::Behind;
use sim_periph::SimDuration;
use sim_periph::time::{Anchored, Clock, Timeline};

/// The count of `clock` a duration `by` before each instant, the count at `Instant::ZERO` for the first `by`:
/// the timeline the receiver asks for the start edge of a character.
#[must_use]
pub fn behind(clock: Anchored<Clock>, by: SimDuration) -> impl Timeline<Value = u64> {
    Behind { clock, by }
}
