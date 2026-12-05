#![doc = include_str!("../../../README.md")]
#![no_std]
#![forbid(unsafe_code)]
#![expect(
    clippy::doc_markdown,
    reason = "the crate text is the README, a design and user doc: names such as RP2350B and SoC in it are \
              prose, not code"
)]

#[cfg(test)]
extern crate std;

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

pub mod bridge;
pub mod clocks;
pub mod led;
pub mod usb_identity;
