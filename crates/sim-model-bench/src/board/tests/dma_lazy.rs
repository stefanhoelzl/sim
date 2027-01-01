//! `BenchDma`'s lazy transfers against its eager ones: the bench machine beside [`Eager`], the same machine that lists no
//! interceptor. Seeded operations, the same on every run, on four channels and the 2D unit, beside the core's accesses of
//! the buffers; then by hand which transfers are lazy, and each rule that the model keeps for them.

use sim::memory::{Bus, Chip, Transfer, WakeUntil, Width};
use sim_test_support::allocations;

use super::cases::Op::{M, R, S, W};
use super::cases::{OWN, Op, RAM, RAM4, descriptor, lines, run_on, start_at};
use super::{at, bus};
use crate::BenchMachine;
use crate::board::dma_2d::Unit;
use crate::board::{BENCH_PERIPHERALS, BenchCycle};
use crate::cpu_only::{FLASH, SRAM, SRAM_SIZE};
use crate::machine::Eager;

/// The channels 0 and 1, and the 2D unit, offsets from the window's base.
const D: u32 = 0xB000;
const D1: u32 = D + 0x20;
const UNIT: u32 = D + 0x100;
const COUNTER_CTRL: u32 = 0x1000;
const COUNTER_RELOAD: u32 = 0x1004;
/// The bytes of each memory that the seeds use.
const ARENA: u32 = 0x400;

/// The numbers of a seed: xorshift64.
struct Draws(u64);

impl Draws {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        u32::try_from(self.0 >> 32).expect("32 bits")
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    fn one_in(&mut self, n: u32) -> bool {
        self.below(n) == 0
    }

    /// An address of the arena, one in nine not a word's; one in `flash` in the flash.
    fn place(&mut self, flash: u32) -> u32 {
        let word = 4 * self.below(ARENA / 4);
        let at = word + if self.one_in(9) { self.below(4) } else { 0 };
        if self.one_in(flash) {
            FLASH + at
        } else {
            SRAM + at
        }
    }

    fn width(&mut self) -> Width {
        [Width::W8, Width::W16, Width::W32][self.below(3) as usize]
    }
}

/// A machine that a seed drives: its cycle, what each access answered, and how often a lazy transfer stood at one.
struct Driven<C: Chip<State = BenchMachine>> {
    bus: Bus<C>,
    now: u64,
    log: Vec<(u64, u32, Option<u32>)>,
    lazy: u32,
}

impl<C: Chip<State = BenchMachine>> Driven<C> {
    /// Goes on by `cycles`, as a core's loop does: it wakes, and no host code looks.
    fn wait(&mut self, cycles: u64) {
        self.now += cycles;
        self.bus.wake_each(at(self.now), WakeUntil::Due, |_| {});
    }

    fn write(&mut self, addr: u32, width: Width, value: u32) {
        if let Some(to) = Transfer::new(addr, width) {
            let done = self.bus.write(to, value, || at(self.now));
            self.log.push((self.now, addr, done.ok().map(|_| 0)));
        }
        self.wait(0);
        self.lazy += u32::from(self.bus.has_ranges());
    }

    fn read(&mut self, addr: u32, width: Width) {
        if let Some(from) = Transfer::new(addr, width) {
            let read = self.bus.read(from, || at(self.now));
            self.log
                .push((self.now, addr, read.ok().map(|(value, _)| value)));
        }
    }

    /// `value` written to the register at `offset`.
    fn set(&mut self, offset: u32, value: u32) {
        self.write(BENCH_PERIPHERALS + offset, Width::W32, value);
    }

    /// A start of the channel at `channel`: by software or at a counter's wraps, of a list, as a circle, with fixed
    /// addresses, seldom one that can't start.
    fn start(&mut self, d: &mut Draws, channel: u32) {
        let (from, to, n) = (d.place(4), d.place(40), d.below(41));
        let advances = match d.below(10) {
            0 => 0,
            1 => 1 << 7,
            _ => 3 << 7,
        };
        let list = d.one_in(6);
        if list {
            // Two descriptors, the second of which another channel's copy may write, or a list of one that loops.
            let first = SRAM + 4 * d.below(ARENA / 4 - 12);
            let second = if d.one_in(3) { first } else { first + 20 };
            let next = if d.one_in(3) { 0 } else { second };
            for (k, word) in (0..).zip([from, to, n, next, OWN, to, from, n, 0, OWN]) {
                self.write(first + 4 * k, Width::W32, word);
            }
            self.set(channel + 0x14, first);
        }
        for (register, value) in [(0x04, from), (0x08, to), (0x0C, n), (0x18, d.below(6))] {
            self.set(channel + register, value);
        }
        let paced = if d.one_in(5) {
            5 << 12 | d.below(4) << 16
        } else {
            0
        };
        let kind = u32::from(d.one_in(6)) << 5 | u32::from(list) << 6 | advances | d.below(3) << 9;
        self.set(channel, 1 | d.next() & 0x1E | kind | paced);
    }

    /// An operation of the 2D unit, seldom with lines that go backwards, half of them in place.
    fn operation(&mut self, d: &mut Draws) {
        let skip = |d: &mut Draws| {
            if d.one_in(12) {
                0_u32.wrapping_sub(d.below(9))
            } else {
                d.below(5)
            }
        };
        let (output, after) = (d.place(60), skip(d));
        let foreground = (d.place(3), skip(d));
        let background = if d.one_in(2) {
            (output, after)
        } else {
            (d.place(20), skip(d))
        };
        let formats = [0x400, 0, 0x700, 0x600][d.below(4) as usize];
        let area = d.below(9) << 16 | d.below(7);
        for (register, value) in [
            (0x08, area),
            (0x0C, foreground.0),
            (0x10, foreground.1),
            (0x14, background.0),
            (0x18, background.1),
            (0x1C, output),
            (0x20, after),
            (0x24, d.next()),
            (0x28, d.next()),
        ] {
            self.set(UNIT + register, value);
        }
        self.set(UNIT, 1 | d.next() & 6 | d.below(4) << 4 | formats);
    }

    /// One operation of the seed.
    fn step(&mut self, d: &mut Draws) {
        let longest = [5, 60, 600][d.below(9).saturating_sub(6).min(2) as usize];
        self.wait(d.below(longest).into());
        let channel = D + 0x20 * d.below(4);
        match d.below(20) {
            0..=4 => self.start(d, channel),
            5 => self.set(channel, 0),
            6 => self.set(channel + 0x10, d.below(32)),
            7 | 8 => self.operation(d),
            9 => self.set(UNIT + 4, 3),
            10 | 11 => {
                let (addr, width, value) = (d.place(5), d.width(), d.next());
                self.write(addr, width, value);
            }
            12..=15 => {
                let (addr, width) = (d.place(20), d.width());
                self.read(addr, width);
            }
            16 | 17 => self.read(BENCH_PERIPHERALS + channel + 4 * d.below(7), Width::W32),
            18 => self.read(BENCH_PERIPHERALS + UNIT + 4 * d.below(2), Width::W32),
            _ => {
                let lines = lines(&mut self.bus, self.now);
                self.log.push((self.now, 0, Some(lines)));
            }
        }
    }
}

/// The operations of `seed`, and every register at the end.
fn driven<C: Chip<State = BenchMachine>>(seed: u64) -> Driven<C> {
    let mut d = Draws(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut run = Driven::<C> {
        bus: bus(),
        now: 0,
        log: vec![],
        lazy: 0,
    };
    for base in [SRAM, FLASH] {
        let bytes = run.bus.view_mut(base).expect("a memory");
        let (words, _) = bytes[..ARENA as usize].as_chunks_mut();
        for word in words {
            *word = d.next().to_le_bytes();
        }
    }
    run.set(COUNTER_RELOAD, 5 + d.below(40));
    run.set(COUNTER_CTRL, 1);
    for _ in 0..120 {
        run.step(&mut d);
    }
    run.wait(700);
    for register in 0..0x4B {
        run.read(BENCH_PERIPHERALS + D + 4 * register, Width::W32);
    }
    run.bus.wake(at(run.now));
    run
}

/// How many seeds a test plays: few, so that each stays far under the watchdog's limit in the mutation run's build too.
const SEEDS: u64 = 2;

/// The seeds of `block`: every value read, the lines, the memories, and the events of the eager machine's.
fn lazy_as_eager(block: u64) {
    let mut lazy = 0;
    for seed in block * SEEDS + 1..=(block + 1) * SEEDS {
        let (run, eager) = (driven::<BenchMachine>(seed), driven::<Eager>(seed));
        let first = run.log.iter().zip(&eager.log).position(|(a, b)| a != b);
        let entries = first.map(|k| (k, run.log[k], eager.log[k]));
        assert_eq!(entries, None, "seed {seed}: lazy, eager");
        for base in [SRAM, FLASH] {
            // No transfer of a seed ends past twice the arena.
            let views = [run.bus.view(base), eager.bus.view(base)];
            let [lazy, eager] = views.map(|view| &view.expect("a memory")[..2 * ARENA as usize]);
            assert!(lazy == eager, "seed {seed}");
        }
        let events = |state: &BenchMachine| state.dma_events(at(run.now));
        assert_eq!(events(run.bus.state()), events(eager.bus.state()), "{seed}");
        assert_eq!(eager.lazy, 0, "seed {seed}");
        lazy += run.lazy;
    }
    assert!(u64::from(lazy) > 40 * SEEDS, "{lazy} writes beside one");
}

mod seeds {
    use super::lazy_as_eager;
    sim_test_support::test_each!(lazy_as_eager; [
        block_0 = 0, block_1 = 1, block_2 = 2, block_3 = 3, block_4 = 4, block_5 = 5,
        block_6 = 6, block_7 = 7, block_8 = 8, block_9 = 9, block_10 = 10, block_11 = 11,
        block_12 = 12, block_13 = 13, block_14 = 14, block_15 = 15, block_16 = 16, block_17 = 17,
        block_18 = 18, block_19 = 19, block_20 = 20, block_21 = 21, block_22 = 22, block_23 = 23,
        block_24 = 24, block_25 = 25, block_26 = 26, block_27 = 27, block_28 = 28, block_29 = 29,
        block_30 = 30, block_31 = 31, block_32 = 32, block_33 = 33, block_34 = 34, block_35 = 35,
        block_36 = 36, block_37 = 37, block_38 = 38, block_39 = 39, block_40 = 40, block_41 = 41,
        block_42 = 42, block_43 = 43, block_44 = 44, block_45 = 45, block_46 = 46, block_47 = 47,
        block_48 = 48, block_49 = 49, block_50 = 50, block_51 = 51, block_52 = 52, block_53 = 53,
        block_54 = 54, block_55 = 55, block_56 = 56, block_57 = 57, block_58 = 58, block_59 = 59,
        block_60 = 60, block_61 = 61, block_62 = 62, block_63 = 63, block_64 = 64, block_65 = 65,
        block_66 = 66, block_67 = 67, block_68 = 68, block_69 = 69, block_70 = 70, block_71 = 71,
        block_72 = 72, block_73 = 73, block_74 = 74, block_75 = 75, block_76 = 76, block_77 = 77,
        block_78 = 78, block_79 = 79, block_80 = 80, block_81 = 81, block_82 = 82, block_83 = 83,
        block_84 = 84, block_85 = 85, block_86 = 86, block_87 = 87, block_88 = 88, block_89 = 89,
        block_90 = 90, block_91 = 91, block_92 = 92, block_93 = 93, block_94 = 94, block_95 = 95,
        block_96 = 96, block_97 = 97, block_98 = 98, block_99 = 99, block_100 = 100, block_101 = 101,
        block_102 = 102, block_103 = 103, block_104 = 104, block_105 = 105, block_106 = 106, block_107 = 107,
        block_108 = 108, block_109 = 109, block_110 = 110, block_111 = 111, block_112 = 112, block_113 = 113,
        block_114 = 114, block_115 = 115, block_116 = 116, block_117 = 117, block_118 = 118, block_119 = 119,
        block_120 = 120, block_121 = 121, block_122 = 122, block_123 = 123, block_124 = 124, block_125 = 125,
        block_126 = 126, block_127 = 127, block_128 = 128, block_129 = 129, block_130 = 130, block_131 = 131,
        block_132 = 132, block_133 = 133, block_134 = 134, block_135 = 135, block_136 = 136, block_137 = 137,
        block_138 = 138, block_139 = 139, block_140 = 140, block_141 = 141, block_142 = 142, block_143 = 143,
    ]);
}

/// Whether a lazy transfer stands after the accesses `ops`, on the bench machine; on both machines each value is the
/// expected one, and the SRAM is equal after them.
fn is_lazy(name: &str, ops: &[Op]) -> bool {
    let lazy = run_on::<BenchMachine>(name, &[ops]);
    let eager = run_on::<Eager>(name, &[ops]);
    assert!(lazy.view(SRAM) == eager.view(SRAM), "{name}: the memory");
    lazy.has_ranges()
}

/// The start of channel 0 with `ctrl`, 8 beats from `src` to `dst`.
const fn block(ctrl: u32, src: u32, dst: u32) -> [Op; 4] {
    start_at(0, D, ctrl, (src, dst, 8))
}

/// By software with both addresses advancing, in plain bytes and aligned: lazy, of each size, a circle too, out of the
/// flash too. Eager: at a request, with an address that stands still, off a beat's size, into the flash, over the
/// SRAM's end, and into a peripheral.
#[test]
fn a_block_between_plain_bytes_by_software_is_lazy() {
    let to = RAM + 0x100;
    for (name, ops) in [
        ("words", block(0x583, RAM, to)),
        ("halfwords", block(0x381, RAM + 2, to)),
        ("bytes", block(0x181, RAM + 1, to + 3)),
        ("a circle", block(0x5A1, RAM, to)),
        ("out of the flash", block(0x581, FLASH, to)),
        (
            "up to the SRAM's end",
            block(0x581, RAM, RAM + SRAM_SIZE - 32),
        ),
    ] {
        assert!(is_lazy(name, &ops), "{name}");
    }
    for (name, ops) in [
        ("at a wrap", block(0x5581, RAM, to)),
        ("from one address", block(0x501, RAM, to)),
        ("to one address", block(0x481, RAM, to)),
        ("an odd source", block(0x581, RAM + 2, to)),
        ("an odd target", block(0x381, RAM, to + 1)),
        ("into the flash", block(0x581, RAM, FLASH)),
        ("over the end", block(0x581, RAM, RAM + SRAM_SIZE - 28)),
        (
            "into a peripheral",
            block(0x581, RAM, BENCH_PERIPHERALS + 0x3000),
        ),
        ("onto itself, a word on", block(0x581, RAM, RAM + 4)),
    ] {
        let lazy = is_lazy(name, &ops);
        // A copy onto itself is one conflict within a transfer, which the framework's copy keeps in order.
        assert_eq!(lazy, name.starts_with("onto"), "{name}");
    }
}

/// A list's block is eager.
#[test]
fn a_list_is_eager() {
    let one = descriptor(0x200, [RAM, RAM + 0x100, 8, 0, OWN]);
    let start = [W(0, D + 0x14, RAM + 0x200), W(0, D, 0x5C1)];
    assert!(!is_lazy("a list", &[&one[..], &start].concat()));
}

/// The 2D unit: `ctrl` over 4 lines of 6 pixels, each surface its first pixel and its skip.
fn operation(ctrl: u32, surfaces: [(u32, u32); 3]) -> Vec<Op> {
    let [foreground, background, output] = surfaces;
    let mut ops = vec![W(0, UNIT + 0x08, 6 << 16 | 4), W(0, UNIT + 0x24, 0x12_3456)];
    let pairs = [(0x0C, foreground), (0x14, background), (0x1C, output)];
    for (register, (first, skip)) in pairs {
        ops.extend([
            W(0, UNIT + register, first),
            W(0, UNIT + register + 4, skip),
        ]);
    }
    ops.push(W(0, UNIT, ctrl));
    ops
}

/// The surfaces of the operations below: a foreground, a background, and an output, each with its skip.
const A: (u32, u32) = (RAM, 1);
const B: (u32, u32) = (RAM + 0x200, 0);
const OUT: (u32, u32) = (RAM + 0x400, 2);
/// A skip that leads each line of 6 pixels before the last.
const BACKWARDS: u32 = 0_u32.wrapping_sub(12);

/// An operation in plain bytes is lazy in each mode, in place too, and beside an input that ends where the output starts,
/// or starts where it ends.
#[test]
fn an_operation_whose_lines_go_forwards_in_plain_bytes_is_lazy() {
    let (before, after) = ((OUT.0 - 48, 0), (OUT.0 + 60, 0));
    for (name, ctrl, surfaces) in [
        ("a fill", 0x401, [A, B, OUT]),
        ("a copy", 0x711, [A, B, OUT]),
        ("a conversion", 0x411, [A, B, OUT]),
        ("a blend", 0x621, [A, B, OUT]),
        ("a blend in place", 0x621, [A, OUT, OUT]),
        ("a constant in place", 0x631, [A, OUT, OUT]),
        ("a fill beside", 0x401, [(RAM + 1, 0), B, OUT]),
        ("from before", 0x711, [before, B, OUT]),
        ("from after", 0x711, [after, B, OUT]),
    ] {
        assert!(is_lazy(name, &operation(ctrl, surfaces)), "{name}");
    }
    // One line of any skip goes forwards.
    let mut line = operation(0x401, [A, B, (OUT.0, BACKWARDS)]);
    line[0] = W(0, UNIT + 0x08, 6 << 16 | 1);
    assert!(is_lazy("one line", &line));
}

/// It is eager where a surface that it uses doesn't start at a multiple of a pixel; where lines go backwards; where a pixel
/// lies in no memory; and where an input shares bytes with the output that aren't the output's own pixels: a pixel on, with
/// another skip, or in another format.
#[test]
fn an_operation_whose_pixels_can_t_be_made_late_is_eager() {
    let (odd, odd_b) = ((RAM + 2, 1), (B.0 + 1, 0));
    let (back, past) = ((RAM + 0x100, BACKWARDS), (RAM + SRAM_SIZE - 0x38, 2));
    for (name, ctrl, surfaces) in [
        ("an odd output", 0x401, [A, B, (OUT.0 + 1, 2)]),
        ("an odd foreground", 0x411, [odd, B, OUT]),
        ("an odd background", 0x621, [A, odd_b, OUT]),
        ("backwards", 0x401, [A, B, (OUT.0, BACKWARDS)]),
        ("from backwards", 0x711, [back, B, OUT]),
        ("out of the memory", 0x401, [A, B, past]),
        ("a pixel on", 0x621, [A, (OUT.0 + 2, 2), OUT]),
        ("another skip", 0x621, [A, (OUT.0, 1), OUT]),
        ("another format", 0x421, [A, OUT, OUT]),
    ] {
        assert!(!is_lazy(name, &operation(ctrl, surfaces)), "{name}");
    }
}

/// The output of a lazy blend, read at each cycle from its start to its end, without host code: each pixel is there from
/// its own instant on.
#[test]
fn a_2d_output_is_read_at_each_pixel_s_instant() {
    fn reads<C: Chip<State = BenchMachine>>() -> Vec<u32> {
        let ops = operation(0x621, [(RAM, 1), (RAM + 0x400, 2), (RAM + 0x400, 2)]);
        let words: Vec<Op> = (0..0x200)
            .map(|k| S(0, 4 * k, k.wrapping_mul(0x9E37_79B9)))
            .collect();
        let mut bus = run_on::<C>("a blend", &[&words, &ops]);
        let mut read = vec![];
        for c in 0..=150 {
            bus.wake_each(at(c), WakeUntil::Due, |_| {});
            for k in 0..16 {
                let word = Transfer::new(RAM + 0x400 + 4 * k, Width::W32).expect("a word");
                read.push(bus.read(word, || at(c)).expect("the SRAM").0);
            }
        }
        read
    }
    let (lazy, eager) = (reads::<BenchMachine>(), reads::<Eager>());
    let first = lazy.iter().zip(&eager).position(|(a, b)| a != b);
    assert_eq!(first, None, "the first other word");
}

/// A wake-up of its own that an access passes stays ahead of the units after it: 8 words by software, `MARK` 2 and the
/// half at 4, the output read at the sixth word's instant with no wake-up before it, and then the wake-ups: every flag
/// is set.
#[test]
fn a_look_past_a_flag_s_wake_up_loses_no_flag() {
    fn status<C: Chip<State = BenchMachine>>() -> u32 {
        let start = [&[W(0, D + 0x18, 2)][..], &block(0x581, RAM, RAM + 0x100)].concat();
        let mut bus = run_on::<C>("a block with a mark", &[&start]);
        let word = |addr| Transfer::new(addr, Width::W32).expect("a word");
        bus.read(word(RAM + 0x100), || at(24)).expect("the SRAM");
        bus.wake(at(40));
        let status = word(BENCH_PERIPHERALS + D + 0x10);
        bus.read(status, || at(40)).expect("the register").0
    }
    assert_eq!((status::<BenchMachine>(), status::<Eager>()), (0xB, 0xB));
}

/// Channel 1 copies onto the next descriptor of channel 0's list, whose first block ends at 8 with the third word,
/// `COUNT`: the lower channel loads the descriptor first, as it was, so its second block has 1 beat and not 3.
#[test]
fn a_list_s_next_descriptor_is_described_with_the_block_before_it() {
    let ops = [
        &descriptor(0x200, [RAM, RAM + 0x100, 3, RAM + 0x220, OWN])[..],
        &descriptor(0x220, [RAM + 4, RAM + 0x140, 1, 0, OWN]),
        &[
            S(0, 0x300, RAM + 4),
            S(0, 0x304, RAM + 0x140),
            S(0, 0x308, 3),
        ],
        &start_at(0, D1, 0x581, (RAM + 0x300, RAM + 0x220, 3)),
        &[W(0, D + 0x14, RAM + 0x200), W(0, D, 0x5C1)],
        &[
            R(12, D + 0x0C, 1),
            M(12, 0x228, 3),
            R(16, D, 0x5C0),
            M(20, 0x210, 1),
        ],
    ]
    .concat();
    is_lazy("a copy onto a descriptor", &ops);
}

/// Channel 1 copies the status word that channel 0 writes at its block's end, 8, in the beat of that instant: the lower
/// channel writes it first, `DONE` of the block 0, so channel 1 copies it as written.
#[test]
fn a_list_s_status_word_is_described_with_its_block() {
    let ops = [
        &descriptor(0x200, [RAM, RAM + 0x100, 2, 0, OWN])[..],
        &start_at(0, D1, 0x581, (RAM + 0x20C, RAM + 0x300, 3)),
        &[W(0, D + 0x14, RAM + 0x200), W(0, D, 0x5C1)],
        &[M(8, 0x210, 1), M(12, 0x304, 1)],
    ]
    .concat();
    is_lazy("a copy of a status word", &ops);
}

/// A lap of a circle by software is lazy again, also after one that a conflict made eager: the framework is told of each.
#[test]
fn each_lap_of_a_circle_is_a_transfer_of_its_own() {
    let circle = start_at(0, D, 0x5A1, (RAM, RAM + 0x100, 4));
    assert!(is_lazy(
        "the third lap",
        &[&circle[..], &[R(35, D + 0x0C, 4)]].concat()
    ));
    // A word into the output at 8: the first lap ends eagerly at 16.
    let conflict = start_at(4, D1, 0x481, (RAM + 0x80, RAM + 0x100, 1));
    let until = |c: u64| [&circle[..], &conflict, &[R(c, D + 0x10, 1 | 2)]].concat();
    assert!(!is_lazy("the first lap", &until(15)[..8]));
    assert!(is_lazy("the second lap", &until(16)));
}

/// The descriptor that a start loads is reached by channel 1's running copy, whose word of the start's instant comes
/// before the start, and so before the load.
#[test]
fn a_load_at_a_start_finds_the_words_of_its_instant() {
    let ops = [
        &descriptor(0x200, [RAM, RAM + 0x100, 1, 0, OWN])[..],
        &[
            S(0, 0x300, RAM + 8),
            S(0, 0x304, RAM + 0x140),
            S(0, 0x308, 2),
        ],
        &start_at(0, D1, 0x581, (RAM + 0x300, RAM + 0x200, 3)),
        &[W(0, D + 0x14, RAM + 0x200), W(8, D, 0x5C1)],
        &[
            R(8, D + 0x0C, 1),
            R(8, D + 0x08, RAM + 0x140),
            M(12, 0x208, 2),
        ],
    ]
    .concat();
    is_lazy("a load beside a copy", &ops);
}

/// A second channel that writes the first one's output in the middle makes both eager from there: the registers go on
/// from the count, the flags come at their beats, and the higher channel's word is the last at an instant.
#[test]
fn a_conflict_makes_a_lazy_block_eager_from_where_it_is() {
    let ops = [
        &RAM4[..],
        &start_at(0, D, 0x583, (RAM, RAM + 0x100, 4)),
        &[
            R(9, D + 0x0C, 2),
            R(9, D + 0x04, RAM + 8),
            R(9, D + 0x08, RAM + 0x108),
        ],
        &start_at(8, D1, 0x581, (RAM, RAM + 0x10C, 2)),
    ];
    // The second start comes at 8, before the reads at 9.
    let ops = [ops[0], ops[1], ops[3], ops[2]].concat();
    assert!(!is_lazy("a conflict", &ops));
    let ends = [
        R(11, D + 0x10, 2),
        R(12, D + 0x0C, 1),
        M(12, 0x10C, 1),
        R(16, D + 0x10, 3),
        M(16, 0x10C, 4),
        M(16, 0x110, 2),
    ];
    is_lazy("its end", &[&ops[..], &ends].concat());
}

/// An operation that a channel's start makes eager goes on from its pixel, and ends at its instant. The channel's word of 0
/// at 19 comes after the pixel 8, at 18, and before the pixel 9, at 20.
#[test]
fn a_conflict_makes_a_lazy_operation_eager_from_where_it_is() {
    let output = (RAM + 0x400, 0);
    let ops = [
        &operation(0x401, [output; 3])[..],
        &start_at(15, D, 0x581, (RAM, RAM + 0x410, 1)),
        &[R(47, UNIT, 0x401), R(48, UNIT, 0x400), R(48, UNIT + 4, 1)],
        &[M(48, 0x410, 0x3456_0000), M(48, 0x42C, 0x3456_3456)],
    ]
    .concat();
    is_lazy("an operation in conflict", &ops);
}

/// A stop at a beat's own cycle keeps that beat and no later one, and a start goes on from the registers, lazily.
#[test]
fn a_stop_ends_a_lazy_block_at_once() {
    let ops = [
        &RAM4[..],
        &start_at(0, D, 0x583, (RAM, RAM + 0x100, 4)),
        &[W(8, D, 0x582), R(20, D + 0x0C, 2), R(20, D + 0x04, RAM + 8)],
        &[M(20, 0x108, 0), W(20, D, 0x583), R(24, D + 0x10, 2)],
    ]
    .concat();
    assert!(is_lazy("a stop, then on", &ops));
}

/// Blocks, circles, and operations started, looked at, and ended lazily allocate nothing once warm.
#[test]
fn lazy_transfers_allocate_nothing() {
    let mut bus = bus::<BenchMachine>();
    let mut round = |from: u64| {
        let set = |bus: &mut Bus<BenchMachine>, c: u64, offset: u32, value: u32| {
            super::write(bus, c, offset, value).expect("the window takes a word");
        };
        for op in block(0x581, RAM, RAM + 0x100).into_iter().chain(start_at(
            0,
            D1,
            0x5A1,
            (RAM, RAM + 0x200, 8),
        )) {
            let W(_, offset, value) = op else {
                panic!("a start writes registers")
            };
            set(&mut bus, from, offset, value);
        }
        for (register, value) in [(0x1C, RAM + 0x300), (0x08, 8 << 16 | 4), (0x00, 1)] {
            set(&mut bus, from, UNIT + register, value);
        }
        assert!(bus.has_ranges());
        let word = Transfer::new(RAM + 0x110, Width::W32).expect("a word");
        for c in from..from + 100 {
            bus.wake(at(c));
            bus.read(word, || at(c)).expect("the SRAM");
        }
        set(&mut bus, from + 100, D1, 0);
        assert!(!bus.has_ranges());
    };
    round(0);
    let counted = allocations(|| (1..20).for_each(|k| round(200 * k)));
    assert_eq!(counted, 0);
}

/// The bus of `C` after `ops`, whose core's run ends at 5, and then the writes `writes` of registers at 5, one after the
/// other with no wake-up between, as host code makes them.
fn written_at_5<C: Chip<State = BenchMachine>>(ops: &[Op], writes: &[(u32, u32)]) -> Bus<C> {
    let mut bus = run_on::<C>("writes in one cycle", &[ops]);
    bus.end_run_at(at(5));
    for &(offset, value) in writes {
        bus.write(super::word(offset), value, || at(5))
            .expect("the window takes a word");
    }
    bus
}

/// A list's start at 5 loads its descriptor in that cycle, whatever another write of the cycle does after it: a stop of
/// channel 1, a start of it, or one of the 2D unit.
fn a_pending_load_stays<C: Chip<State = BenchMachine>>() {
    let ops = [
        &RAM4[..],
        &descriptor(0x200, [RAM, RAM + 0x100, 2, 0, OWN]),
        &[W(0, D + 0x14, RAM + 0x200)],
        &[
            W(0, UNIT + 0x08, 1 << 16 | 1),
            W(0, UNIT + 0x1C, RAM + 0x300),
        ],
        // Its first beat is at 8, so no wake-up is due at 5 before the writes.
        &start_at(4, D1, 0x581, (RAM, RAM + 0x180, 8)),
    ]
    .concat();
    let list = (D, 0x5C1);
    for writes in [
        &[list][..],
        &[list, (D1, 0)],
        &[list, (D1, 0), (D1, 0x581)],
        &[list, (UNIT, 0x401)],
    ] {
        let mut bus = written_at_5::<C>(&ops, writes);
        assert_eq!(bus.head(), Some(at(5)), "{writes:x?}: the load");
        let read = |bus: &mut Bus<C>, offset| super::read(bus, 40, offset).expect("a register");
        assert_eq!(read(&mut bus, D), 0x5C0, "{writes:x?}");
        assert_eq!(read(&mut bus, D + 0x10), 3, "{writes:x?}");
        assert_eq!(bus.fetch(RAM + 0x104, Width::W32), Ok(2), "{writes:x?}");
    }
}

#[test]
fn a_write_after_a_list_s_start_in_its_cycle_leaves_the_load() {
    a_pending_load_stays::<BenchMachine>();
    a_pending_load_stays::<Eager>();
}

/// An eager operation's end is told to the framework, by its last pixel or by an error at one: a block onto its output
/// after it is lazy, as after a lazy operation.
#[test]
fn an_operation_that_ended_conflicts_with_nothing() {
    let past = (RAM + SRAM_SIZE - 0x38, 2);
    for (name, ctrl, surfaces, status) in [
        ("a lazy blend", 0x621, [A, OUT, OUT], 1),
        ("an eager blend", 0x421, [A, OUT, OUT], 1),
        ("an error", 0x401, [A, B, past], 2),
    ] {
        let ops = [
            &operation(ctrl, surfaces)[..],
            &[R(200, UNIT + 4, status)],
            &start_at(200, D, 0x581, (RAM, surfaces[2].0, 8)),
        ]
        .concat();
        assert!(is_lazy(name, &ops), "{name}");
    }
}

/// A unit whose operation isn't lazy stays where it is when the framework hands it back.
#[test]
fn an_eager_operation_isn_t_moved_back() {
    let mut unit = Unit::default();
    let start = [(0x08, 4 << 16 | 1), (0x1C, RAM), (0x00, 0x401)];
    for (register, value) in start {
        unit.write(register, value, BenchCycle::new(0));
    }
    assert!(unit.pixel().is_some());
    assert_eq!(unit.answer(0, BenchCycle::new(2)), None);
    let before = unit.clone();
    unit.go_on_from(0);
    assert_eq!(unit, before);
    assert_eq!(unit.at(), BenchCycle::new(4));
}
