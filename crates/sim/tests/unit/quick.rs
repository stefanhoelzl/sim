//! The quick path of a watched target that backs no bytes (specs/architecture/route.md, "The frameless helper"): each
//! access makes its transfer once and its delivery once, whichever of the two ways ends it, `Bus::read_quick` and
//! `Bus::write_quick` alone or `Bus::deliver_quick` after them; and a listed count that isn't one to one with the core's
//! clock, by a read's second function. Every expected value is worked out by hand from the toy's registers.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Change, Chip, Connection, Consumer, Counted, General,
    MemoryView, Model, ModelId, Producer, Shape, Target, Transfer, View, Width,
};
use sim::signal::{Change as Moved, Digital, Edges, Input, Level, Outputs};
use sim::time::{AccessInstant, Clock, CoreClock, CycleAt, Freq, Instant, SimDuration};
use sim_test_support::allocations;

use crate::signals::flip;

/// The source, whose every access is a callback; and the sink of its line, whose reaction stores into its bytes.
const SOURCE: u32 = 0x100;
const SINK: u32 = 0x200;

/// The source's registers, by what an access of one does: nothing, sets its line into the sink, sets its model's slot
/// 10 ps after it, both, or sets its line into the core. Each is refused, after it did so, 0x20 past it.
const NOTHING: u32 = 0x00;
const LINE: u32 = 0x04;
const SLOT: u32 = 0x08;
const BOTH: u32 = 0x0C;
const CORE: u32 = 0x10;
const REFUSED: u32 = 0x20;

/// What a read of the source answers, wider than a byte and a halfword, and what a write writes.
const VALUE: u32 = 0x8765_4321;

/// The instant of the accesses, and the end of the run.
const AT: Instant = Instant::from_ps(400);
const END: Instant = Instant::from_ps(1_000);

/// A transfer the source saw: its instant, its offset, its width, and a write's value.
type Seen = (u64, u32, Width, Option<u32>);

/// The state: each transfer the source saw; the instant of each change the sink saw; and the lines.
#[derive(Clone, Debug, PartialEq)]
struct Toy {
    seen: Vec<Seen>,
    sunk: Vec<u64>,
    lines: Outputs<Digital, 2>,
    sink: Input<Digital>,
    core_in: Input<Digital>,
}

/// The source's window, `BACKED` of its bytes backed: none, or all.
struct Source<const BACKED: u32>;

impl<const BACKED: u32> MemoryView for Source<BACKED> {
    const SIZE: u32 = 0x40;
    const BACKED: u32 = BACKED;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x40,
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

/// The sink's window: a word of plain bytes.
struct Sink;

impl MemoryView for Sink {
    const SIZE: u32 = 4;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// An access of the source, `value` a write's.
fn touched(
    toy: &mut Toy,
    view: &mut View<'_>,
    access: Access,
    value: Option<u32>,
) -> Result<(), BusFault> {
    let (at, offset) = (access.instant().as_ps(), access.offset());
    toy.seen.push((at, offset, access.width(), value));
    let does = offset & !REFUSED;
    if does == LINE || does == BOTH {
        flip(&mut toy.lines, TO_SINK);
    }
    if does == SLOT || does == BOTH {
        view.wake_at(Some(access.instant() + SimDuration::from_ps(10)));
    }
    if does == CORE {
        toy.lines.set(TO_CORE, Digital::HIGH);
    }
    if offset & REFUSED != 0 {
        return Err(BusFault::new());
    }
    Ok(())
}

/// The chip whose source backs `BACKED` bytes: with none its accesses take the quick path, with all the general one.
struct Board<const BACKED: u32>;

impl<const BACKED: u32> Chip for Board<BACKED> {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        Target {
            base: SOURCE,
            shape: Shape::of::<Source<BACKED>>(),
            read: |toy, view, access| touched(toy, view, access, None).map(|()| VALUE),
            write: |toy, view, access, value| touched(toy, view, access, Some(value)),
        },
        Target {
            base: SINK,
            shape: Shape::of::<Sink>(),
            read: |_, view, access| sim::memory::read(&mut Sink, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Sink, view, access, value),
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Sources, TO_SINK, ToSink>(),
        Connection::of::<Sources, TO_CORE, ToCore>(),
    ];
    const MODELS: &'static [Model<Toy>] = &[Model::at(&[SOURCE], |_, _, _| {})];
}

/// The lines of the outputs.
const TO_SINK: usize = 0;
const TO_CORE: usize = 1;

/// The source's outputs: its line into the sink, and the one into the core.
struct Sources;

impl<const BACKED: u32> Producer<Board<BACKED>> for Sources {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SOURCE));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.lines;
}

struct ToSink;

impl<const BACKED: u32> Consumer<Board<BACKED>> for ToSink {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SINK));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.sink;
    const REACTION: fn(&mut Toy, &mut View<'_>, Moved<Digital>) = |toy, view, change| {
        toy.sunk.push(change.at.as_ps());
        view.store(0, Width::W32, 1).expect("its word");
    };
}

struct ToCore;

impl<const BACKED: u32> Consumer<Board<BACKED>> for ToCore {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.core_in;
}

/// The bus, no slot before its run's end.
fn board<const BACKED: u32>() -> Bus<Board<BACKED>> {
    let mut bus = Bus::new(Toy {
        seen: Vec::new(),
        sunk: Vec::new(),
        lines: Outputs::new([Digital::LOW; 2]),
        sink: Input::new(Digital::LOW),
        core_in: Input::new(Digital::LOW),
    });
    bus.end_run_at(END);
    bus
}

/// The transfer of `width` at `addr`.
fn transfer(addr: u32, width: Width) -> Transfer {
    Transfer::new(addr, width).expect("an aligned transfer")
}

/// The instant of the accesses: one function, so that every test reaches one instance of each leaf.
fn at() -> Instant {
    AT
}

/// The answer of an access, a write's value 0.
type Answer = Result<(u32, Option<Change>), BusFault>;

/// The access of `width` at `addr`, a write of `value` or a read, as an engine makes it: by the quick path; where that
/// left all of it, by the general one; where it left the delivery, by that. With the answer, what was left.
fn access<C: Chip>(
    bus: &mut Bus<C>,
    (addr, width): (u32, Width),
    value: Option<u32>,
) -> (Answer, &'static str) {
    let transfer = transfer(addr, width);
    let quick = match value {
        None => bus.read_quick(transfer, at),
        Some(value) => bus
            .write_quick(transfer, value, at)
            .map(|done| done.map(|change| (0, change))),
    };
    match quick {
        Ok(answer) => (answer, "nothing"),
        Err(General::Whole) => {
            let answer = match value {
                None => bus.read(transfer, at),
                Some(value) => bus.write(transfer, value, at).map(|change| (0, change)),
            };
            (answer, "all")
        }
        Err(General::Delivery(answer)) => {
            (bus.deliver_quick((addr, width, answer), at), "the delivery")
        }
    }
}

/// What an access leaves of the bus: its answer's value and, of its change, whether it is a record and whether it ends
/// the run; the record; the end flag; the head; and what the source and the sink saw, and the core's input.
type Left = (
    Result<(u32, Option<(bool, bool)>), BusFault>,
    core::ops::Range<u64>,
    bool,
    Option<Instant>,
    (Vec<Seen>, Vec<u64>, Digital),
);

fn left<const BACKED: u32>(bus: &mut Bus<Board<BACKED>>, answer: Answer) -> Left {
    let flags = |change: Change| (change.recorded(), change.ends_run());
    let ended = bus.take_end();
    let toy = bus.state();
    (
        answer.map(|(value, change)| (value, change.map(flags))),
        bus.changed().clone(),
        ended,
        bus.head(),
        (toy.seen.clone(), toy.sunk.clone(), toy.core_in.value()),
    )
}

/// What an access of `width` at the register `does`, refused or not, and a write or not, leaves of a bus of
/// [`board`]: the transfer seen once, at its instant; one delivery where it set the line into the sink, whose reaction's
/// word is the record; and the end of the run where it set the slot or the core's line.
fn expected(does: u32, width: Width, refused: bool, write: bool) -> Left {
    let bits = VALUE & (u32::MAX >> (32 - 8 * width.bytes()));
    let line = [LINE, BOTH].contains(&does);
    let slot = [SLOT, BOTH].contains(&does);
    let ends = slot || does == CORE;
    let change = (line || ends).then_some((true, ends));
    let answer = match (refused, write) {
        (true, _) => Err(BusFault::new()),
        (false, true) => Ok((0, change)),
        (false, false) => Ok((bits, change)),
    };
    let offset = does + if refused { REFUSED } else { 0 };
    let toy = (
        vec![(400, offset, width, write.then_some(bits))],
        vec![400; usize::from(line)],
        Level::from(does == CORE).into(),
    );
    let record = if line { 0x200..0x204 } else { 0..0 };
    let head = slot.then_some(Instant::from_ps(410));
    (answer, record, ends, head, toy)
}

/// An access of `width` at the register `does`, taken and refused, read and written: the quick path finishes it only
/// where the callback did nothing, else leaves its delivery, and leaves what is worked out by hand ([`expected`]) and what
/// the general path leaves, on the chip whose source backs its bytes.
fn each_access_once(does: u32, width: Width) {
    for (refused, write) in [(false, false), (false, true), (true, false), (true, true)] {
        let offset = does + if refused { REFUSED } else { 0 };
        let place = (SOURCE + offset, width);
        let value = write.then_some(VALUE);
        let (mut quick, mut general) = (board::<0>(), board::<0x40>());

        let (answer, rest) = access(&mut quick, place, value);
        let done = left(&mut quick, answer);
        let rests = if does == NOTHING {
            "nothing"
        } else {
            "the delivery"
        };
        assert_eq!(rest, rests, "{offset:#x} {value:?}");
        let expected = expected(does, width, refused, write);
        assert_eq!(done, expected, "{offset:#x} {value:?}");

        let (answer, rest) = access(&mut general, place, value);
        assert_eq!(rest, "all", "{offset:#x} {value:?}");
        assert_eq!(left(&mut general, answer), done, "{offset:#x} {value:?}");
        assert_eq!(general.state(), quick.state(), "{offset:#x} {value:?}");
    }
}

mod each_access_makes_one_transfer_and_one_delivery {
    use super::{BOTH, CORE, LINE, NOTHING, SLOT, Width, each_access_once};

    sim_test_support::test_each!(each_access_once; [
        that_does_nothing = super::NOTHING,
        that_sets_the_line = super::LINE,
        that_sets_the_slot = super::SLOT,
        that_sets_both = super::BOTH,
        that_sets_the_core_s_line = super::CORE,
    ]; [
        of_a_byte = super::Width::W8,
        of_a_halfword = super::Width::W16,
        of_a_word = super::Width::W32,
    ]);
}

/// Where a slot lies before the run's end, a quick access is left whole, with nothing done; the general one wakes what
/// is due and makes it, once.
#[test]
fn a_slot_before_the_run_s_end_leaves_the_access_whole() {
    let mut bus = board::<0>();
    let armed = access(&mut bus, (SOURCE + SLOT, Width::W32), None);
    assert!(
        armed
            .0
            .is_ok_and(|(_, change)| change.is_some_and(Change::ends_run))
    );
    let before = bus.clone();
    let word = transfer(SOURCE + LINE, Width::W32);
    assert_eq!(bus.read_quick(word, at), Err(General::Whole));
    assert_eq!(bus.write_quick(word, 1, at), Err(General::Whole));
    assert_eq!(&bus, &before);
    for write in [None, Some(1)] {
        let (_, rest) = access(&mut bus, (SOURCE + LINE, Width::W32), write);
        assert_eq!(rest, "all");
    }
    assert_eq!(
        (bus.state().seen.len(), &bus.state().sunk),
        (3, &vec![400; 2])
    );
}

/// A quick access empties the record, so that a fault after it finds no earlier operation's stores; one left whole
/// too.
#[test]
fn a_quick_access_empties_the_record() {
    let mut bus = board::<0>();
    let set = |bus: &mut Bus<Board<0>>| {
        let (answer, _) = access(bus, (SOURCE + LINE, Width::W32), None);
        assert!(answer.is_ok_and(|(_, change)| change.is_some_and(Change::recorded)));
        assert!(!bus.changed().is_empty());
    };
    set(&mut bus);
    let (answer, rest) = access(&mut bus, (SOURCE + REFUSED, Width::W32), None);
    assert_eq!((answer, rest), (Err(BusFault::new()), "nothing"));
    assert!(bus.changed().is_empty());
    // With a slot before the run's end the access that leaves the record takes the general path.
    let _ = bus.write(transfer(SOURCE + SLOT, Width::W32), 0, at);
    set(&mut bus);
    let quick = bus.write_quick(transfer(SOURCE, Width::W32), 0, at);
    assert_eq!(quick, Err(General::Whole));
    assert!(bus.changed().is_empty());
}

/// A delivery handed back at an address that no window holds delivers nothing: a bus fault, as an access there.
#[test]
fn a_delivery_at_no_window_is_a_bus_fault() {
    let mut bus = board::<0>();
    let quick = bus.read_quick(transfer(SOURCE + LINE, Width::W32), at);
    let Err(General::Delivery(answer)) = quick else {
        panic!("the delivery is left: {quick:?}");
    };
    let done = bus.deliver_quick((0x9000, Width::W32, answer), at);
    assert_eq!((done, bus.state().sunk.len()), (Err(BusFault::new()), 0));
}

/// What each answer says, for host code that prints it.
#[test]
fn each_answer_says_what_is_left() {
    let mut bus = board::<0>();
    let quick = bus.read_quick(transfer(SOURCE + LINE, Width::W32), at);
    let left = quick.expect_err("the delivery is left");
    assert_eq!(left.to_string(), "the access's delivery is left");
    assert_eq!(
        General::Whole.to_string(),
        "the access takes the general path"
    );
}

#[test]
fn deliveries_of_quick_accesses_allocate_nothing() {
    let mut bus = board::<0>();
    let mut round = |k: usize| {
        let write = (k % 2 == 1).then_some(1);
        let refused = [0, REFUSED][k / 2 % 2];
        let (_, rest) = access(&mut bus, (SOURCE + LINE + refused, Width::W32), write);
        assert_eq!(rest, "the delivery");
        bus.state_mut().seen.clear();
        bus.state_mut().sunk.clear();
    };
    (0..4).for_each(&mut round);
    assert_eq!(allocations(|| (0..1_000).for_each(&mut round)), 0);
}

// ---- a listed count ----

/// A counter on a clock of its own, a watched target since it has a model: a read and a write ask the count.
#[derive(Clone, Debug, PartialEq)]
struct Counter {
    edges: Edges,
    written: Option<u64>,
}

const COUNTER: u32 = 0x100;

struct Counts;

impl Chip for Counts {
    type State = Counter;
    const TARGETS: &'static [Target<Counter>] = &[Target {
        base: COUNTER,
        shape: Shape::of::<Source<0>>(),
        read: |c, _, access| {
            Ok(u32::try_from(c.edges.count(access.instant())).expect("a short count"))
        },
        write: |c, _, access, _| {
            c.written = Some(c.edges.count(access.instant()));
            Ok(())
        },
    }];
    const MODELS: &'static [Model<Counter>] = &[Model::at(&[COUNTER], |_, _, _| {})];
    const COUNTS: &'static [Counted<Counter>] = &[Counted {
        target: COUNTER,
        edges: |c| &mut c.edges,
    }];
}

/// The clock of `hz` whose edge 0 is at `ps`.
fn clock(hz: u64, ps: u64) -> Clock {
    Clock::new(
        Freq::from_hz(hz).expect("a frequency"),
        Instant::from_ps(ps),
    )
}

/// The bus of the count of `clock` from instant 0, and the core's clock of 160 MHz from there.
fn counts(clock_of_count: Clock) -> (Bus<Counts>, CoreClock) {
    let mut bus = Bus::new(Counter {
        edges: Edges::new(Digital::clock(clock_of_count), Instant::from_ps(0)),
        written: None,
    });
    bus.end_run_at(Instant::MAX);
    (bus, CoreClock::new(clock(160_000_000, 0)))
}

/// The quick read of the counter at `core`'s cycle `n` by its first function or its second; `None` where it is left.
fn counted<const BY_CALL: bool>(bus: &mut Bus<Counts>, core: &CoreClock, n: u64) -> Option<u32> {
    let at = || AccessInstant::new(core, CycleAt::new(n));
    let quick = bus.read_quick_at::<0, BY_CALL, _>(transfer(COUNTER, Width::W32), at);
    quick.ok().map(|read| read.expect("a count answers").0)
}

/// The count that the general path reads.
fn general(bus: &mut Bus<Counts>, core: &CoreClock, n: u64) -> u32 {
    let at = || AccessInstant::new(core, CycleAt::new(n));
    let read = bus.read(transfer(COUNTER, Width::W32), at);
    read.expect("a count answers").0
}

/// Three clocks beside a core of 160 MHz, 6 250 ps a cycle, each read at cycles 1, 10, and 100 by both functions and by
/// the general path, after a first read, left whole by both, that made the count's constants. One to one: 1, 10, 100
/// edges, by either function. 48 MHz, a period of 20 833 1/3 ps: none by 6 250 ps, 3 by 62 500, 30 by 625 000, by the
/// second function alone. 160 MHz from 100 000 ps on, after the core's stretch began, so that no ratio holds for the
/// stretch: none, none, and the edges after instant 0 from 100 000 to 625 000, 85, by the second alone.
#[test]
fn a_count_answers_by_the_function_of_its_ratio() {
    for (of_count, one_to_one, expected) in [
        (clock(160_000_000, 0), true, [1, 10, 100]),
        (clock(48_000_000, 0), false, [0, 3, 30]),
        (clock(160_000_000, 100_000), false, [0, 0, 85]),
    ] {
        let (mut bus, core) = counts(of_count);
        let before = bus.clone();
        assert_eq!(counted::<false>(&mut bus, &core, 0), None);
        assert_eq!(counted::<true>(&mut bus, &core, 0), None);
        assert_eq!(bus, before);
        assert_eq!(general(&mut bus, &core, 0), 0);
        for (n, count) in [1, 10, 100].into_iter().zip(expected) {
            let first = counted::<false>(&mut bus, &core, n);
            assert_eq!(first, one_to_one.then_some(count), "at {n}");
            assert_eq!(counted::<true>(&mut bus, &core, n), Some(count), "at {n}");
            assert_eq!(general(&mut bus, &core, n), count, "at {n}");
        }
    }
}

/// Only a watched target that backs no bytes and has a listed count has a second function.
#[test]
fn a_target_with_a_listed_count_has_a_second_function() {
    let by_call = [
        Bus::<Counts>::reads_by_call::<0>(),
        Bus::<Board<0>>::reads_by_call::<0>(),
    ];
    assert_eq!(by_call, [true, false]);
}

/// After a change of the core's clock both functions leave the first read whole, and the constants of the stretch
/// before never answer: 48 MHz's 6 edges by 125 000 ps, and from there a core of 100 MHz, whose cycle 10 is at
/// 225 000 ps, the count's edge 10.
#[test]
fn a_new_stretch_of_the_core_s_clock_leaves_a_count_whole_once() {
    let (mut bus, core) = counts(clock(48_000_000, 0));
    assert_eq!(general(&mut bus, &core, 20), 6);
    assert_eq!(counted::<true>(&mut bus, &core, 20), Some(6));
    let slower = CoreClock::new(clock(100_000_000, 125_000));
    assert_eq!(counted::<true>(&mut bus, &slower, 10), None);
    assert_eq!(general(&mut bus, &slower, 10), 10);
    assert_eq!(counted::<true>(&mut bus, &slower, 10), Some(10));
}

/// A quick write of a count's target answers whether the count has its constants of the stretch or not, and at any ratio:
/// 48 MHz's 3 edges at the core's cycle 10. Like the general one it makes none, so a read after it is left whole.
#[test]
fn a_quick_write_answers_with_and_without_the_count_s_constants() {
    let (mut bus, core) = counts(clock(48_000_000, 0));
    let at = || AccessInstant::new(&core, CycleAt::new(10));
    let word = transfer(COUNTER, Width::W32);
    assert_eq!(bus.write_quick(word, 0, at), Ok(Ok(None)));
    assert_eq!(bus.state_mut().written.take(), Some(3));
    assert_eq!(counted::<true>(&mut bus, &core, 10), None);
    general(&mut bus, &core, 1);
    assert_eq!(bus.write_quick(word, 0, at), Ok(Ok(None)));
    assert_eq!(bus.state().written, Some(3));
}
