#![doc = include_str!("../../README.md")]
#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

mod client;
mod framing;
pub mod hardware_test;
mod program;
mod select;
pub mod swd;
mod transport;

pub use select::{Candidate, SelectError, select};
pub use transport::{Transport, TransportError};

#[cfg(test)]
mod fake;
