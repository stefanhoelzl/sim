//! The simulator's framework core: time, the address space, the IR and its unit builder, the ISA and executor
//! traits, the core and its cycle budget, the translation cache, and the ELF loader. It knows no ISA and no core.
//!
//! [`desc`] is the language an ISA describes its instructions in, once each: the description IR, its builder, the
//! value types, and the decode tables computed at compile time.
//!
//! With the cargo feature `conformance`, [`conformance`] holds the suite every executor passes: a test ISA, its
//! reference step function, and the cases; and the descriptions' reference evaluator with the cases on a described
//! test ISA.

#![forbid(unsafe_code)]

// The output of sim's macros names `::sim`, also in sim's own described test ISA (`conformance`).
extern crate self as sim;

mod budget;
mod cache;
#[cfg(feature = "conformance")]
pub mod conformance;
pub mod desc;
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
