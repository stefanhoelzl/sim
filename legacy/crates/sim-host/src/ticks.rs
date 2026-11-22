//! The host's cycle counter for profiling (profiling.md "Frames and the host clock"), through `quanta`: `rdtsc` on
//! `x86_64` hosts with an invariant TSC, `CNTVCT_EL0` on `aarch64`, a monotonic clock elsewhere. The profiler converts
//! ticks to nanoseconds with a rate it calibrates against the wall clock over its window.

use std::sync::OnceLock;

/// The host clock's ticks now: monotonic, at a constant rate the profiler calibrates. Nothing here is visible to the
/// guest.
#[must_use]
#[inline]
pub fn host_ticks() -> u64 {
    static CLOCK: OnceLock<quanta::Clock> = OnceLock::new();
    CLOCK.get_or_init(quanta::Clock::new).raw()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ticks_run_forward() {
        let before = host_ticks();
        std::thread::sleep(std::time::Duration::from_millis(1));
        assert!(host_ticks() > before);
    }
}
