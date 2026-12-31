//! What the engine's limits follow (specs/architecture/access-site.md, "The limits of a chip that lists an
//! interceptor"): the bytes of a memory below the lowest range of a direction, `Bus::free`; the count of the sets and
//! the releases, `Bus::range_changes`; and the end of the core's run at a set, not at a release.

use sim::memory::{
    AddressRange, Bus, Chip, Interceptor, Master, Shape, Target, View, WakeUntil, Width,
};

use super::toy::{Regs, at, input, output, plain, ps, word};

const RAM: u32 = 0x1000;
const LEN: u32 = 0x400;
/// The master's registers.
const DMA: u32 = 0x2000;

/// What a write of the master's registers, or its wake-up, does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Set(AddressRange),
    Release(AddressRange),
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
struct Toy(Act);

impl Toy {
    fn act(&self, view: &mut View<'_>) {
        match self.0 {
            Act::Set(range) => view.intercept(range),
            Act::Release(range) => view.release(range),
            Act::Nothing => {}
        }
    }
}

/// The registers at `base`: a write of 0 does the act there and then, and sets no slot; one of another value wakes the
/// master at its instant, which does it.
const fn registers(base: u32) -> Target<Toy> {
    Target {
        base,
        shape: Shape::of::<Regs<0x100>>(),
        read: |_, _, _| Ok(0),
        write: |toy, view, access, value| {
            if value == 0 {
                toy.act(view);
            } else {
                view.wake_at(Some(at(&access)));
            }
            Ok(())
        },
    }
}

const fn master(target: u32) -> Master<Toy> {
    Master {
        target,
        wake: |toy, view, _| {
            toy.act(view);
            None
        },
        answer: |_, _, _, _| None,
    }
}

struct Board;

impl Chip for Board {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        plain::<_, LEN>(RAM),
        registers(DMA),
        plain::<_, 0x400>(0xFFFF_FC00),
    ];
    const MASTERS: &'static [Master<Toy>] = &[master(DMA)];
    const INTERCEPTORS: &'static [Interceptor<Toy>] = &[Interceptor {
        target: DMA,
        catch_up: |_, _, _| {},
    }];
}

/// A chip that lists none.
struct Unlisted;

impl Chip for Unlisted {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = Board::TARGETS;
    const MASTERS: &'static [Master<Toy>] = Board::MASTERS;
}

/// The master does `act` in a wake-up at 100 ps, between two runs.
fn wakes(bus: &mut Bus<Board>, act: Act) {
    bus.state_mut().0 = act;
    bus.write(word(DMA), 1, || ps(100)).expect("a register");
    bus.wake_each(ps(100), WakeUntil::Due, |_| ());
}

/// A bus with `ranges`.
fn with(ranges: &[AddressRange]) -> Bus<Board> {
    let mut bus = Bus::new(Toy(Act::Nothing));
    for &range in ranges {
        wakes(&mut bus, Act::Set(range));
    }
    bus
}

/// The free bytes of the RAM, for reads and for writes.
fn free(bus: &Bus<Board>) -> [u32; 2] {
    [false, true].map(|write| bus.free((RAM, LEN), write))
}

fn range(start: u64, end: u64, (read, write): (bool, bool)) -> AddressRange {
    AddressRange {
        start,
        end,
        read,
        write,
    }
}

/// Up to the range's start where a byte of the memory lies in it, 0 where it starts before the memory; every byte where
/// it ends at the memory's start or starts at its end.
#[test]
fn the_free_bytes_end_at_the_range_s_start() {
    let (ram, end) = (u64::from(RAM), u64::from(RAM + LEN));
    for (start, past, expected) in [
        (ram, ram + 4, 0),
        (ram + 1, ram + 2, 1),
        (ram + 0x100, ram + 0x104, 0x100),
        (end - 1, end, LEN - 1),
        (end - 1, end + 0x100, LEN - 1),
        (ram - 4, ram + 1, 0),
        (ram - 4, end + 4, 0),
        (ram - 4, ram, LEN),
        (end, end + 4, LEN),
        (0, 1 << 32, 0),
    ] {
        let both = with(&[range(start, past, (true, true))]);
        assert_eq!(free(&both), [expected; 2], "{start:#x} to {past:#x}");
    }
    assert_eq!(free(&with(&[])), [LEN; 2]);
}

/// The last bytes of the space, whose end no `u32` holds.
#[test]
fn a_memory_may_end_with_the_space() {
    let top = (0xFFFF_FC00, 0x400);
    let bus = with(&[range(0xFFFF_FFFC, 1 << 32, (true, true))]);
    assert_eq!(bus.free(top, false), 0x3FC);
    assert_eq!(with(&[]).free(top, true), 0x400);
}

#[test]
fn a_range_bounds_its_own_directions_alone() {
    let at = u64::from(RAM) + 0x40;
    for (kinds, expected) in [
        ((true, false), [0x40, LEN]),
        ((false, true), [LEN, 0x40]),
        ((true, true), [0x40; 2]),
        ((false, false), [LEN; 2]),
    ] {
        let bus = with(&[range(at, at + 4, kinds)]);
        assert_eq!(free(&bus), expected, "{kinds:?}");
    }
}

/// The lowest of two ranges, in either order of their sets; and once the lower is released, the higher.
#[test]
fn the_lowest_range_counts_until_its_release() {
    let (low, high) = (input(RAM + 0x20, 4), output(RAM + 0x80, 4));
    for ranges in [[low, high], [high, low]] {
        let mut bus = with(&ranges);
        assert_eq!(free(&bus), [0x80, 0x20]);
        wakes(&mut bus, Act::Release(low));
        assert_eq!(free(&bus), [0x80; 2]);
        wakes(&mut bus, Act::Release(high));
        assert_eq!(free(&bus), [LEN; 2]);
    }
}

/// Each set and each release of a range counts, one that changes nothing doesn't; two buses compare by their ranges and
/// not by the count, which a clone keeps.
#[test]
fn a_set_and_a_release_count_and_equal_buses_may_have_other_counts() {
    let range = output(RAM, 4);
    let mut bus = with(&[]);
    assert_eq!(bus.range_changes(), 0);
    for (act, count) in [
        (Act::Set(range), 1),
        (Act::Release(output(RAM, 5)), 1),
        (Act::Release(range), 2),
        (Act::Release(range), 2),
        (Act::Nothing, 2),
    ] {
        wakes(&mut bus, act);
        assert_eq!(bus.range_changes(), count, "{act:?}");
    }
    assert_eq!(bus.clone().range_changes(), 2);
    let mut other = with(&[]);
    wakes(&mut other, Act::Nothing);
    assert_ne!(bus.range_changes(), other.range_changes());
    assert_eq!(bus, other);
}

/// Whether the write of the DMA's register that does `act` in its callback, at 250 ps in a run to 1 000 ps, ends the
/// run: by its answer, and by the bus's flag.
fn ends(bus: &mut Bus<Board>, act: Act) -> bool {
    bus.state_mut().0 = act;
    bus.end_run_at(ps(1_000));
    let change = bus.write(word(DMA), 0, || ps(250)).expect("a register");
    let by_answer = change.is_some_and(sim::memory::Change::ends_run);
    assert_eq!(bus.take_end(), by_answer);
    by_answer
}

/// A callback that sets a range and no slot ends the core's run; one that releases it, or does neither, doesn't. The
/// next run is free of it.
#[test]
fn a_set_ends_the_core_s_run_and_a_release_does_not() {
    let mut bus = with(&[]);
    let range = output(RAM, 4);
    assert!(ends(&mut bus, Act::Set(range)));
    assert!(!ends(&mut bus, Act::Nothing));
    assert!(!ends(&mut bus, Act::Release(range)));
    assert_eq!(free(&bus), [LEN; 2]);
}

/// Whether a chip lists one is a constant of its type.
#[test]
fn a_chip_knows_whether_it_lists_an_interceptor() {
    assert_eq!(
        [Bus::<Board>::INTERCEPTS, Bus::<Unlisted>::INTERCEPTS],
        [true, false]
    );
    let bus = Bus::<Unlisted>::new(Toy(Act::Nothing));
    assert_eq!((bus.range_changes(), bus.free((RAM, LEN), true)), (0, LEN));
    assert_eq!(bus.fetch(RAM, Width::W32), Ok(0));
}
