//! The rules of the model API that need a harness, on `#[model]` test models in `Harness`.
//!
//! They live here, not in `sim-periph` (testing.md "The harness machine"): an in-crate test of `sim-periph` can't use
//! `sim_machine::Harness`, which would bring a second copy of `sim-periph`'s types.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

pub mod anchor_restart;
pub mod clock;
pub mod clock_path;
pub mod continuous;
pub mod countdown;
pub mod hooks;
pub mod instant;
pub mod relay;
pub mod stamp;
