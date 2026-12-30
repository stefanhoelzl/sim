//! The ISA vector generator (the files in tests/vectors/README.md): for every encoding of sim-arch-armv8m's decode
//! tables a plan of rows that show every pair of levels of two columns (fields, operand values, flags), the triples of
//! an operation with two edges, and places in IT blocks, each case calculated from its row's identity. Three steps
//! linked only by files: the inputs come from the plan alone, the board records a result for every input
//! (`vectors-oracle` in hardware/fw), and `expect` gives the expected outcomes from those results alone.
//!
//! ```text
//!  decode tables, facts ──► plan ──► inputs/<class>.txt ──► record on the board ──► results/<class>.txt
//!                                          │                                              │
//!                                          └──────────────────► expect ◄──────────────────┘
//!                                                                 └──► expected/<class>.txt
//! ```
//!
//! The board's programs (`programs`), short assembly programs with their handlers, take the same steps in files of their
//! own.
//!
//! This crate holds the plan, the steps `inputs` and `expect`, and their commands; the files are
//! `sim-vectors-format`'s, here as [`mod@format`].
//!
//! ```
//! use sim_vectors::format::Insn;
//!
//! let insn: Insn = "f102 0301".parse()?;
//! assert_eq!(insn.bytes(), [0x02, 0xf1, 0x01, 0x03]);
//! # Ok::<(), sim_vectors::format::FormatError>(())
//! ```

#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

pub use sim_vectors_format as format;

mod cases;
pub mod cli;
pub mod design;
mod expect;
mod inputs;
pub mod items;
mod parallel;
mod plan;
mod programs;
pub mod rng;
mod tables;
// The routes of the committed inputs the board routes by their encoding (specs/architecture/isa-vectors.md, "A run on
// the board"), with their test; its `committed` reads the committed inputs for `expect`'s tests too.
#[cfg(test)]
mod routes;
// The test of the declared reads against the translator's runs (`sim_arch_armv8m::facts`).
#[cfg(test)]
#[path = "rules/reads.rs"]
mod reads;
