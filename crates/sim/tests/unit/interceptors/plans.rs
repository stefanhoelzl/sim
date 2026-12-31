//! `Transfers` by hand: which plans run lazily and where, the ranges set for each, conflicts in both orders, the instants
//! of the units on clocks whose edges don't lie on whole picoseconds, what a catch-up moves, and the plans that no master
//! may make. A master of four channels does in the callback of its register what the test asks for.

use core::ops::Range;

use sim::memory::{
    Bus, BusFault, Bytes, Chip, Connection, Consumer, Interceptor, Master, Model, ModelId,
    Producer, Shape, Target, TransferPlan, Transfers, View, Width,
};
use sim::signal::{Digital, Input, Outputs};
use sim::time::{Clock, CycleAt, Freq, Instant};

use super::toy::{
    self, Plain, Regs, STORES_TWO, every, flash, low, memory, plain, ps, word, words,
};

/// Plain bytes; two memories side by side; a flash; plain bytes beside a word whose read is computed; plain bytes of a
/// target with a model, with a master, that a connection leads to, and that one comes from.
const RAM: u32 = 0x1000;
const LOW: u32 = 0x2000;
const HIGH: u32 = 0x2100;
const FLASH: u32 = 0x3000;
const COMPUTED: u32 = 0x4000;
const MODEL: u32 = 0x5000;
const MASTER: u32 = 0x5100;
const CONSUMER: u32 = 0x5200;
const PRODUCER: u32 = 0x5300;
/// The registers of the master of four channels, of another like it, and of one with no interceptor.
const DMA: u32 = 0x6000;
const OTHER: u32 = 0x6100;
const UNLISTED: u32 = 0x6200;

/// A plan that owns its ranges.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    inputs: Vec<Range<u64>>,
    outputs: Vec<Range<u64>>,
    units: u32,
    pace: Option<Clock>,
    copies: bool,
}

impl Plan {
    /// The copy of `units` words from `from` to `to`, one every 100 ps from 1 100 ps on.
    fn copy(from: u32, to: u32, units: u32) -> Self {
        Self {
            inputs: vec![words(from, units)],
            outputs: vec![words(to, units)],
            units,
            pace: Some(every(1_100, 100)),
            copies: true,
        }
    }

    /// The same with no pace.
    fn eager(from: u32, to: u32, units: u32) -> Self {
        Self {
            pace: None,
            ..Self::copy(from, to, units)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Start(usize, Plan),
    End(usize),
    /// It sets its slot.
    Wake(u64),
}

/// A master of four channels: what it does at the next write of its register, and what that answered, a start 1 where it
/// is lazy; the units that its transform was asked for, and whether the transform faults.
#[derive(Clone, Debug, Default, PartialEq)]
struct Dma {
    transfers: Transfers<4>,
    acts: Vec<Act>,
    answers: Vec<u32>,
    made: Vec<(usize, Range<u32>)>,
    faults: bool,
}

impl Dma {
    fn act(&mut self, view: &mut View<'_>) {
        for act in self.acts.drain(..) {
            match act {
                Act::Start(n, plan) => {
                    let plan = TransferPlan {
                        inputs: &plan.inputs,
                        outputs: &plan.outputs,
                        units: plan.units,
                        pace: plan.pace,
                        copies: plan.copies,
                    };
                    let lazy = self.transfers.start(view, n, &plan);
                    assert_eq!(lazy, self.transfers.is_lazy(n));
                    self.answers.push(lazy.into());
                }
                Act::End(n) => self.answers.push(self.transfers.end(view, n)),
                Act::Wake(at) => view.wake_at(Some(ps(at))),
            }
        }
    }

    /// The transform stores the number of each unit at the word of the RAM's second half that its channel and it name.
    fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
        let (made, faults) = (&mut self.made, self.faults);
        self.transfers.catch_up(bytes, through, |n, units, bytes| {
            made.push((n, units.clone()));
            let to = if faults { FLASH } else { RAM + 0x200 };
            let channel = u32::try_from(n).expect("a channel");
            units
                .into_iter()
                .try_for_each(|k| bytes.store(to + 0x40 * channel + 4 * k, Width::W32, 0x100 + k))
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    dmas: [Dma; 3],
    line: Outputs<Digital, 1>,
    input: Input<Digital>,
}

/// The producer's output, its line.
struct FromProducer;

impl Producer<Board> for FromProducer {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PRODUCER));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.line;
}

struct Wire;

impl Consumer<Board> for Wire {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(CONSUMER));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.input;
}

/// The registers of the master `K` at `base`: a write does what is asked, a read answers the units moved of channel 0.
const fn registers<const K: usize>(base: u32) -> Target<Toy> {
    Target {
        base,
        shape: Shape::of::<Regs<4>>(),
        read: |toy, _, _| Ok(toy.dmas[K].transfers.moved(0)),
        write: |toy, view, _, _| {
            toy.dmas[K].act(view);
            Ok(())
        },
    }
}

const fn idle(target: u32) -> Master<Toy> {
    Master {
        target,
        wake: |_, _, _| None,
        answer: |_, _, _, _| None,
    }
}

const fn interceptor<const K: usize>(target: u32) -> Interceptor<Toy> {
    Interceptor {
        target,
        catch_up: |toy, bytes, through| toy.dmas[K].catch_up(bytes, through),
    }
}

/// 64 bytes, the last word's read computed.
struct Computed;

impl sim::memory::MemoryView for Computed {
    const SIZE: u32 = 64;
    const BACKED: u32 = 64;
    const RANGES: &'static [sim::memory::CallbackRange] = &[sim::memory::CallbackRange {
        start: 60,
        end: 64,
        read: true,
        write: false,
    }];

    fn read(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        _: sim::memory::Access,
    ) -> Result<u32, BusFault> {
        Ok(7)
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        _: sim::memory::Access,
        _: u32,
    ) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

struct Board;

impl Chip for Board {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        plain::<_, 0x400>(RAM),
        plain::<_, 0x100>(LOW),
        plain::<_, 0x100>(HIGH),
        flash::<_, 64, STORES_TWO>(FLASH),
        Target {
            base: COMPUTED,
            shape: Shape::of::<Computed>(),
            read: |_, view, access| sim::memory::read(&mut Computed, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Computed, view, access, value),
        },
        plain::<_, 64>(MODEL),
        plain::<_, 64>(MASTER),
        plain::<_, 64>(CONSUMER),
        plain::<_, 64>(PRODUCER),
        registers::<0>(DMA),
        registers::<1>(OTHER),
        registers::<2>(UNLISTED),
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<FromProducer, 0, Wire>()];
    const MODELS: &'static [Model<Toy>] = &[Model::at(&[MODEL], |_, _, _| {})];
    const MASTERS: &'static [Master<Toy>] = &[idle(MASTER), idle(DMA), idle(OTHER), idle(UNLISTED)];
    const INTERCEPTORS: &'static [Interceptor<Toy>] =
        &[interceptor::<0>(DMA), interceptor::<1>(OTHER)];
}

/// The board, each word of the RAM its number.
fn board() -> Bus<Board> {
    let mut bus = Bus::new(Toy {
        dmas: Default::default(),
        line: Outputs::new([Digital::LOW]),
        input: low(),
    });
    toy::fill(&mut bus, RAM, |k| k);
    toy::fill(&mut bus, FLASH, |k| 0xF00 + k);
    bus
}

/// The acts of the master at `base` at the instant `now`: what they answered.
fn act(bus: &mut Bus<Board>, (base, now): (u32, u64), acts: &[Act]) -> Vec<u32> {
    let k = [DMA, OTHER, UNLISTED].iter().position(|&dma| dma == base);
    let k = k.expect("a master");
    bus.state_mut().dmas[k].acts = acts.to_vec();
    bus.write(word(base), 0, || ps(now)).expect("the register");
    core::mem::take(&mut bus.state_mut().dmas[k].answers)
}

/// The start of `plan` on channel `n` of the first master at 1 000 ps: whether it runs lazily.
fn start(bus: &mut Bus<Board>, n: usize, plan: Plan) -> bool {
    act(bus, (DMA, 1_000), &[Act::Start(n, plan)]) == [1]
}

/// Which channels of the first master run lazily.
fn lazy(bus: &Bus<Board>) -> [bool; 4] {
    core::array::from_fn(|n| bus.state().dmas[0].transfers.is_lazy(n))
}

/// Each range as an input, with an output in the RAM, and as an output, with an input there: whether the transfer is
/// lazy.
#[test]
fn an_input_and_an_output_lie_in_plain_bytes() {
    for (name, range, reads, writes) in [
        ("plain bytes", words(LOW, 4), true, true),
        ("up to the last", words(LOW + 0xF0, 4), true, true),
        ("a whole target", words(LOW, 64), true, true),
        ("over two memories", words(HIGH - 8, 4), false, false),
        ("no target", words(0x9000, 4), false, false),
        ("past 2^32", 1 << 32..(1 << 32) + 16, false, false),
        ("no byte", words(LOW, 0), false, false),
        ("a flash", words(FLASH + 4, 4), true, false),
        ("beside a computed word", words(COMPUTED, 4), false, false),
        ("a model's bytes", words(MODEL, 4), false, false),
        ("a master's bytes", words(MASTER, 4), false, false),
        ("a consumer's bytes", words(CONSUMER, 4), false, false),
        ("a producer's bytes", words(PRODUCER, 4), false, false),
        ("the registers", words(DMA, 1), false, false),
    ] {
        let of = |inputs: Range<u64>, outputs: Range<u64>| Plan {
            inputs: vec![inputs],
            outputs: vec![outputs],
            copies: false,
            ..Plan::copy(RAM, RAM + 0x40, 4)
        };
        let input = start(&mut board(), 0, of(range.clone(), words(RAM, 4)));
        let output = start(&mut board(), 0, of(words(RAM, 4), range));
        assert_eq!((input, output), (reads, writes), "{name}");
    }
}

/// Four ranges of one plan each count: any of them out of plain bytes makes it eager.
#[test]
fn every_range_of_a_plan_counts() {
    let good = [LOW, LOW + 0x20, HIGH, HIGH + 0x20].map(|base| words(base, 4));
    let plan = |ranges: &[Range<u64>]| Plan {
        inputs: ranges[..2].to_vec(),
        outputs: ranges[2..].to_vec(),
        copies: false,
        ..Plan::copy(RAM, RAM, 4)
    };
    assert!(start(&mut board(), 0, plan(&good)));
    for k in 0..4 {
        let mut ranges = good.clone();
        ranges[k] = words(MODEL, 4);
        assert!(!start(&mut board(), 0, plan(&ranges)), "range {k}");
    }
    // An output alone, as a fill's.
    let fill = Plan {
        inputs: vec![],
        ..plan(&good)
    };
    assert!(start(&mut board(), 0, fill));
}

/// With no pace, one whose first edge lies past the last instant, or no unit, a transfer is eager.
#[test]
fn a_transfer_with_no_known_instant_is_eager() {
    assert!(start(&mut board(), 0, Plan::copy(RAM, LOW, 4)));
    assert!(!start(&mut board(), 0, Plan::eager(RAM, LOW, 4)));
    let past = Clock::new(Freq::MIN, Instant::MAX).renumbered(CycleAt::new(1));
    let late = Plan {
        pace: Some(past),
        ..Plan::copy(RAM, LOW, 4)
    };
    assert_eq!(past.edge(CycleAt::ZERO), None);
    assert!(!start(&mut board(), 0, late));
    let none = Plan {
        units: 0,
        ..Plan::copy(RAM, LOW, 4)
    };
    assert!(!start(&mut board(), 0, none));
}

/// The master of a view that no interceptor stands for runs every transfer eagerly: one that the chip doesn't list, and a
/// model's test's, whose views have a slot and none.
#[test]
fn a_master_that_nothing_moves_for_is_eager() {
    let mut bus = board();
    let starts = [Act::Start(0, Plan::copy(RAM, LOW, 4))];
    assert_eq!(act(&mut bus, (UNLISTED, 1_000), &starts), [0]);
    let (mut bytes, mut slot) = ([0; 64], None);
    let plan = TransferPlan {
        inputs: &[words(0, 4)],
        outputs: &[words(16, 4)],
        units: 4,
        pace: Some(every(100, 100)),
        copies: true,
    };
    let mut transfers = Transfers::<1>::default();
    assert!(!transfers.start(&mut View::with_wake(&mut bytes, &mut slot), 0, &plan));
    let mut view = View::of(&mut bytes);
    assert!(!transfers.start(&mut view, 0, &plan));
    assert_eq!((transfers.end(&mut view, 0), transfers.moved(0)), (0, 0));
    // A view with no slot has no range to release.
    view.release(toy::output(0, 1));
}

/// The copy of four units whose inputs and outputs are the ranges given, each its first address and its bytes; and the same
/// by the master's transform.
fn copy_of(inputs: &[(u64, u64)], outputs: &[(u64, u64)]) -> [Plan; 2] {
    let ranges = |of: &[(u64, u64)]| of.iter().map(|&(start, len)| start..start + len).collect();
    [true, false].map(|copies| Plan {
        inputs: ranges(inputs),
        outputs: ranges(outputs),
        copies,
        ..Plan::copy(RAM, LOW, 4)
    })
}

/// A copy has one input and one output of equal length, a multiple of its units, and an output that doesn't start inside
/// the first unit it reads. The master's transform has no such rule.
#[test]
fn a_copy_whose_ranges_don_t_fit_is_eager() {
    let (from, to, more) = ((RAM.into(), 16), (LOW.into(), 16), (HIGH.into(), 16));
    for (name, inputs, outputs, lazy) in [
        ("equal", &[from][..], &[to][..], true),
        ("no input", &[], &[to], false),
        ("no output", &[from], &[], false),
        ("two inputs", &[from, more], &[to], false),
        ("two outputs", &[from], &[to, more], false),
        ("a longer output", &[from], &[(0x2000, 20)], false),
        ("a shorter output", &[from], &[(0x2000, 12)], false),
        ("bytes to spare", &[(0x1000, 18)], &[(0x2000, 18)], false),
        ("half a byte a unit", &[(0x1000, 2)], &[(0x2000, 2)], false),
        ("a byte a unit", &[(0x1000, 4)], &[(0x2000, 4)], true),
        ("onto itself", &[from], &[from], true),
        ("a byte above", &[from], &[(0x1001, 16)], false),
        (
            "a byte less than a unit above",
            &[from],
            &[(0x1003, 16)],
            false,
        ),
        ("a unit above", &[from], &[(0x1004, 16)], true),
        ("a byte below", &[(0x1001, 16)], &[from], true),
    ] {
        let [copy, transform] = copy_of(inputs, outputs);
        assert_eq!(start(&mut board(), 0, copy), lazy, "{name}");
        assert!(start(&mut board(), 0, transform), "{name}");
    }
    let backwards = Plan {
        inputs: vec![Range {
            start: 4112,
            end: 4096,
        }],
        ..Plan::copy(RAM, LOW, 4)
    };
    assert!(!start(&mut board(), 0, backwards));
    let past = Plan {
        outputs: vec![Range {
            start: 1 << 32,
            end: (1 << 32) + 16,
        }],
        ..Plan::copy(RAM, LOW, 4)
    };
    assert!(!start(&mut board(), 0, past));
}

/// How many bytes from the start of the target at `base`, of `len`, lie below the ranges of reads and of writes.
fn free(bus: &Bus<Board>, base: u32, len: u32) -> [u32; 2] {
    [false, true].map(|write| bus.free((base, len), write))
}

/// The ranges set: an output's reads and writes, an input's writes, and all of a flash, whose write callback may change
/// any of its bytes; the end releases them.
#[test]
fn an_output_is_a_range_of_both_kinds_and_an_input_one_of_writes() {
    let mut bus = board();
    assert!(start(&mut bus, 0, Plan::copy(RAM + 0x10, LOW + 0x20, 4)));
    assert!(start(&mut bus, 1, Plan::copy(FLASH + 8, LOW + 0x80, 2)));
    assert_eq!(free(&bus, RAM, 0x400), [0x400, 0x10]);
    assert_eq!(free(&bus, LOW, 0x100), [0x20, 0x20]);
    assert_eq!(free(&bus, FLASH, 64), [64, 0]);
    act(&mut bus, (DMA, 1_010), &[Act::End(0)]);
    assert_eq!(free(&bus, RAM, 0x400), [0x400; 2]);
    assert_eq!(free(&bus, LOW, 0x100), [0x80, 0x80]);
    act(&mut bus, (DMA, 1_020), &[Act::End(1)]);
    assert!(!bus.has_ranges());
}

/// A second transfer beside a lazy one of the master, and the same two in the other order: both go on eagerly where one
/// writes a byte that the other reaches, and stay lazy where they share bytes that both read, or lie beside each other.
#[test]
fn two_transfers_in_conflict_run_eagerly() {
    let first = Plan::copy(RAM, RAM + 0x40, 4);
    for (name, second, conflicts) in [
        ("apart", Plan::copy(RAM + 0x80, RAM + 0xC0, 4), false),
        ("one input", Plan::copy(RAM, RAM + 0xC0, 4), false),
        ("beside", Plan::copy(RAM + 0x10, RAM + 0x50, 4), false),
        ("before", Plan::copy(RAM + 0x80, RAM + 0x30, 4), false),
        (
            "reads the output's last word",
            Plan::copy(RAM + 0x4C, RAM + 0xC0, 4),
            true,
        ),
        (
            "reads its first",
            Plan::copy(RAM + 0x34, RAM + 0xC0, 4),
            true,
        ),
        (
            "writes the output",
            Plan::copy(RAM + 0x80, RAM + 0x4C, 4),
            true,
        ),
        (
            "writes the input",
            Plan::copy(RAM + 0x80, RAM + 0xC, 4),
            true,
        ),
    ] {
        for [one, two] in [[&first, &second], [&second, &first]] {
            let mut bus = board();
            assert!(start(&mut bus, 2, one.clone()), "{name}");
            assert_eq!(start(&mut bus, 0, two.clone()), !conflicts, "{name}");
            assert_eq!(lazy(&bus), [!conflicts, false, !conflicts, false], "{name}");
            assert_eq!(bus.has_ranges(), !conflicts, "{name}");
        }
        // Beside an eager one, which stays eager.
        let eager = Plan {
            pace: None,
            ..second.clone()
        };
        let mut bus = board();
        start(&mut bus, 0, eager.clone());
        assert_eq!(start(&mut bus, 1, first.clone()), !conflicts, "{name}");
        let mut bus = board();
        start(&mut bus, 1, first.clone());
        assert!(!start(&mut bus, 0, eager), "{name}");
        assert_eq!(lazy(&bus)[1], !conflicts, "{name}");
    }
}

/// A flash counts whole where it is read lazily: an eager transfer that programs another word of it conflicts, whichever
/// starts first, since the write callback changes two words.
#[test]
fn a_flash_s_input_conflicts_with_a_write_anywhere_in_it() {
    let (reads, programs) = (Plan::copy(FLASH, LOW, 2), Plan::eager(RAM, FLASH + 0x20, 2));
    let mut bus = board();
    assert!(start(&mut bus, 0, reads.clone()));
    assert!(!start(&mut bus, 1, programs.clone()));
    assert_eq!(lazy(&bus), [false; 4]);
    let mut bus = board();
    assert!(!start(&mut bus, 1, programs));
    assert!(!start(&mut bus, 0, reads.clone()));
    // Two that read it are both lazy.
    let mut bus = board();
    assert!(start(&mut bus, 0, reads));
    assert!(start(&mut bus, 1, Plan::copy(FLASH + 8, HIGH, 2)));
}

/// Another master's lazy transfer: what its units would meet makes this one eager, the other's output read or written and
/// its input written; not a byte that both read.
#[test]
fn another_master_s_range_makes_a_transfer_eager() {
    for (name, plan, is_lazy) in [
        ("reads its input", Plan::copy(RAM, HIGH, 4), true),
        ("reads its output", Plan::copy(LOW, HIGH, 4), false),
        ("writes its output", Plan::copy(RAM + 0x40, LOW, 4), false),
        ("writes its input", Plan::copy(RAM + 0x40, RAM, 4), false),
    ] {
        let mut bus = board();
        let other = [Act::Start(0, Plan::copy(RAM, LOW, 4))];
        assert_eq!(act(&mut bus, (OTHER, 1_000), &other), [1]);
        assert_eq!(start(&mut bus, 0, plan), is_lazy, "{name}");
        assert!(bus.state().dmas[1].transfers.is_lazy(0), "{name}");
    }
}

/// A transfer that a second one makes eager keeps its count until its end, which answers it once; a start in its place
/// begins at 0.
#[test]
fn the_count_of_a_transfer_stands_until_its_end() {
    let mut bus = board();
    assert!(start(&mut bus, 0, Plan::copy(RAM, LOW, 8)));
    bus.wake(ps(1_250));
    assert_eq!(bus.read(word(DMA), || ps(1_350)).expect("the count").0, 3);
    let conflict = Act::Start(1, Plan::eager(RAM + 0x80, LOW, 1));
    act(&mut bus, (DMA, 1_350), &[conflict]);
    bus.wake(ps(1_800));
    assert_eq!(bus.state().dmas[0].transfers.moved(0), 3);
    let ends = act(&mut bus, (DMA, 1_800), &[Act::End(0), Act::End(0)]);
    assert_eq!(ends, [3, 0]);
    // The words from the fourth on aren't moved.
    assert_eq!(memory(&bus, LOW)[..5], [0, 1, 2, 0, 0]);
    let again = |to| Act::Start(2, Plan::copy(RAM, to, 8));
    let two = [Act::End(1), again(HIGH), again(HIGH + 0x40), Act::End(2)];
    assert_eq!(act(&mut bus, (DMA, 1_050), &two), [0, 1, 1, 0]);
    assert!(!bus.has_ranges());
}

/// Unit k is made at edge k: not 1 ps before it, on clocks of 48 MHz and 32.768 kHz, whose edges fall between
/// picoseconds, and of 160 MHz, from any first edge and at any divisor.
#[test]
fn a_unit_is_made_at_its_edge_and_not_before() {
    for hz in [48_000_000, 32_768, 160_000_000] {
        let clock = Clock::new(Freq::from_hz(hz).expect("a frequency"), ps(0));
        for (first, divisor) in [(1, 1), (1, 3), (2, 7), (5, 2), (59, 11), (100, 64)] {
            let divisor = core::num::NonZeroU64::new(divisor).expect("a divisor");
            let pace = clock.divided(divisor, CycleAt::new(first));
            let mut bus = board();
            let plan = Plan {
                pace: Some(pace),
                ..Plan::copy(RAM, LOW, 40)
            };
            assert_eq!(act(&mut bus, (DMA, 1), &[Act::Start(0, plan)]), [1]);
            for unit in 0..40 {
                let cycle = first + divisor.get() * u64::from(unit);
                let edge = clock.edge(CycleAt::new(cycle)).expect("an instant");
                let moved = |bus: &Bus<Board>| bus.state().dmas[0].transfers.moved(0);
                bus.wake(ps(edge.as_ps() - 1));
                assert_eq!(moved(&bus), unit, "{hz} Hz, edge {cycle}, 1 ps before");
                bus.wake(edge);
                assert_eq!(moved(&bus), unit + 1, "{hz} Hz, edge {cycle}");
            }
            // None comes after the last.
            bus.wake(Instant::MAX);
            assert_eq!(bus.state().dmas[0].transfers.moved(0), 40);
        }
    }
}

/// The units go to the transform in their order, each call after the last one's, none twice, channel by channel; a
/// catch-up with nothing due, also at an earlier instant, calls nothing; a copy never asks it.
#[test]
fn a_catch_up_makes_the_units_after_the_last_ones() {
    let mut bus = board();
    let transform = |n: u32| Plan {
        inputs: vec![],
        outputs: vec![words(RAM + 0x200 + 0x40 * n, 8)],
        copies: false,
        ..Plan::copy(RAM, LOW, 8)
    };
    let starts = [
        Act::Start(3, transform(3)),
        Act::Start(1, transform(1)),
        Act::Start(0, Plan::copy(RAM, LOW, 8)),
    ];
    assert_eq!(act(&mut bus, (DMA, 1_000), &starts), [1, 1, 1]);
    for through in [1_050, 1_100, 1_099, 1_100, 1_450, 1_200, 5_000, 6_000] {
        bus.wake(ps(through));
    }
    let made = [
        (1, 0..1),
        (3, 0..1),
        (1, 1..4),
        (3, 1..4),
        (1, 4..8),
        (3, 4..8),
    ];
    assert_eq!(bus.state().dmas[0].made, made);
    let numbers: Vec<u32> = (0x100..0x108).collect();
    assert_eq!(memory(&bus, RAM)[0x90..0x98], numbers);
    assert_eq!(memory(&bus, RAM)[0xB0..0xB8], numbers);
    assert_eq!(memory(&bus, LOW)[..9], [0, 1, 2, 3, 4, 5, 6, 7, 0]);
}

/// A copy whose output overlaps its input moves as its units would: a word on, each word takes the first one's value; a
/// word back, the words shift; in any cut.
#[test]
fn a_copy_that_overlaps_itself_goes_unit_by_unit() {
    for cut in [1_100, 1_300, 1_550, 1_900] {
        let mut bus = board();
        assert!(start(&mut bus, 0, Plan::copy(RAM + 0x10, RAM + 0x14, 6)));
        assert!(start(&mut bus, 1, Plan::copy(RAM + 0x44, RAM + 0x40, 6)));
        assert!(start(&mut bus, 2, Plan::copy(RAM + 0x80, RAM + 0x88, 6)));
        bus.wake(ps(cut));
        bus.wake(ps(2_000));
        let ram = memory(&bus, RAM);
        assert_eq!(ram[3..12], [3, 4, 4, 4, 4, 4, 4, 4, 11], "cut at {cut}");
        assert_eq!(ram[15..24], [15, 17, 18, 19, 20, 21, 22, 22, 23]);
        assert_eq!(ram[32..41], [32, 33, 32, 33, 32, 33, 32, 33, 40]);
    }
}

/// A look that passes a wake-up of the master in a run that goes on moves no unit from its instant on: what the master
/// does there comes first. Its own wake-up at the instant then finds them moved.
#[test]
fn a_catch_up_stops_before_the_master_s_own_wake_up() {
    let mut bus = board();
    let acts = [Act::Start(0, Plan::copy(RAM, LOW, 8)), Act::Wake(1_300)];
    act(&mut bus, (DMA, 1_000), &acts);
    let moved = |bus: &Bus<Board>| bus.state().dmas[0].transfers.moved(0);
    let look = |bus: &mut Bus<Board>, now| bus.read(word(LOW), || ps(now)).expect("the RAM");
    look(&mut bus, 1_299);
    assert_eq!(moved(&bus), 2);
    look(&mut bus, 1_600);
    assert_eq!(moved(&bus), 2);
    bus.wake(ps(1_300));
    assert_eq!(moved(&bus), 3);
    look(&mut bus, 1_600);
    assert_eq!(moved(&bus), 6);
}

/// A plan of five ranges.
#[test]
#[should_panic(expected = "a transfer has at most 4 ranges")]
fn a_plan_of_five_ranges_panics() {
    let plan = Plan {
        inputs: vec![words(RAM, 1); 4],
        ..Plan::eager(RAM, LOW, 1)
    };
    start(&mut board(), 0, plan);
}

/// A channel that the master doesn't have, at each function.
#[test]
#[should_panic(expected = "a master names one of its channels")]
fn a_start_of_a_channel_past_the_last_panics() {
    start(&mut board(), 4, Plan::eager(RAM, LOW, 1));
}

#[test]
#[should_panic(expected = "a master names one of its channels")]
fn an_end_of_a_channel_past_the_last_panics() {
    act(&mut board(), (DMA, 1_000), &[Act::End(4)]);
}

#[test]
#[should_panic(expected = "a master names one of its channels")]
fn a_question_about_a_channel_past_the_last_panics() {
    let _ = Transfers::<2>::default().is_lazy(2);
}

#[test]
#[should_panic(expected = "index out of bounds")]
fn the_count_of_a_channel_past_the_last_panics() {
    let _ = Transfers::<2>::default().moved(2);
}

/// A transform that leaves plain bytes: its fault isn't dropped.
#[test]
#[should_panic(expected = "the units of a lazy transfer lie in its ranges")]
fn a_transform_that_faults_panics() {
    let mut bus = board();
    bus.state_mut().dmas[0].faults = true;
    let plan = Plan {
        copies: false,
        ..Plan::copy(RAM, LOW, 4)
    };
    assert!(start(&mut bus, 0, plan));
    bus.wake(ps(1_100));
}

/// The targets' shapes are their models' (`shape-is-the-model-s`).
#[test]
fn each_plain_target_is_plain() {
    assert_eq!(Board::TARGETS[5].shape, Shape::of::<Plain<64>>());
    assert_eq!(Board::TARGETS[4].shape, Shape::of::<Computed>());
}
