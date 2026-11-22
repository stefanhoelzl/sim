//! The cross-thread stop of a run ([`StopHandle`], core-machine.md "The run loop"; crates/sim-machine/README.md
//! "Stopping a run").

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sim_periph::{Instant, SimDuration};

/// The length of a stop granule: a request ends a run at the next multiple of it of simulated time (1 ms).
/// Shorter, and the per-granule cost of the run loop shows in the speed of a run; longer, and a stop of a busy guest
/// waits for more host time (1 ms of a 160 MHz core is 160 k cycles, well under a ms of host time).
pub(crate) const GRANULE: SimDuration = SimDuration::from_ps(1_000_000_000);

/// A request to end a running [`Machine::run_for`](crate::Machine::run_for), from any thread
/// ([`Machine::stop_handle`](crate::Machine::stop_handle)). Cheap to clone; all clones ask the same machine.
///
/// The request is *level-triggered*: it stays until a run takes it, which ends that run with
/// [`Exit::Stopped`](crate::Exit::Stopped) at the next stop granule of simulated time, so a request made while
/// no run is going stops the next run at its first granule, and a request that arrives in the last granule of a
/// run (the run ends by its time) is taken by the next run. When the stop takes effect is documented at
/// [`Machine::run_for`](crate::Machine::run_for).
#[derive(Clone, Debug)]
pub struct StopHandle(Arc<AtomicBool>);

impl StopHandle {
    pub(crate) fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    /// Asks the machine to end its running (or its next) `run_for` at the next stop granule.
    pub fn stop(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether a request waits for a run to take it.
    #[must_use]
    pub fn is_requested(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Takes the request: whether there was one.
    pub(crate) fn take(&self) -> bool {
        self.0.swap(false, Ordering::AcqRel)
    }
}

/// The end of the stop granule after `from`, or `end` if that comes first.
pub(crate) fn granule_end(from: Instant, end: Instant) -> Instant {
    let granule = GRANULE.as_ps();
    (from.as_ps() / granule)
        .checked_add(1)
        .and_then(|n| n.checked_mul(granule))
        .map_or(end, |ps| end.min(Instant::from_ps(ps)))
}

#[cfg(test)]
#[path = "stop_tests.rs"]
mod tests;
