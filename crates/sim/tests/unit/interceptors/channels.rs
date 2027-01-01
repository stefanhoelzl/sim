//! `Transfers` at the edges of its channels and of its plans (specs/architecture/interceptors.md, "Lazy transfers"): a
//! master of 64 channels, a plan of no unit and of one, an input beside two callback ranges, and what a start in place
//! of a transfer and an end leave.

use core::ops::Range;

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Interceptor, Master, MemoryView, Shape, Target,
    TransferPlan, Transfers, View, Width,
};

use super::toy::{Regs, every, memory, plain, ps, word, words};

const RAM: u32 = 0x1000;
const OUT: u32 = 0x2000;
const MIXED: u32 = 0x3000;
const DMA: u32 = 0x4000;

/// A plan's input, its units, and whether it is a copy; its output lies at [`OUT`], a word a unit, and its units are
/// made every 100 ps from 1 100 ps on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plan {
    from: u32,
    units: u32,
    copies: bool,
}

/// What the master does at the next write of its register.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Start(usize, Plan),
    End(usize),
}

/// A master of 64 channels: what it does next, and what that answered, a start 1 where it is lazy.
#[derive(Clone, Debug, Default, PartialEq)]
struct Dma {
    transfers: Transfers<64>,
    act: Option<Act>,
    answer: u32,
}

impl Dma {
    fn act(&mut self, view: &mut View<'_>) {
        match self.act.take() {
            Some(Act::Start(n, plan)) => {
                let plan = TransferPlan {
                    inputs: &[words(plan.from, 4)],
                    outputs: &[words(OUT, 4)],
                    units: plan.units,
                    pace: Some(every(1_100, 100)),
                    copies: plan.copies,
                };
                self.answer = self.transfers.start(view, n, &plan).into();
            }
            Some(Act::End(n)) => self.answer = self.transfers.end(view, n),
            None => {}
        }
    }
}

/// 32 bytes: a word whose writes alone run a callback, one whose reads do, and plain ones.
struct Mixed;

impl MemoryView for Mixed {
    const SIZE: u32 = 32;
    const BACKED: u32 = 32;
    const RANGES: &'static [CallbackRange] = &[
        CallbackRange {
            start: 0,
            end: 4,
            read: false,
            write: true,
        },
        CallbackRange {
            start: 4,
            end: 8,
            read: true,
            write: false,
        },
    ];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(7)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

struct Board;

impl Chip for Board {
    type State = Dma;
    const TARGETS: &'static [Target<Dma>] = &[
        plain::<_, 0x400>(RAM),
        plain::<_, 0x400>(OUT),
        Target {
            base: MIXED,
            shape: Shape::of::<Mixed>(),
            read: |_, view, access| sim::memory::read(&mut Mixed, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Mixed, view, access, value),
        },
        Target {
            base: DMA,
            shape: Shape::of::<Regs<4>>(),
            read: |_, _, _| Ok(0),
            write: |dma, view, _, _| {
                dma.act(view);
                Ok(())
            },
        },
    ];
    const MASTERS: &'static [Master<Dma>] = &[Master {
        target: DMA,
        wake: |_, _, _| None,
        answer: |_, _, _, _| None,
    }];
    const INTERCEPTORS: &'static [Interceptor<Dma>] = &[Interceptor {
        target: DMA,
        catch_up: |dma, bytes, through| {
            let transform = |_, _: Range<u32>, _: &mut sim::memory::Bytes<'_>| Ok(());
            dma.transfers.catch_up(bytes, through, transform);
        },
    }];
}

/// The bus, each word of the RAM its number from 1 on.
fn board() -> Bus<Board> {
    let mut bus = Bus::new(Dma::default());
    super::toy::fill(&mut bus, RAM, |k| k + 1);
    bus
}

/// The answer of the master's `act` at `now`.
fn act(bus: &mut Bus<Board>, now: u64, act: Act) -> u32 {
    bus.state_mut().act = Some(act);
    bus.write(word(DMA), 0, || ps(now)).expect("the register");
    bus.state().answer
}

/// The copy of four words.
const COPY: Plan = Plan {
    from: RAM,
    units: 4,
    copies: true,
};

/// The last of 64 channels is one as the first: its transfer runs lazily, and a catch-up moves its units.
#[test]
fn each_of_64_channels_moves_its_units() {
    for n in [0, 62, 63] {
        let mut bus = board();
        assert_eq!(act(&mut bus, 1_000, Act::Start(n, COPY)), 1);
        bus.wake(ps(1_200));
        assert_eq!(bus.state().transfers.moved(n), 2, "channel {n}");
        assert_eq!(memory(&bus, OUT)[..3], [1, 2, 0], "channel {n}");
        assert_eq!(act(&mut bus, 1_300, Act::End(n)), 3, "channel {n}");
    }
}

/// A transfer without a unit is eager, one that the master's transform makes as a copy; one of a single unit is lazy.
#[test]
fn a_transfer_is_lazy_from_one_unit_on() {
    for copies in [true, false] {
        for (units, lazy) in [(0, 0), (1, 1), (2, 1)] {
            let plan = Plan {
                units,
                copies,
                ..COPY
            };
            let started = act(&mut board(), 1_000, Act::Start(0, plan));
            assert_eq!(started, lazy, "{plan:?}");
        }
    }
}

/// An input is eager in a target where any callback is of reads, also beside one of writes, and though its own bytes have
/// none.
#[test]
fn an_input_beside_a_callback_of_reads_is_eager() {
    let plan = Plan {
        from: MIXED + 0x10,
        ..COPY
    };
    assert_eq!(act(&mut board(), 1_000, Act::Start(0, plan)), 0);
}

/// A start in place of a transfer that moved units begins at 0, as `Transfers::moved` and the end say.
#[test]
fn a_start_in_place_of_a_transfer_begins_at_0() {
    let mut bus = board();
    act(&mut bus, 1_000, Act::Start(5, COPY));
    bus.wake(ps(1_200));
    assert_eq!(bus.state().transfers.moved(5), 2);
    let eager = Plan { units: 0, ..COPY };
    assert_eq!(act(&mut bus, 1_200, Act::Start(5, eager)), 0);
    assert_eq!(bus.state().transfers.moved(5), 0);
    assert_eq!(act(&mut bus, 1_200, Act::End(5)), 0);
}

/// At first no channel runs, and an end leaves nothing of its transfer: the transfers equal those of a master that
/// started none, so that two buses in the same state are equal.
#[test]
fn an_end_leaves_the_transfers_as_at_first() {
    let fresh = Transfers::<64>::default();
    assert!((0..64).all(|n| !fresh.is_lazy(n) && fresh.moved(n) == 0));
    for n in [0, 9] {
        let mut bus = board();
        act(&mut bus, 1_000, Act::Start(n, COPY));
        assert_ne!(bus.state().transfers, fresh);
        act(&mut bus, 1_400, Act::End(n));
        assert_eq!(bus.state().transfers, fresh, "channel {n}");
    }
    assert_eq!(board().fetch(RAM, Width::W32), Ok(1));
}
