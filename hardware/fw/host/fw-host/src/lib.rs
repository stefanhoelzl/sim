#![doc = include_str!("../../README.md")]
#![forbid(unsafe_code)]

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
