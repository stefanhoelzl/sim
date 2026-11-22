//! The L1 vector format (`tests/vectors/README.md`), shared by the vector generator and the oracles
//! (`sim-harness`) and by the simulator's own tests that replay the stored vectors (the IR evaluator test of
//! `sim-isa-thumb`, the JIT test of `sim-harness`): one parser and one comparison for all of them.
//!
//! - [`state`]: the architectural state, outcomes and exceptions.
//! - [`vector`]: the vector files and disagreement records.
//! - [`replay`]: the stored vectors as cases and their comparison.

#![forbid(unsafe_code)]

pub mod replay;
pub mod state;
pub mod vector;
