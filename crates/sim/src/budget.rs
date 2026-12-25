//! A run of a core: the [`Budget`] it may spend and the [`Progress`] it reports
//! (specs/architecture/exceptions.md, "The run").

use crate::time::{CoreClock, CycleAt, CycleCount};

/// What a run of a core may spend: its cycles at its clock.
///
/// The clock and the first cycle serve only the instants of its accesses: the run's cycle `n` is the clock's edge
/// `first + n`; the run counts its cycles from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Budget {
    /// The core's clock since its last change, constant within the run.
    pub clock: CoreClock,
    /// The core's cycle on it at the run's first cycle.
    pub first: CycleAt,
    /// The cycles the run may spend: an instruction starts only before they are spent, and always finishes.
    pub cycles: CycleCount,
}

/// What a run spent, and the core's state after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Progress<S> {
    /// The cycles the code spent: at least the budget's, by the rest of the last instruction, where the core runs on
    /// and neither an access nor the architecture's own next event ([`Translate::event`](crate::Translate::event))
    /// ended the run early; those to the first boundary at or after that event, where it did; those through the
    /// instruction of the access that ended it, where one did
    /// ([`Bus::ENDS_RUNS`](crate::memory::Bus::ENDS_RUNS)); what it ran, where it stopped.
    pub cycles: CycleCount,
    /// The core's state after the run.
    pub core: CoreState<S>,
}

/// The core's state after a run, `S` the architecture's stop reasons ([`Translate::Stop`](crate::Translate::Stop)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoreState<S> {
    /// It runs on: the run spent its budget, also where the core sleeps, or an access or the architecture's own next
    /// event ended it early ([`Progress::cycles`]).
    Running,
    /// It stopped, and runs no instruction until it is resumed.
    Stopped {
        /// Why.
        stop: S,
        /// The pc where the run ended.
        pc: u32,
    },
}
