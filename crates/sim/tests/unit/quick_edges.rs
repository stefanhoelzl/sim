//! The edges of a quick access (specs/architecture/route.md, "The frameless helper"): the view its callback gets, a
//! delivery at the last byte of a page, a slot that a callback may not set, and the constants of a listed count
//! (specs/architecture/signals.md, "A count at an access") that the general path makes for it. Every expected value is
//! worked out by hand.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Change, Chip, Connection, Consumer, Counted, General,
    MemoryView, Model, ModelId, Producer, Shape, Target, Transfer, View, Width,
};
use sim::signal::{Digital, Edges, Input, Outputs};
use sim::time::{AccessInstant, Clock, CoreClock, CycleAt, Freq, Instant, SimDuration};

use crate::signals::flip;

/// The registers, a page that no window follows.
const REGS: u32 = 0x400;
/// What an access of a register does: sets its model's slot 50 ps before itself, or 100 000 ps after itself, or flips the
/// line into the core. One of any other answers the count; a write of it keeps the count.
const EARLY: u32 = 0x00;
const LATER: u32 = 0x04;
const COUNT: u32 = 0x08;
const LINE: u32 = 0x3FF;

struct Regs;

impl MemoryView for Regs {
    const SIZE: u32 = 0x400;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x400,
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

/// The state: the count, the line, and how many bytes the last callback's view held.
#[derive(Clone, Debug, PartialEq)]
struct Toy {
    edges: Edges,
    line: Outputs<Digital, 1>,
    core: Input<Digital>,
    held: Option<usize>,
}

fn touched(toy: &mut Toy, view: &mut View<'_>, access: Access) -> u32 {
    toy.held = Some(view.bytes().len());
    match access.offset() {
        EARLY => {
            let now = access.instant().as_ps();
            view.wake_at(Some(Instant::from_ps(now - 50)));
        }
        LATER => view.wake_at(Some(access.instant() + SimDuration::from_ps(100_000))),
        LINE => {
            flip(&mut toy.line, 0);
        }
        _ => {
            let count = toy.edges.count(access.instant());
            return u32::try_from(count).expect("a short count");
        }
    }
    0
}

struct Board;

/// The registers' output, their line.
struct FromRegs;

impl Producer<Board> for FromRegs {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(REGS));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.line;
}

struct ToCore;

impl Consumer<Board> for ToCore {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.core;
}

impl Chip for Board {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[Target {
        base: REGS,
        shape: Shape::of::<Regs>(),
        read: |toy, view, access| Ok(touched(toy, view, access)),
        write: |toy, view, access, _| {
            touched(toy, view, access);
            Ok(())
        },
    }];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<FromRegs, 0, ToCore>()];
    const MODELS: &'static [Model<Toy>] = &[Model::at(&[REGS], |_, _, _| {})];
    const COUNTS: &'static [Counted<Toy>] = &[Counted {
        target: REGS,
        edges: |toy| &mut toy.edges,
    }];
}

/// The bus whose count is of `clock`'s edges after instant 0, the end of its run at `end`.
fn board(clock: Clock, end: u64) -> Bus<Board> {
    let mut bus = Bus::new(Toy {
        edges: Edges::new(Digital::clock(clock), ps(0)),
        line: Outputs::new([Digital::LOW]),
        core: Input::new(Digital::LOW),
        held: None,
    });
    bus.end_run_at(ps(end));
    bus
}

const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// The clock of `hz` whose edge 0 is at `zero` ps.
fn clock(hz: u64, zero: u64) -> Clock {
    Clock::new(Freq::from_hz(hz).expect("a frequency"), ps(zero))
}

/// The transfer of `width` at the register `offset`.
fn at(offset: u32, width: Width) -> Transfer {
    Transfer::new(REGS + offset, width).expect("an aligned transfer")
}

/// The core's clock of 100 MHz, 10 000 ps a cycle.
fn core() -> CoreClock {
    CoreClock::new(clock(100_000_000, 0))
}

/// The quick read of the count at `core`'s cycle `n`, by the function of a count one to one with the clock, or `BY_CALL`
/// by that of any ratio; `None` where it is left.
fn counted<const BY_CALL: bool>(bus: &mut Bus<Board>, core: &CoreClock, n: u64) -> Option<u32> {
    let now = || AccessInstant::new(core, CycleAt::new(n));
    let quick = bus.read_quick_at::<0, BY_CALL, _>(at(COUNT, Width::W32), now);
    quick.ok().map(|read| read.expect("a count answers").0)
}

/// The same by the general path.
fn general(bus: &mut Bus<Board>, core: &CoreClock, n: u64) -> u32 {
    let now = || AccessInstant::new(core, CycleAt::new(n));
    let read = bus.read(at(COUNT, Width::W32), now);
    read.expect("a count answers").0
}

/// The target backs no bytes, so the view of its callback holds none on the quick path, as on the general one.
#[test]
fn the_view_of_a_quick_access_holds_no_bytes() {
    let core = core();
    let mut bus = board(clock(100_000_000, 0), 1_000_000);
    // The count's constants, without which a quick read is left.
    assert_eq!(general(&mut bus, &core, 1), 1);
    assert_eq!(bus.state_mut().held.take(), Some(0));
    assert_eq!(counted::<false>(&mut bus, &core, 2), Some(2));
    assert_eq!(bus.state_mut().held.take(), Some(0));
    let now = || AccessInstant::new(&core, CycleAt::new(3));
    let write = bus.write_quick(at(COUNT, Width::W32), 0, now);
    assert_eq!(write, Ok(Ok(None)));
    assert_eq!(bus.state().held, Some(0));
}

/// A delivery that a quick access left at the last byte of a page, which no window follows, goes along its target's
/// connections: the core's line is high, and the access answers.
#[test]
fn a_delivery_at_the_last_byte_of_a_page_is_its_target_s() {
    let mut bus = board(clock(100_000_000, 0), 1_000_000);
    let now = || ps(500);
    let quick = bus.write_quick(at(LINE, Width::W8), 0, now);
    let Err(General::Delivery(left)) = quick else {
        panic!("the delivery is left: {quick:?}");
    };
    let done = bus.deliver_quick((REGS + LINE, Width::W8, left), now);
    assert!(done.is_ok_and(|(_, change)| change.is_some_and(Change::ends_run)));
    assert_eq!(bus.state().core.value(), Digital::HIGH);
}

/// A callback that a quick read runs past the end of the run sets its model's slot before its own instant, and before
/// no end that would leave the access: a debug build panics (`wake-not-before-now`).
#[test]
#[should_panic(expected = "a callback sets its model's slot after its instant")]
fn a_quick_read_that_sets_a_slot_in_the_past_panics() {
    let core = core();
    let mut bus = board(clock(100_000_000, 0), 1_000);
    general(&mut bus, &core, 0);
    let now = || AccessInstant::new(&core, CycleAt::new(1));
    let _ = bus.read_quick_at::<0, false, _>(at(EARLY, Width::W32), now);
}

/// So does a quick write.
#[test]
#[should_panic(expected = "a callback sets its model's slot after its instant")]
fn a_quick_write_that_sets_a_slot_in_the_past_panics() {
    let mut bus = board(clock(100_000_000, 0), 1_000);
    let _ = bus.write_quick(at(EARLY, Width::W32), 0, || ps(10_000));
}

/// A read on the general path where a slot lies before the run's end makes the count's constants too: once no slot lies
/// there, the next read of the core's stretch is quick. 50 MHz, an edge each two cycles of 100 MHz: 1 by cycle 3, 4 by
/// cycle 8.
#[test]
fn a_read_with_a_slot_before_the_end_makes_the_count_s_constants() {
    let core = core();
    let mut bus = board(clock(50_000_000, 0), 1_000_000);
    bus.write(at(LATER, Width::W32), 0, || ps(20_000))
        .expect("a register");
    assert_eq!(bus.head(), Some(ps(120_000)));
    assert_eq!(counted::<true>(&mut bus, &core, 3), None);
    assert_eq!(general(&mut bus, &core, 3), 1);
    // The run ends before the slot.
    bus.end_run_at(ps(110_000));
    assert_eq!(counted::<true>(&mut bus, &core, 8), Some(4));
}

/// A core's clock of a period of 1 ps, the shortest, is one to one with a count of the same frequency: from edge 0 at
/// 100 ps, cycle 5 is at 105 ps, the count's edge 105.
#[test]
fn a_count_is_one_to_one_with_a_core_of_one_picosecond_a_cycle() {
    let core = CoreClock::new(Clock::new(Freq::MAX, ps(100)));
    let mut bus = board(Clock::new(Freq::MAX, ps(0)), 1_000_000);
    assert_eq!(general(&mut bus, &core, 0), 100);
    assert_eq!(counted::<false>(&mut bus, &core, 5), Some(105));
}
