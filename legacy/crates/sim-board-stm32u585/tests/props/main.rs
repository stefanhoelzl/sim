//! Property and differential tests of the board crate (specs/architecture/testing.md "Concepts").
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

mod image_kinds;
mod slow_reasons;
