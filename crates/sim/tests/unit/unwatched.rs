//! A master's transfers into a memory that no model, no master, and no connection has (specs/architecture/masters.md,
//! "A master's wake-up"): the answer and the stores of each, one that the memory refuses among them, and of one that
//! meets a range. The transfers that reach translated code are `sim-model-cortex-m`'s `masters`, whose RAM is such a
//! memory.

use sim::memory::{
    Access, AddressRange, Bus, BusFault, CallbackRange, Chip, Interceptor, Master, MemoryView,
    Shape, Step, Target, Transfer, View, WakeUntil, Width,
};
use sim::time::Instant;

/// The two masters' registers, the second's with an interceptor; and the memory.
const DMA: u32 = 0x400;
const LAZY: u32 = 0x800;
const RAM: u32 = 0x1000;

/// The memory: 0x20 bytes. A write of the word at `REFUSES` stores it at `KEPT` and is refused, as is a read there; a
/// read of `WIDE` answers more than its width.
const KEPT: u32 = 0x10;
const REFUSES: u32 = 0x18;
const WIDE: u32 = 0x1C;

struct Memory;

impl MemoryView for Memory {
    const SIZE: u32 = 0x20;
    const BACKED: u32 = 0x20;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: REFUSES,
        end: 0x20,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        match access.offset() {
            WIDE => Ok(0xAABB_CCDD),
            _ => Err(BusFault::new()),
        }
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        _: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.store(KEPT, Width::W32, value)?;
        Err(BusFault::new())
    }
}

/// A master's registers.
struct Registers;

impl MemoryView for Registers {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }

    /// Wakes the master `value` picoseconds after instant 0.
    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        _: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(ps(value)));
        Ok(())
    }
}

/// The transfers that the first master makes, its answers, and the instants up to which the second was caught up.
#[derive(Clone, Debug, Default, PartialEq)]
struct Toy {
    steps: Vec<Step>,
    answers: Vec<Result<u32, BusFault>>,
    caught: Vec<Instant>,
}

impl Toy {
    fn next(&mut self) -> Option<Step> {
        (!self.steps.is_empty()).then(|| self.steps.remove(0))
    }
}

/// The target of the model `$model`, which has no state, at `$base`.
macro_rules! target {
    ($base:expr, $model:ident) => {
        Target {
            base: $base,
            shape: Shape::of::<$model>(),
            read: |_, view, access| sim::memory::read(&mut $model, view, access),
            write: |_, view, access, value| sim::memory::write(&mut $model, view, access, value),
        }
    };
}

struct Board;

impl Chip for Board {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        target!(DMA, Registers),
        target!(LAZY, Registers),
        target!(RAM, Memory),
    ];
    const MASTERS: &'static [Master<Toy>] = &[
        Master {
            target: DMA,
            wake: |toy, _, _| toy.next(),
            answer: |toy, _, _, answer| {
                toy.answers.push(answer);
                toy.next()
            },
        },
        // Its one wake-up sets a range on the memory's first word, both ways.
        Master {
            target: LAZY,
            wake: |_, view, _| {
                view.intercept(AddressRange {
                    start: RAM.into(),
                    end: u64::from(RAM) + 4,
                    read: true,
                    write: true,
                });
                None
            },
            answer: |_, _, _, _| None,
        },
    ];
    const INTERCEPTORS: &'static [Interceptor<Toy>] = &[Interceptor {
        target: LAZY,
        catch_up: |toy, _, through| toy.caught.push(through),
    }];
}

const fn ps(ps: u32) -> Instant {
    Instant::from_ps(ps as u64)
}

fn at(addr: u32, width: Width) -> Transfer {
    Transfer::new(addr, width).expect("an aligned transfer")
}

/// The bus whose first master makes `steps` at 200 ps, the range set at 100 ps where `range`; and the addresses that
/// each round of the wake-ups at 200 ps stored, none left out.
fn ran(steps: &[Step], range: bool) -> (Bus<Board>, Vec<(u64, u64)>) {
    let mut bus = Bus::<Board>::new(Toy {
        steps: steps.to_vec(),
        ..Toy::default()
    });
    for (base, delay) in [(DMA, 200), (LAZY, 100)]
        .into_iter()
        .take(1 + usize::from(range))
    {
        bus.write(at(base, Width::W32), delay, || ps(0))
            .expect("the register takes the write");
    }
    bus.wake_each(ps(199), WakeUntil::Due, |_| {});
    let mut stored = vec![];
    bus.wake_each(ps(200), WakeUntil::Due, |addresses| {
        stored.extend((!addresses.is_empty()).then_some((addresses.start, addresses.end)));
    });
    (bus, stored)
}

/// The word at `offset` of the memory.
fn word(bus: &Bus<Board>, offset: usize) -> u32 {
    let bytes = bus.view(RAM).expect("the memory has bytes");
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("four bytes"))
}

#[test]
fn a_write_stores_its_width_and_a_read_answers_its_width() {
    let steps = [
        Step::Write(at(RAM + 4, Width::W32), 0x1122_3344),
        Step::Write(at(RAM + 6, Width::W8), 0xFFFF_FF55),
        Step::Read(at(RAM + 4, Width::W32)),
        Step::Read(at(RAM + 6, Width::W16)),
        Step::Read(at(RAM + WIDE, Width::W16)),
    ];
    let (bus, stored) = ran(&steps, false);
    let ram = u64::from(RAM);
    assert_eq!(stored, [(ram + 4, ram + 8), (ram + 6, ram + 7)]);
    let answers = [0, 0, 0x1155_3344, 0x1155, 0xCCDD].map(Ok);
    assert_eq!(
        (word(&bus, 4), &bus.state().answers[..]),
        (0x1155_3344, &answers[..])
    );
}

/// A refused write answers a fault, and what it stored before is among the wake-up's stores; a refused read stores
/// nothing; and the master goes on after both.
#[test]
fn a_refusal_answers_a_fault_and_keeps_what_was_stored() {
    let steps = [
        Step::Write(at(RAM + REFUSES, Width::W32), 7),
        Step::Read(at(RAM + REFUSES, Width::W32)),
        Step::Read(at(RAM + KEPT, Width::W32)),
    ];
    let (bus, stored) = ran(&steps, false);
    let kept = u64::from(RAM + KEPT);
    assert_eq!(stored, [(kept, kept + 4)]);
    let fault = Err(BusFault::new());
    assert_eq!(bus.state().answers, [fault, fault, Ok(7)]);
}

/// A transfer into the range calls the other master's interceptor before it is made, up to its own instant's turn: the
/// other master's slot lies after the first's, so up to 1 ps before it. One past the range calls none.
#[test]
fn a_transfer_that_meets_a_range_calls_its_interceptor_first() {
    let steps = |offset| {
        [
            Step::Write(at(RAM + offset, Width::W32), 9),
            Step::Read(at(RAM + offset, Width::W32)),
        ]
    };
    for (offset, caught) in [(0, vec![ps(199); 2]), (4, vec![])] {
        let (bus, stored) = ran(&steps(offset), true);
        let at = u64::from(RAM + offset);
        assert_eq!(stored, [(at, at + 4)]);
        assert_eq!(bus.state().answers, [Ok(0), Ok(9)]);
        assert_eq!(bus.state().caught, caught, "at {offset}");
    }
    assert_eq!(ran(&steps(0), false).0.state().caught, []);
}

/// A transfer to an address that no window holds is refused and changes no input of the core: the wake-ups beside a sleeping
/// core go on past it to their bound, 300 ps, which is what they answer.
#[test]
fn a_transfer_to_no_window_doesn_t_end_a_sleeping_core_s_wake_ups() {
    let nowhere = at(0x9000, Width::W32);
    for step in [Step::Read(nowhere), Step::Write(nowhere, 1)] {
        let mut bus = Bus::<Board>::new(Toy {
            steps: vec![step],
            ..Toy::default()
        });
        bus.write(at(DMA, Width::W32), 200, || ps(0))
            .expect("the register takes the write");
        let reached = bus.wake_each(ps(300), WakeUntil::CoreInput, |_| {});
        let answers = &bus.state().answers[..];
        assert_eq!(
            (reached, answers),
            (ps(300), &[Err(BusFault::new())][..]),
            "{step:?}"
        );
    }
}
