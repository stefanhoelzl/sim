//! The translator's side of an ISA, [`Translate`], the block it writes, [`BlockOut`], and the core they run.

mod block;
pub mod enc;

#[doc(hidden)]
pub use block::__private;
pub use block::{
    AccessForm, AccessTable, Assembler, BlockCycles, BlockKey, BlockOut, Boundary, ColdLabel,
    Direction, ExitReason, FaultExit, HostFlags, HostReg, InvalidExitReason, Layout, MapReg, Raise,
    SLOW_FAULT, Stage, Translate,
};

use crate::budget::CycleBudget;
use crate::memory::Fault;
use crate::time::Clock;

/// A core: its ISA, state, clock, cycle budget, and chip `S`, a [`Soc`](crate::memory::Soc) of a chip type.
///
/// The chip is the last field, so that a core coerces to one of `dyn` [`Code`](crate::memory::Code), as the engine
/// runs it.
#[derive(Clone, Debug)]
pub struct Core<I: Translate, S: ?Sized> {
    /// The instruction set and the cost of its classes.
    pub isa: I,
    /// The state: the pc and the registers.
    pub state: I::State,
    /// The core clock: the edge of each cycle.
    pub clock: Clock,
    /// The core's now and the deadline of its run.
    pub budget: CycleBudget,
    /// The chip it runs on: its memory and its peripherals.
    pub soc: S,
}

/// Why a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RunEnd {
    /// The budget reached the deadline at an instruction boundary; the pc is the next instruction.
    BudgetSpent,
    /// An instruction raised to the core, which the ISA wrote into the state.
    Sync,
    /// A breakpoint instruction at `pc` ended the run: the core model resolves it. The pc is `pc`; the
    /// instruction's cost is charged.
    Breakpoint {
        /// The address of the breakpoint instruction.
        pc: u32,
    },
    /// An instruction, or the translation at `pc`, faulted. The pc is `pc`; the instruction's cost isn't
    /// charged, and its state writes before the fault stay.
    Fault {
        /// The address of the faulting instruction.
        pc: u32,
        /// The fault.
        fault: Fault,
    },
}
