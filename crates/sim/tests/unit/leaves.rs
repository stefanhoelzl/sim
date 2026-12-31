//! The leaf of a watched target with connections (specs/architecture/agenda.md, "The check on the callback path"): it
//! delivers where its callback set an output, and answers as the general path does, which the same access takes on the
//! same chip where a slot lies before the run's end. Every expected value is worked out by hand.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, MemoryView, Model, ModelId,
    Producer, Shape, Target, Transfer, View, Width,
};
use sim::signal::{Change, Digital, Input, Level, Outputs};
use sim::time::Instant;

use crate::signals::flip;

/// The switch, the lamp, and the clock, whose model's slot decides the path.
const SWITCH: u32 = 0x100;
const LAMP: u32 = 0x200;
const CLOCK: u32 = 0x300;

/// What an access of the switch does, the bits of the value written or of the offset read: it turns the line to the lamp
/// over, turns the line to the core over, turns the lamp's over and back, stores into the switch's own word at `OWN`, and
/// refuses.
const LINE: u32 = 0x04;
const CORE: u32 = 0x08;
const TWICE: u32 = 0x10;
const STORE: u32 = 0x20;
const REFUSE: u32 = 0x40;
const OWN: u32 = 0x80;

/// The chip's state: the switch's two outputs, the lamp's input and the core's, the lamp's reactions with the clock's
/// wake-ups each saw, and the clock's wake-ups.
#[derive(Clone, Debug, PartialEq)]
struct Board {
    lines: Outputs<Digital, 2>,
    lamp: Input<Digital>,
    pin: Input<Digital>,
    seen: Vec<(Change<Digital>, u32)>,
    ticks: u32,
}

/// The switch's window: callbacks both ways below `OWN`, then a word of bytes.
struct Switch;

impl MemoryView for Switch {
    const SIZE: u32 = 0x84;
    const BACKED: u32 = 0x84;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: OWN,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

/// A word of plain bytes whose write sets the slot of its model, where it has one, by a callback.
struct Word<const ARMS: bool>;

impl<const ARMS: bool> MemoryView for Word<ARMS> {
    const SIZE: u32 = 8;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 4,
        end: 8,
        read: false,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        _: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(Instant::from_ps(value.into())));
        Ok(())
    }
}

/// The access of the switch that does what the bits `does` say.
fn act(board: &mut Board, view: &mut View<'_>, does: u32) -> Result<(), BusFault> {
    let turned = Level::from(board.lines.values()[TO_LAMP] == Digital::LOW);
    if does & (LINE | TWICE) != 0 {
        board.lines.set(TO_LAMP, turned.into());
    }
    if does & TWICE != 0 {
        board.lines.set(TO_LAMP, (!turned).into());
    }
    if does & CORE != 0 {
        flip(&mut board.lines, TO_CORE);
    }
    if does & STORE != 0 {
        view.store(OWN, Width::W32, does)?;
    }
    if does & REFUSE != 0 {
        return Err(BusFault::new());
    }
    Ok(())
}

/// The lines of the outputs.
const TO_LAMP: usize = 0;
const TO_CORE: usize = 1;

/// The switch's outputs: its line into the lamp, and the one into the core.
struct FromSwitch;

impl Producer<Board> for FromSwitch {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SWITCH));
    const OUTPUTS: fn(&mut Board) -> &mut Self::Outputs = |b| &mut b.lines;
}

/// The switch's line into the lamp, whose reaction stores the clock's wake-ups, 0x100 more, into its word.
struct ToLamp;

impl Consumer<Board> for ToLamp {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(LAMP));
    const INPUT: fn(&mut Board) -> &mut Input<Digital> = |b| &mut b.lamp;
    const REACTION: fn(&mut Board, &mut View<'_>, Change<Digital>) = |b, view, change| {
        b.seen.push((change, b.ticks));
        view.store(0, Width::W32, 0x100 + b.ticks)
            .expect("its word");
    };
}

/// The switch's other line into the core.
struct ToCore;

impl Consumer<Board> for ToCore {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Board) -> &mut Input<Digital> = |b| &mut b.pin;
}

impl Chip for Board {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: SWITCH,
            shape: Shape::of::<Switch>(),
            read: |b, view, access| {
                if access.offset() >= OWN {
                    return sim::memory::read(&mut Switch, view, access);
                }
                act(b, view, access.offset()).map(|()| 7)
            },
            write: |b, view, access, value| {
                if access.offset() >= OWN {
                    return sim::memory::write(&mut Switch, view, access, value);
                }
                act(b, view, value)
            },
        },
        Target {
            base: LAMP,
            shape: Shape::of::<Word<false>>(),
            read: |_, view, access| sim::memory::read(&mut Word::<false>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Word::<false>, view, access, value)
            },
        },
        Target {
            base: CLOCK,
            shape: Shape::of::<Word<true>>(),
            read: |_, view, access| sim::memory::read(&mut Word::<true>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Word::<true>, view, access, value)
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<FromSwitch, TO_LAMP, ToLamp>(),
        Connection::of::<FromSwitch, TO_CORE, ToCore>(),
    ];
    const MODELS: &'static [Model<Self>] = &[Model::at(&[CLOCK], |b, view, _| {
        b.ticks += 1;
        view.store(0, Width::W32, b.ticks).expect("its word");
    })];
}

const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word")
}

/// What an access answered and left: its value, 0 for a write; whether its change is recorded, and whether it ended the
/// run; the bus's end flag; and the bus.
#[derive(Debug)]
struct Seen {
    answer: Result<(u32, (Option<bool>, bool)), BusFault>,
    ended: bool,
    bus: Bus<Board>,
}

/// The access `does` of the switch at 1 000 ps, by a read or a write, in a run up to `end`, the clock's slot at `slot`.
fn access(does: u32, reads: bool, (end, slot): (u64, u32)) -> Seen {
    let mut bus = Bus::<Board>::new(Board {
        lines: Outputs::new([Digital::LOW; 2]),
        lamp: Input::new(Digital::LOW),
        pin: Input::new(Digital::LOW),
        seen: Vec::new(),
        ticks: 0,
    });
    bus.write(word(CLOCK + 4), slot, || ps(0))
        .expect("the clock takes its slot");
    bus.end_run_at(ps(end));
    let at = || ps(1_000);
    let answer = if reads {
        bus.read(word(SWITCH + does), at)
    } else {
        bus.write(word(SWITCH), does, at).map(|change| (0, change))
    };
    Seen {
        answer: answer.map(|(value, change)| {
            (
                value,
                (
                    change.map(sim::memory::Change::recorded),
                    change.is_some_and(sim::memory::Change::ends_run),
                ),
            )
        }),
        ended: bus.take_end(),
        bus,
    }
}

/// No slot before the run's end: the watched leaf. The clock's slot before it, after the access: the general path.
const LEAF: (u64, u32) = (2_000, 3_000);
const GENERAL: (u64, u32) = (4_000, 3_000);

/// What an access `does` answers, a read where `reads`: its value with `change`, or the refusal.
fn answered<T>(does: u32, reads: bool, change: T) -> Result<(u32, T), BusFault> {
    if does & REFUSE != 0 {
        return Err(BusFault::new());
    }
    Ok((if reads { 7 } else { 0 }, change))
}

/// The access `does`, a read where `reads`, on both paths: they leave equal buses and records, and the slot before the
/// run's end ends the run on the general path, by a recorded change. What the leaf answered.
fn on_both_paths(does: u32, reads: bool) -> Seen {
    let (leaf, general) = (access(does, reads, LEAF), access(does, reads, GENERAL));
    let name = format!("{does:#x}, reads {reads}");
    assert_eq!(leaf.bus, general.bus, "{name}");
    assert_eq!(leaf.bus.changed(), general.bus.changed(), "{name}");
    let ended = answered(does, reads, (Some(true), true));
    assert_eq!((general.answer, general.ended), (ended, true), "{name}");
    leaf
}

/// Each access of the switch, by a read and a write, on both paths: whether its change is recorded, whether it ends the
/// run where no slot does, the record, and the changes that the lamp took.
#[test]
fn a_wired_leaf_answers_as_the_general_path_does() {
    let (lamp, own) = (0x200..0x204_u64, 0x180..0x184_u64);
    let cases = [
        // No output set.
        (0, None, false, 0..0, 0),
        (STORE, Some(true), false, own.clone(), 0),
        (REFUSE, None, false, 0..0, 0),
        (STORE | REFUSE, None, false, own.clone(), 0),
        // An output set, to another level or back to its own.
        (LINE, Some(true), false, lamp.clone(), 1),
        (TWICE, None, false, 0..0, 0),
        (LINE | STORE, Some(true), false, 0x180..0x204, 1),
        (LINE | REFUSE, None, false, lamp.clone(), 1),
        (LINE | STORE | REFUSE, None, false, 0x180..0x204, 1),
        // The core's.
        (CORE, Some(true), true, 0..0, 0),
        (CORE | REFUSE, None, true, 0..0, 0),
        (CORE | LINE, Some(true), true, lamp, 1),
    ];
    for (does, recorded, ends, record, changes) in cases {
        for reads in [true, false] {
            let name = format!("{does:#x}, reads {reads}");
            let leaf = on_both_paths(does, reads);
            let expected = answered(does, reads, (recorded, ends));
            assert_eq!((leaf.answer, leaf.ended), (expected, ends), "{name}");
            assert_eq!(leaf.bus.changed(), &record, "{name}");
            let state = leaf.bus.state();
            assert_eq!(state.seen.len(), changes, "{name}");
            assert_eq!(
                state.pin.value(),
                Level::from(does & CORE != 0).into(),
                "{name}: the core's input"
            );
        }
    }
}

/// An access of a slot's instant wakes its model first, whose store is in the record beside the reaction's, refused or
/// not, and the reaction sees the wake-up.
#[test]
fn an_access_of_a_wired_leaf_at_a_slot_s_instant_wakes_its_model_first() {
    for (does, record) in [
        (0, 0x300..0x304),
        (LINE, 0x200..0x304),
        (LINE | REFUSE, 0x200..0x304),
    ] {
        for reads in [true, false] {
            let seen = access(does, reads, (4_000, 1_000));
            let name = format!("{does:#x}, reads {reads}");
            let expected = answered(does, reads, (Some(true), true));
            assert_eq!((seen.answer, seen.ended), (expected, true), "{name}");
            assert_eq!(seen.bus.changed(), &record, "{name}");
            assert_eq!((seen.bus.state().ticks, seen.bus.head()), (1, None));
            assert!(seen.bus.state().seen.iter().all(|&(change, ticks)| {
                (change.at, change.after, ticks) == (ps(1_000), Digital::HIGH, 1)
            }));
        }
    }
}

/// The switch's plain word reads and writes on the leaf as bytes do: a store is its transfer's change.
#[test]
fn a_wired_leaf_s_bytes_change_by_the_transfer() {
    let mut bus = access(0, true, LEAF).bus;
    let change = bus
        .write(word(SWITCH + OWN), 9, || ps(1_500))
        .expect("bytes");
    assert_eq!(change.map(sim::memory::Change::recorded), Some(false));
    assert_eq!(bus.read(word(SWITCH + OWN), || ps(1_500)), Ok((9, None)));
}
