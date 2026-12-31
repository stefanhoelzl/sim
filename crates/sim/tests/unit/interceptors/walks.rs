//! Where an access calls an interceptor and how far (specs/architecture/interceptors.md, "The catch-ups", "The turn"),
//! by hand and in the order of what happened: the walk after the wake-ups that a target's leaf makes, at the edges of
//! its pages too; which accesses and wake-ups mark the turn; what the quick path still finishes; the bytes of a
//! catch-up at the edges of a target; and the marks that a release leaves.

use sim::memory::{
    AddressRange, Bus, BusFault, Bytes, Chip, Code, Connection, Consumer, General, Interceptor,
    Master, ModelId, Producer, Shape, Step, Target, Transfer, View, WakeUntil, Width,
};
use sim::signal::{Change, Digital, Input, Outputs};
use sim::time::{Instant, SimDuration};

use super::toy::{Regs, at, flip, input, low, output, plain, ps, word};

/// A page of plain bytes, and after it a page whose accesses wake what is due, since a connection leads to it; a page of
/// no window comes next.
const RAM: u32 = 0x1000;
const WATCHED: u32 = 0x1400;
const GAP: u32 = 0x1800;
/// Two memories on one page: the accesses of the first wake what is due, those of the second don't.
const SMALL: u32 = 0x2000;
const BESIDE: u32 = 0x2010;
/// The registers of the three masters, in their list's order; the first and the last have an interceptor.
const FIRST: u32 = 0x3000;
const ACTOR: u32 = 0x3400;
const LAST: u32 = 0x3800;

/// What happened: a master's wake-up, or its catch-up, by the master's number, at or up to an instant.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    Woke(usize, u64),
    Caught(usize, u64),
}
use Event::{Caught, Woke};

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    log: Vec<Event>,
    /// The ranges that the next wake-up of each master sets and releases, and the transfer that it makes.
    sets: [Vec<AddressRange>; 3],
    releases: [Vec<AddressRange>; 3],
    step: Option<Step>,
    /// What each catch-up writes and then reads, and the answers.
    moves: Option<(u32, Width)>,
    moved: Vec<(Result<(), BusFault>, Result<u32, BusFault>)>,
    /// What each catch-up copies: from, to, and the bytes.
    copies: Option<(u32, u32, u32)>,
    /// A line into the first master, and one into the watched memories, which nothing moves.
    host: Outputs<Digital, 2>,
    /// The second master's line, which each of its wake-ups moves.
    actor: Outputs<Digital, 1>,
    inputs: [Input<Digital>; 4],
}

impl Toy {
    fn wake(&mut self, k: usize, view: &mut View<'_>, now: Instant) -> Option<Step> {
        self.log.push(Woke(k, now.as_ps()));
        for range in self.sets[k].drain(..) {
            view.intercept(range);
        }
        for range in self.releases[k].drain(..) {
            view.release(range);
        }
        if k == 1 {
            flip(&mut self.actor, 0);
        }
        self.step.take()
    }

    fn catch_up(&mut self, k: usize, bytes: &mut Bytes<'_>, through: Instant) {
        self.log.push(Caught(k, through.as_ps()));
        if let Some((addr, width)) = self.moves {
            let stored = bytes.store(addr, width, 0xA1B2_C3D4);
            self.moved.push((stored, bytes.load(addr, width)));
        }
        if let Some((from, to, len)) = self.copies {
            bytes.copy(from, to, len).expect("plain bytes");
        }
    }
}

/// The registers at `base`, a page: a write wakes their master that many picoseconds later.
const fn registers(base: u32) -> Target<Toy> {
    Target {
        base,
        shape: Shape::of::<Regs<0x400>>(),
        read: |_, _, _| Ok(0),
        write: |_, view, access, delay| {
            view.wake_at(Some(at(&access) + SimDuration::from_ps(delay.into())));
            Ok(())
        },
    }
}

const fn master<const K: usize>(target: u32) -> Master<Toy> {
    Master {
        target,
        wake: |toy, view, now| toy.wake(K, view, now),
        answer: |_, _, _, _| None,
    }
}

const fn interceptor<const K: usize>(target: u32) -> Interceptor<Toy> {
    Interceptor {
        target,
        catch_up: |toy, bytes, through| toy.catch_up(K, bytes, through),
    }
}

/// The lines of the outputs.
const LINE: usize = 0;
const STILL: usize = 1;

/// Host code's outputs: the line that it turns over, and one that it doesn't.
struct Host;

impl Producer<Board> for Host {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.host;
}

/// The second master's output, its line.
struct Actor;

impl Producer<Board> for Actor {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(ACTOR));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.actor;
}

/// The connection of host code's line into the first master, or of the one that nothing moves into the memory at `TO`.
struct Into<const TO: u32, const K: usize>;

impl<const TO: u32, const K: usize> Consumer<Board> for Into<TO, K> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TO));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.inputs[K];
}

/// The second master's line into the core.
struct ToCore;

impl Consumer<Board> for ToCore {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.inputs[3];
}

struct Board;

impl Chip for Board {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        plain::<_, 0x400>(RAM),
        plain::<_, 0x400>(WATCHED),
        plain::<_, 16>(SMALL),
        plain::<_, 16>(BESIDE),
        registers(FIRST),
        registers(ACTOR),
        registers(LAST),
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Host, STILL, Into<WATCHED, 0>>(),
        Connection::of::<Host, STILL, Into<SMALL, 1>>(),
        Connection::of::<Host, LINE, Into<FIRST, 2>>(),
        Connection::of::<Actor, 0, ToCore>(),
    ];
    const MASTERS: &'static [Master<Toy>] =
        &[master::<0>(FIRST), master::<1>(ACTOR), master::<2>(LAST)];
    const INTERCEPTORS: &'static [Interceptor<Toy>] =
        &[interceptor::<0>(FIRST), interceptor::<2>(LAST)];
}

fn board() -> Bus<Board> {
    Bus::new(Toy {
        log: vec![],
        sets: Default::default(),
        releases: Default::default(),
        step: None,
        moves: None,
        moved: vec![],
        copies: None,
        host: Outputs::new([Digital::LOW; 2]),
        actor: Outputs::new([Digital::LOW]),
        inputs: [low(); 4],
    })
}

/// The master whose registers lie at `base` is told at `now` to wake `delay` picoseconds later.
fn arm(bus: &mut Bus<Board>, base: u32, now: u64, delay: u32) {
    bus.write(word(base), delay, || ps(now))
        .expect("a register");
}

/// What was done at the wake-ups due at or before `through`, no host code going on after them.
fn wake(bus: &mut Bus<Board>, through: u64) {
    bus.wake_each(ps(through), WakeUntil::Due, |_| ());
}

/// A bus whose last master set `ranges` at 10 ps, no slot before the end of its run, its log empty.
fn with(ranges: &[AddressRange]) -> Bus<Board> {
    let mut bus = board();
    bus.state_mut().sets[2] = ranges.to_vec();
    arm(&mut bus, LAST, 10, 0);
    wake(&mut bus, 10);
    bus.end_run_at(Instant::MAX);
    bus.state_mut().log.clear();
    bus
}

/// The access of `transfer` at `now`, a write where `write`.
fn touch(bus: &mut Bus<Board>, transfer: Transfer, write: bool, now: u64) {
    if write {
        bus.write(transfer, 0, || ps(now)).expect("plain bytes");
    } else {
        bus.read(transfer, || ps(now)).expect("plain bytes");
    }
}

fn transfer(addr: u32, width: Width) -> Transfer {
    Transfer::new(addr, width).expect("an aligned transfer")
}

/// The range of both kinds over the bytes of `of` alone.
fn over(of: Transfer) -> AddressRange {
    let start = u64::from(of.addr());
    AddressRange {
        end: start + u64::from(of.width().bytes()),
        ..output(of.addr(), 1)
    }
}

/// An access that wakes a master due before it calls the interceptor after that wake-up, and once: in the middle of a
/// page, at a page's first and last byte, whose neighbors on the next pages wake nothing, and at the last byte of a
/// memory beside one on its page that wakes nothing.
#[test]
fn the_walk_comes_after_the_wake_ups_before_the_access() {
    for of in [
        word(WATCHED + 0x100),
        word(WATCHED),
        transfer(WATCHED, Width::W8),
        transfer(WATCHED + 0x3FF, Width::W8),
        transfer(SMALL + 15, Width::W8),
    ] {
        for write in [false, true] {
            let mut bus = with(&[over(of)]);
            arm(&mut bus, ACTOR, 100, 50);
            touch(&mut bus, of, write, 200);
            let expected = [Woke(1, 150), Caught(2, 200)];
            assert_eq!(bus.state().log, expected, "{of:x?} {write}");
        }
    }
}

/// So does one of a kind that the range names, and only such a one.
#[test]
fn the_walk_after_the_wake_ups_goes_by_the_access_s_kind() {
    let writes = input(WATCHED, 1);
    let reads = AddressRange {
        read: true,
        write: false,
        ..writes
    };
    for (range, write, calls) in [
        (writes, true, true),
        (writes, false, false),
        (reads, true, false),
        (reads, false, true),
    ] {
        let mut bus = with(&[range]);
        arm(&mut bus, ACTOR, 100, 50);
        touch(&mut bus, word(WATCHED), write, 200);
        let mut expected = vec![Woke(1, 150)];
        expected.extend(calls.then_some(Caught(2, 200)));
        assert_eq!(bus.state().log, expected, "{range:?} {write}");
    }
}

/// Where nothing wakes before the access of such a target, the walk comes at once: with no slot set, with one after the
/// access, and with one before it that lies past the end of the run, which the access doesn't wake.
#[test]
fn an_access_that_wakes_nothing_calls_at_once() {
    for (armed, end) in [(None, 1_000), (Some(200), 1_000), (Some(50), 120)] {
        for write in [false, true] {
            let mut bus = with(&[output(WATCHED, 1)]);
            bus.end_run_at(ps(end));
            if let Some(delay) = armed {
                arm(&mut bus, ACTOR, 100, delay);
            }
            touch(&mut bus, word(WATCHED), write, 200);
            assert_eq!(bus.state().log, [Caught(2, 200)], "{armed:?} {write}");
        }
    }
}

/// A master whose own wake-up was the last at the instant has had its turn there: a reaction of it at the same instant
/// finds it caught up through the instant.
#[test]
fn a_master_has_had_its_turn_at_its_own_wake_up() {
    let mut bus = board();
    bus.state_mut().sets[0] = vec![output(RAM, 1)];
    arm(&mut bus, FIRST, 100, 0);
    wake(&mut bus, 100);
    arm(&mut bus, FIRST, 200, 300);
    bus.state_mut().log.clear();
    wake(&mut bus, 500);
    bus.drive(|toy| flip(&mut toy.host, LINE));
    let expected = [Caught(0, 500), Woke(0, 500), Caught(0, 500)];
    assert_eq!(bus.state().log, expected);
}

/// At the start nothing has had its turn past instant 0: a reaction at 1 ps of a master that set its range at 0 finds it
/// caught up to 1 ps before.
#[test]
fn nothing_has_had_its_turn_before_the_first_wake_up() {
    let mut bus = board();
    bus.state_mut().sets[0] = vec![output(RAM, 1)];
    arm(&mut bus, FIRST, 0, 0);
    wake(&mut bus, 0);
    bus.advance(ps(1));
    bus.drive(|toy| flip(&mut toy.host, LINE));
    assert_eq!(bus.state().log, [Woke(0, 0), Caught(0, 0)]);
}

/// The instant up to which the last master is caught up before the transfer of the one before it in the list, which wakes
/// at 150 ps, after the core's access at 200 ps that `passes` the wake-up.
fn caught_after(bus: &mut Bus<Board>, passes: impl FnOnce(&mut Bus<Board>)) -> Vec<Event> {
    arm(bus, ACTOR, 100, 50);
    passes(bus);
    bus.state_mut().log.clear();
    bus.state_mut().step = Some(Step::Read(word(RAM)));
    wake(bus, 200);
    core::mem::take(&mut bus.state_mut().log)
}

/// An access on a page with no range, which passes a wake-up in a run that goes on and wakes nothing, marks no turn: the
/// master that wakes after it, at the earlier instant, comes before the lazy one's unit of that instant.
#[test]
fn an_access_beside_every_range_marks_no_turn() {
    for write in [false, true] {
        let mut bus = with(&[output(RAM, 1)]);
        let log = caught_after(&mut bus, |bus| touch(bus, word(BESIDE), write, 200));
        assert_eq!(log, [Woke(1, 150), Caught(2, 149)], "{write}");
    }
}

/// Nor does an access of a register that ends no run, past the run's end, where it wakes nothing.
#[test]
fn an_access_of_a_register_that_ends_no_run_marks_no_turn() {
    let mut bus = with(&[output(RAM, 1)]);
    bus.end_run_at(ps(120));
    let log = caught_after(&mut bus, |bus| touch(bus, word(FIRST), false, 200));
    assert_eq!(log, [Woke(1, 150), Caught(2, 149)]);
}

/// The quick access of a page with a range and no window leaves the access whole, so that the general one calls the
/// interceptor before its bus fault; of a page with neither it answers the fault.
#[test]
fn a_quick_access_leaves_a_page_with_a_range_and_no_window() {
    let mut bus = with(&[output(GAP, 1)]);
    for (addr, left) in [(GAP, true), (GAP + 0x400, false)] {
        let (whole, fault) = (Err(General::Whole), Ok(Err(BusFault::new())));
        let (read, write) = if left {
            (whole, Err(General::Whole))
        } else {
            (fault, Ok(Err(BusFault::new())))
        };
        assert_eq!(bus.read_quick(word(addr), || ps(200)), read, "{addr:x}");
        assert_eq!(bus.write_quick(word(addr), 1, || ps(200)), write);
    }
    assert_eq!(bus.state().log, []);
}

/// The quick access of a master's register leaves it whole only where that master has an interceptor and any range
/// stands.
#[test]
fn a_quick_access_finishes_at_the_registers_that_nothing_catches_up() {
    for (ranges, finished) in [
        (&[][..], [true, true, true]),
        (&[output(RAM, 1)], [false, true, false]),
    ] {
        let mut bus = with(ranges);
        let registers = [FIRST, ACTOR, LAST].map(word);
        let read = registers.map(|one| bus.read_quick(one, || ps(200)).is_ok());
        assert_eq!(read, finished, "{ranges:?}");
        // The write sets the slot past the run's end, so that it leaves nothing either.
        bus.end_run_at(ps(300));
        let write = registers.map(|one| bus.write_quick(one, 200, || ps(200)).is_ok());
        assert_eq!(write, finished, "{ranges:?}");
    }
}

/// Code meets an output where one of its bytes lies in a range whose reads call; never an input.
#[test]
fn code_meets_an_output_to_the_byte() {
    use Width::{W8, W16, W32};
    let bus = with(&[output(RAM + 0x10, 4)]);
    for (offset, width, meets) in [
        (0, W32, false),
        (0xC, W32, false),
        (0xF, W8, false),
        (0xF, W16, true),
        (0x10, W8, true),
        (0x10, W32, true),
        (0x1F, W8, true),
        (0x20, W8, false),
    ] {
        let met = Code::meets_output(&bus, RAM + offset, width);
        assert_eq!(met, meets, "{offset:#x} {width:?}");
    }
    let bus = with(&[input(RAM + 0x10, 4)]);
    assert!(!Code::meets_output(&bus, RAM + 0x10, W32));
}

/// What a catch-up's store and load of `width` at `addr` answer, and the bytes that the bus notes as stored for the
/// engine.
fn moved(
    addr: u32,
    width: Width,
) -> (
    Result<(), BusFault>,
    Result<u32, BusFault>,
    core::ops::Range<u64>,
) {
    let mut bus = with(&[output(RAM + 0x80, 1)]);
    bus.state_mut().moves = Some((addr, width));
    bus.wake(ps(200));
    let (stored, loaded) = bus.state().moved[0];
    let [_, late] = bus.take_outputs();
    (stored, loaded, late)
}

/// The bytes at a target's edges are its own, whatever lies on the next page or beside it on its page; the bus notes the
/// bytes written and no others. A value that starts in a target and ends past it, in the next one's bytes, is a bus
/// fault, and nothing is noted.
#[test]
fn a_catch_up_s_bytes_end_with_their_target() {
    use Width::{W8, W16, W32};
    for (addr, width, value) in [
        (RAM + 0x20, W32, 0xA1B2_C3D4),
        (RAM + 0x3FF, W8, 0xD4),
        (WATCHED, W8, 0xD4),
        (WATCHED, W16, 0xC3D4),
        (SMALL + 15, W8, 0xD4),
        (BESIDE, W8, 0xD4),
    ] {
        let start = u64::from(addr);
        let bytes = start..start + u64::from(width.bytes());
        assert_eq!(moved(addr, width), (Ok(()), Ok(value), bytes), "{addr:x}");
    }
    let fault = BusFault::new();
    for (addr, width) in [
        (RAM + 0x3FD, W32),
        (RAM + 0x3FF, W16),
        (SMALL + 13, W32),
        (SMALL + 15, W16),
    ] {
        let answers = (Err(fault), Err(fault), 0..0);
        assert_eq!(moved(addr, width), answers, "{addr:x}");
    }
}

/// A copy to one byte above its input goes byte by byte, each read as the last one left it, so that the first byte
/// fills the output; onto itself it changes nothing.
#[test]
fn a_copy_one_byte_up_fills_with_the_first_byte() {
    for (to, expected) in [(RAM + 1, [5, 5, 5, 5, 5, 6]), (RAM, [5, 1, 2, 3, 4, 6])] {
        let mut bus = with(&[output(RAM + 0x80, 1)]);
        let ram = bus.view_mut(RAM).expect("the RAM");
        ram[..6].copy_from_slice(&[5, 1, 2, 3, 4, 6]);
        bus.state_mut().copies = Some((RAM, to, 4));
        bus.wake(ps(200));
        let ram = bus.view(RAM).expect("the RAM");
        assert_eq!(ram[..6], expected, "{to:x}");
    }
}

/// A line that a master's wake-up moves changes at the wake-up's instant, the bus's now.
#[test]
fn a_master_s_line_changes_at_its_wake_up_s_instant() {
    let mut bus = board();
    arm(&mut bus, ACTOR, 100, 400);
    wake(&mut bus, 600);
    let change = Change {
        at: ps(500),
        before: Digital::LOW,
        after: Digital::HIGH,
    };
    assert_eq!(bus.state().inputs[3].last(), change);
    assert_eq!(bus.now(), ps(500));
}

/// The release of a range over three pages leaves the mark of the one in the middle, where another range stands, and of no
/// other (`marks-are-the-ranges`).
#[test]
fn a_release_leaves_the_marks_of_the_pages_shared_alone() {
    let (long, middle) = (output(RAM, 0x300), output(WATCHED, 1));
    let mut bus = with(&[long, middle]);
    let marked = |bus: &mut Bus<Board>| {
        [RAM, GAP].map(|addr| bus.read_quick(word(addr), || ps(200)) == Err(General::Whole))
    };
    assert_eq!(marked(&mut bus), [true, true]);
    bus.state_mut().releases[2] = vec![long];
    arm(&mut bus, LAST, 300, 0);
    wake(&mut bus, 300);
    bus.end_run_at(Instant::MAX);
    assert_eq!(marked(&mut bus), [false, false]);
    bus.state_mut().log.clear();
    touch(&mut bus, word(WATCHED), false, 400);
    assert_eq!(bus.state().log, [Caught(2, 400)]);
}
