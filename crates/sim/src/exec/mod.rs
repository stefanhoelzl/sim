//! The translator's side of an architecture, [`Translate`], the block it writes, [`BlockOut`], and the fetch it reads
//! code through, [`Fetch`]; the core's side of an access: its alignment, its transfers, and its faults.

mod access;
mod block;
pub mod enc;

pub use access::{AccessKind, Align, Alignment, Fault, FaultKind, Transfers};
#[doc(hidden)]
pub use block::__private;
pub use block::{
    AccessForm, AccessTable, Arg, Assembler, BlockCycles, BlockKey, BlockOut, Boundary, ColdLabel,
    Direction, EndAt, EndTo, ExitReason, FaultExit, Fetch, FpForm, HostReg, InvalidExitReason,
    Layout, MapRange, MapReg, Raise, Resume, RoutineSlots, SLOW_ENDED, SLOW_FAULT, Stage,
    Translate,
};

/// How an input of the core moved since the core last ran ([`Translate::input`]).
///
/// An input that is high now and moved rose with its last change, so there is no fourth.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Moved {
    /// It is high now.
    Rose,
    /// It is low now, and never rose.
    Fell,
    /// It is low now, and rose in between.
    Pulsed,
}

/// What the core does, as its architecture answers from its state ([`Translate::execution`]).
///
/// At a run's start and after each exit that may have changed it, the engine goes on, moves to the budget's end, or
/// ends the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Execution<S> {
    /// It runs instructions: the run goes on.
    Running,
    /// It sleeps until an exception wakes it: the run spends the rest of its budget.
    Sleeping,
    /// It stopped for `S`, the architecture's reason: the run ends.
    Stopped(S),
}
