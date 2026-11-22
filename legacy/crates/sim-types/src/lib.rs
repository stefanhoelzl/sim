//! Foundation types shared by every layer: the units `Instant` (ps), `SimDuration`, `Ticks`, `Cycles`, `Freq`,
//! `Addr`, `IrqNum`, the address `Window`, the index set `BitSet`, the line `Level`; the access attributes `Size`,
//! `AccessKind` and the bus attributes `Attrs` (with `MasterId`); the state layout (`RegId`, `StateLayout`) and
//! the generic core ↔ machine boundary (`CoreModel`, `CoreBus`, `CoreEvent`, `RunMode`), which the core models,
//! the JIT and the machine share without depending on each other; the debug probe interface (`Probe`,
//! `DebugAccess`, `DebugEvent`, `ProbeAction`, `MemFault`); per-thread scratch buffers (`scratch`); the read
//! recorder of the cell tracking (`track`); the register image of a register block and its layout (`image`); the
//! unified memory access types (`mem`, memory-access.md "Concepts").
//!
//! Every unit is its own type; there are no implicit conversions between them. Conversions between time and
//! ticks live in `sim-time` (clock domains). Arithmetic that can overflow is checked and returns `None`.
#![forbid(unsafe_code)]

mod access;
mod active;
mod addr;
mod bits;
mod bus_error;
mod core;
mod count;
mod freq;
pub mod image;
mod layout;
mod level;
pub mod mem;
mod probe;
pub mod scratch;
mod symbol;
mod time;
pub mod track;

pub use access::{AccessKind, MasterId, Size};
pub use active::ActiveSet;
pub use addr::{Addr, IrqNum, Window};
pub use bits::{BitSet, Members};
pub use bus_error::{BusError, TimedMark};
pub use core::{
    BusFault, BusFaultKind, CoreAccess, CoreBus, CoreEvent, CoreModel, RunMode, WaitFor,
};
pub use count::{Cycles, Ticks};
pub use freq::{Freq, FreqError};
pub use layout::{LayoutError, LayoutOf, RegId, StateLayout, StateSlot};
pub use level::Level;
pub use mem::Attrs;
pub use probe::{DebugAccess, DebugEvent, MemFault, Probe, ProbeAction};
pub use symbol::Symbol;
pub use time::{Instant, SimDuration};
