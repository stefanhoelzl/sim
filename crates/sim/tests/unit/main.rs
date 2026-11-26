//! Unit tests of sim (specs/architecture/testing.md "Concepts"): one binary, counted for coverage.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: a fixture that fails to build fails its test"
)]

mod conformance;
mod core;
mod desc;
mod described;
mod elf;
mod ir;
mod memory;
mod time;
