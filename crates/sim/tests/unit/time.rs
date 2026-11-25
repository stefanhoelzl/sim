//! Time: the point and amount arithmetic, its saturation, the frequency range, and the clock's conversions at the
//! ends of the ranges (the property tests compare them with a big-integer reference).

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
    assert_eq!(u64::from(Cycles1::new(11).unwrap()), 11);
    assert_eq!(CycleCount::from(Cycles1::ONE), CycleCount::new(1));
    assert_eq!(u64::from(Freq::from_hz(12).unwrap()), 12);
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
fn the_edge_of_a_cycle_is_rounded_down_and_none_past_the_last_instant() {
    let three_hz = Clock::new(Freq::from_hz(3).unwrap());
    assert_eq!(
        three_hz.edge(CycleAt::new(2)),
        Some(Instant::from_ps(666_666_666_666))
    );
    let one_hz = Clock::new(Freq::MIN);
    assert_eq!(
        one_hz.edge(CycleAt::new(u64::MAX / 1_000_000_000_000)),
        Some(Instant::from_ps(18_446_744_000_000_000_000))
    );
    assert_eq!(
        one_hz.edge(CycleAt::new(u64::MAX / 1_000_000_000_000 + 1)),
        None
    );
    assert_eq!(
        Clock::new(Freq::MAX).edge(CycleAt::new(u64::MAX)),
        Some(Instant::from_ps(u64::MAX))
    );
}

#[test]
fn an_instant_goes_to_the_first_cycle_at_or_after_it() {
    let three_hz = Clock::new(Freq::from_hz(3).unwrap());
    assert_eq!(
        three_hz.cycle_at_or_after(Instant::from_ps(0)),
        CycleAt::ZERO
    );
    assert_eq!(
        three_hz.cycle_at_or_after(Instant::from_ps(333_333_333_333)),
        CycleAt::new(1)
    );
    assert_eq!(
        three_hz.cycle_at_or_after(Instant::from_ps(333_333_333_334)),
        CycleAt::new(2)
    );
    let max = Clock::new(Freq::MAX);
    assert_eq!(
        max.cycle_at_or_after(Instant::from_ps(u64::MAX)),
        CycleAt::new(u64::MAX)
    );
}

#[test]
fn the_last_instant_is_the_end_of_the_range_where_a_sum_saturates() {
    assert_eq!(Instant::MAX.as_ps(), u64::MAX);
    assert_eq!(Instant::MAX + SimDuration::from_ps(1), Instant::MAX);
    assert!(Instant::from_ps(u64::MAX - 1) < Instant::MAX);
}
