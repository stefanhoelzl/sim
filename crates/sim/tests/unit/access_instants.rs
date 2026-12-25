//! The instant of an access: the core's cycle on the core's clock, an `Instant` where it is used as one
//! (specs/architecture/access-site.md, "The instant").

use sim::memory::{Access, Width};
use sim::time::{AccessInstant, Clock, CoreClock, CycleAt, Freq, Instant, SimDuration};

/// The clock of `hz` anchored at `anchor` ps.
fn clock(hz: u64, anchor: u64) -> Clock {
    Clock::new(
        Freq::from_hz(hz).expect("a frequency"),
        Instant::from_ps(anchor),
    )
}

/// 48 MHz's edge 1 falls at 20 833 + 1/3 ps after its anchor and is at the picosecond after it: the instant, its ticks,
/// and the instant a duration later.
#[test]
fn an_access_instant_is_the_edge_of_its_cycle() {
    let core = CoreClock::new(clock(48_000_000, 1_000));
    let at = AccessInstant::new(&core, CycleAt::new(1));
    assert_eq!(Instant::from(at), Instant::from_ps(21_834));
    assert_eq!(at.as_ps(), 21_834);
    assert_eq!(at + SimDuration::from_ps(66), Instant::from_ps(21_900));
}

/// Past the instants' range the instant is the last one.
#[test]
fn an_access_instant_past_the_range_is_the_last_instant() {
    let core = CoreClock::new(clock(160_000_000, 0));
    let at = |n| AccessInstant::new(&core, CycleAt::new(n));
    let last = u64::MAX / 6_250;
    assert_eq!(at(last).as_ps(), last * 6_250);
    assert_eq!(at(last + 1), Instant::MAX);
}

/// An `Instant` is an access's instant and back, the first and the last among them.
#[test]
fn an_instant_and_back_is_the_same() {
    for ps in [0, 1, 6_250, u64::MAX - 1, u64::MAX] {
        let instant = Instant::from_ps(ps);
        let at = AccessInstant::from(instant);
        assert_eq!((Instant::from(at), at.as_ps()), (instant, ps));
    }
}

/// Access instants are equal where their instants are, on whatever clocks: 160 MHz's edge 10 and 48 MHz's 3 at 62 500
/// ps.
#[test]
fn access_instants_are_equal_by_their_instants() {
    let (fast, slow) = (
        CoreClock::new(clock(160_000_000, 0)),
        CoreClock::new(clock(48_000_000, 0)),
    );
    let at = AccessInstant::new(&fast, CycleAt::new(10));
    assert_eq!(at, AccessInstant::new(&slow, CycleAt::new(3)));
    assert_eq!(at, Instant::from_ps(62_500));
    assert_ne!(at, AccessInstant::new(&fast, CycleAt::new(3)));
    assert_ne!(at, Instant::from_ps(62_501));
}

/// `Access::new` makes a constant, and accesses are equal by their offset, their width, and their instant.
#[test]
fn an_access_is_made_in_a_constant_and_equal_by_its_parts() {
    const ACCESS: Access<'_> = Access::new(4, Width::W32, Instant::from_ps(62_500));
    assert_eq!(ACCESS.instant(), Instant::from_ps(62_500));
    assert_eq!(ACCESS, Access::new(4, Width::W32, Instant::from_ps(62_500)));
    assert_ne!(ACCESS, Access::new(4, Width::W32, Instant::from_ps(62_501)));
}

/// A core's clock is its value, edge 0's exact instant and the exact period: equal and shown alike whoever made it, and
/// another where the frequency, the anchor, or the part of a picosecond at which edge 0 falls is.
#[test]
fn a_core_clock_is_equal_by_its_value() {
    let of = |hz, anchor| CoreClock::new(clock(hz, anchor));
    let one = of(160_000_000, 0);
    assert_eq!(one, of(160_000_000, 0));
    assert_eq!(format!("{one:?}"), format!("{:?}", of(160_000_000, 0)));
    // 48 MHz from its edge 1, at 20 833 1/3 ps, and from 20 833 ps.
    let third = CoreClock::new(clock(48_000_000, 0).renumbered(CycleAt::new(1)));
    for (one, other) in [
        (one, of(48_000_000, 0)),
        (one, of(160_000_000, 6_250)),
        (one, CoreClock::PICOSECONDS),
        (third, of(48_000_000, 20_833)),
    ] {
        assert_ne!(one, other);
    }
}
