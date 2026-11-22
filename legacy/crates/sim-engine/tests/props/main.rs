//! Property tests of the engine crate (specs/architecture/testing.md "Concepts").
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

mod memory_paths;
