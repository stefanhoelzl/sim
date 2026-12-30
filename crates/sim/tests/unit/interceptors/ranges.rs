//! A range by hand: which accesses call its interceptor, to the byte; its set and its release; pages of two ranges, of
//! no target, and of a clone; what a catch-up's bytes answer; and what none of it allocates.

use sim::Transfers;
use sim::memory::{
    Access, AddressRange, Bus, BusFault, Bytes, CallbackRange, Chip, Connect, Connection,
    Interceptor, Master, MemoryView, Shape, Step, Target, Transfer, View, WakeUntil, Width,
};
use sim::signal::{Input, Level, Output};
use sim::time::{Instant, SimDuration};
use sim_test_support::allocations;

use super::toy::{Regs, STORES, at, flash, flip, input, low, output, plain, ps, word};

/// Two pages of plain bytes; then on one page a small memory, a window with a computed word between plain ones, and a
/// flash, side by side; the registers of the master with an interceptor, and of one with none.
const RAM: u32 = 0x1000;
const SMALL: u32 = 0x2000;
const COMPUTED: u32 = 0x2010;
const FLASH: u32 = 0x2020;
const DMA: u32 = 0x3000;
const BARE: u32 = 0x3100;
/// A page that no window touches, and the last page of the space, which a window fills.
const GAP: u32 = 0x9000;
const TOP: u32 = 0xFFFF_FC00;

/// What a master does at a wake-up.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Add(AddressRange),
    Drop(AddressRange),
    Make(Step),
    /// It moves its line, which goes to the core and to the other master.
    Line,
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    /// What the masters do at the next wake-up, and the range that the first one's reaction adds.
    acts: Vec<Act>,
    adds: Option<AddressRange>,
    /// The instants up to which the bus caught the first master up, and the answers to the masters' transfers.
    caught: Vec<u64>,
    answers: Vec<Result<u32, BusFault>>,
    /// What each catch-up reads and writes, and the answers.
    loads: Vec<(u32, Width)>,
    stores: Vec<(u32, Width)>,
    loaded: Vec<Result<u32, BusFault>>,
    stored: Vec<Result<(), BusFault>>,
    line: Output<Level>,
    core: Input<Level>,
    other: Input<Level>,
}

impl Toy {
    /// The acts up to a transfer.
    fn act(&mut self, view: &mut View<'_>) -> Option<Step> {
        while !self.acts.is_empty() {
            match self.acts.remove(0) {
                Act::Add(range) => view.intercept(range),
                Act::Drop(range) => view.release(range),
                Act::Make(step) => return Some(step),
                Act::Line => flip(&mut self.line),
            }
        }
        None
    }

    fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
        self.caught.push(through.as_ps());
        for &(addr, width) in &self.loads {
            self.loaded.push(bytes.load(addr, width));
        }
        for &(addr, width) in &self.stores {
            self.stored.push(bytes.store(addr, width, 0xA1B2_C3D4));
        }
    }
}

/// Four words, the third computed by a callback of reads alone.
struct Computed;

impl MemoryView for Computed {
    const SIZE: u32 = 16;
    const BACKED: u32 = 12;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 8,
        end: 16,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(7)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

/// The registers at `base`: a write wakes their master that many picoseconds later.
const fn registers(base: u32) -> Target<Toy> {
    Target {
        base,
        shape: Shape::of::<Regs<0x100>>(),
        read: |_, _, _| Ok(0),
        write: |_, view, access, delay| {
            view.wake_at(Some(at(&access) + SimDuration::from_ps(delay.into())));
            Ok(())
        },
    }
}

const fn master(target: u32) -> Master<Toy> {
    Master {
        target,
        wake: |toy, view, _| toy.act(view),
        answer: |toy, view, _, got| {
            toy.answers.push(got);
            toy.act(view)
        },
    }
}

/// The second master's line into the core, and into the first master, whose reaction adds a range.
struct ToCore;
struct ToMaster;

impl Connect<Board> for ToCore {
    type Value = Level;
    const FROM: Option<u32> = Some(BARE);
    const OUTPUT: fn(&Toy) -> &Output<Level> = |toy| &toy.line;
    const INPUT: fn(&mut Toy) -> &mut Input<Level> = |toy| &mut toy.core;
}

impl Connect<Board> for ToMaster {
    type Value = Level;
    const FROM: Option<u32> = Some(BARE);
    const TO: Option<u32> = Some(DMA);
    const OUTPUT: fn(&Toy) -> &Output<Level> = |toy| &toy.line;
    const INPUT: fn(&mut Toy) -> &mut Input<Level> = |toy| &mut toy.other;
    const REACTION: fn(&mut Toy, &mut View<'_>, sim::signal::Change<Level>) =
        |toy, view, _| toy.adds.iter().for_each(|&range| view.intercept(range));
}

struct Board;

impl Chip for Board {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        plain::<_, 0x800>(RAM),
        plain::<_, 16>(SMALL),
        Target {
            base: COMPUTED,
            shape: Shape::of::<Computed>(),
            read: |_, view, access| sim::memory::read(&mut Computed, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Computed, view, access, value),
        },
        flash::<_, 16, STORES>(FLASH),
        registers(DMA),
        registers(BARE),
        plain::<_, 0x400>(TOP),
    ];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<ToCore>(), Connection::of::<ToMaster>()];
    const MASTERS: &'static [Master<Toy>] = &[master(DMA), master(BARE)];
    const INTERCEPTORS: &'static [Interceptor<Toy>] = &[Interceptor {
        target: DMA,
        catch_up: Toy::catch_up,
    }];
}

fn board() -> Bus<Board> {
    Bus::new(Toy {
        acts: vec![],
        adds: None,
        caught: vec![],
        answers: vec![],
        loads: vec![],
        stores: vec![],
        loaded: vec![],
        stored: vec![],
        line: Output::new(Level::Low),
        core: low(),
        other: low(),
    })
}

/// The master whose registers lie at `base` wakes at `now` for `acts`; no host code goes on after it.
fn wake(bus: &mut Bus<Board>, base: u32, now: u64, acts: &[Act]) {
    bus.state_mut().acts = acts.to_vec();
    bus.write(word(base), 0, || ps(now)).expect("a register");
    bus.wake_each(ps(now), WakeUntil::Due, |_| ());
    bus.state_mut().caught.clear();
}

/// A bus with `ranges`, set at 100 ps.
fn with(ranges: &[AddressRange]) -> Bus<Board> {
    let mut bus = board();
    let acts: Vec<Act> = ranges.iter().copied().map(Act::Add).collect();
    wake(&mut bus, DMA, 100, &acts);
    bus
}

/// The instants up to which `act` had the first master caught up.
fn caught(bus: &mut Bus<Board>, act: impl FnOnce(&mut Bus<Board>)) -> Vec<u64> {
    bus.state_mut().caught.clear();
    act(bus);
    core::mem::take(&mut bus.state_mut().caught)
}

/// How often a core's access of `transfer` at 250 ps, a write where `write`, called the interceptor.
fn calls(bus: &mut Bus<Board>, transfer: Transfer, write: bool) -> usize {
    let caught = caught(bus, |bus| {
        let _ = if write {
            bus.write(transfer, 0, || ps(250)).map(|_| 0)
        } else {
            bus.read(transfer, || ps(250)).map(|(value, _)| value)
        };
    });
    assert!(caught.iter().all(|&through| through == 250));
    caught.len()
}

/// The ranges of the edges' tests: 16 bytes over a page's end, for the kinds given.
fn over_a_page(read: bool, write: bool) -> AddressRange {
    AddressRange {
        read,
        write,
        ..output(RAM + 0x3F8, 4)
    }
}

/// Every aligned access of each width from 16 bytes before to 16 bytes past a range over a page's end: it calls the
/// interceptor once where they share a byte and the range is of its kind.
#[test]
fn an_access_calls_where_it_shares_a_byte_with_a_range_of_its_kind() {
    for (read, write) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut bus = with(&[over_a_page(read, write)]);
        let (first, past) = (RAM + 0x3F8, RAM + 0x408);
        let transfers = (first - 16..past + 16).flat_map(|addr| {
            [Width::W8, Width::W16, Width::W32].map(|width| Transfer::new(addr, width))
        });
        for transfer in transfers.flatten() {
            let addr = transfer.addr();
            let shares = addr < past && first < addr + transfer.width().bytes();
            let seen = [false, true].map(|writes| calls(&mut bus, transfer, writes));
            let expected = [read, write].map(|kind| usize::from(shares && kind));
            assert_eq!(seen, expected, "{transfer:x?}");
        }
    }
}

/// A word split over a range's first byte: two of its transfers lie before it, and the one in it calls once.
#[test]
fn a_split_access_calls_once_for_each_transfer_in_the_range() {
    let mut bus = with(&[output(RAM + 0x10, 4)]);
    for (addr, expected) in [
        (RAM + 0x0C, 0),
        (RAM + 0x0D, 1),
        (RAM + 0x0E, 1),
        (RAM + 0x11, 3),
        (RAM + 0x1F, 1),
        (RAM + 0x20, 0),
    ] {
        let caught = caught(&mut bus, |bus| {
            Transfers::split(addr, Width::W32)
                .write(0, |transfer, value| bus.write(transfer, value, || ps(250)))
                .expect("plain bytes");
        });
        assert_eq!(caught, vec![250; expected], "{addr:x}");
    }
}

/// An access on a page that no window touches calls the interceptor and faults: the core's, and a master's. One on the
/// last page of the space reaches its bytes.
#[test]
fn a_range_may_lie_where_no_target_does() {
    let mut bus = with(&[output(GAP, 1), output(TOP + 0x3FC, 1)]);
    let gap = caught(&mut bus, |bus| {
        assert_eq!(bus.read(word(GAP), || ps(250)), Err(BusFault::new()));
        assert_eq!(bus.write(word(GAP), 1, || ps(260)), Err(BusFault::new()));
        assert_eq!(bus.read(word(GAP + 4), || ps(270)), Err(BusFault::new()));
    });
    assert_eq!(gap, [250, 260]);
    // A slot due before the access is no reason to wait there: a gap wakes nothing.
    let overdue = caught(&mut bus, |bus| {
        bus.write(word(BARE), 1, || ps(270)).expect("a register");
        assert_eq!(bus.read(word(GAP), || ps(275)), Err(BusFault::new()));
        bus.wake_each(ps(275), WakeUntil::Due, |_| ());
    });
    assert_eq!(overdue, [275]);
    let top = caught(&mut bus, |bus| {
        assert_eq!(bus.read(word(TOP + 0x3FC), || ps(280)), Ok((0, None)));
    });
    assert_eq!(top, [280]);
    let by_master = caught(&mut bus, |bus| {
        bus.state_mut().acts = vec![Act::Make(Step::Read(word(GAP)))];
        bus.write(word(BARE), 0, || ps(300)).expect("a register");
        bus.wake_each(ps(300), WakeUntil::Due, |_| ());
    });
    assert_eq!(by_master, [300]);
    assert_eq!(bus.state().answers, [Err(BusFault::new())]);
}

/// The quick access of a marked page leaves the access whole, with nothing done; beside it, it finishes.
#[test]
fn a_quick_access_leaves_a_page_with_a_range() {
    let mut bus = with(&[output(RAM, 1)]);
    let quick = caught(&mut bus, |bus| {
        assert!(bus.read_quick(word(RAM + 0x80), || ps(250)).is_err());
        assert!(bus.write_quick(word(RAM + 0x80), 1, || ps(250)).is_err());
        assert!(bus.read_quick(word(RAM + 0x400), || ps(250)).is_ok());
        assert!(bus.write_quick(word(RAM + 0x400), 1, || ps(250)).is_ok());
    });
    assert_eq!(quick, []);
    assert_eq!(bus.fetch(RAM + 0x80, Width::W32), Ok(0));
}

/// A release takes one range equal to its own away, and none where only the kinds or an end differ; what stays on the
/// page still calls, and the last one's release ends that.
#[test]
fn a_release_takes_one_equal_range_away() {
    let (first, second) = (output(RAM, 1), output(RAM + 0x3FC, 2));
    let mut bus = with(&[first, second, first]);
    let ends = [RAM, RAM + 0x3FC, RAM + 0x400].map(word);
    let mut dropped = |range: AddressRange| {
        wake(&mut bus, DMA, 100, &[Act::Drop(range)]);
        ends.map(|transfer| calls(&mut bus, transfer, false))
    };
    assert_eq!(dropped(input(RAM, 1)), [1, 1, 1]);
    assert_eq!(dropped(output(RAM, 2)), [1, 1, 1]);
    assert_eq!(dropped(first), [1, 1, 1]);
    assert_eq!(dropped(first), [0, 1, 1]);
    assert_eq!(dropped(first), [0, 1, 1]);
    assert_eq!(dropped(second), [0, 0, 0]);
}

/// Whether an access of the kinds asked would call: by any range of either kind that shares a byte, the view's own; none
/// after its release, and none of a view with no slot, whose release takes nothing.
#[test]
fn a_view_asks_whether_an_access_would_call() {
    #[derive(Clone, Debug, PartialEq)]
    struct Asks(Vec<bool>);
    struct One;
    const RANGE: AddressRange = AddressRange {
        start: 0x1010,
        end: 0x1020,
        read: false,
        write: true,
    };
    impl Chip for One {
        type State = Asks;
        const TARGETS: &'static [Target<Asks>] = &[
            plain::<_, 0x100>(0x1000),
            Target {
                base: 0x2000,
                shape: Shape::of::<Regs<4>>(),
                read: |_, _, _| Ok(0),
                write: |asks, view, _, _| {
                    let ask = |view: &View<'_>, start, end, read, write| {
                        view.is_intercepted(AddressRange {
                            start,
                            end,
                            read,
                            write,
                        })
                    };
                    view.intercept(RANGE);
                    asks.0 = vec![
                        ask(view, 0x1000, 0x1010, true, true),
                        ask(view, 0x1000, 0x1011, true, true),
                        ask(view, 0x101F, 0x1030, false, true),
                        ask(view, 0x1020, 0x1030, true, true),
                        ask(view, 0x1010, 0x1020, true, false),
                    ];
                    view.release(RANGE);
                    asks.0.push(view.is_intercepted(RANGE));
                    Ok(())
                },
            },
        ];
        const MASTERS: &'static [Master<Asks>] = &[Master {
            target: 0x2000,
            wake: |_, _, _| None,
            answer: |_, _, _, _| None,
        }];
        const INTERCEPTORS: &'static [Interceptor<Asks>] = &[Interceptor {
            target: 0x2000,
            catch_up: |_, _, _| {},
        }];
    }
    let mut bus = Bus::<One>::new(Asks(vec![]));
    bus.write(word(0x2000), 0, || ps(100)).expect("a register");
    assert_eq!(bus.state().0, [false, true, true, false, false, false]);
    let mut bytes = [0; 4];
    let mut view = View::of(&mut bytes);
    view.release(RANGE);
    assert!(!view.is_intercepted(RANGE));
}

/// A clone has the ranges, and marks of its own: the original's release leaves them. Buses are equal by their ranges, in
/// whatever order these were set.
#[test]
fn a_clone_has_ranges_of_its_own_and_buses_compare_by_them() {
    let (a, b) = (output(RAM, 1), input(RAM + 0x700, 4));
    let mut bus = with(&[a, b]);
    let mut clone = bus.clone();
    assert_eq!(bus, clone);
    assert_eq!(bus, with(&[b, a]));
    wake(&mut bus, DMA, 100, &[Act::Drop(a), Act::Drop(b)]);
    assert_ne!(bus, clone);
    assert_eq!(bus, with(&[]));
    assert_eq!(calls(&mut bus, word(RAM), false), 0);
    assert_eq!(calls(&mut clone, word(RAM), false), 1);
    assert_eq!(calls(&mut clone, word(RAM + 0x700), true), 1);
}

/// While the master has a range, the bus catches it up where host code goes on, before its registers' callback, and
/// before its wake-up; without one, never.
#[test]
fn a_master_with_a_range_is_caught_up_before_its_own_functions() {
    let act = |bus: &mut Bus<Board>| {
        bus.wake(ps(200));
        bus.read(word(DMA), || ps(210)).expect("a register");
        bus.write(word(DMA), 5, || ps(220)).expect("a register");
        bus.wake_each(ps(230), WakeUntil::Due, |_| ());
    };
    assert_eq!(caught(&mut with(&[]), act), []);
    let mut bus = with(&[output(RAM, 1)]);
    assert_eq!(caught(&mut bus, act), [200, 210, 220, 225]);
}

/// A transfer of a master whose wake-up set the range doesn't call its own interceptor. One of a master that had a
/// line's reaction set the other's range in its wake-up calls the other's, from its next transfer on.
#[test]
fn a_range_set_in_a_wake_up_holds_for_its_next_transfer() {
    let read = Act::Make(Step::Read(word(RAM)));
    let mut bus = board();
    let own = caught(&mut bus, |bus| {
        bus.state_mut().acts = vec![Act::Add(output(RAM, 1)), read, read];
        bus.write(word(DMA), 0, || ps(100)).expect("a register");
        bus.wake_each(ps(100), WakeUntil::Due, |_| ());
    });
    assert_eq!(own, []);
    let mut bus = board();
    let other = caught(&mut bus, |bus| {
        bus.state_mut().adds = Some(output(RAM, 1));
        bus.state_mut().acts = vec![read, Act::Line, read];
        bus.write(word(BARE), 0, || ps(100)).expect("a register");
        bus.wake_each(ps(100), WakeUntil::Due, |_| ());
    });
    assert_eq!(other.len(), 1);
}

/// A sleeping core's wake-ups end after the instant that changed its input, where a range stands too; the wake-ups after
/// it wait.
#[test]
fn the_wake_ups_beside_a_sleeping_core_end_at_its_input() {
    for ranges in [&[][..], &[output(RAM, 1)]] {
        let mut bus = with(ranges);
        bus.state_mut().acts = vec![Act::Line];
        for (base, delay) in [(BARE, 100), (DMA, 200)] {
            bus.write(word(base), delay, || ps(1_000))
                .expect("a register");
        }
        let reached = bus.wake_each(ps(1_300), WakeUntil::CoreInput, |_| ());
        assert_eq!((reached, bus.head()), (ps(1_100), Some(ps(1_200))));
        let reached = bus.wake_each(ps(1_300), WakeUntil::CoreInput, |_| ());
        assert_eq!((reached, bus.head()), (ps(1_300), None));
    }
}

/// What a catch-up's bytes answer, by address: plain bytes at any alignment, also on a page that window edges split; a
/// fault where a callback of the direction runs, past the bytes, over a window's end, and in a gap.
#[test]
fn a_catch_up_s_bytes_are_the_plain_ones() {
    use Width::{W8, W16, W32};
    // The address and the width; then whether a load and a store reach bytes.
    let table = [
        (RAM, W32, true, true),
        (RAM + 0x3FE, W32, true, true),
        (RAM + 0x7FF, W8, true, true),
        (RAM + 0x7FE, W32, false, false),
        (RAM - 4, W32, false, false),
        (SMALL, W32, true, true),
        (SMALL + 13, W16, true, true),
        (SMALL + 14, W32, false, false),
        (COMPUTED + 4, W32, true, true),
        (COMPUTED + 6, W32, false, false),
        (COMPUTED + 8, W32, false, false),
        (COMPUTED + 12, W8, false, false),
        (FLASH, W32, true, false),
        (FLASH + 0x10, W8, false, false),
        (DMA, W32, false, false),
        (GAP, W32, false, false),
        (TOP + 0x3FC, W32, true, true),
        (TOP + 0x3FE, W32, false, false),
    ];
    for (addr, width, loads, stores) in table {
        let mut bus = with(&[output(RAM, 1)]);
        bus.state_mut().stores = vec![(addr, width)];
        bus.wake(ps(200));
        bus.state_mut().stores.clear();
        bus.state_mut().loads = vec![(addr, width)];
        bus.wake(ps(200));
        let state = bus.state();
        let stored = if stores { Ok(()) } else { Err(BusFault::new()) };
        assert_eq!(state.stored, [stored], "{addr:x} {width:?}");
        let value = if stores {
            0xA1B2_C3D4 & (u32::MAX >> (32 - 8 * width.bytes()))
        } else {
            0
        };
        let loaded = if loads {
            Ok(value)
        } else {
            Err(BusFault::new())
        };
        assert_eq!(state.loaded, [loaded], "{addr:x} {width:?}");
        // The bus shows the same bytes.
        if stores && bus.fetch(addr, width).is_ok() {
            assert_eq!(bus.fetch(addr, width), Ok(value));
        }
    }
}

/// Once warm, while a range stands, nothing allocates: a set and a release beside it; the walk of an access in the range,
/// and on its page; and the catch-ups before the access, before the master's callbacks and its wake-up, and where host
/// code goes on.
#[test]
fn sets_releases_and_walks_allocate_nothing() {
    let mut bus = with(&[output(RAM, 1)]);
    let (first, second) = (output(RAM, 4), input(RAM + 0x3FC, 4));
    let round = [
        Act::Add(first),
        Act::Add(second),
        Act::Make(Step::Read(word(RAM))),
        Act::Drop(first),
        Act::Drop(second),
    ];
    let mut rounds = |count: usize| {
        let state = bus.state_mut();
        state.acts = Vec::with_capacity(round.len());
        state.caught = Vec::with_capacity(8 * count);
        state.answers = Vec::with_capacity(count);
        let counted = allocations(|| {
            for _ in 0..count {
                bus.state_mut().acts.extend(round);
                bus.write(word(DMA), 0, || ps(100)).expect("the register");
                bus.wake(ps(100));
                let words = [RAM, RAM + 0x20, DMA].map(word);
                assert_eq!(
                    words.map(|one| bus.read(one, || ps(100)).is_ok()),
                    [true; 3]
                );
            }
        });
        // Before the register's write, the wake-up, host code, the read in the range, and the register's read.
        assert_eq!(bus.state().caught, vec![100; 5 * count]);
        counted
    };
    rounds(1);
    assert_eq!(rounds(500), 0);
}

/// A range of no byte.
#[test]
#[should_panic(expected = "an interceptor's range holds an address")]
fn an_empty_range_panics() {
    with(&[AddressRange {
        end: RAM.into(),
        ..output(RAM, 1)
    }]);
}

/// A master with no interceptor.
#[test]
#[should_panic(expected = "a view that sets a range is of an interceptor's target")]
fn a_range_of_a_master_with_no_interceptor_panics() {
    wake(&mut board(), BARE, 100, &[Act::Add(output(RAM, 1))]);
}

/// A view of a model's test.
#[test]
#[should_panic(expected = "a view that sets a range is of an interceptor's target")]
fn a_range_of_a_view_with_no_agenda_panics() {
    let (mut bytes, mut slot) = ([0; 4], None);
    View::with_wake(&mut bytes, &mut slot).intercept(output(RAM, 1));
}
