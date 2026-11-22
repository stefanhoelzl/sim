//! Layer L1: single-instruction differential testing against oracles (specs/architecture/testing.md).
//!
//! - [`oracle`]: the oracle port ([`oracle::InstrOracle`]) and the shared memory layout.
//! - [`qemu`]: QEMU 11 `mps2-an505` adapter (gdbstub). The Unicorn adapter lives in `oracle-unicorn` (GPL).
//! - [`classes`], `encoding`, [`generator`]: encoding tables and the vector generator with shrinking.
//! - [`vector`], [`state`], [`replay`]: the stored vector format and its replay (`tests/vectors/README.md`),
//!   re-exported from `sim-l1-format`.
//! - [`conformance`]: adapter self-test cases every oracle must pass.
//! - [`probe`]: `l1 probe`, the oracle capability probes (FP, NOCP, stack-limit check value).
//! - [`cli`]: `l1 gen` / `l1 check` / `l1 list` / `l1 probe`.

mod classes;
pub mod cli;
pub mod conformance;
mod encoding;
mod gdb_regs;
pub mod generator;
pub mod oracle;
pub mod probe;
pub mod qemu;
mod rng;
mod rsp;
pub use sim_l1_format::{replay, state, vector};
