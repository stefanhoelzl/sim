//! The benchmarks' machines and their runners. The CPU-only machine ([`cpu_only`]): the U585's flash and SRAM as the
//! models of [`memory`], `Flash` and `Ram`, and a Cortex-M33 run by the translator; every benchmark but
//! membench-registers and the tests of the other crates run on it. The bench machine
//! (specs/planned/memory-access/bench-peripherals.md): the CPU-only machine's flash and SRAM and the bench peripherals of
//! membench-registers, `BenchFlag`, `BenchCounter`, `BenchFifo`, and two `BenchPort`s, five targets at their offsets
//! from the fixed base `0x4040_0000` (bench-board.md, "In the memory-access milestone"), among the dummy windows of the
//! STM32U585's peripherals (route.md, "The bench machine").
//!
//! The peripherals' time is their own count of accesses: each word access to any of the five happens at the count of
//! the accesses before it, then the count rises by one.

#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

pub mod cpu_only;
mod machine;
pub mod memory;
mod peripherals;

pub use machine::BenchMachine;
