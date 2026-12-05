//! The ISA vector generator (specs/planned/vectors-and-speed/vector-generator.md, the format in
//! tests/vectors/README.md): for every encoding of sim-isa-armv8m's decode tables a plan of rows that show every pair
//! of levels of two columns (fields, operand values, flags), the triples of an operation with two edges, and places in
//! IT blocks, each case calculated from its row's identity; it runs each on two instruction oracles, Unicorn and QEMU,
//! and stores the outcomes they agree on as vectors; a disagreement is shrunk, stored, and queued for a hardware capture.
//!
//! ```text
//!  decode tables, rules ──► plan: columns, design, standing words ──► rows ──► case of a row ──► probe on oracle 1
//!       ──► memory blocks ──► every oracle ──► agree ──► vector file (format A)
//!                                         └─► disagree ──► shrink ──► record, capture queue
//! ```
//!
//! This crate holds the generator, the format, the QEMU oracle, and the commands; `sim-vectors-unicorn` holds the
//! Unicorn oracle and the binary, the GPL side apart.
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

mod cases;
pub mod cli;
pub mod conformance;
pub mod design;
pub mod format;
mod generate;
pub mod items;
pub mod oracle;
mod parallel;
mod plan;
pub mod qemu;
pub mod rng;
mod rsp;
mod rules;
#[cfg(test)]
mod toy;
