//! The ISA vector generator (the files in tests/vectors/README.md): for every encoding of sim-isa-armv8m's decode tables
//! a plan of rows that show every pair of levels of two columns (fields, operand values, flags), the triples of an
//! operation with two edges, and places in IT blocks, each case calculated from its row's identity. Three steps linked
//! only by files: the inputs come from the plan alone, each oracle records a result for every input of a class in one
//! call, and a merge gives the expected outcomes and the disagreements.
//!
//! ```text
//!  decode tables, rules ──► plan ──► inputs/<class>.txt ──► record on an oracle ──► results/<oracle>/<class>.txt
//!                                          │                                                 │
//!                                          └──────────────────► expect ◄─────────────────────┘
//!                                                                 ├──► expected/<class>.txt
//!                                                                 └──► disagreements/<class>.txt
//! ```
//!
//! This crate holds the plan, the steps, the files, the QEMU oracle, and the commands; `sim-vectors-unicorn` holds the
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
mod expect;
pub mod format;
mod inputs;
pub mod items;
pub mod oracle;
mod parallel;
mod plan;
pub mod qemu;
mod record;
pub mod rng;
mod rsp;
mod rules;
#[cfg(test)]
mod toy;
