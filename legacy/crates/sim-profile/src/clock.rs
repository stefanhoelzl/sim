//! The host's wall clock (profiling.md "Frames and the host clock").
//!
//! The profiler is the one place that reads the wall clock: a model's time is `Instant`, but the real-time factor
//! and the cost of the framework are host time. Nothing here is visible to the guest.

use std::time::{Duration, UNIX_EPOCH};

#[expect(
    clippy::disallowed_types,
    reason = "the profiler's wall clock for the real-time factor (profiling.md, \"Frames and the host clock\"); never visible to the guest"
)]
type HostInstant = std::time::Instant;

#[expect(
    clippy::disallowed_types,
    reason = "the profile's start time stamp (pprof `time_nanos`); never visible to the guest"
)]
type HostSystemTime = std::time::SystemTime;

/// A running wall-clock timer.
#[derive(Clone, Copy, Debug)]
pub struct Stopwatch(HostInstant);

impl Stopwatch {
    /// Starts now.
    #[must_use]
    pub fn start() -> Stopwatch {
        Stopwatch(HostInstant::now())
    }

    /// Nanoseconds since [`Stopwatch::start`] (saturating).
    #[must_use]
    pub fn elapsed_nanos(&self) -> u64 {
        saturating_nanos(self.0.elapsed())
    }
}

/// Nanoseconds since the Unix epoch now (0 if the host clock is before it, saturating).
#[must_use]
pub fn unix_nanos() -> i64 {
    let since = HostSystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
}

fn saturating_nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// The rate from host clock ticks to nanoseconds: `ticks` host ticks took `nanos` ns on the wall clock (the
/// recorder calibrates its windows with it, profiling.md "Frames and the host clock").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Calibration {
    ticks: u64,
    nanos: u64,
}

impl Calibration {
    /// One tick is one nanosecond: the rate when no tick passed to measure one.
    pub const NANOSECONDS: Calibration = Calibration { ticks: 1, nanos: 1 };

    /// `ticks` host ticks took `nanos` ns; [`Calibration::NANOSECONDS`] if no tick passed.
    #[must_use]
    pub fn measured(ticks: u64, nanos: u64) -> Calibration {
        if ticks == 0 {
            return Calibration::NANOSECONDS;
        }
        Calibration { ticks, nanos }
    }

    /// `ticks` host ticks in nanoseconds (rounded down, saturating).
    #[must_use]
    pub fn nanos(&self, ticks: u64) -> u64 {
        let ns = u128::from(ticks) * u128::from(self.nanos) / u128::from(self.ticks);
        u64::try_from(ns).unwrap_or(u64::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_measured_rate_converts_ticks_without_overflow() {
        let tsc = Calibration::measured(3_000_000_000, 1_000_000_000);
        assert_eq!(tsc.nanos(3_000), 1_000);
        assert_eq!(tsc.nanos(u64::MAX), 6_148_914_691_236_517_205);
        let slow = Calibration::measured(1, u64::MAX);
        assert_eq!(slow.nanos(u64::MAX), u64::MAX, "saturates");
        assert_eq!(Calibration::measured(0, 5), Calibration::NANOSECONDS);
        assert_eq!(Calibration::NANOSECONDS.nanos(42), 42);
    }

    #[test]
    fn the_stopwatch_and_the_unix_time_run_forward() {
        let watch = Stopwatch::start();
        let before = unix_nanos();
        std::thread::sleep(Duration::from_millis(2));
        assert!(watch.elapsed_nanos() >= 2_000_000);
        assert!(before > 1_700_000_000_000_000_000, "after 2023");
        assert!(unix_nanos() >= before);
        assert!(format!("{watch:?}").contains("Stopwatch"));
        assert_eq!(saturating_nanos(Duration::MAX), u64::MAX);
    }
}
