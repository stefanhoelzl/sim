//! The oracle's deadlines and its run's duration: a host tool's wall clock, not a model's.
#![expect(
    clippy::disallowed_types,
    reason = "the oracle waits for the board with timeouts and reports how long a record took; it is a host tool, not a model"
)]

use std::time::{Duration, Instant};

/// A moment after which a wait gives up.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Deadline(Instant);

impl Deadline {
    /// `d` from now.
    pub(crate) fn after(d: Duration) -> Self {
        Self(Instant::now() + d)
    }

    /// Whether it passed.
    pub(crate) fn passed(self) -> bool {
        Instant::now() >= self.0
    }
}

/// The time since a start.
#[derive(Clone, Copy, Debug)]
pub struct Since(Instant);

impl Since {
    /// From now.
    #[must_use]
    pub fn now() -> Self {
        Self(Instant::now())
    }

    /// The seconds since.
    #[must_use]
    pub fn seconds(self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
}
