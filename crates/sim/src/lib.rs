//! The simulator's framework core: time, the address space, the IR and its unit builder, the ISA and executor
//! traits, the core and its cycle budget, the translation cache, and the ELF loader. It knows no ISA and no core.
//!
//! With the cargo feature `conformance`, [`conformance`] holds the suite every executor passes: a test ISA, its
//! reference step function, and the cases.

#![forbid(unsafe_code)]

mod budget;
mod cache;
#[cfg(feature = "conformance")]
pub mod conformance;
pub mod elf;
mod exec;
pub mod ir;
pub mod memory;
mod state;
pub mod time;

pub use budget::CycleBudget;
pub use cache::TranslationCache;
pub use exec::{Core, Executor, Isa, RunEnd};
pub use state::{CoreState, Slot};
