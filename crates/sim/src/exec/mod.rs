//! The translator's side of an ISA, [`Translate`], the block it writes, [`BlockOut`], and the fetch it reads code
//! through, [`Fetch`]; the core's side of an access: its alignment, its transfers, and its faults.

mod access;
mod block;
pub mod enc;

pub use access::{AccessKind, Align, Alignment, Fault, FaultKind, Transfers};
#[doc(hidden)]
pub use block::__private;
pub use block::{
    AccessForm, AccessTable, Assembler, BlockCycles, BlockKey, BlockOut, Boundary, ColdLabel,
    Direction, ExitReason, FaultExit, Fetch, HostFlags, HostReg, InvalidExitReason, Layout,
    MapRange, MapReg, Raise, RoutineSlots, SLOW_FAULT, Stage, Translate,
};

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
