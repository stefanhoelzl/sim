//! The clock's whole period (specs/planned/memory-access/models.md, "Public API"): an edge is one multiplication.

use sim::time::{Clock, CycleAt, Freq, Instant};

fn hz(hz: u64) -> Freq {
    Freq::from_hz(hz).expect("a frequency above 0 Hz")
}

#[test]
fn a_clock_of_160_mhz_has_its_edges_6_250_ps_apart() {
    let clock = Clock::new(hz(160_000_000), Instant::from_ps(0));
    for (cycle, ps) in [(0, 0), (1, 6_250), (2, 12_500), (1_000, 6_250_000)] {
        assert_eq!(
            clock.edge(CycleAt::new(cycle)),
            Some(Instant::from_ps(ps)),
            "{cycle}"
        );
    }
    assert_eq!(
        clock.first_at_or_after(Instant::from_ps(6_250)),
        CycleAt::new(1)
    );
    assert_eq!(
        clock.first_at_or_after(Instant::from_ps(6_251)),
        CycleAt::new(2)
    );
}

/// At 160 MHz the last cycle with an edge is `u64::MAX / 6 250`.
#[test]
fn an_edge_past_the_last_instant_is_none() {
    let clock = Clock::new(hz(160_000_000), Instant::from_ps(0));
    let last = u64::MAX / 6_250;
    assert_eq!(
        clock.edge(CycleAt::new(last)),
        Some(Instant::from_ps(last * 6_250))
    );
    assert_eq!(clock.edge(CycleAt::new(last + 1)), None);
    assert_eq!(clock.edge(CycleAt::new(u64::MAX)), None);
}
