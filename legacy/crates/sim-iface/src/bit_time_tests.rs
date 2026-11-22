use super::*;

fn hz(n: u64) -> Freq {
    Freq::hz(n).unwrap()
}

fn cycles(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn den(n: u64) -> NonZeroU64 {
    NonZeroU64::new(n).unwrap()
}

#[test]
fn of_clock_equals_rate_of_clock_over_cycles() {
    let bt = BitTime::of_clock(hz(16_000_000), cycles(139)).unwrap();
    assert_eq!(bt, BitTime::from_rate(Freq::new(16_000_000, 139).unwrap()));
    assert_eq!(bt.span(10), Some(SimDuration::from_ps(86_875_000)));
}

#[test]
fn of_clock_past_64_bit_fractions_is_an_error() {
    let clock = Freq::new(1, u64::MAX - 1).unwrap();
    assert_eq!(
        BitTime::of_clock(clock, cycles(3)),
        Err(FreqError::Overflow)
    );
    assert!(BitTime::of_clock(clock, cycles(1)).is_ok());
}

#[test]
fn span_rounds_once_up_to_whole_picoseconds() {
    // 3 bits/s: one bit is 333 333 333 333.3 ps; 3 bits are exactly 1 s, not 3 × the rounded bit.
    let bt = BitTime::from_rate(hz(3));
    assert_eq!(bt.span(1), Some(SimDuration::from_ps(333_333_333_334)));
    assert_eq!(bt.span(3), Some(SimDuration::from_ps(1_000_000_000_000)));
    assert_eq!(bt.span(0), Some(SimDuration::ZERO));
}

#[test]
fn at_and_at_fraction_are_exact_positions_from_t0() {
    let bt = BitTime::from_rate(hz(3));
    let t0 = Instant::from_ps(5);
    assert_eq!(bt.at(t0, 3), Some(Instant::from_ps(1_000_000_000_005)));
    // 1½ bits = 0.5 s exactly.
    assert_eq!(
        bt.at_fraction(t0, 1, 1, den(2)),
        Some(Instant::from_ps(500_000_000_005))
    );
    // ¼ bit = 83 333 333 333.3 ps, rounded up.
    assert_eq!(
        bt.at_fraction(t0, 0, 1, den(4)),
        Some(Instant::from_ps(83_333_333_339))
    );
    // num may exceed den: (0 + 3/2) = 1½ bits.
    assert_eq!(
        bt.at_fraction(t0, 0, 3, den(2)),
        bt.at_fraction(t0, 1, 1, den(2))
    );
}

#[test]
fn a_span_beyond_the_time_range_is_none() {
    assert_eq!(BitTime::from_rate(hz(1)).span(u64::MAX), None);
    let max = BitTime::from_rate(Freq::new(1_000_000_000_000, 1).unwrap()).span(u64::MAX);
    assert_eq!(max, Some(SimDuration::from_ps(u64::MAX)));
}

#[test]
fn an_instant_beyond_the_time_range_is_none() {
    let bt = BitTime::from_rate(hz(1_000_000));
    assert_eq!(bt.at(Instant::MAX, 1), None);
    assert_eq!(bt.at(Instant::MAX, 0), Some(Instant::MAX));
    assert_eq!(bt.at_fraction(Instant::MAX, 0, 1, den(2)), None);
    assert_eq!(
        bt.at_fraction(Instant::ZERO, u64::MAX, 1, den(u64::MAX)),
        None,
        "the offset alone exceeds the duration range"
    );
}

#[test]
fn ordered_by_duration_exactly() {
    let fast = BitTime::from_rate(hz(115_200));
    let slow = BitTime::from_rate(hz(9_600));
    assert!(fast < slow);
    assert_eq!(slow.cmp(&fast), Ordering::Greater);
    assert_eq!(slow.partial_cmp(&slow), Some(Ordering::Equal));
    // 16 MHz / 139 vs 32 MHz / 278: the same duration.
    assert_eq!(
        BitTime::of_clock(hz(16_000_000), cycles(139)).unwrap(),
        BitTime::of_clock(hz(32_000_000), cycles(278)).unwrap()
    );
    assert_ne!(fast, slow);
}

#[test]
fn half_at_is_consistent_with_span_parts() {
    let bt = BitTime::of_clock(hz(16_000_000), cycles(139)).unwrap();
    for h in [0_u128, 1, 2, 3, 19, 21] {
        let start = bt.span_parts(h, BitTime::HALVES).unwrap();
        assert_eq!(bt.half_at(start), h);
        let before = SimDuration::from_ps(start.as_ps().saturating_sub(1));
        assert_eq!(bt.half_at(before), h.saturating_sub(1));
    }
    // A rate whose half bits are not whole picoseconds: 3 bits/s.
    let odd = BitTime::from_rate(hz(3));
    let h1 = odd.span_parts(1, BitTime::HALVES).unwrap();
    assert_eq!(odd.half_at(h1), 1);
    assert_eq!(odd.half_at(SimDuration::from_ps(h1.as_ps() - 1)), 0);
}

#[test]
fn serde_round_trip() {
    let bt = BitTime::of_clock(hz(16_000_000), cycles(139)).unwrap();
    let json = serde_json::to_string(&bt).unwrap();
    assert_eq!(serde_json::from_str::<BitTime>(&json).unwrap(), bt);
    assert!(format!("{bt:?}").contains("BitTime"));
}
