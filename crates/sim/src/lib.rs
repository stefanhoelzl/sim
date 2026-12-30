//! The simulator's framework core: time, memory and the chip, the translator's side of an architecture ([`Translate`],
//! [`BlockOut`], [`Fetch`]), the core's side of an access, a run's budget and progress, and the ELF loader. It knows no
//! architecture and no core.
//!
//! [`desc`] is the language an architecture describes the instructions of its ISA in, once each: their encodings, the
//! decode tables computed at compile time, and the translation each instance gives the translator.

#![deny(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

mod budget;
pub mod desc;
pub mod elf;
mod exec;
pub mod memory;
pub mod signal;
pub mod time;

pub use budget::{Budget, CoreState, Progress};
#[doc(hidden)]
pub use exec::__private;
pub use exec::{
    AccessForm, AccessKind, AccessTable, Align, Alignment, Arg, Assembler, BlockCycles, BlockKey,
    BlockOut, Boundary, ColdLabel, Direction, EndAt, EndTo, Execution, ExitReason, Fault,
    FaultExit, FaultKind, Fetch, FpForm, HostReg, InvalidExitReason, Layout, MapRange, MapReg,
    Moved, Raise, Resume, RoutineSlots, SLOW_ENDED, SLOW_FAULT, Stage, Transfers, Translate,
};
