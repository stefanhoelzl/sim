#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

// The register list's macro comes before the model module, which names it.
#[macro_use]
mod ppb;
// A `#[model]` module is inline in its file (an attribute on a module file is unstable); the file loads through
// `#[path]` and the inline module carries `#[path = "."]`, so its child files resolve from `src/`, each naming its
// file (`dcb.rs`).
#[path = "core.rs"]
mod core;
mod registers;
mod spec;

pub use crate::core::cortex_m::{CorePort, CoreWarning, CortexM, Irq};
pub use registers::CortexMRegisters;
pub use spec::{Arch, CortexMConfig, CortexMSpec, IrqLines, PriorityBits, SpecError, VectorTable};
