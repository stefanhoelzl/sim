//! The delivery's own tests, which reach the bus's region and the wiring's helpers: every answer of a target with
//! connections, an access and a drive over a region shorter than the layout (`region-is-the-layout`), and the helpers
//! the compiler runs on a chip's list.

use super::{
    Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, MemoryView, NO_CONNECTION,
    Producer, Shape, Target, TargetId, Transfer, View, Width, Wiring, extended, index_of, placed,
    rank_of,
};
use crate::signal::{Change, Digital, Input, Level, Outputs};
use crate::time::Instant;

/// The lever's base and the lamp's.
const LEVER: u32 = 0x100;
const LAMP: u32 = 0x200;

/// A producer of 16 bytes: its word at 0 sets its line on a write, high for a value other than 0, and turns it over on
/// a read; its word at 4 stores a write's value into its own word at 8, sets the line by the value's bit 0, and refuses
/// where its bit 1 is set, and a read turns the line over and refuses; from 8, plain bytes.
#[derive(Clone, Debug, PartialEq)]
struct Lever {
    line: Outputs<Digital, 1>,
}

impl MemoryView for Lever {
    const SIZE: u32 = 0x10;
    const BACKED: u32 = 0x10;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 8,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        self.line.set(
            0,
            (!self.line.values()[0].level_from(access.instant())).into(),
        );
        if access.offset() == 4 {
            return Err(BusFault::new());
        }
        Ok(0)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        if access.offset() == 0 {
            self.line.set(0, Level::from(value != 0).into());
            return Ok(());
        }
        view.store(8, Width::W32, value)
            .expect("the word lies in the view");
        self.line.set(0, Level::from(value & 1 != 0).into());
        if value & 2 != 0 {
            return Err(BusFault::new());
        }
        Ok(())
    }
}

/// A consumer of a word of plain bytes, which holds the count of its reactions, and a word whose callbacks refuse.
#[derive(Clone, Debug, PartialEq)]
struct Lamp {
    line: Input<Digital>,
    count: u32,
}

impl MemoryView for Lamp {
    const SIZE: u32 = 8;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 4,
        end: 8,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The rig's state: the lever, the lamp, and a tap of the lever's line with no target.
#[derive(Clone, Debug, PartialEq)]
struct Rig {
    lever: Lever,
    lamp: Lamp,
    tap: Input<Digital>,
}

/// The lever's outputs: its line.
struct FromLever;

impl Producer<RigChip> for FromLever {
    type Outputs = Outputs<Digital, 1>;
    const BASE: Option<u32> = Some(LEVER);
    const OUTPUTS: fn(&mut Rig) -> &mut Self::Outputs = |r| &mut r.lever.line;
}

/// The lever's line into the lamp, whose reaction counts in its word.
struct ToLamp;

impl Connect<RigChip> for ToLamp {
    type Value = Digital;
    type From = FromLever;
    const LINE: usize = 0;
    const TO: Option<u32> = Some(LAMP);
    const INPUT: fn(&mut Rig) -> &mut Input<Digital> = |r| &mut r.lamp.line;
    const REACTION: fn(&mut Rig, &mut View<'_>, Change<Digital>) = |r, view, _| {
        r.lamp.count += 1;
        let _ = view.store(0, Width::W32, r.lamp.count);
    };
}

/// The lever's line into the tap, a consumer with no target.
struct ToTap;

impl Connect<RigChip> for ToTap {
    type Value = Digital;
    type From = FromLever;
    const LINE: usize = 0;
    const INPUT: fn(&mut Rig) -> &mut Input<Digital> = |r| &mut r.tap;
}

/// The rig: the lever at [`LEVER`], the lamp at [`LAMP`].
struct RigChip;

impl Chip for RigChip {
    type State = Rig;
    const TARGETS: &'static [Target<Rig>] = &[
        Target {
            base: LEVER,
            shape: Shape::of::<Lever>(),
            read: |r: &mut Rig, view, access| super::read(&mut r.lever, view, access),
            write: |r: &mut Rig, view, access, value| {
                super::write(&mut r.lever, view, access, value)
            },
        },
        Target {
            base: LAMP,
            shape: Shape::of::<Lamp>(),
            read: |r: &mut Rig, view, access| super::read(&mut r.lamp, view, access),
            write: |r: &mut Rig, view, access, value| {
                super::write(&mut r.lamp, view, access, value)
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<ToLamp>(), Connection::of::<ToTap>()];
}

/// The rig's bus at reset.
fn rig() -> Bus<RigChip> {
    Bus::new(Rig {
        lever: Lever {
            line: Outputs::new([Digital::LOW]),
        },
        lamp: Lamp {
            line: Input::new(Digital::LOW),
            count: 0,
        },
        tap: Input::new(Digital::LOW),
    })
}

/// The word transfer at `addr`.
fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word transfer")
}

/// The instant of `ps` picoseconds.
fn ps(ps: u64) -> impl Fn() -> Instant {
    move || Instant::from_ps(ps)
}

/// The lever's change, by its target and whether it is recorded.
fn lever(change: Option<super::Change>) -> Option<(TargetId, bool)> {
    change.map(|change| (change.target(), change.recorded()))
}

/// Each answer of a write to a target with connections: a delivery whose reaction stored, recorded; the same level
/// again, none; a plain store of its own bytes, the transfer's; a store of its own bytes elsewhere with no delivery,
/// recorded; a callback that refuses after it delivered, a fault whose record holds the reaction's stores.
#[test]
fn a_target_with_connections_answers_each_write() {
    let mut bus = rig();
    let id = TargetId::holding::<RigChip>(LEVER).expect("the lever's id");
    let (recorded, plain) = (Some((id, true)), Some((id, false)));
    assert_eq!(bus.write(word(LEVER), 1, ps(10)).map(lever), Ok(recorded));
    assert_eq!(
        (bus.changed(), bus.now()),
        (&(0x200..0x204), Instant::from_ps(10))
    );
    assert_eq!(bus.write(word(LEVER), 1, ps(20)).map(lever), Ok(None));
    assert_eq!(bus.write(word(LEVER + 8), 5, ps(30)).map(lever), Ok(plain));
    assert_eq!(
        bus.write(word(LEVER + 4), 1, ps(40)).map(lever),
        Ok(recorded)
    );
    assert_eq!(
        (bus.changed(), bus.now()),
        (&(0x108..0x10C), Instant::from_ps(10))
    );
    assert_eq!(bus.write(word(LEVER + 4), 2, ps(50)), Err(BusFault::new()));
    assert_eq!(bus.changed(), &(0x108..0x204));
    assert_eq!(
        (bus.state().lamp.count, bus.fetch(LAMP, Width::W32)),
        (2, Ok(2))
    );
}

/// Each answer of a read: a delivery whose reaction stored, recorded; a callback that refuses after it delivered, a
/// fault; a plain load, no change; a read and a write past its window, a fault; and the lamp's refusals.
#[test]
fn a_target_with_connections_answers_each_read() {
    let mut bus = rig();
    let id = TargetId::holding::<RigChip>(LEVER).expect("the lever's id");
    let read = bus.read(word(LEVER), ps(60));
    assert_eq!(
        read.map(|(value, change)| (value, lever(change))),
        Ok((0, Some((id, true))))
    );
    assert_eq!(bus.read(word(LEVER + 4), ps(70)), Err(BusFault::new()));
    assert_eq!(bus.read(word(LEVER + 8), ps(80)), Ok((0, None)));
    assert_eq!(bus.read(word(LEVER + 0x10), ps(90)), Err(BusFault::new()));
    assert_eq!(bus.read(word(LAMP + 4), ps(90)), Err(BusFault::new()));
    assert_eq!(bus.write(word(LAMP + 4), 1, ps(90)), Err(BusFault::new()));
    assert_eq!(
        bus.write(word(LEVER + 0x10), 1, ps(90)),
        Err(BusFault::new())
    );
    let state = bus.state();
    assert_eq!(
        (state.lamp.count, state.tap.last().at),
        (2, Instant::from_ps(70))
    );
    assert_eq!(bus.fetch(LAMP, Width::W32), Ok(2));
}

/// Where the region ends before the layout (`region-is-the-layout`), a bug of sim, an access to a target with
/// connections faults before its callback, and a drive delivers nothing: no input changes.
#[test]
fn over_a_region_shorter_than_the_layout_nothing_is_delivered() {
    let mut bus = rig();
    bus.region = Box::new([0; 3]);
    assert_eq!(bus.write(word(LEVER), 1, ps(10)), Err(BusFault::new()));
    assert_eq!(bus.read(word(LEVER), ps(10)), Err(BusFault::new()));
    bus.drive(|r| r.lever.line.set(0, Digital::HIGH));
    let state = bus.state();
    assert_eq!(
        (state.lamp.line.value(), state.tap.value(), state.lamp.count),
        (Digital::LOW, Digital::LOW, 0)
    );
}

/// The helpers the compiler runs on a chip's list: a target by its base, a range of connections extended, a
/// producer's rank, and whether a consumer is placed; a connection made and copied at run time.
#[test]
fn the_wiring_s_helpers_find_rank_and_extend() {
    let targets = RigChip::TARGETS;
    assert_eq!(
        [LEVER, LAMP, 0x300].map(|base| index_of(targets, base)),
        [Some(0), Some(1), None]
    );
    assert_eq!((extended((0, 0), 3), extended((1, 3), 3)), ((3, 4), (1, 4)));
    assert_eq!(
        [None, Some(LAMP), Some(0x300)].map(|from| rank_of(targets, from)),
        [0, 2, usize::MAX]
    );
    assert_eq!(
        [None, Some(LAMP), Some(0x300)].map(|to| placed(targets, to)),
        [true, true, false]
    );
    let (lamp, tap) = (
        Connection::<RigChip>::of::<ToLamp>(),
        Connection::<RigChip>::of::<ToTap>(),
    );
    assert_eq!(
        (lamp.consumer, tap.consumer),
        ((1, (0x10, 4)), (u16::MAX, (0, 0)))
    );
    #[expect(
        clippy::clone_on_copy,
        reason = "the hand-written Clone, which a copy doesn't call"
    )]
    let copy = lamp.clone();
    assert_eq!(
        format!("{copy:?}"),
        "Connection { from: Some(256), to: Some(512), .. }"
    );
}

/// The marks of a target whose connections go from lines of two words, the higher word first in the list: the words in
/// their order, each with its lines and the place of its first head; the heads by line; and each line's connections
/// chained in the list's order. A target after it with no connection has no word.
#[test]
fn the_wiring_s_marks_hold_each_line_s_connections() {
    let lamp = Connection::<RigChip>::of::<ToLamp>();
    let list = [130, 3, 130, 1, 3].map(|line| Connection { line, ..lamp });
    let mut wiring = Wiring::EMPTY;
    wiring.from[0] = (0, 5);
    let (wiring, places) = wiring.with_marks(&list, 0, (0, 0));
    let (wiring, after) = wiring.with_marks(&list, 1, places);
    assert_eq!((places, after), ((2, 3), (2, 3)));
    assert_eq!(wiring.marked[..2], [(0, 2), (2, 2)]);
    assert_eq!(
        [0, 1].map(|k: usize| {
            let entry = wiring.words[k];
            (entry.word, entry.lines, entry.heads)
        }),
        [(0, 0b1010, 0), (2, 0b100, 2)]
    );
    assert_eq!(wiring.heads[..3], [3, 1, 0]);
    assert_eq!(
        wiring.next[..5],
        [2, 4, NO_CONNECTION, NO_CONNECTION, NO_CONNECTION]
    );
}

/// On a chip with connections, each access starts the record empty: after a recorded change, an access that faults
/// before any delivery, past the lever's window, leaves it empty, so that the core finds no stores there.
#[test]
fn an_access_that_faults_before_a_delivery_records_nothing() {
    let mut bus = rig();
    bus.write(word(LEVER), 1, ps(10))
        .expect("the lever takes the write");
    assert_eq!(bus.changed(), &(0x200..0x204));
    assert_eq!(bus.read(word(LEVER + 0x10), ps(20)), Err(BusFault::new()));
    assert_eq!(bus.changed(), &(0..0));
}

/// The rig's chip whose lever backs no bytes: its leaf needs none of the region before its callback.
struct BareChip;

/// The bare lever's line into the lamp, and into the tap, which makes its accesses end runs.
struct BareLine<const TAP: bool>;

impl<const TAP: bool> Connect<BareChip> for BareLine<TAP> {
    type Value = Level;
    const FROM: Option<u32> = Some(LEVER);
    const TO: Option<u32> = if TAP { None } else { Some(LAMP) };
    const OUTPUT: fn(&Rig) -> &Output<Level> = |r| &r.lever.line;
    const INPUT: fn(&mut Rig) -> &mut Input<Level> = if TAP {
        |r| &mut r.tap
    } else {
        |r| &mut r.lamp.line
    };
}

/// The bare lever's window: a word of callbacks, no bytes.
struct Bare;

impl MemoryView for Bare {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

impl Chip for BareChip {
    type State = Rig;
    const TARGETS: &'static [Target<Rig>] = &[
        Target {
            base: LEVER,
            shape: Shape::of::<Bare>(),
            read: |_, view, access| super::read(&mut Bare, view, access),
            write: |r: &mut Rig, view, access, value| {
                r.lever.line.set(Level::from(value != 0));
                super::write(&mut Bare, view, access, value)
            },
        },
        RigChip::TARGETS[1],
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<BareLine<false>>(),
        Connection::of::<BareLine<true>>(),
    ];
}

/// The same for a producer that backs no bytes, whose callback, which sets its line and refuses, runs before the region is
/// asked for: no input changes, where over the whole region both do.
#[test]
fn a_producer_of_no_bytes_delivers_nothing_over_a_shorter_region() {
    let mut bus = Bus::<BareChip>::new(rig().state().clone());
    let inputs = |bus: &Bus<BareChip>| (bus.state().lamp.line.value(), bus.state().tap.value());
    assert_eq!(bus.write(word(LEVER), 1, ps(10)), Err(BusFault::new()));
    assert_eq!(inputs(&bus), (Level::High, Level::High));
    assert_eq!(bus.read(word(LEVER), ps(15)), Err(BusFault::new()));
    bus.region = Box::new([0; 3]);
    assert_eq!(bus.write(word(LEVER), 0, ps(20)), Err(BusFault::new()));
    assert_eq!(inputs(&bus), (Level::High, Level::High));
}
