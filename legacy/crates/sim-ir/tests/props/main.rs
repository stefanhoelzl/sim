//! Property tests of the IR (specs/architecture/testing.md "Concepts"): generated blocks and raw op sequences through
//! the builder, the evaluator and the passes. One binary, built only in the props profile and not counted for
//! coverage. `testgen` is also used by the JIT's tests (`sim-engine/tests/jit`).
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

#[path = "cases.rs"]
mod cases;
mod passes;
mod raw;
mod space;
#[path = "../ir/state.rs"]
mod state;
mod testgen;
