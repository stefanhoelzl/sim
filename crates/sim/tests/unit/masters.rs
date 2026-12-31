//! Masters beside the core (specs/architecture/masters.md, "A master's wake-up"), on toy chips with no core, driven
//! through the bus at instants: a master's transfers run at its wake-up's instant, after the models' events at it and
//! in the list's order; what it stores and drives reaches the record and the models as a core's access does; and the
//! write that starts it runs it at the write's own instant. Every expected value is worked out by hand from the toy's
//! scripts.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Change, Chip, Connection, Consumer, Counted, Master,
    MemoryView, Model, ModelId, Producer, Shape, Step, Target, Transfer, View, Width,
};
use sim::signal::{Change as Moved, Digital, Edges, Input, Outputs};
use sim::time::{AccessInstant, Clock, CoreClock, CycleAt, Freq, Instant, SimDuration};
use sim_test_support::allocations;

use crate::signals::flip;

/// The registers of the three masters, of the model, of the FIFO, and of the counter; the RAM; and an address that no
/// window holds.
const DMA: [u32; 3] = [0x100, 0x200, 0x300];
const TICK: u32 = 0x400;
const FIFO: u32 = 0x500;
const COUNT: u32 = 0x600;
const RAM: u32 = 0x1000;
const NOWHERE: u32 = 0x9000;

/// The FIFO's item, which a read takes, wider than a byte.
const ITEM: u32 = 0x105;

/// The registers of [`Regs`]: a write of `ARM` sets the slot that many picoseconds after it, of `EARLY` 1 ps before it,
/// and of `REFUSE` stores at `KEPT` and is refused; `OWN` holds what a master or a reaction stores through its view.
const ARM: u32 = 0x0;
const EARLY: u32 = 0x4;
const REFUSE: u32 = 0x8;
const KEPT: u32 = 0x10;
const OWN: u32 = 0x14;

/// The instant of `ps` picoseconds.
const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// The word transfer at `addr`.
fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word transfer")
}

/// The read of the word at `addr`, and the write of `value` there.
fn read(addr: u32) -> Act {
    Act::Issue(Step::Read(word(addr)))
}
fn write(addr: u32, value: u32) -> Act {
    Act::Issue(Step::Write(word(addr), value))
}

/// What a master does next: it goes on to the next act within a call until one issues a transfer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Issue(Step),
    /// Toggles the first master's line.
    Toggle,
    /// Stores into its own `OWN`.
    Store,
    /// Sets its own slot that many picoseconds after its instant.
    Sleep(u64),
    /// Returns none: the acts after it wait for the next wake-up.
    Rest,
}

/// The state of the toy chips: the masters' scripts, with each wake-up and each answer, by the master and its instant;
/// the model's count; the lines; what the FIFO took, by its instant; and a count at 160 MHz.
#[derive(Clone, Debug, PartialEq)]
struct Toy {
    scripts: [Vec<Act>; 3],
    wakes: Vec<(usize, u64)>,
    answers: Vec<(u64, Result<u32, BusFault>)>,
    ticks: u32,
    line: Outputs<Digital, 1>,
    line_in: Input<Digital>,
    fifo: Outputs<Digital, 2>,
    asked: Input<Digital>,
    full: Input<Digital>,
    taken: Vec<(u64, u32)>,
    edges: Edges,
}

/// The registers of a master or of the model: four callbacks, then plain bytes.
struct Regs;

impl MemoryView for Regs {
    const SIZE: u32 = 0x20;
    const BACKED: u32 = 0x20;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x10,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        match access.offset() {
            ARM => view.wake_at(Some(
                access.instant() + SimDuration::from_ps(u64::from(value)),
            )),
            EARLY => view.wake_at(Some(ps(access.instant().as_ps() - 1))),
            REFUSE => {
                view.store(KEPT, Width::W32, value)?;
                return Err(BusFault::new());
            }
            _ => {}
        }
        Ok(())
    }
}

/// A window of 0x100 plain bytes.
struct Bytes;

impl MemoryView for Bytes {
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

/// A register of one word, a callback `READ` or not at a read and one at a write, no bytes.
struct Word<const READ: bool>;

impl<const READ: bool> MemoryView for Word<READ> {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: READ,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }

    /// Starts the master at the write's instant.
    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(access.instant().into()));
        Ok(())
    }
}

/// The target of a model with no state at `base`.
macro_rules! target {
    ($base:expr, $model:expr, $shape:ty) => {
        Target {
            base: $base,
            shape: Shape::of::<$shape>(),
            read: |_, view, access| sim::memory::read(&mut $model, view, access),
            write: |_, view, access, value| sim::memory::write(&mut $model, view, access, value),
        }
    };
}

const TARGETS: &[Target<Toy>] = &[
    target!(DMA[0], Regs, Regs),
    target!(DMA[1], Regs, Regs),
    target!(DMA[2], Regs, Regs),
    // A read at 0 answers the model's count.
    Target {
        base: TICK,
        shape: Shape::of::<Regs>(),
        read: |toy, view, access| match access.offset() {
            0 => Ok(toy.ticks),
            _ => sim::memory::read(&mut Regs, view, access),
        },
        write: |_, view, access, value| sim::memory::write(&mut Regs, view, access, value),
    },
    // A read takes an item and asks for the next; a write puts one.
    Target {
        base: FIFO,
        shape: Shape::of::<Word<true>>(),
        read: |toy, _, _| {
            flip(&mut toy.fifo, ASKS);
            Ok(ITEM)
        },
        write: |toy, _, access, value| {
            toy.taken.push((access.instant().as_ps(), value));
            flip(&mut toy.fifo, FILLED);
            Ok(())
        },
    },
    Target {
        base: COUNT,
        shape: Shape::of::<Word<true>>(),
        read: |toy, _, access| {
            Ok(u32::try_from(toy.edges.count(access.instant())).expect("a short count"))
        },
        write: |_, _, _, _| Ok(()),
    },
    target!(RAM, Bytes, Bytes),
];

/// The reaction of the model to its two lines: it counts 10, stores into its own `OWN`, and wakes at the change's instant.
fn react(toy: &mut Toy, view: &mut View<'_>, change: Moved<Digital>) {
    toy.ticks += 10;
    view.store(OWN, Width::W32, toy.ticks).expect("its bytes");
    view.wake_at(Some(change.at));
}

/// The lines of the outputs.
const ASKS: usize = 0;
const FILLED: usize = 1;

/// The first master's output, its line.
struct First;

impl<C: Chip<State = Toy>> Producer<C> for First {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA[0]));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.line;
}

/// The FIFO's outputs: its request, at a read of it, and its line at a write.
struct Fifo;

impl<C: Chip<State = Toy>> Producer<C> for Fifo {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(FIFO));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.fifo;
}

/// The first master's line into the model.
struct Line;

impl<C: Chip<State = Toy>> Consumer<C> for Line {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TICK));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.line_in;
    const REACTION: fn(&mut Toy, &mut View<'_>, Moved<Digital>) = react;
}

/// The FIFO's request, at a read of it, into the first master, whose reaction stores into its `OWN` and wakes it at the
/// change's instant.
struct Request;

impl<C: Chip<State = Toy>> Consumer<C> for Request {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA[0]));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.asked;
    const REACTION: fn(&mut Toy, &mut View<'_>, Moved<Digital>) = |_, view, change| {
        view.store(OWN, Width::W32, 1).expect("its bytes");
        view.wake_at(Some(change.at));
    };
}

/// The FIFO's level, at a write of it, into the model.
struct Filled;

impl<C: Chip<State = Toy>> Consumer<C> for Filled {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TICK));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.full;
    const REACTION: fn(&mut Toy, &mut View<'_>, Moved<Digital>) = react;
}

/// Master `n`'s acts at `at`, up to the next transfer or the script's end.
fn act(toy: &mut Toy, view: &mut View<'_>, at: Instant, n: usize) -> Option<Step> {
    while !toy.scripts[n].is_empty() {
        match toy.scripts[n].remove(0) {
            Act::Issue(step) => return Some(step),
            Act::Toggle => {
                flip(&mut toy.line, 0);
            }
            Act::Store => view.store(OWN, Width::W32, 1).expect("its bytes"),
            Act::Sleep(delay) => view.wake_at(Some(at + SimDuration::from_ps(delay))),
            Act::Rest => return None,
        }
    }
    None
}

/// Master `N`, which runs its script.
const fn master<const N: usize>() -> Master<Toy> {
    Master {
        target: DMA[N],
        wake: |toy, view, at| {
            toy.wakes.push((N, at.as_ps()));
            act(toy, view, at, N)
        },
        answer: |toy, view, at, answer| {
            toy.answers.push((at.as_ps(), answer));
            act(toy, view, at, N)
        },
    }
}

/// The model's wake-up: one more, stored.
const TICKS: Model<Toy> = Model::at(&[TICK], |toy, view, _| {
    toy.ticks += 1;
    view.store(KEPT, Width::W32, toy.ticks).expect("its bytes");
});

const COUNTS: &[Counted<Toy>] = &[Counted {
    target: COUNT,
    edges: |toy| &mut toy.edges,
}];

/// The chip of the three masters, the model, and the lines.
struct Listed;

impl Chip for Listed {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<First, 0, Line>(),
        Connection::of::<Fifo, ASKS, Request>(),
        Connection::of::<Fifo, FILLED, Filled>(),
    ];
    const MODELS: &'static [Model<Toy>] = &[TICKS];
    const MASTERS: &'static [Master<Toy>] = &[master::<0>(), master::<1>(), master::<2>()];
    const COUNTS: &'static [Counted<Toy>] = COUNTS;
}

/// The same with the masters' list turned.
struct Turned;

impl Chip for Turned {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<First, 0, Line>(),
        Connection::of::<Fifo, ASKS, Request>(),
        Connection::of::<Fifo, FILLED, Filled>(),
    ];
    const MODELS: &'static [Model<Toy>] = &[TICKS];
    const MASTERS: &'static [Master<Toy>] = &[master::<2>(), master::<1>(), master::<0>()];
    const COUNTS: &'static [Counted<Toy>] = COUNTS;
}

/// The first master alone, whose line goes into itself and wakes it at the change's instant.
struct Echoed;

struct Echo;

impl Consumer<Echoed> for Echo {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA[0]));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.asked;
    const REACTION: fn(&mut Toy, &mut View<'_>, Moved<Digital>) =
        |_, view, change| view.wake_at(Some(change.at));
}

impl Chip for Echoed {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<First, 0, Echo>()];
    const MASTERS: &'static [Master<Toy>] = &[master::<0>()];
}

/// The clock of 160 MHz from instant 0, an edge every 6 250 ps.
fn clock() -> Clock {
    Clock::new(Freq::from_hz(160_000_000).expect("a frequency"), ps(0))
}

/// The bus whose masters run `scripts`.
fn chip<C: Chip<State = Toy>>(scripts: [&[Act]; 3]) -> Bus<C> {
    Bus::new(Toy {
        scripts: scripts.map(<[Act]>::to_vec),
        wakes: Vec::new(),
        answers: Vec::new(),
        ticks: 0,
        line: Outputs::new([Digital::LOW]),
        line_in: Input::new(Digital::LOW),
        fifo: Outputs::new([Digital::LOW; 2]),
        asked: Input::new(Digital::LOW),
        full: Input::new(Digital::LOW),
        taken: Vec::new(),
        edges: Edges::new(Digital::clock(clock()), ps(0)),
    })
}

/// The bus of [`Listed`] whose first master, armed for 500 ps, ran `script`, woken through `through` ps.
fn ran(script: &[Act], through: u64) -> Bus<Listed> {
    let mut bus = chip([script, &[], &[]]);
    arm(&mut bus, DMA[0], 500);
    bus.wake(ps(through));
    bus
}

/// Sets the slot of the target at `base` to `at` ps, by a write at instant 0.
fn arm<C: Chip>(bus: &mut Bus<C>, base: u32, at: u32) {
    bus.write(word(base + ARM), at, || ps(0))
        .expect("the registers take the write");
}

/// The word of plain bytes at `addr`.
fn held<C: Chip>(bus: &Bus<C>, addr: u32) -> u32 {
    bus.fetch(addr, Width::W32).expect("plain bytes")
}

// ---- the instant and the order ----

/// A read and a write reach their targets at the wake-up's instant, not at the one the bus wakes through, after the
/// model's event at it; the next wake-up is the slot the master set.
#[test]
fn a_transfer_runs_at_the_wake_up_s_instant_after_the_models_events_at_it() {
    let mut bus = chip::<Listed>([&[Act::Sleep(100), read(TICK), write(FIFO, 9)], &[], &[]]);
    arm(&mut bus, DMA[0], 500);
    arm(&mut bus, TICK, 500);
    bus.wake(ps(700));
    let toy = bus.state();
    assert_eq!(toy.answers, [(500, Ok(1)), (500, Ok(0))]);
    assert_eq!(toy.taken, [(500, 9)]);
    assert_eq!(toy.wakes, [(0, 500), (0, 600)]);
    assert_eq!((bus.now(), bus.head()), (ps(600), None));
}

/// A byte transfer writes the low byte of its value alone and answers one alone, whatever the target answers above it.
#[test]
fn a_byte_transfer_carries_its_byte_alone() {
    let byte = |addr| Transfer::new(addr, Width::W8).expect("a byte");
    let script = [
        Act::Issue(Step::Write(byte(RAM + 1), 0xABCD)),
        Act::Issue(Step::Write(byte(FIFO), 0xABCD)),
        Act::Issue(Step::Read(byte(FIFO))),
    ];
    let bus = ran(&script, 500);
    assert_eq!(held(&bus, RAM), 0xCD00);
    let toy = bus.state();
    assert_eq!(toy.taken, [(500, 0xCD)]);
    assert_eq!(toy.answers, [(500, Ok(0)), (500, Ok(0)), (500, Ok(5))]);
}

/// The masters due at one instant run in the list's order, each to its end, whatever the order they were armed in.
#[test]
fn the_list_orders_the_masters_of_one_instant() {
    fn run<C: Chip<State = Toy>>() -> (Vec<usize>, u32) {
        let scripts = [1, 2, 3].map(|n| [read(RAM), write(RAM, n)]);
        let mut bus = chip::<C>([&scripts[0], &scripts[1], &scripts[2]]);
        for base in [DMA[1], DMA[2], DMA[0]] {
            arm(&mut bus, base, 500);
        }
        bus.wake(ps(500));
        let order = bus.state().wakes.iter().map(|wake| wake.0).collect();
        (order, held(&bus, RAM))
    }
    assert_eq!(run::<Listed>(), (vec![0, 1, 2], 3));
    assert_eq!(run::<Turned>(), (vec![2, 1, 0], 1));
}

/// A master that starts one listed before it: that one runs once its starter ended, before the master still due.
#[test]
fn a_master_that_starts_an_earlier_one_runs_it_before_those_still_due() {
    let mut bus = chip::<Listed>([
        &[write(RAM, 1)],
        &[write(DMA[0] + ARM, 0), read(RAM)],
        &[read(RAM)],
    ]);
    arm(&mut bus, DMA[1], 500);
    arm(&mut bus, DMA[2], 500);
    bus.wake(ps(500));
    let toy = bus.state();
    assert_eq!(toy.wakes, [(1, 500), (0, 500), (2, 500)]);
    let values: Vec<_> = toy.answers.iter().map(|answer| answer.1).collect();
    assert_eq!(values, [Ok(0), Ok(0), Ok(0), Ok(1)]);
}

// ---- outputs, models, and the record ----

/// An output set in `wake` and one set in `answer` are each delivered before the transfer that the call returned, and
/// the model that the reaction arms at the instant wakes before it: 10 at each reaction, 1 at each wake-up. One set by
/// the call that ends the master is delivered too.
#[test]
fn an_output_is_delivered_before_the_transfer_its_call_returned() {
    let script = [
        Act::Toggle,
        read(TICK),
        Act::Toggle,
        read(TICK),
        Act::Toggle,
    ];
    let bus = ran(&script, 500);
    assert_eq!(bus.state().answers, [(500, Ok(11)), (500, Ok(22))]);
    assert_eq!(bus.state().ticks, 33);
}

/// A model that a transfer's delivery arms at the instant wakes before the master's next transfer.
#[test]
fn a_model_that_a_transfer_arms_wakes_before_the_next_transfer() {
    let bus = ran(&[write(FIFO, 9), read(TICK)], 500);
    assert_eq!(bus.state().answers, [(500, Ok(0)), (500, Ok(11))]);
}

/// The record holds the stores of the master's own view, in `wake` and in `answer`.
#[test]
fn the_record_holds_the_master_s_own_stores() {
    for script in [&[Act::Store][..], &[read(COUNT), Act::Store]] {
        assert_eq!(ran(script, 500).changed(), &(0x114..0x118));
    }
}

/// The record holds a transfer's bytes, those that its callback stored elsewhere, also where it refused, and those of
/// the reactions to it.
#[test]
fn the_record_holds_a_transfer_s_stores_and_its_reactions() {
    assert_eq!(ran(&[write(RAM + 4, 1)], 500).changed(), &(0x1004..0x1008));
    let refused = ran(&[write(DMA[1] + REFUSE, 6)], 500);
    assert_eq!(refused.changed(), &(0x210..0x214));
    assert_eq!(held(&refused, DMA[1] + KEPT), 6);
    assert_eq!(ran(&[read(FIFO)], 500).changed(), &(0x114..0x118));
    // A master that only reads leaves the record empty.
    assert_eq!(ran(&[read(RAM)], 500).changed(), &(0..0));
}

/// The record holds the stores of the reactions to the master's own output and of the model they wake.
#[test]
fn the_record_holds_the_stores_of_the_models_woken_between() {
    let bus = ran(&[Act::Toggle, read(RAM)], 500);
    assert_eq!(bus.changed(), &(0x410..0x418));
}

/// A count at a master's access answers by the instant, 10 edges at 62 500 ps, and keeps the constants of the core's
/// clock, from which the core's quick path goes on.
#[test]
fn a_count_at_a_master_s_access_answers_by_the_instant_and_keeps_the_core_s_constants() {
    let core = CoreClock::new(clock());
    let at = |n| AccessInstant::new(&core, CycleAt::new(n));
    let mut bus = chip::<Listed>([&[read(COUNT)], &[], &[]]);
    let quick = |bus: &mut Bus<Listed>, n| bus.read_quick(word(COUNT), || at(n)).ok();
    assert_eq!(quick(&mut bus, 9), None);
    assert_eq!(bus.read(word(COUNT), || at(9)), Ok((9, None)));
    arm(&mut bus, DMA[0], 62_500);
    bus.wake(ps(62_500));
    assert_eq!(bus.state().answers, [(62_500, Ok(10))]);
    assert_eq!(quick(&mut bus, 11), Some(Ok((11, None))));
}

/// A write that no window holds, or that its target refuses, answers a fault; the read before it keeps its effect, the
/// item taken from the FIFO.
#[test]
fn a_refused_write_answers_a_fault_and_leaves_the_read_s_effect() {
    let refused = Err(BusFault::new());
    let script = [
        read(FIFO),
        write(NOWHERE, 5),
        write(DMA[1] + REFUSE, 5),
        read(NOWHERE),
    ];
    let bus = ran(&script, 500);
    let values: Vec<_> = bus.state().answers.iter().map(|answer| answer.1).collect();
    assert_eq!(values, [Ok(ITEM), refused, refused, refused]);
    assert_eq!(bus.state().fifo.values()[ASKS], Digital::HIGH);
}

// ---- the slot ----

/// A reaction that arms the master at the instant during its own transfer wakes it again after its `None`, as does its
/// own register, which it reaches as any other.
#[test]
fn a_slot_set_at_the_instant_while_the_master_ran_wakes_it_again() {
    for (transfer, answer) in [(read(FIFO), ITEM), (write(DMA[0] + ARM, 0), 0)] {
        let bus = ran(&[transfer, write(RAM, 3)], 500);
        assert_eq!(bus.state().wakes, [(0, 500), (0, 500)]);
        assert_eq!(bus.state().answers, [(500, Ok(answer)), (500, Ok(0))]);
        assert_eq!(bus.head(), None);
    }
}

/// The bus of [`Echoed`] whose master, armed for 500 ps, ran `script`, woken through 500 ps.
fn echoed(script: &[Act]) -> Bus<Echoed> {
    let mut bus = chip([script, &[], &[]]);
    arm(&mut bus, DMA[0], 500);
    bus.wake(ps(500));
    bus
}

/// An output that `wake` set, whose reaction arms the same master at the instant, wakes it again after its `None`: the
/// slot is the reaction's, no breach of the call's.
#[test]
fn an_output_set_in_wake_that_arms_its_own_master_wakes_it_again() {
    let bus = echoed(&[Act::Toggle]);
    assert_eq!(bus.state().wakes, [(0, 500), (0, 500)]);
    assert_eq!(bus.head(), None);
}

/// The same for an output that `answer` set.
#[test]
fn an_output_set_in_answer_that_arms_its_own_master_wakes_it_again() {
    let bus = echoed(&[read(RAM), Act::Toggle]);
    assert_eq!(bus.state().wakes, [(0, 500), (0, 500)]);
    assert_eq!(bus.state().answers, [(500, Ok(0))]);
    assert_eq!(bus.head(), None);
}

/// `steps-end`: a master that its own output wakes goes on at one instant with no transfer, as often as it sets the
/// output, and ends where it stops.
#[test]
fn a_master_that_its_own_output_wakes_ends_by_its_bound() {
    let bus = echoed(&[Act::Toggle, Act::Rest, Act::Toggle, Act::Rest, Act::Toggle]);
    assert_eq!(bus.state().wakes, [(0, 500); 4]);
    assert_eq!((bus.state().answers.len(), bus.head()), (0, None));
}

#[test]
#[should_panic(expected = "a master sets its own slot after its instant, or empties it")]
fn a_wake_of_a_master_that_sets_its_own_slot_at_its_instant_panics() {
    ran(&[Act::Sleep(0)], 500);
}

#[test]
#[should_panic(expected = "a master sets its own slot after its instant, or empties it")]
fn an_answer_that_sets_its_own_slot_at_its_instant_panics() {
    ran(&[read(RAM), Act::Sleep(0)], 500);
}

/// A model's callback still sets its slot after its instant, also on a chip with masters.
#[test]
#[should_panic(expected = "a callback sets its model's slot after its instant")]
fn a_model_s_callback_that_sets_its_slot_at_its_instant_panics_beside_masters() {
    let mut bus = chip::<Listed>([&[], &[], &[]]);
    let _ = bus.write(word(TICK + ARM), 0, || ps(400));
}

#[test]
#[should_panic(expected = "a callback sets its master's slot at or after its instant")]
fn a_master_s_callback_that_sets_its_slot_before_its_instant_panics() {
    let mut bus = chip::<Listed>([&[], &[], &[]]);
    let _ = bus.write(word(DMA[0] + EARLY), 0, || ps(400));
}

// ---- the start at the write's instant ----

/// The write that starts a master ends the run and leaves the master due at its own instant. A plain access there sees
/// the bytes from before the master, the limit; one of a watched target wakes it first, and its answer is a recorded
/// change of the master's stores.
#[test]
fn a_write_starts_its_master_at_its_own_instant() {
    let mut bus = chip::<Listed>([&[write(RAM, 7)], &[], &[]]);
    bus.end_run_at(ps(1_000));
    let started = bus.write(word(DMA[0] + ARM), 0, || ps(400));
    assert_eq!(
        started.map(|change| change.map(Change::ends_run)),
        Ok(Some(true))
    );
    assert_eq!((bus.head(), held(&bus, RAM)), (Some(ps(400)), 0));
    assert_eq!(bus.read(word(RAM), || ps(400)), Ok((0, None)));
    let (ticks, change) = bus.read(word(TICK), || ps(400)).expect("the count");
    assert_eq!(ticks, 0);
    assert_eq!(change.map(Change::recorded), Some(true));
    assert_eq!(bus.changed(), &(0x1000..0x1004));
    assert_eq!((held(&bus, RAM), bus.head()), (7, None));
    assert_eq!(bus.state().wakes, [(0, 400)]);
}

// ---- a chip with a master alone ----

/// The master of [`Alone`] walks a list in the RAM from its first word: it reads each entry's link, the next entry's
/// address or 0, and writes the entries left into the entry's second word. It takes at most `BOUND` entries.
#[derive(Clone, Debug, PartialEq)]
struct Walker {
    entry: u32,
    left: u32,
    linked: Option<u32>,
    failed: bool,
}

const BOUND: u32 = 4;

impl Walker {
    /// The read of the link of the entry at `entry`.
    fn visit(&mut self, entry: u32) -> Option<Step> {
        self.entry = entry;
        Transfer::new(entry, Width::W32).map(Step::Read)
    }

    /// After a transfer: of a link, the write of the entries left; of that, the next entry, none after the last, or
    /// the error where the bound is reached.
    fn go_on(&mut self, answer: Result<u32, BusFault>) -> Option<Step> {
        let Some(link) = self.linked.take() else {
            self.linked = answer.ok();
            self.left -= 1;
            return Transfer::new(self.entry + 4, Width::W32).map(|at| Step::Write(at, self.left));
        };
        self.failed = link != 0 && self.left == 0;
        if link == 0 || self.failed {
            return None;
        }
        self.visit(link)
    }
}

const WALKERS: &[Master<Walker>] = &[Master {
    target: 0x100,
    wake: |walker, _, _| {
        walker.left = BOUND;
        walker.visit(RAM)
    },
    answer: |walker, _, _, answer| walker.go_on(answer),
}];

/// A master alone: no model, no connection, a register with callbacks both ways and no bytes, and the RAM.
struct Alone;

impl Chip for Alone {
    type State = Walker;
    const TARGETS: &'static [Target<Walker>] = &[
        target!(0x100, Word::<true>, Word<true>),
        target!(RAM, Bytes, Bytes),
    ];
    const MASTERS: &'static [Master<Walker>] = WALKERS;
}

/// The same with no read callback, and the first with no master.
struct Written;

impl Chip for Written {
    type State = Walker;
    const TARGETS: &'static [Target<Walker>] = &[
        target!(0x100, Word::<false>, Word<false>),
        target!(RAM, Bytes, Bytes),
    ];
    const MASTERS: &'static [Master<Walker>] = WALKERS;
}

struct Bare;

impl Chip for Bare {
    type State = Walker;
    const TARGETS: &'static [Target<Walker>] = Alone::TARGETS;
}

/// The bus of the walker over the list whose links are `links`, an entry of 8 bytes each.
fn walker(links: &[u32]) -> Bus<Alone> {
    let mut bus = Bus::new(Walker {
        entry: 0,
        left: 0,
        linked: None,
        failed: false,
    });
    for (entry, &link) in (RAM..).step_by(8).zip(links) {
        bus.write(word(entry), link, || ps(0)).expect("the RAM");
    }
    bus
}

/// A master alone makes a chip's accesses end runs. No read changes bytes a fetch reads in a run that goes on, also
/// where a watched target has a read callback: a read inside which the master wakes ends the run.
#[test]
fn a_master_alone_ends_runs_and_no_read_changes_bytes_in_one_that_goes_on() {
    let flags = [
        [
            Bus::<Alone>::WAKES,
            Bus::<Alone>::ENDS_RUNS,
            Bus::<Alone>::READS_CHANGE,
        ],
        [
            Bus::<Written>::WAKES,
            Bus::<Written>::ENDS_RUNS,
            Bus::<Written>::READS_CHANGE,
        ],
        [
            Bus::<Bare>::WAKES,
            Bus::<Bare>::ENDS_RUNS,
            Bus::<Bare>::READS_CHANGE,
        ],
    ];
    assert_eq!(
        flags,
        [[true, true, false], [true, true, false], [false; 3]]
    );
}

/// `steps-end`: the bus makes a list's transfers at one instant as long as its master goes on; one whose last entry
/// links to its first ends by the master's own bound.
#[test]
fn a_list_that_loops_ends_by_its_master_s_bound() {
    for (links, left, failed) in [([RAM + 8, 0], 2, false), ([RAM + 8, RAM], 0, true)] {
        let mut bus = walker(&links);
        bus.write(word(0x100), 1, || ps(400)).expect("started");
        bus.wake(ps(400));
        let state = bus.state();
        assert_eq!((state.left, state.failed, bus.head()), (left, failed, None));
        assert_eq!(held(&bus, RAM + 12), left);
    }
}

#[test]
fn wake_ups_and_transfers_of_a_master_allocate_nothing() {
    let mut bus = walker(&[RAM + 8, RAM + 16, 0]);
    let counted = allocations(|| {
        for k in 1..1_000 {
            bus.write(word(0x100), 1, || ps(k)).expect("started");
            bus.wake(ps(k));
        }
    });
    assert_eq!((counted, held(&bus, RAM + 20)), (0, 1));
}

/// A master clones and shows its target.
#[test]
fn a_master_clones_and_shows_its_target() {
    let master = Alone::MASTERS[0];
    #[expect(clippy::clone_on_copy, reason = "the test of the hand-written Clone")]
    let cloned = master.clone();
    assert_eq!(cloned.target, 0x100);
    assert_eq!(format!("{master:?}"), "Master { target: 256, .. }");
}
