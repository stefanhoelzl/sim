//! The bus's own tests of the counts a chip lists ([`Chip::COUNTS`]): when it makes a count's constants, which no answer
//! shows, since a count without them is right and slower (specs/architecture/signals.md, "A count at an access").

use super::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, Counted, MemoryView, ModelId,
    Producer, Shape, Target, Transfer, View, Width,
};
use crate::signal::{Change, Digital, Edges, Input, Outputs};
use crate::time::{AccessInstant, Clock, CoreClock, CycleAt, Freq, Instant};

/// The base of the target whose count the chip lists, and of the one it doesn't.
const LISTED: u32 = 0x100;
const OTHER: u32 = 0x200;

/// The clock of `hz` anchored at `anchor` ps.
fn clock(hz: u64, anchor: u64) -> Clock {
    Clock::new(
        Freq::from_hz(hz).expect("a frequency"),
        Instant::from_ps(anchor),
    )
}

/// A count behind a word: a read answers it, a write puts it on 120 MHz.
#[derive(Clone, Debug, PartialEq)]
struct Counter {
    edges: Edges,
    line: Outputs<Digital, 1>,
}

impl MemoryView for Counter {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let count = self.edges.count(access.instant());
        assert_eq!(count, self.edges.count(Instant::from(access.instant())));
        Ok(u32::try_from(count).expect("a short count"))
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        let after = Digital::clock(clock(120_000_000, 0));
        self.edges.change(Change {
            at: access.instant().into(),
            before: after,
            after,
        });
        Ok(())
    }
}

/// The two counters, and the core's inputs of their lines.
#[derive(Clone, Debug, PartialEq)]
struct Pair {
    counters: [Counter; 2],
    core: [Input<Digital>; 2],
}

/// The output of counter `N`, its line.
struct Counting<const N: usize>;

impl<const N: usize> Producer<PairChip> for Counting<N> {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target([LISTED, OTHER][N]));
    const OUTPUTS: fn(&mut Pair) -> &mut Self::Outputs = |p| &mut p.counters[N].line;
}

/// The line of counter `N` into the core, so that its target's accesses take the general path.
struct Line<const N: usize>;

impl<const N: usize> Consumer<PairChip> for Line<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Pair) -> &mut Input<Digital> = |p| &mut p.core[N];
}

/// The target of counter `N`, a constant.
struct At<const N: usize>;

impl<const N: usize> At<N> {
    const TARGET: Target<Pair> = Target {
        base: [LISTED, OTHER][N],
        shape: Shape::of::<Counter>(),
        read: |p, view, access| super::read(&mut p.counters[N], view, access),
        write: |p, view, access, value| super::write(&mut p.counters[N], view, access, value),
    };
}

/// The chip of the two counters, which lists the first's count.
struct PairChip;

impl Chip for PairChip {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[At::<0>::TARGET, At::<1>::TARGET];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Counting<0>, 0, Line<0>>(),
        Connection::of::<Counting<1>, 0, Line<1>>(),
    ];
    const COUNTS: &'static [Counted<Pair>] = &[Counted {
        target: LISTED,
        edges: |p| &mut p.counters[0].edges,
    }];
}

/// The bus of two counts of `clock` from instant 0.
fn bus(clock: Clock) -> Bus<PairChip> {
    let counter = Counter {
        edges: Edges::new(Digital::clock(clock), Instant::from_ps(0)),
        line: Outputs::new([Digital::LOW]),
    };
    Bus::new(Pair {
        counters: [counter.clone(), counter],
        core: [Input::new(Digital::LOW); 2],
    })
}

/// The answers of a read of both counts at `core`'s cycle `n`.
fn counts(bus: &mut Bus<PairChip>, core: &CoreClock, n: u64) -> [u32; 2] {
    [LISTED, OTHER].map(|base| {
        let word = Transfer::new(base, Width::W32).expect("an aligned word");
        let at = || AccessInstant::new(core, CycleAt::new(n));
        bus.read(word, at).expect("a count answers").0
    })
}

/// The stretches that the two counts have constants of.
fn stretches(bus: &Bus<PairChip>) -> [Option<CoreClock>; 2] {
    [0, 1].map(|k| bus.state().counters[k].edges.stretch())
}

/// The core's clock of `hz` from its first edge at or after `start` ps.
fn stretch(hz: u64, start: u64) -> CoreClock {
    let clock = clock(hz, 0);
    CoreClock::new(clock.renumbered(clock.first_at_or_after(Instant::from_ps(start))))
}

/// The bus gives the listed count the constants of the core's clock that asks; the count that isn't listed gets none.
/// Another core, on 48 MHz, that starts at the same picosecond and reaches the same cycle keeps the first's constants
/// and counts right by the instant: 48 MHz's edge 3 at 160 MHz's edge 10, and its own edge 10.
#[test]
fn two_cores_of_two_clocks_from_one_instant_count_right() {
    let mut bus = bus(clock(48_000_000, 0));
    let (fast, slow) = (stretch(160_000_000, 0), stretch(48_000_000, 0));
    assert_eq!(stretches(&bus), [None, None]);
    for (core, n, want) in [
        (&fast, 9, 2),
        (&fast, 10, 3),
        (&slow, 10, 10),
        (&fast, 30, 9),
    ] {
        assert_eq!(counts(&mut bus, core, n), [want; 2]);
        assert_eq!(stretches(&bus), [Some(fast), None]);
    }
}

/// A switch away and back to an identical clock is three stretches: 160 MHz from 0, 48 MHz from its edge 3 at 62 500 ps,
/// and 160 MHz from its edge 20 at 125 000 ps. At cycle 2 of each, 48 MHz's edges are 0, 5, and 6.
#[test]
fn a_switch_away_and_back_makes_the_constants_anew() {
    let mut bus = bus(clock(48_000_000, 0));
    for (hz, start, want) in [
        (160_000_000, 0, 0),
        (48_000_000, 62_500, 5),
        (160_000_000, 125_000, 6),
    ] {
        let core = stretch(hz, start);
        assert_eq!(counts(&mut bus, &core, 2), [want; 2], "from {start}");
        assert_eq!(stretches(&bus), [Some(core), None], "from {start}");
    }
}

/// Two changes of the core's clock at one instant, 62 500 ps, to 48 MHz and on to 120 MHz or back to 160 MHz, with an
/// access of each stretch: the later ones start at the first's picosecond and count right by the instant. 100 MHz's
/// edges at cycle 7 of each, 208 334, 125 000 (120 MHz from its edge 8 at 66 667 ps), and 106 250 ps.
#[test]
fn two_changes_at_one_instant_count_right() {
    let mut bus = bus(clock(100_000_000, 0));
    let slow = stretch(48_000_000, 62_500);
    assert_eq!(counts(&mut bus, &slow, 7), [20; 2]);
    let back = stretch(160_000_000, 62_500);
    assert_eq!(counts(&mut bus, &back, 7), [10; 2]);
    assert_eq!(stretches(&bus), [Some(slow), None]);
    let on = stretch(120_000_000, 62_500);
    assert_eq!(counts(&mut bus, &on, 7), [12; 2]);
    assert_eq!(stretches(&bus), [Some(on), None]);
}

/// A copied machine whose copy changes its clock: each counts on its own stretch, from the same instant on.
#[test]
fn a_copy_whose_clock_changes_counts_on_its_own() {
    let mut bus = bus(clock(48_000_000, 0));
    let shared = stretch(160_000_000, 0);
    assert_eq!(counts(&mut bus, &shared, 10), [3; 2]);
    let mut copy = bus.clone();
    let (kept, changed) = (stretch(160_000_000, 62_500), stretch(48_000_000, 62_500));
    for (n, own, copied) in [(0, 3, 3), (10, 6, 13)] {
        assert_eq!(counts(&mut bus, &kept, n), [own; 2], "cycle {n}");
        assert_eq!(counts(&mut copy, &changed, n), [copied; 2], "cycle {n}");
    }
    assert_eq!(stretches(&bus), [Some(kept), None]);
    assert_eq!(stretches(&copy), [Some(changed), None]);
}

/// Host code with no core asks at an `Instant`: right, and it makes no constants, so that a core from instant 0 still
/// gets its own; after them, right as before.
#[test]
fn an_access_at_an_instant_makes_no_constants() {
    let mut bus = bus(clock(48_000_000, 0));
    let word = Transfer::new(LISTED, Width::W32).expect("an aligned word");
    let host = |bus: &mut Bus<PairChip>, ps| {
        bus.read(word, || Instant::from_ps(ps))
            .map(|(count, _)| count)
    };
    assert_eq!(host(&mut bus, 62_500), Ok(3));
    assert_eq!(stretches(&bus), [None, None]);
    let core = stretch(160_000_000, 0);
    assert_eq!(counts(&mut bus, &core, 20), [6; 2]);
    assert_eq!(stretches(&bus), [Some(core), None]);
    assert_eq!(host(&mut bus, 145_834), Ok(7));
}

/// Two stretches whose edges 0 share the picosecond and the period and not the instant: 48 MHz from its edge 1, at
/// 20 833 1/3 ps, whose instant is 20 834 ps, and from 20 833 ps. 48 MHz from 0 has edge 1 at the first alone, also
/// where 160 MHz from 20 833 ps, whose period is another, has the constants.
#[test]
fn a_stretch_from_the_same_picosecond_counts_by_the_instant() {
    let third = stretch(48_000_000, 20_834);
    let whole = CoreClock::new(clock(48_000_000, 20_833));
    let fast = CoreClock::new(clock(160_000_000, 20_833));
    for first in [third, fast] {
        let mut bus = bus(clock(48_000_000, 0));
        for (core, want) in [
            (first, None),
            (third, Some(1)),
            (whole, Some(0)),
            (fast, Some(0)),
        ] {
            let counted = counts(&mut bus, &core, 0);
            assert!(want.is_none_or(|want| counted == [want; 2]), "{core:?}");
            assert_eq!(stretches(&bus), [Some(first), None]);
        }
        // At cycle 3: 83 334, 83 333, and 39 583 ps.
        for (core, want) in [(third, 4), (whole, 3), (fast, 1)] {
            assert_eq!(counts(&mut bus, &core, 3), [want; 2], "{core:?}");
        }
    }
}

/// A count whose clock starts in the middle of a stretch, 160 MHz from 62 500 ps, the core's cycle 10, gets no constants
/// in it, before the clock's edge 0 or after it, and gets them in the next stretch, from that edge on.
#[test]
fn a_count_whose_clock_starts_within_a_stretch_gets_no_constants_in_it() {
    let mut bus = bus(clock(160_000_000, 62_500));
    let core = stretch(160_000_000, 0);
    for (n, count) in [(0, 0), (9, 0), (10, 1), (12, 3)] {
        assert_eq!(counts(&mut bus, &core, n), [count; 2], "cycle {n}");
        assert_eq!(stretches(&bus), [None, None], "cycle {n}");
    }
    let next = stretch(160_000_000, 62_500);
    assert_eq!(counts(&mut bus, &next, 4), [5; 2]);
    assert_eq!(stretches(&bus), [Some(next), None]);
}

/// Two cores of equal clocks, one behind the other, share a stretch by its value: the one ahead reads after edge 0 of
/// the count's clock, at cycle 12, the other before it, at cycle 3, where the count is 0. So on one bus, and where the
/// state moves to a new bus with the second core.
#[test]
fn two_cores_of_equal_clocks_one_behind_the_other_count_right() {
    let mut ahead = bus(clock(160_000_000, 62_500));
    let (first, second) = (stretch(160_000_000, 0), stretch(160_000_000, 0));
    assert_eq!(counts(&mut ahead, &first, 12), [3; 2]);
    let mut moved = Bus::<PairChip>::new(ahead.state().clone());
    for bus in [&mut ahead, &mut moved] {
        assert_eq!(counts(bus, &second, 3), [0; 2]);
        assert_eq!(counts(bus, &first, 13), [4; 2]);
    }
}

/// A change of the count's clock drops its constants, and the next access makes them for the new clock: 160 MHz to
/// cycle 8, 50 000 ps, 120 MHz's edge 6, and three edges of 120 MHz to cycle 12.
#[test]
fn a_change_of_the_clock_drops_the_constants() {
    let mut bus = bus(clock(160_000_000, 0));
    let core = CoreClock::new(clock(160_000_000, 0));
    assert_eq!(counts(&mut bus, &core, 4), [4; 2]);
    for base in [LISTED, OTHER] {
        let word = Transfer::new(base, Width::W32).expect("an aligned word");
        let at = || AccessInstant::new(&core, CycleAt::new(8));
        assert!(bus.write(word, 0, at).is_ok());
    }
    assert_eq!(stretches(&bus), [None, None]);
    assert_eq!(counts(&mut bus, &core, 8), [8; 2]);
    assert_eq!(stretches(&bus), [Some(core), None]);
    assert_eq!(counts(&mut bus, &core, 12), [11; 2]);
}

/// A listed count clones and shows its target.
#[test]
fn a_listed_count_clones_and_shows_its_target() {
    let counted = PairChip::COUNTS[0];
    #[expect(clippy::clone_on_copy, reason = "the test of the hand-written Clone")]
    let cloned = counted.clone();
    assert_eq!(cloned.target, LISTED);
    assert_eq!(format!("{counted:?}"), "Counted { target: 256, .. }");
}
