//! Property tests of sim (specs/architecture/testing.md "Concepts"): one binary, built only in the props profile and
//! not counted for coverage. The clock's conversions against a big-integer reference.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: every frequency drawn is in range, so its conversion can't fail"
)]

use num_bigint::BigUint;
use proptest::prelude::*;
use sim::time::{Clock, CycleAt, Freq, Instant};

const TICKS_PER_SECOND: u64 = 1_000_000_000_000;

/// `floor(n * 10^12 / f)`, `None` past `u64`.
fn reference_edge(n: u64, f: u64) -> Option<u64> {
    u64::try_from(BigUint::from(n) * TICKS_PER_SECOND / f).ok()
}

/// `ceil(t * f / 10^12)`, `None` past `u64`: the tests show it never is.
fn reference_cycle(t: u64, f: u64) -> Option<u64> {
    let product = BigUint::from(t) * f;
    let cycles = (product + (TICKS_PER_SECOND - 1)) / TICKS_PER_SECOND;
    u64::try_from(cycles).ok()
}

/// Frequencies: both ends, ones that don't divide 10^12, and any in range.
fn freq() -> impl Strategy<Value = u64> {
    prop_oneof![
        Just(1),
        Just(3),
        Just(7),
        Just(160_000_000),
        Just(160_000_001),
        Just(999_999_999_999),
        Just(TICKS_PER_SECOND),
        1..=TICKS_PER_SECOND,
    ]
}

/// Values: both ends of `u64`, the values around the last cycle of `f` whose edge is in `u64`, and any.
fn value(f: u64) -> impl Strategy<Value = u64> {
    let exact = ((1_u128 << 64) * u128::from(f) - 1) / u128::from(TICKS_PER_SECOND);
    let last = u64::try_from(exact).unwrap_or(u64::MAX);
    prop_oneof![
        Just(0),
        Just(1),
        Just(u64::MAX),
        Just(u64::MAX - 1),
        (0..=2_u64).prop_map(move |d| last.saturating_sub(1).saturating_add(d)),
        any::<u64>(),
    ]
}

fn clock(f: u64) -> Clock {
    Clock::new(Freq::from_hz(f).unwrap())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn edge_is_the_reference((f, n) in freq().prop_flat_map(|f| (Just(f), value(f)))) {
        prop_assert_eq!(clock(f).edge(CycleAt::new(n)).map(Instant::as_ps), reference_edge(n, f));
    }

    #[test]
    fn first_cycle_is_the_reference(f in freq(), t in any::<u64>()) {
        prop_assert_eq!(Some(clock(f).cycle_at_or_after(Instant::from_ps(t)).get()), reference_cycle(t, f));
    }

    #[test]
    fn first_cycle_at_the_ends(f in freq(), t in prop_oneof![0..4_u64, (u64::MAX - 4)..=u64::MAX]) {
        prop_assert_eq!(Some(clock(f).cycle_at_or_after(Instant::from_ps(t)).get()), reference_cycle(t, f));
    }

    #[test]
    fn a_cycle_is_the_first_at_or_after_its_edge(f in freq(), n in any::<u64>()) {
        let clock = clock(f);
        if let Some(edge) = clock.edge(CycleAt::new(n)) {
            prop_assert_eq!(clock.cycle_at_or_after(edge), CycleAt::new(n));
        }
    }
}
