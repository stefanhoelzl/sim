//! The bridge (README "Requests and sessions"): the bridge task, which moves the bridge interface's packets and runs
//! each request through `fw-core`'s `Bridge`, and the module's `Hardware`, which applies its decisions.
//!
//! ```text
//!  bulk OUT ──► task ──► Bridge::serve ──► task ──► bulk IN
//!                            │
//!                            ▼
//!                     ModuleHardware ──► I2C1 driver (per op), PAC registers, dma (arena, channels)
//! ```
//!
//! This module holds no code of its own: it stays at the crate root's `deny(unsafe_code)`, because a `forbid` here
//! would reach its child `dma`, the one module that expects `unsafe_code`; `hardware` and `task` forbid it.

mod dma;
mod hardware;
mod task;

pub(crate) use dma::ARENA_BYTES;
pub(crate) use hardware::{I2cPeripherals, ModuleHardware};
pub(crate) use task::run;
