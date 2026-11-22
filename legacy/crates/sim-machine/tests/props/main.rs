//! Property and differential tests of the machine crate (specs/architecture/testing.md "Concepts"), built in the
//! optimized `props` profile.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

mod selector_switch;
