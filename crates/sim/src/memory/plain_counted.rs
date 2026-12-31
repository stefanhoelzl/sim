//! The bus's own tests of a listed count ([`Chip::COUNTS`]) at a target with neither a model nor a connection: when the
//! quick path answers and when it leaves the access, with nothing done, to the bus's general one, which makes the
//! count's constants (specs/architecture/signals.md, "A count at an access").

use super::{
    Access, Bus, BusFault, CallbackRange, Chip, Counted, General, MemoryView, Shape, Target,
    Transfer, View, Width,
};
use crate::signal::{Digital, Edges};
use crate::time::{AccessInstant, Clock, CoreClock, CycleAt, Freq, Instant};

/// The base of the target whose count the chip lists, and of the one it doesn't.
const LISTED: u32 = 0x100;
const OTHER: u32 = 0x200;

/// A count behind a word: a read answers it, a write keeps it.
#[derive(Clone, Debug, PartialEq)]
struct Counter {
    edges: Edges,
    written: Option<u64>,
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
        Ok(u32::try_from(self.edges.count(access.instant())).expect("a short count"))
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        self.written = Some(self.edges.count(access.instant()));
        Ok(())
    }
}

/// The target of counter `N`, a constant.
struct At<const N: usize>;

impl<const N: usize> At<N> {
    const TARGET: Target<[Counter; 2]> = Target {
        base: [LISTED, OTHER][N],
        shape: Shape::of::<Counter>(),
        read: |p, view, access| super::read(&mut p[N], view, access),
        write: |p, view, access, value| super::write(&mut p[N], view, access, value),
    };
}

/// The chip of the two counters, which lists the first's count.
struct Plain;

impl Chip for Plain {
    type State = [Counter; 2];
    const TARGETS: &'static [Target<[Counter; 2]>] = &[At::<0>::TARGET, At::<1>::TARGET];
    const COUNTS: &'static [Counted<[Counter; 2]>] = &[Counted {
        target: LISTED,
        edges: |p| &mut p[0].edges,
    }];
}

/// The clock of `hz` anchored at 0.
fn clock(hz: u64) -> Clock {
    Clock::new(Freq::from_hz(hz).expect("a frequency"), Instant::from_ps(0))
}

/// The bus of two counts of the clock of `hz` from instant 0.
fn bus(hz: u64) -> Bus<Plain> {
    let counter = Counter {
        edges: Edges::new(Digital::clock(clock(hz)), Instant::from_ps(0)),
        written: None,
    };
    Bus::new([counter.clone(), counter])
}

/// The core's clock of `hz` from its first edge at or after `start` ps.
fn stretch(hz: u64, start: u64) -> CoreClock {
    let clock = clock(hz);
    CoreClock::new(clock.renumbered(clock.first_at_or_after(Instant::from_ps(start))))
}

/// The word at `base`.
fn word(base: u32) -> Transfer {
    Transfer::new(base, Width::W32).expect("an aligned word")
}

/// The count that a quick read at `base` answers at `core`'s cycle `n`; `None` where it leaves the access.
fn quick(bus: &mut Bus<Plain>, base: u32, core: &CoreClock, n: u64) -> Option<u32> {
    let answer = bus.read_quick(word(base), || AccessInstant::new(core, CycleAt::new(n)));
    answer.ok().map(|read| read.expect("a count answers").0)
}

/// The count that a read at `base` answers at `core`'s cycle `n`, by any path.
fn read(bus: &mut Bus<Plain>, base: u32, core: &CoreClock, n: u64) -> u32 {
    let at = || AccessInstant::new(core, CycleAt::new(n));
    bus.read(word(base), at).expect("a count answers").0
}

/// The stretches that the two counts have constants of.
fn stretches(bus: &Bus<Plain>) -> [Option<CoreClock>; 2] {
    [0, 1].map(|k: usize| bus.state()[k].edges.stretch())
}

/// At the first access of a stretch a quick read leaves the listed count's target with nothing done, and the general
/// read answers and makes the constants, from which the next quick read answers. The count that isn't listed answers at
/// once, by the instant.
#[test]
fn a_quick_read_answers_from_the_constants_the_general_one_made() {
    let mut bus = bus(160_000_000);
    let core = stretch(160_000_000, 0);
    let before = bus.clone();
    assert_eq!(quick(&mut bus, LISTED, &core, 4), None);
    assert_eq!((stretches(&bus), &bus), ([None, None], &before));
    assert_eq!(quick(&mut bus, OTHER, &core, 4), Some(4));
    assert_eq!(read(&mut bus, LISTED, &core, 4), 4);
    assert_eq!(stretches(&bus), [Some(core), None]);
    assert_eq!(quick(&mut bus, LISTED, &core, 5), Some(5));
}

/// After each change of the core's clock a quick read leaves the access; after the general one it answers where the
/// new clock is one to one with the count's, 160 MHz: 160 MHz, 48 MHz from 62 500 ps, whose cycle 3 is 125 000 ps, and
/// 160 MHz from there, its edge 20.
#[test]
fn a_quick_read_answers_where_the_listed_count_is_one_to_one_with_the_core() {
    let mut bus = bus(160_000_000);
    for (hz, start, n, count, again) in [
        (160_000_000, 0, 4, 4, Some(4)),
        (48_000_000, 62_500, 3, 20, None),
        (160_000_000, 125_000, 2, 22, Some(22)),
    ] {
        let core = stretch(hz, start);
        let answers = [
            quick(&mut bus, LISTED, &core, n),
            Some(read(&mut bus, LISTED, &core, n)),
            quick(&mut bus, LISTED, &core, n),
            quick(&mut bus, OTHER, &core, n),
        ];
        assert_eq!(
            answers,
            [None, Some(count), again, Some(count)],
            "from {start}"
        );
        assert_eq!(stretches(&bus), [Some(core), None], "from {start}");
    }
}

/// A quick write as a quick read: it leaves the access with nothing written, and the general write makes the constants.
#[test]
fn a_quick_write_answers_where_the_listed_count_is_one_to_one_with_the_core() {
    let mut bus = bus(160_000_000);
    let core = &stretch(160_000_000, 0);
    let at = |n| move || AccessInstant::new(core, CycleAt::new(n));
    let written = |bus: &Bus<Plain>| [0, 1].map(|k: usize| bus.state()[k].written);
    assert_eq!(
        bus.write_quick(word(LISTED), 1, at(4)),
        Err(General::default())
    );
    assert_eq!((written(&bus), stretches(&bus)), ([None; 2], [None; 2]));
    assert_eq!(bus.write_quick(word(OTHER), 1, at(5)), Ok(Ok(None)));
    assert_eq!(bus.write(word(LISTED), 1, at(6)), Ok(None));
    assert_eq!(written(&bus), [Some(6), Some(5)]);
    assert_eq!(stretches(&bus), [Some(*core), None]);
    assert_eq!(bus.write_quick(word(LISTED), 1, at(7)), Ok(Ok(None)));
    assert_eq!(written(&bus), [Some(7), Some(5)]);
}

/// A listed count on another clock than the core's never answers the quick path: 48 MHz's 3 edges at 160 MHz's edge 10.
#[test]
fn a_listed_count_on_another_clock_leaves_every_quick_access() {
    let mut bus = bus(48_000_000);
    let core = stretch(160_000_000, 0);
    for _ in 0..2 {
        assert_eq!(quick(&mut bus, LISTED, &core, 10), None);
        assert_eq!(read(&mut bus, LISTED, &core, 10), 3);
    }
    assert_eq!(stretches(&bus), [Some(core), None]);
}
