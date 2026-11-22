//! Thumb front-end tests (one test binary): L1 vectors through the IR evaluator, per-class unit tests,
//! decoder properties and the bench `CoreMark` instruction set.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]
#![expect(
    clippy::cast_possible_truncation,
    reason = "the test double stores IR values into register-sized fields by design"
)]
#![expect(
    clippy::struct_excessive_bools,
    reason = "the test double mirrors the architectural flag bits"
)]

mod blocks;
#[path = "../../../sim-ir/tests/props/cases.rs"]
mod cases;
mod coremark;
mod cpu;
mod decode;
mod flags;
mod fp;
mod ids;
mod memory;
mod props;
mod stack_limit;
mod vectors;
