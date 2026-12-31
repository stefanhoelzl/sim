//! The one loop of wake-ups (specs/architecture/masters.md, "One loop of wake-ups"): at an instant every model due, in
//! the list's order, with a model that their delivery arms there, then every master due; and the stores of each
//! transfer and of each round of the models on their own (`Bus::wake_each`), their hull in the record of `Bus::wake`.
//! The expected values are worked out by hand.

use core::ops::Range;

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, Master, MemoryView, Model,
    ModelId, Producer, Shape, Step, Target, Transfer, View, WakeUntil, Width,
};
use sim::signal::{Change, Digital, Input, Outputs};
use sim::time::{Instant, SimDuration};
use sim_test_support::allocations;

use crate::signals::flip;

/// The two models' targets, the two masters', and the RAM.
const MODELS: [u32; 2] = [0x100, 0x200];
const MASTERS: [u32; 2] = [0x300, 0x400];
const RAM: u32 = 0x1000;

/// The chip's state: each wake-up, by its target and its instant; the slot its view held at its start; the first model's
/// line into the second; and the picoseconds after which the first model wakes again, if any.
#[derive(Clone, Debug, PartialEq)]
struct Board {
    log: Vec<(u32, u64)>,
    held: Vec<Option<Instant>>,
    line: Outputs<Digital, 1>,
    input: Input<Digital>,
    again: Option<u64>,
}

/// A register whose write arms its slot at the instant it holds, in ps, then a word of bytes.
struct Regs;

impl MemoryView for Regs {
    const SIZE: u32 = 8;
    const BACKED: u32 = 8;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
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

/// A window of 0x100 plain bytes.
struct Ram;

impl MemoryView for Ram {
    const SIZE: u32 = 0x100;
    const BACKED: u32 = 0x100;
    const RANGES: &'static [CallbackRange] = &[];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The wake-up of the model or master at `base`: logged, and its word stored.
fn woken(board: &mut Board, view: &mut View<'_>, (base, at): (u32, Instant)) {
    board.held.push(view.wake());
    board.log.push((base, at.as_ps()));
    view.store(4, Width::W32, 1).expect("its word");
}

/// The first model's output, its line.
struct First;

impl Producer<Board> for First {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(MODELS[0]));
    const OUTPUTS: fn(&mut Board) -> &mut Self::Outputs = |b| &mut b.line;
}

/// The first model's line into the second, whose reaction arms it at the change's instant.
struct Line;

impl Consumer<Board> for Line {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(MODELS[1]));
    const INPUT: fn(&mut Board) -> &mut Input<Digital> = |b| &mut b.input;
    const REACTION: fn(&mut Board, &mut View<'_>, Change<Digital>) =
        |_, view, change| view.wake_at(Some(change.at));
}

/// The target at `base`, of a model or a master.
const fn regs(base: u32) -> Target<Board> {
    Target {
        base,
        shape: Shape::of::<Regs>(),
        read: |_, view, access| sim::memory::read(&mut Regs, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Regs, view, access, value),
    }
}

/// Master `N`: a write of the RAM's word at 0x80 `N`, and one of the word 0x40 after it.
const fn master<const N: usize>() -> Master<Board> {
    Master {
        target: MASTERS[N],
        wake: |b, _, at| {
            b.log.push((MASTERS[N], at.as_ps()));
            Some(Step::Write(word(RAM + [0, 0x80][N]), 1))
        },
        answer: |b, _, at, _| {
            let first = b.log.last() == Some(&(MASTERS[N], at.as_ps()));
            b.log.push((RAM, at.as_ps()));
            first.then(|| Step::Write(word(RAM + [0x40, 0xC0][N]), 1))
        },
    }
}

impl Chip for Board {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        regs(MODELS[0]),
        regs(MODELS[1]),
        regs(MASTERS[0]),
        regs(MASTERS[1]),
        Target {
            base: RAM,
            shape: Shape::of::<Ram>(),
            read: |_, view, access| sim::memory::read(&mut Ram, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Ram, view, access, value),
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<First, 0, Line>()];
    const MODELS: &'static [Model<Self>] = &[
        Model::at(&[MODELS[0]], |b, view, at| {
            woken(b, view, (MODELS[0], at));
            flip(&mut b.line, 0);
            if let Some(again) = b.again {
                view.wake_at(Some(at + SimDuration::from_ps(again)));
            }
        }),
        Model::at(&[MODELS[1]], |b, view, at| woken(b, view, (MODELS[1], at))),
    ];
    const MASTERS: &'static [Master<Self>] = &[master::<0>(), master::<1>()];
}

const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word")
}

/// The board whose slots at `bases` are at `at` ps.
fn armed(bases: &[u32], at: u32) -> Bus<Board> {
    let mut bus = Bus::<Board>::new(Board {
        log: Vec::new(),
        held: Vec::new(),
        line: Outputs::new([Digital::LOW]),
        input: Input::new(Digital::LOW),
        again: None,
    });
    for &base in bases {
        bus.write(word(base), at, || ps(0)).expect("its slot");
    }
    bus
}

/// The board whose slots are all at 500 ps, armed from the last to the first.
fn full() -> Bus<Board> {
    armed(&[MASTERS[1], MASTERS[0], MODELS[1], MODELS[0]], 500)
}

/// What wakes at 500 ps of [`full`]: the models, the second again by the first's line, and the masters, each to its end.
const ORDER: [(u32, u64); 9] = [
    (MODELS[0], 500),
    (MODELS[1], 500),
    (MODELS[1], 500),
    (MASTERS[0], 500),
    (RAM, 500),
    (RAM, 500),
    (MASTERS[1], 500),
    (RAM, 500),
    (RAM, 500),
];

/// Two models and two masters due at one instant wake in the list's order, and a model that the first one's line arms
/// there wakes again at it, before the masters, whatever the order in which their slots were set. Each finds its own
/// slot empty.
#[test]
fn the_models_and_the_masters_of_one_instant_wake_in_the_list_s_order() {
    let mut bus = full();
    bus.wake(ps(499));
    assert_eq!(bus.state().log, []);
    bus.wake(ps(700));
    assert_eq!(bus.state().log, ORDER);
    assert_eq!(bus.state().held, [None; 3]);
    assert_eq!((bus.now(), bus.head()), (ps(500), None));
}

/// A model that no slot armed wakes at the instant that the first one's line arms it at; one that sets its slot again
/// wakes there, and the other slots keep their place meanwhile.
#[test]
fn a_model_armed_at_the_instant_wakes_in_it() {
    let mut bus = armed(&[MODELS[0]], 500);
    bus.state_mut().again = Some(100);
    bus.write(word(MASTERS[0]), 550, || ps(0)).expect("a slot");
    bus.wake(ps(600));
    let woken: Vec<_> = bus
        .state()
        .log
        .iter()
        .filter(|wake| wake.0 != RAM)
        .collect();
    assert_eq!(
        woken,
        [
            &(MODELS[0], 500),
            &(MODELS[1], 500),
            &(MASTERS[0], 550),
            &(MODELS[0], 600),
            &(MODELS[1], 600)
        ]
    );
    assert_eq!(bus.head(), Some(ps(700)));
}

/// The stores of each round of an instant's models, and of each transfer, go to the caller one by one, and the record is
/// left empty; `Bus::wake` leaves their hull there.
#[test]
fn each_round_of_the_models_and_each_transfer_names_its_own_stores() {
    let mut bus = full();
    let mut stored: Vec<Range<u64>> = Vec::new();
    bus.wake_each(ps(500), WakeUntil::Due, |one| stored.push(one));
    let word = |at: u32| u64::from(at)..u64::from(at) + 4;
    assert_eq!(
        stored,
        [
            0x104..0x208,
            word(MODELS[1] + 4),
            word(RAM),
            word(RAM + 0x40),
            word(RAM + 0x80),
            word(RAM + 0xC0)
        ]
    );
    assert_eq!(bus.changed(), &(0..0));
    let mut whole = full();
    whole.wake(ps(500));
    assert_eq!(whole.changed(), &(0x104..0x10C4));
    assert_eq!(whole, bus);
    // With none due, nothing is stored, and the record of the last wake-ups goes.
    whole.wake_each(ps(900), WakeUntil::Due, |one| stored.push(one));
    assert_eq!(stored.len(), 6);
    assert_eq!(whole.changed(), &(0..0));
}

/// Inside an access the stores of the wake-ups before it are the access's record.
#[test]
fn the_wake_ups_inside_an_access_store_into_its_record() {
    let mut bus = full();
    let change = bus.write(word(MODELS[1]), 900, || ps(500)).expect("taken");
    assert_eq!(change.map(sim::memory::Change::recorded), Some(true));
    assert_eq!(bus.changed(), &(0x104..0x10C4));
    assert_eq!(bus.state().log, ORDER);
    assert_eq!(bus.head(), Some(ps(900)));
}

/// Wake-ups whose stores are named one by one allocate nothing (coding-guidelines.md, "Runtime hygiene").
#[test]
fn wake_ups_that_name_each_store_allocate_nothing() {
    let mut bus = full();
    bus.state_mut().again = Some(500);
    bus.state_mut().log.reserve(10_000);
    bus.state_mut().held.reserve(10_000);
    let mut bytes = 0;
    let counted = allocations(|| {
        for k in 1..=1_000 {
            bus.wake_each(ps(500 * k), WakeUntil::Due, |one| {
                bytes += one.end - one.start;
            });
        }
    });
    // The first instant's models' 0x104 to 0x208 with the second due, its other round, and the four transfers; then two
    // rounds an instant, a word each.
    assert_eq!((counted, bytes), (0, 0x104 + 4 + 4 * 4 + 999 * 8));
}
