//! Integration tests of the JIT (one test binary): differential tests against the IR evaluator, a fuzz test
//! of the trust boundary, directed lowering tests, and dispatcher / code-cache / exact-budget tests with a toy
//! front-end.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed unwrap or expect is a test failure"
)]

mod alloc;
mod bits;
mod breakpoints;
mod budget;
mod chain;
mod diff;
mod dispatch;
mod edges;
mod errors;
mod fuzz;
mod image;
mod interp;
mod lowering;
mod ops;
mod resume;
mod split_tables;
mod support;
// The random block generator of the IR property tests, shared with sim-ir's `props` binary.
#[path = "../../../sim-ir/tests/props/cases.rs"]
mod cases;
#[path = "../../../sim-ir/tests/props/testgen.rs"]
mod testgen;
mod toy;
