//! The clocks the unit tests deliver, as a producer of a frequency drives them (the harness's rule,
//! `time::check::driven`).

use sim_periph::time::{ClockEnable, check};
use sim_periph::{Anchored, Clock, Freq};
use sim_types::Instant;

/// The stopped clock of an unconnected clock input.
pub(crate) fn stopped() -> Anchored<Clock> {
    check::anchor(Clock::root().gate(ClockEnable::Disabled))
}

pub(crate) use check::driven;

/// [`driven`] from the stopped clock at `Instant::ZERO`.
pub(crate) fn from_zero(freq: Option<Freq>) -> Anchored<Clock> {
    driven(&stopped(), freq, Instant::ZERO)
}
