//! The clock's whole period (specs/planned/memory-access/models.md, "Public API"): a frequency whose period isn't a
//! whole number of picoseconds is refused, and an edge is one multiplication.

use sim::time::{Clock, CycleAt, CycleCount, Freq, Instant, PeriodNotWhole};

fn hz(hz: u64) -> Freq {
    Freq::from_hz(hz).expect("a frequency above 0 Hz")
}

#[test]
fn a_clock_of_160_mhz_has_its_edges_6_250_ps_apart() {
    let clock = Clock::new(hz(160_000_000)).expect("a clock of 160 MHz");
    for (cycle, ps) in [(0, 0), (1, 6_250), (2, 12_500), (1_000, 6_250_000)] {
        assert_eq!(
            clock.after(Instant::from_ps(0), CycleCount::new(cycle)),
            Some(Instant::from_ps(ps)),
            "{cycle}"
        );
    }
    assert_eq!(
        clock.cycle_at_or_after(Instant::from_ps(6_250)),
        CycleAt::new(1)
    );
    assert_eq!(
        clock.cycle_at_or_after(Instant::from_ps(6_251)),
        CycleAt::new(2)
    );
}

/// 48 MHz and 120 MHz have periods of 20 833.3 ps and 8 333.3 ps; 1 Hz and 10^12 Hz have whole ones.
#[test]
fn a_frequency_whose_period_isn_t_whole_picoseconds_is_refused() {
    for f in [48_000_000, 120_000_000, 3, 7, 999_999_999_999] {
        assert_eq!(Clock::new(hz(f)), Err(PeriodNotWhole(hz(f))), "{f}");
    }
    assert_eq!(
        PeriodNotWhole(hz(48_000_000)).to_string(),
        "the period of Freq(48000000) isn't a whole number of picoseconds"
    );
    assert!(Clock::new(Freq::MIN).is_ok());
    assert!(Clock::new(Freq::MAX).is_ok());
}

/// At 160 MHz the last cycle with an edge is `u64::MAX / 6 250`.
#[test]
fn an_edge_past_the_last_instant_is_none() {
    let clock = Clock::new(hz(160_000_000)).expect("a clock of 160 MHz");
    let last = u64::MAX / 6_250;
    assert_eq!(
        clock.after(Instant::from_ps(0), CycleCount::new(last)),
        Some(Instant::from_ps(last * 6_250))
    );
    assert_eq!(
        clock.after(Instant::from_ps(0), CycleCount::new(last + 1)),
        None
    );
    assert_eq!(
        clock.after(Instant::from_ps(0), CycleCount::new(u64::MAX)),
        None
    );
}
