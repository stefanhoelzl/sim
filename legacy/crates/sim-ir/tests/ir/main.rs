//! Integration tests of the IR: semantics, rules, builder, evaluator and passes (one test binary).
#![expect(
    clippy::many_single_char_names,
    reason = "operands are named like the formulas they test (a, b, x, y)"
)]
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

mod builder;
mod eval;
mod passes;
mod rules;
mod semantics;
mod state;
