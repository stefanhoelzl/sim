//! The agenda's own tests, which reach the bus's region and run one instance of each leaf
//! (specs/architecture/agenda.md, "The check on the callback path"): every answer of a watched target, a model's and a
//! producer's, with no slot before the run's end and with one, a wake-up before the callback, an access past the
//! window, and an access over a region shorter than the layout (`region-is-the-layout`); the models' `Clone` and
//! `Debug`.

use core::cell::Cell;

use super::{
    Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, MemoryView, Model, Shape,
    Target, Transfer, View, Width,
};
use crate::signal::{Change, Input, Level, Output};
use crate::time::Instant;

std::thread_local! {
    /// The instant of the tests' accesses.
    static NOW: Cell<u64> = const { Cell::new(0) };
}

/// The instant of the tests' accesses: one function, so that every test reaches one instance of each leaf.
fn at() -> Instant {
    Instant::from_ps(NOW.with(Cell::get))
}

/// The model's, the producer's, and the consumer's bases.
const MODEL: u32 = 0x100;
const PRODUCER: u32 = 0x200;
const CONSUMER: u32 = 0x300;

/// A window of 16 bytes, one callback range over the first 12 both ways: a write of the word at 0 arms the model that
/// many picoseconds later, or nothing for 0, and sets the line by its bit 31; of the word at 4 stores its value there;
/// of the word at 8 stores it at 12, outside the transfer; a read of the word at 0 answers the model's slot, at 4 its
/// bytes, at 8 refuses; every access of the word at 12 runs no callback; a callback whose value has bit 30 set refuses.
struct Regs;

impl MemoryView for Regs {
    const SIZE: u32 = 0x10;
    const BACKED: u32 = 0x10;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0xC,
        read: true,
        write: true,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        match access.offset() {
            0 => Ok(view
                .wake()
                .map_or(0, |at| u32::try_from(at.as_ps()).unwrap_or(u32::MAX))),
            4 => view.load(access.offset(), access.width()),
            _ => Err(BusFault::new()),
        }
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        if value & 1 << 30 != 0 {
            return Err(BusFault::new());
        }
        match access.offset() {
            0 => {
                let later = access.instant().as_ps() + u64::from(value & 0xFFFF);
                view.wake_at((value & 0xFFFF != 0).then_some(Instant::from_ps(later)));
                Ok(())
            }
            4 => view.store(4, Width::W32, value),
            _ => view.store(12, Width::W32, value),
        }
    }
}

/// The state: the producer's line into the consumer and into the core, the consumer's wake-ups.
#[derive(Clone, Debug, PartialEq)]
struct State {
    line: Output<Level>,
    seen: Input<Level>,
    core: Input<Level>,
    woken: u32,
}

/// A target of the regs at `base`, whose write sets the line by bit 31.
const fn regs(base: u32) -> Target<State> {
    Target {
        base,
        shape: Shape::of::<Regs>(),
        read: |_, view, access| super::read(&mut Regs, view, access),
        write: |s, view, access, value| {
            s.line.set(Level::from(value >> 31 != 0));
            super::write(&mut Regs, view, access, value)
        },
    }
}

/// The producer's line into the consumer, whose reaction stores the line's level into its word at 4 and arms its
/// model at the change's instant where the level is high.
struct Line;

impl Connect<Watch> for Line {
    type Value = Level;
    const FROM: Option<u32> = Some(PRODUCER);
    const TO: Option<u32> = Some(CONSUMER);
    const OUTPUT: fn(&State) -> &Output<Level> = |s| &s.line;
    const INPUT: fn(&mut State) -> &mut Input<Level> = |s| &mut s.seen;
    const REACTION: fn(&mut State, &mut View<'_>, Change<Level>) = |_, view, change| {
        let high = change.after == Level::High;
        let _ = view.store(4, Width::W32, u32::from(high));
        if high {
            view.wake_at(Some(change.at));
        }
    };
}

/// The producer's line into the core.
struct CoreLine;

impl Connect<Watch> for CoreLine {
    type Value = Level;
    const FROM: Option<u32> = Some(PRODUCER);
    const OUTPUT: fn(&State) -> &Output<Level> = |s| &s.line;
    const INPUT: fn(&mut State) -> &mut Input<Level> = |s| &mut s.core;
}

/// The chip: a model's target, a producer's, and a consumer's with a model, and a model of no target.
struct Watch;

impl Chip for Watch {
    type State = State;
    const TARGETS: &'static [Target<State>] = &[regs(MODEL), regs(PRODUCER), regs(CONSUMER)];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<Line>(), Connection::of::<CoreLine>()];
    const MODELS: &'static [Model<State>] = &[
        Model {
            target: Some(MODEL),
            wake: |_, view, _| {
                let _ = view.store(8, Width::W32, 0xA);
            },
        },
        Model {
            target: Some(CONSUMER),
            wake: |s, _, _| s.woken += 1,
        },
        Model {
            target: None,
            wake: |_, _, _| {},
        },
    ];
}

/// The producer's line into the consumer on a chip with no model and no connection to the core, whose accesses end
/// no run: its reaction stores the line's level into the consumer's word at 4.
struct Quiet;

impl Connect<Unwatched> for Quiet {
    type Value = Level;
    const FROM: Option<u32> = Some(PRODUCER);
    const TO: Option<u32> = Some(CONSUMER);
    const OUTPUT: fn(&State) -> &Output<Level> = |s| &s.line;
    const INPUT: fn(&mut State) -> &mut Input<Level> = |s| &mut s.seen;
    const REACTION: fn(&mut State, &mut View<'_>, Change<Level>) = |_, view, change| {
        let _ = view.store(4, Width::W32, u32::from(change.after == Level::High));
    };
}

/// The chip of the producer and the consumer alone, with no model.
struct Unwatched;

impl Chip for Unwatched {
    type State = State;
    const TARGETS: &'static [Target<State>] = &[regs(PRODUCER), regs(CONSUMER)];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Quiet>()];
}

/// The state at reset.
fn reset() -> State {
    State {
        line: Output::new(Level::Low),
        seen: Input::new(Level::Low),
        core: Input::new(Level::Low),
        woken: 0,
    }
}

/// The bus of the chip, the end of the run set where `end`, so that no slot lies before it.
fn watch(end: Option<u64>) -> Bus<Watch> {
    let mut bus = Bus::<Watch>::new(reset());
    if let Some(end) = end {
        bus.end_run_at(Instant::from_ps(end));
    }
    bus
}

/// The word transfer at `addr`.
fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word transfer")
}

/// A read and a write of the word at `addr` at `t`: their answers, a change as its target, its record flag, and its end.
fn both<C: Chip<State = State>>(
    bus: &mut Bus<C>,
    addr: u32,
    t: u64,
    value: u32,
) -> [Result<Option<(bool, bool)>, BusFault>; 2] {
    NOW.with(|now| now.set(t));
    let of = |change: Option<super::Change>| change.map(|c| (c.recorded(), c.ends_run()));
    let write = bus.write(word(addr), value, at).map(of);
    let read = bus.read(word(addr), at).map(|(_, change)| of(change));
    [write, read]
}

/// Every answer of each watched target where no slot lies before the run's end: a plain answer, the transfer's bytes,
/// a record, a refusal, an access past the window.
#[test]
fn a_watched_access_with_no_slot_before_the_end_answers_each_way() {
    let mut bus = watch(Some(10));
    for base in [MODEL, PRODUCER, CONSUMER] {
        assert_eq!(
            both(&mut bus, base + 4, 100, 7),
            [Ok(Some((false, false))), Ok(None)],
            "{base:#x}"
        );
        assert_eq!(
            both(&mut bus, base + 8, 100, 7),
            [Ok(Some((true, false))), Err(BusFault::new())],
            "{base:#x}"
        );
        assert_eq!(
            both(&mut bus, base, 100, 1 << 30)[0],
            Err(BusFault::new()),
            "{base:#x}"
        );
        assert_eq!(
            both(&mut bus, base + 0x10, 100, 0),
            [Err(BusFault::new()), Err(BusFault::new())]
        );
    }
}

/// A write that arms the model before the run's end: its answer ends the run; the read answers the slot; the bus wakes
/// the model at 150.
#[test]
fn a_write_that_arms_the_model_before_the_end_ends_the_run() {
    let mut bus = watch(Some(1_000_000));
    assert_eq!(both(&mut bus, MODEL, 100, 50)[0], Ok(Some((true, true))));
    NOW.with(|now| now.set(120));
    assert_eq!(bus.read(word(MODEL), at).map(|(value, _)| value), Ok(150));
    assert!(bus.take_end());
    // Due at 150: the bus wakes the model, whose store at 8 is the record.
    bus.wake(Instant::from_ps(200));
    assert_eq!(bus.view(MODEL).map(|bytes| bytes[8]), Some(0xA));
    assert_eq!((bus.head(), bus.changed()), (None, &(0x108..0x10C)));
}

/// A view of the tests' slot answers it.
#[test]
fn a_view_with_a_test_slot_answers_it() {
    let (mut bytes, mut slot) = ([0; 4], Some(Instant::from_ps(7)));
    assert_eq!(
        View::with_wake(&mut bytes, &mut slot).wake(),
        Some(Instant::from_ps(7))
    );
}

/// Every answer where a slot lies before the run's end: a wake-up first where one is due, its store in the record; a
/// delivery to the consumer and to the core, which ends the run; a refusal; an access past the window.
#[test]
fn a_watched_access_with_a_slot_before_the_end_wakes_the_models_due_first() {
    let mut bus = watch(None);
    assert_eq!(both(&mut bus, MODEL, 100, 50)[0], Ok(Some((true, true))));
    // Due at 150: the write at 200 wakes the model first, whose store at 8 is its record; an answer that only ends the
    // run is a record of nothing.
    assert_eq!(
        both(&mut bus, MODEL + 4, 200, 3),
        [Ok(Some((true, true))), Ok(Some((true, true)))]
    );
    assert_eq!(bus.view(MODEL).map(|bytes| bytes[8]), Some(0xA));
    // The producer's line high: the consumer's reaction stores and arms its model at its instant, which wakes there.
    assert_eq!(
        both(&mut bus, PRODUCER + 4, 300, 1 << 31)[0],
        Ok(Some((true, true)))
    );
    assert_eq!(bus.state().core.value(), Level::High);
    NOW.with(|now| now.set(300));
    let _ = bus.read(word(CONSUMER + 4), at);
    assert_eq!(
        (bus.state().woken, bus.view(CONSUMER).map(|bytes| bytes[4])),
        (1, Some(1))
    );
    for base in [MODEL, PRODUCER] {
        refuses_and_ends(&mut bus, base);
    }
}

/// The accesses at 400 of the target at `base` where a slot lies before the run's end: a refusal, an access past the
/// window, and a read that only ends the run.
fn refuses_and_ends(bus: &mut Bus<Watch>, base: u32) {
    assert_eq!(
        both(bus, base, 400, 1 << 30)[0],
        Err(BusFault::new()),
        "{base:#x}"
    );
    assert_eq!(
        both(bus, base + 0x10, 400, 0),
        [Err(BusFault::new()), Err(BusFault::new())]
    );
    assert_eq!(
        both(bus, base + 4, 400, 9)[1],
        Ok(Some((true, true))),
        "{base:#x}"
    );
}

/// An access over a region shorter than the layout, a bug of sim (`region-is-the-layout`), faults at its leaf, with no
/// slot before the end and with one; the bus wakes no model.
#[test]
fn a_watched_access_over_a_region_shorter_than_the_layout_faults() {
    for end in [Some(10), None] {
        let mut bus = watch(end);
        let _ = both(&mut bus, MODEL, 100, 50);
        bus.region = Box::new([0; 3]);
        for base in [MODEL, PRODUCER] {
            assert_eq!(
                both(&mut bus, base + 4, 200, 1),
                [Err(BusFault::new()), Err(BusFault::new())]
            );
        }
        // Nor does a wake-up: the model due at 150 stays due.
        bus.wake(Instant::from_ps(300));
        assert_eq!(bus.head(), Some(Instant::from_ps(150)));
    }
}

/// A model clones and shows its target; the model of no target wakes into nothing; a target of the regs at a base.
#[test]
fn a_model_clones_and_shows_its_target() {
    (Watch::MODELS[2].wake)(&mut reset(), &mut View::of(&mut []), Instant::from_ps(0));
    assert_eq!(regs(MODEL).base, MODEL);
    let model = Watch::MODELS[0];
    #[expect(clippy::clone_on_copy, reason = "the test of the hand-written Clone")]
    let cloned = model.clone();
    assert_eq!(cloned.target, Some(MODEL));
    assert_eq!(format!("{model:?}"), "Model { target: Some(256), .. }");
}

/// A target with connections on a chip whose accesses end no run takes the leaf with a delivery: a write that sets the
/// line delivers, its answer a recorded change that ends no run; an access past the window and one over a region
/// shorter than the layout (`region-is-the-layout`) fault.
#[test]
fn a_wired_target_of_a_chip_that_ends_no_run_delivers_and_faults() {
    let mut bus = Bus::<Unwatched>::new(reset());
    assert_eq!(
        both(&mut bus, PRODUCER + 8, 100, 1),
        [Ok(Some((true, false))), Err(BusFault::new())]
    );
    assert_eq!(
        both(&mut bus, PRODUCER + 4, 100, 1 << 31)[0],
        Ok(Some((true, false)))
    );
    assert_eq!(bus.view(CONSUMER).map(|bytes| bytes[4]), Some(1));
    assert_eq!(
        both(&mut bus, PRODUCER + 0x10, 100, 0),
        [Err(BusFault::new()), Err(BusFault::new())]
    );
    bus.region = Box::new([0; 3]);
    assert_eq!(
        both(&mut bus, PRODUCER + 4, 200, 1),
        [Err(BusFault::new()), Err(BusFault::new())]
    );
}
