//! A stretch of the core's clock and its ratio to another clock, on clocks whose edge 0 lies between picoseconds
//! (specs/architecture/signals.md, "A count at an access").

use super::{Clock, CoreClock, CycleAt, Freq, Instant, Ratio};

/// The clock of `hz` whose edge 0 is at `zero` ps.
fn clock(hz: u64, zero: u64) -> Clock {
    Clock::new(
        Freq::from_hz(hz).expect("a frequency"),
        Instant::from_ps(zero),
    )
}

/// The constants of `clock` for `core`: `p`, `r`, `q`, and the whole edges.
fn constants(core: Clock, clock: Clock) -> Option<(u64, u64, u64, u64)> {
    Ratio::of(core, clock).map(|(ratio, whole)| (ratio.p, ratio.r, ratio.q, whole))
}

/// A stretch is one of an equal value: of a whole period, 6 250 ps, by its two words, and of 20 833 1/3 ps, whose
/// `period` is 0, by every field; not one of another edge 0, period, or part of a picosecond.
#[test]
fn a_stretch_is_every_one_of_its_value() {
    let (whole, parted) = (clock(160_000_000, 50), clock(48_000_000, 50));
    for one in [whole, parted] {
        assert!(CoreClock::new(one).is(&CoreClock::new(one)), "{one:?}");
    }
    for (one, other) in [
        (whole, clock(160_000_000, 51)),
        (whole, clock(80_000_000, 50)),
        (whole, parted),
        (parted, clock(48_000_000, 51)),
        (parted, clock(120_000_000, 50)),
        // Edge 0 at 20 883 1/3 ps and at 20 883 ps.
        (
            parted.renumbered(CycleAt::new(1)),
            clock(48_000_000, 20_883),
        ),
    ] {
        assert!(!CoreClock::new(one).is(&CoreClock::new(other)), "{other:?}");
    }
}

/// 48 MHz from its edge 1 at 20 833 1/3 ps, for a core of 160 MHz whose edge 0 is a third of a picosecond before it, at
/// 20 833 ps: 3 edges in 10 cycles. The distance is -1/3 ps, whose whole edges are -1, and the rest 62 499 of the 62 500
/// thirds of a period, 9 tenths and a part: so the clock's edge 0 isn't at or before the core's cycle 0.
#[test]
fn a_clock_s_part_of_a_picosecond_counts_against_the_distance() {
    let slow = clock(48_000_000, 0).renumbered(CycleAt::new(1));
    let core = clock(160_000_000, 20_833);
    assert_eq!(constants(core, slow), Some((3, 9, 10, u64::MAX)));
}

/// The same clock for a core of 120 MHz whose edge 0 is a whole picosecond before it, at 20 832 1/3 ps: the distances of
/// their edges are a picosecond or more, so there is a ratio, 2 edges in 5 cycles. The distance is -1 ps, whose whole
/// edges are -1, and the rest 20 832 1/3 of 20 833 1/3 ps, 4 fifths and a part.
#[test]
fn a_clock_a_picosecond_after_a_core_between_picoseconds_has_a_ratio() {
    let slow = clock(48_000_000, 0).renumbered(CycleAt::new(1));
    let core = clock(120_000_000, 12_499).renumbered(CycleAt::new(1));
    assert_eq!(constants(core, slow), Some((2, 4, 5, u64::MAX)));
}
