//! The bench machine and its runners: every benchmark runs on it (specs/architecture/benchmarks.md). The CPU-only
//! machine ([`cpu_only`]): the U585's flash and SRAM as the models of [`memory`], `Flash` and `Ram`, and a Cortex-M33
//! run by the translator; the bench machine's memories, and the chip of the unit tests of the core and of the loader.
//! The bench machine: the CPU-only machine's flash and SRAM and the bench peripherals of membench-registers,
//! `BenchFlag`, `BenchCounter`, `BenchFifo`, and two `BenchPort`s, five targets at their offsets from the fixed base
//! `0x4040_0000` (specs/architecture/bench-board.md, "membench's bench peripherals"), among the dummy windows of the
//! STM32U585's peripherals (crates/sim-model-bench/src/machine.rs, "The description").
//!
//! The peripherals' time is the guest's: each access happens at its cycle of the bench clock, 160 MHz, since reset
//! (specs/architecture/bench-board.md, "The guest's time").

#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

pub mod cpu_only;
mod machine;
pub mod memory;
mod peripherals;
mod sig;

pub use machine::BenchMachine;
pub use sig::SigEvents;
