//! Time: the point and amount arithmetic, its saturation, the frequency range, and the clock's conversions at the
//! ends of the ranges.

use sim::time::{Clock, CycleAt, CycleCount, Cycles1, Freq, FreqOutOfRange, Instant, SimDuration};

#[test]
fn a_point_minus_a_point_is_an_amount() {
    assert_eq!(
        Instant::from_ps(30) - Instant::from_ps(10),
        SimDuration::from_ps(20)
    );
    assert_eq!(
        Instant::from_ps(10) - Instant::from_ps(30),
        SimDuration::from_ps(0)
    );
    assert_eq!(CycleAt::new(30) - CycleAt::new(10), CycleCount::new(20));
    assert_eq!(CycleAt::new(10) - CycleAt::new(30), CycleCount::ZERO);
}

#[test]
fn a_point_plus_an_amount_is_a_point_saturating_at_the_end() {
    assert_eq!(
        Instant::from_ps(30) + SimDuration::from_ps(5),
        Instant::from_ps(35)
    );
    assert_eq!(
        Instant::from_ps(u64::MAX - 1) + SimDuration::from_ps(5),
        Instant::from_ps(u64::MAX)
    );
    assert_eq!(CycleAt::new(30) + CycleCount::new(5), CycleAt::new(35));
    assert_eq!(
        CycleAt::new(u64::MAX) + CycleCount::new(1),
        CycleAt::new(u64::MAX)
    );
    assert_eq!(CycleCount::new(2) + CycleCount::new(3), CycleCount::new(5));
    assert_eq!(
        CycleCount::new(u64::MAX) + CycleCount::new(3),
        CycleCount::new(u64::MAX)
    );
}

#[test]
fn each_unit_converts_into_its_value() {
    assert_eq!(u64::from(Instant::from_ps(7)), 7);
    assert_eq!(u64::from(SimDuration::from_ps(8)), 8);
    assert_eq!(u64::from(CycleAt::new(9)), 9);
    assert_eq!(u64::from(CycleCount::new(10)), 10);
    assert_eq!(
        u64::from(Cycles1::new(11).expect("11 cycles is a cost of at least 1")),
        11
    );
    assert_eq!(CycleCount::from(Cycles1::ONE), CycleCount::new(1));
    assert_eq!(
        u64::from(Freq::from_hz(12).expect("12 Hz is a frequency")),
        12
    );
    assert_eq!(CycleAt::ZERO.get(), 0);
}

#[test]
fn a_static_cost_is_nonzero() {
    assert_eq!(Cycles1::new(0), None);
    assert_eq!(Cycles1::new(1), Some(Cycles1::ONE));
}

#[test]
fn a_frequency_is_1_hz_to_1_thz() {
    assert_eq!(Freq::from_hz(0), Err(FreqOutOfRange(0)));
    assert_eq!(Freq::from_hz(1).map(Freq::hz), Ok(1));
    assert_eq!(Freq::from_hz(1_000_000_000_000), Ok(Freq::MAX));
    assert_eq!(
        Freq::from_hz(1_000_000_000_001),
        Err(FreqOutOfRange(1_000_000_000_001))
    );
    assert_eq!(Freq::MIN.hz(), 1);
    assert_eq!(
        FreqOutOfRange(0).to_string(),
        "0 Hz is outside 1 Hz to 10^12 Hz"
    );
}

#[test]
fn the_edge_of_a_cycle_is_whole_periods_and_none_past_the_last_instant() {
    let zero = Instant::from_ps(0);
    let four_hz = Clock::new(Freq::from_hz(4).expect("4 Hz is a frequency"), zero);
    assert_eq!(
        four_hz.edge(CycleAt::new(2)),
        Some(Instant::from_ps(500_000_000_000))
    );
    let one_hz = Clock::new(Freq::MIN, zero);
    assert_eq!(
        one_hz.edge(CycleAt::new(u64::MAX / 1_000_000_000_000)),
        Some(Instant::from_ps(18_446_744_000_000_000_000))
    );
    assert_eq!(
        one_hz.edge(CycleAt::new(u64::MAX / 1_000_000_000_000 + 1)),
        None
    );
    assert_eq!(
        Clock::new(Freq::MAX, zero).edge(CycleAt::new(u64::MAX)),
        Some(Instant::from_ps(u64::MAX))
    );
}

#[test]
fn an_instant_goes_to_the_first_cycle_at_or_after_it() {
    let zero = Instant::from_ps(0);
    let four_hz = Clock::new(Freq::from_hz(4).expect("4 Hz is a frequency"), zero);
    assert_eq!(
        four_hz.first_at_or_after(Instant::from_ps(0)),
        CycleAt::ZERO
    );
    assert_eq!(
        four_hz.first_at_or_after(Instant::from_ps(250_000_000_000)),
        CycleAt::new(1)
    );
    assert_eq!(
        four_hz.first_at_or_after(Instant::from_ps(250_000_000_001)),
        CycleAt::new(2)
    );
    let max = Clock::new(Freq::MAX, zero);
    assert_eq!(
        max.first_at_or_after(Instant::from_ps(u64::MAX)),
        CycleAt::new(u64::MAX)
    );
}

#[test]
fn the_last_instant_is_the_end_of_the_range_where_a_sum_saturates() {
    assert_eq!(Instant::MAX.as_ps(), u64::MAX);
    assert_eq!(Instant::MAX + SimDuration::from_ps(1), Instant::MAX);
    assert!(Instant::from_ps(u64::MAX - 1) < Instant::MAX);
}

#[test]
fn a_cycle_is_the_first_at_or_after_its_edge() {
    // 4 Hz: the edges of cycles 1, 2, and 5 are 250 000 000 000, 500 000 000 000, and 1 250 000 000 000 ps. 160 MHz:
    // the edges of cycles 1 and 3 are 6250 and 18 750 ps. One picosecond before an edge the first cycle at or after it
    // is the edge's; one after, the next.
    let zero = Instant::from_ps(0);
    let four_hz = Clock::new(Freq::from_hz(4).expect("4 Hz is a frequency"), zero);
    let fast = Clock::new(
        Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
        zero,
    );
    let edges = [
        (four_hz, 1, 250_000_000_000),
        (four_hz, 2, 500_000_000_000),
        (four_hz, 5, 1_250_000_000_000),
        (fast, 1, 6250),
        (fast, 3, 18_750),
    ];
    for (clock, n, ps) in edges {
        let edge = clock.edge(CycleAt::new(n));
        assert_eq!(edge, Some(Instant::from_ps(ps)), "{clock:?}, cycle {n}");
        assert_eq!(
            clock.first_at_or_after(Instant::from_ps(ps)),
            CycleAt::new(n)
        );
        assert_eq!(
            clock.first_at_or_after(Instant::from_ps(ps - 1)),
            CycleAt::new(n)
        );
        assert_eq!(
            clock.first_at_or_after(Instant::from_ps(ps + 1)),
            CycleAt::new(n + 1)
        );
    }
}

#[test]
fn the_last_cycle_with_an_edge_is_the_last_below_2_to_the_64_ticks() {
    // The last cycle n with n * period < 2^64 is floor((2^64 - 1) / period). 4 Hz: the period is 250 000 000 000 ps,
    // so n is 73 786 976, whose edge is 18 446 744 * 10^12 ps; the next one's, 18 446 744 250 000 000 000, is past
    // u64::MAX.
    let zero = Instant::from_ps(0);
    let four_hz = Clock::new(Freq::from_hz(4).expect("4 Hz is a frequency"), zero);
    assert_eq!(
        four_hz.edge(CycleAt::new(73_786_976)),
        Some(Instant::from_ps(18_446_744_000_000_000_000))
    );
    assert_eq!(four_hz.edge(CycleAt::new(73_786_977)), None);
    // 160 MHz: the period is 6250 ps, so n is 2 951 479 051 793 528, whose edge is 2^64 - 1616 ps; the next one's is
    // 4634 ps past u64::MAX.
    let fast = Clock::new(
        Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
        zero,
    );
    assert_eq!(
        fast.edge(CycleAt::new(2_951_479_051_793_528)),
        Some(Instant::from_ps(18_446_744_073_709_550_000))
    );
    assert_eq!(fast.edge(CycleAt::new(2_951_479_051_793_529)), None);
}

/// The instant `n` periods after a start: whole periods from the start, `None` past the last instant, also where the
/// product of the cycles and the period overflows by itself, and where the sum with the start does.
#[test]
fn the_instant_after_a_start_is_whole_periods_and_none_past_the_last_instant() {
    let four = Freq::from_hz(4).expect("4 Hz is a frequency");
    let zero = Instant::from_ps(0);
    let four_hz = Clock::new(four, zero);
    assert_eq!(four_hz.edge(CycleAt::ZERO), Some(zero));
    assert_eq!(
        four_hz.edge(CycleAt::new(2)),
        Some(Instant::from_ps(500_000_000_000))
    );
    let start = Instant::from_ps(1_000);
    let from_start = Clock::new(four, start);
    assert_eq!(from_start.edge(CycleAt::ZERO), Some(start));
    assert_eq!(
        from_start.edge(CycleAt::new(2)),
        Some(Instant::from_ps(500_000_001_000))
    );
    // The last cycle whose instant from 0 is one, 73 786 976, and the first past it; the product of u64::MAX
    // cycles overflows.
    assert_eq!(
        four_hz.edge(CycleAt::new(73_786_976)),
        Some(Instant::from_ps(18_446_744_000_000_000_000))
    );
    assert_eq!(four_hz.edge(CycleAt::new(73_786_977)), None);
    assert_eq!(four_hz.edge(CycleAt::new(u64::MAX)), None);
}

/// From a late start the sum with the start overflows, not the product; at 10^12 Hz, where a cycle is a tick, the
/// line's last instant is reached exactly.
#[test]
fn the_instant_after_a_late_start_is_none_where_the_sum_overflows() {
    let four = Freq::from_hz(4).expect("4 Hz is a frequency");
    // 73 709 551 615 ps are left after it, less than a period.
    let late = Instant::from_ps(18_446_744_000_000_000_000);
    let from_late = Clock::new(four, late);
    assert_eq!(from_late.edge(CycleAt::ZERO), Some(late));
    assert_eq!(from_late.edge(CycleAt::new(1)), None);
    assert_eq!(
        Clock::new(four, Instant::MAX).edge(CycleAt::ZERO),
        Some(Instant::MAX)
    );
    let one_ps = Clock::new(Freq::MAX, Instant::from_ps(1));
    assert_eq!(one_ps.edge(CycleAt::new(u64::MAX - 1)), Some(Instant::MAX));
    assert_eq!(one_ps.edge(CycleAt::new(u64::MAX)), None);
}
