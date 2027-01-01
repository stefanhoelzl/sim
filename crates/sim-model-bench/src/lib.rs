//! The bench machine and its runners: every benchmark runs on it (specs/architecture/benchmarks.md). The CPU-only
//! machine ([`cpu_only`]): the U585's flash and SRAM as the models of [`memory`], `Flash` and `Ram`, and a Cortex-M33
//! run by the translator; the bench machine's memories, and the chip of the unit tests of the core and of the loader.
//! The bench machine: the CPU-only machine's flash and SRAM and the bench board, 18 bench peripherals, a target each,
//! at their slots from the fixed base `0x4040_0000` (specs/architecture/bench-board.md, "Concepts"), among the dummy
//! windows of the STM32U585's peripherals (crates/sim-model-bench/src/machine.rs, "The description").
//!
//! The peripherals' time is the guest's: each access happens at its cycle of the bench clock, 160 MHz, since reset
//! (specs/architecture/bench-board.md, "The guest's time").
//!
//! One of them is port A of [`gpio`], two ports of pins with pads. Two nets join four of its pins, and a [`keyboard`],
//! an external model that replays a list of key changes, is on 11 more: the bench machine is a board. The models of
//! [`link`], a peripheral and an external model that exchange words by a bench protocol, and those of
//! [`voltage`], an external source of a voltage and an ADC, are on no bench machine: the tests and the measurements of
//! pads and nets run them on boards of their own, with a GPIO each.

#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

mod board;
pub mod cpu_only;
pub mod gpio;
pub mod keyboard;
pub mod link;
mod machine;
pub mod memory;
pub mod voltage;

pub use board::{BoardEvents, DmaEvents};
pub use machine::{BenchChip, BenchMachine};
