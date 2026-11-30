//! The ISA vector generator (specs/planned/vectors-and-speed/vector-generator.md, the format in
//! tests/vectors/README.md): it draws cases for every encoding of sim-isa-armv8m's decode tables, in every position
//! of an IT block, runs each on two instruction oracles, Unicorn and QEMU, and stores the outcomes they agree on as
//! vectors; a disagreement is shrunk, stored, and queued for a hardware capture.
//!
//! ```text
//!  decode tables ──► classes, encodings ──► cases (rules: UNPREDICTABLE, pc writes, roles) ──► probe on oracle 1
//!       ──► memory blocks ──► every oracle ──► agree ──► vector file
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

mod cases;
pub mod cli;
pub mod conformance;
pub mod format;
mod generate;
pub mod oracle;
pub mod qemu;
mod rng;
mod rsp;
mod rules;
#[cfg(test)]
mod toy;
