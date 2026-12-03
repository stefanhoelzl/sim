//! The bench machine (specs/planned/memory-access/bench-peripherals.md): the CPU-only machine's flash and SRAM and the
//! bench peripherals of membench-registers, `BenchFlag`, `BenchCounter`, `BenchFifo`, and two `BenchPort`s, one
//! target over their window at the fixed base `0x4040_0000` (bench-board.md, "In the memory-access milestone"). Only
//! membench-registers runs on it; every other benchmark and the ISA tests keep the CPU-only machine.
//!
//! The peripherals' time is their own count of accesses: each word access to any of the five happens at the count of
//! the accesses before it, then the count rises by one.

#![forbid(unsafe_code)]

mod machine;
mod peripherals;

pub use machine::BenchMachine;
