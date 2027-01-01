//! The bench GPIO model (`sim_model_bench::gpio`) on a board of nets and an external model ([`desk`]): firmware and a
//! peripheral on the same pins, `IDR`, the mux, and the pulls. Every expected level is worked out by hand from the
//! instants of the writes and the shifter's bit of 1 us, and from the rule that a read at `t` sees the level just
//! before `t`; none is taken from a run.

use sim::memory::{Bus, BusFault, Transfer, Width};
use sim::signal::{Digital, Level, PadOutput, Pull, Word};
use sim::time::{Clock, Freq, Instant};
use sim_engine::Translator;
use sim_model_bench::gpio::{IDR, MODE, MUX, ODR, PULL, SETCLR};
use sim_model_cortex_m::{CortexM, CortexMConfig};
use sim_test_support::allocations;

use Level::{High, Low};

pub(crate) mod desk;

use desk::{
    BARE, BIT, CLOCK, DATA, Desk, FLASH, HALF, Mcu, PAD, PORT, Probe, RAM, REVERSED, SHIFTER, WIRED,
};

fn ps(t: u64) -> Instant {
    Instant::from_ps(t)
}

/// The board, whose accesses come in the order of their instants.
struct Rig<const W: u8>(Bus<Desk<W>>);

/// What the probe does: instant, pad, and output.
type Plan<'a> = &'a [(u64, usize, PadOutput)];

impl<const W: u8> Rig<W> {
    fn new(plan: Plan<'_>) -> Self {
        let mut probe = Probe::new();
        probe.listens = true;
        probe.plan = plan.iter().map(|p| (ps(p.0), p.1, p.2)).collect();
        Self(Bus::new(Desk::new(Mcu::new(Digital::LOW), probe)))
    }

    fn write(&mut self, addr: u32, value: u32, t: u64) {
        self.0.wake(ps(t));
        let word = Transfer::new(addr, Width::W32).expect("a word");
        assert!(self.0.write(word, value, || ps(t)).is_ok());
    }

    /// The value of `width` at `addr` at `t`.
    fn load(&mut self, addr: u32, width: Width, t: u64) -> u32 {
        self.0.wake(ps(t));
        let transfer = Transfer::new(addr, width).expect("an aligned transfer");
        self.0.read(transfer, || ps(t)).expect("a register").0
    }

    /// `IDR` of port `port` at `t`.
    fn read(&mut self, port: usize, t: u64) -> u32 {
        self.load(PORT[port] + IDR, Width::W32, t)
    }

    /// The edges that the probe's pad `pad` heard until `end`: those the signals have themselves and those of a change.
    fn edges(&self, pad: usize, end: u64) -> Vec<(u64, Level)> {
        let heard = &self.0.state().probe.heard;
        let mine: Vec<_> = heard.iter().filter(|heard| heard.0 == pad).collect();
        let mut edges = Vec::new();
        for (k, &&(_, at, edge, signal)) in mine.iter().enumerate() {
            let until = mine.get(k + 1).map_or(ps(end), |next| next.1);
            edges.extend(edge.map(|level| (at.as_ps(), level)));
            let mut now = at;
            while let Some((at, level)) = signal.next_edge(now).filter(|e| e.0 <= until) {
                edges.push((at.as_ps(), level));
                now = at;
            }
        }
        edges
    }

    /// The instant and the edge of the last change of the shifter's input `input`.
    fn entered(&mut self, input: usize, t: u64) -> (u64, Option<Level>) {
        self.0.wake(ps(t));
        let last = self.0.state().mcu.shifter.ins[input].last();
        (last.at.as_ps(), last.edge())
    }
}

/// The probe's outputs.
const HIGH: PadOutput = PAD.drive(Digital::HIGH);
const LOW: PadOutput = PAD.drive(Digital::LOW);
const FREE: PadOutput = PAD.release(Pull::None);

/// Runs the reads of `IDR` before `t`, in order; a run calls it before its write at `t`.
type Before<'a, const W: u8> = &'a mut dyn FnMut(&mut Rig<W>, u64);

/// The levels of `IDR` that `run` gives, `reads` of (port, instant, levels of the port's pins): in one run that reads
/// them all, and in a run per read, since the model keeps what a read found.
fn reads_are<const W: u8>(
    run: impl Fn(&mut Rig<W>, Before<'_, W>),
    plan: Plan<'_>,
    reads: &[(usize, u64, u32)],
) {
    for only in core::iter::once(None).chain((0..reads.len()).map(Some)) {
        let mut rig = Rig::<W>::new(plan);
        let mut next = 0;
        let mut before = |rig: &mut Rig<W>, t: u64| {
            while let Some(&(port, at, levels)) = reads.get(next).filter(|read| read.1 < t) {
                let read = only.is_none_or(|only| only == next);
                let found = read.then(|| rig.read(port, at));
                assert_eq!(found, read.then_some(levels), "read {next} at {at}");
                next += 1;
            }
        };
        run(&mut rig, &mut before);
        before(&mut rig, u64::MAX);
    }
}

// ---- pulls and releases ----

/// The button of the concept: open, the pin's pull-up makes the net high; pressed, its pad drives it low. Before the
/// write of `PULL` at 1 000 the net floats at its first level, low.
#[test]
fn a_button_with_a_pull_up_reads_high_open_and_low_pressed() {
    reads_are::<WIRED>(
        |rig, before| {
            before(rig, 1_000);
            rig.write(PORT[0] + PULL, 0b01, 1_000);
        },
        &[(5_000, 0, LOW), (9_000, 0, FREE)],
        &[
            (0, 999, 0),
            (0, 1_001, 1),
            (0, 4_999, 1),
            (0, 5_000, 1),
            (0, 5_001, 0),
            (0, 9_000, 0),
            (0, 9_001, 1),
        ],
    );
}

/// Pin 1 sends 0x02 from 10 us: bit 1, the one high bit, starts at 11 us, the instant of the release, which keeps it.
#[test]
fn a_pin_released_at_an_edge_keeps_the_level_after_it() {
    let start = 10 * BIT;
    let high = start + BIT;
    reads_are::<WIRED>(
        |rig, before| {
            rig.write(PORT[0] + MODE, 0b10_00, 1_000);
            rig.write(SHIFTER + DATA, 0x02, start);
            before(rig, high);
            rig.write(PORT[0] + MODE, 0, high);
        },
        &[],
        &[
            (0, high - 1, 0),
            (0, high + 1, 2),
            (0, high + BIT + 1, 2),
            (0, high + 100 * BIT, 2),
        ],
    );
}

/// Every pin with no net reads its own output: a pull-up in input mode, nothing of the pull while it drives, the
/// pull-up again, a pull-down, and with no pull, or the reserved 3, the level it had.
#[test]
fn a_pin_with_no_net_reads_its_own_output() {
    reads_are::<BARE>(
        |rig, before| {
            for (register, value, t) in [
                (PULL, 0b01_00, 1_000),
                (MODE, 0b01_00, 2_000),
                (ODR, 0b10, 3_000),
                (ODR, 0b00, 4_000),
                (MODE, 0, 5_000),
                (PULL, 0b00_00, 6_000),
                (PULL, 0b10_00, 7_000),
                (PULL, 0b11_00, 8_000),
            ] {
                before(rig, t);
                rig.write(PORT[1] + register, value, t);
            }
        },
        &[],
        &[
            (1, 999, 0),
            (1, 1_001, 2),
            (1, 2_001, 0),
            (1, 3_001, 2),
            (1, 4_001, 0),
            (1, 5_001, 2),
            (1, 6_001, 2),
            (1, 7_001, 0),
            (1, 8_001, 0),
        ],
    );
}

/// The pins at the edges of the ports with no net, each with the one pull-up that its own port gives it: pin 15 of port
/// A, and pins 0 and 15 of port B. Each is read before its pull changes, too.
#[test]
fn the_first_and_the_last_pin_of_a_port_are_its_own() {
    reads_are::<BARE>(
        |rig, before| {
            for (port, value, t) in [
                (0, 0b01 << 30, 1_000),
                (1, 0b01, 2_000),
                (1, 0b01 << 30, 3_000),
            ] {
                before(rig, t);
                rig.write(PORT[port] + PULL, value | 0b10 << 2, t);
            }
        },
        &[],
        &[
            (0, 999, 0),
            (1, 999, 0),
            (0, 1_001, 0x8000),
            (1, 1_001, 0),
            (0, 2_001, 0x8000),
            (1, 2_001, 1),
            (1, 3_001, 0x8001),
        ],
    );
}

/// `ODR` moves no pin at reset, an input: it drives none.
#[test]
fn a_write_of_odr_moves_no_pin_at_reset() {
    reads_are::<BARE>(
        |rig, _| rig.write(PORT[0] + ODR, 0xFFFF, 1_000),
        &[],
        &[(0, 1_001, 0)],
    );
}

// ---- one byte, two senders ----

/// 0xA5, the lowest bit first: 1 0 1 0 0 1 0 1.
const BYTE: u32 = 0xA5;
const BITS: [u32; 8] = [1, 0, 1, 0, 0, 1, 0, 1];
const START: u64 = 10 * BIT;

/// The edges of its data line, from low, and of its clock line, by hand.
fn data_edges() -> Vec<(u64, Level)> {
    [
        (0, High),
        (1, Low),
        (2, High),
        (3, Low),
        (5, High),
        (6, Low),
        (7, High),
    ]
    .map(|(bit, level)| (START + bit * BIT, level))
    .to_vec()
}

fn clock_edges() -> Vec<(u64, Level)> {
    let rise = |bit| START + bit * BIT + HALF;
    (0..8)
        .flat_map(|bit| [(rise(bit), High), (rise(bit) + HALF, Low)])
        .collect()
}

/// Sends the byte by the shifter, pins 0 and 1 in their alternate function.
fn by_shifter<const W: u8>(rig: &mut Rig<W>, before: Before<'_, W>) {
    rig.write(PORT[0] + MODE, 0b10_10, 1_000);
    before(rig, START);
    rig.write(SHIFTER + DATA, BYTE, START);
}

/// Sends it by writes of the pins, a bit and the clock's fall in one write, the clock's rise in the next.
fn by_writes<const W: u8>(rig: &mut Rig<W>, before: Before<'_, W>) {
    rig.write(PORT[0] + MODE, 0b01_01, 1_000);
    let mut put = |rig: &mut Rig<W>, set: u32, clear: u32, t| {
        before(rig, t);
        rig.write(PORT[0] + SETCLR, set | clear << 16, t);
    };
    for (bit, value) in (0..).zip(BITS) {
        let t = START + bit * BIT;
        put(rig, value << 1, 1 | (1 - value) << 1, t);
        put(rig, 1, 0, t + HALF);
    }
    put(rig, 0, 1, START + 8 * BIT);
}

/// The external model takes equal edges at equal instants from the peripheral and from the writes.
#[test]
fn a_byte_by_writes_and_by_the_peripheral_is_one_to_the_external_model() {
    let end = START + 20 * BIT;
    let mut one = Rig::<WIRED>::new(&[]);
    by_shifter(&mut one, &mut |_, _| {});
    let mut other = Rig::<WIRED>::new(&[]);
    by_writes(&mut other, &mut |_, _| {});
    for rig in [&one, &other] {
        assert_eq!(rig.edges(0, end), clock_edges());
        assert_eq!(rig.edges(1, end), data_edges());
    }
    let changes = |rig: &Rig<WIRED>| {
        let heard = rig.0.state().probe.heard.iter();
        heard.filter(|heard| heard.0 < 2).count()
    };
    // Two of `Bus::new`, and two of the mode write, which puts a supply behind each low; then one signal each against
    // the clock's 16 edges and the data's 7, a write that changes no level being none.
    assert_eq!((changes(&one), changes(&other)), (4 + 2, 4 + 16 + 7));
}

/// The board ends the same with its connections listed in either order: the chip, the nets, and what each of the
/// probe's pads heard.
#[test]
fn the_order_of_the_connections_changes_no_result() {
    type Edges = Vec<Vec<(u64, Level)>>;
    fn run<const W: u8>(send: fn(&mut Rig<W>, Before<'_, W>)) -> (Mcu, Edges, u32) {
        let mut rig = Rig::<W>::new(&[(START + BIT, 3, HIGH), (START + 2 * BIT, 1, LOW)]);
        send(&mut rig, &mut |_, _| {});
        let read = rig.read(0, START + 9 * BIT);
        let edges = (0..desk::NETS).map(|pad| rig.edges(pad, START + 9 * BIT));
        let edges = edges.collect();
        (rig.0.state().mcu.clone(), edges, read)
    }
    assert_eq!(run::<WIRED>(by_shifter), run::<REVERSED>(by_shifter));
    assert_eq!(run::<WIRED>(by_writes), run::<REVERSED>(by_writes));
}

// ---- `IDR` ----

/// The levels of the clock and the data line just before `t`, by the edges worked out by hand.
fn levels(t: u64) -> u32 {
    let last = |edges: Vec<(u64, Level)>| {
        let before = edges.iter().rfind(|edge| edge.0 < t);
        u32::from(before.is_some_and(|edge| edge.1 == High))
    };
    last(clock_edges()) | last(data_edges()) << 1
}

/// Reads at every edge of the frame, 1 ps before it, and 1 ps after it; `own` leaves out those at the core's own
/// writes, at which it reads nothing.
fn around(own: impl Fn(u64) -> bool) -> Vec<(usize, u64, u32)> {
    let edges = clock_edges().into_iter().chain(data_edges());
    let mut instants: Vec<u64> = edges.flat_map(|e| [e.0 - 1, e.0, e.0 + 1]).collect();
    instants.sort_unstable();
    instants.dedup();
    instants.retain(|&t| !own(t));
    instants.into_iter().map(|t| (0, t, levels(t))).collect()
}

/// A read sees the frame's levels at each instant around each edge, on pins with a net and with none.
#[test]
fn idr_reads_the_levels_around_each_edge_of_a_frame() {
    let ahead = around(|t| t == START);
    // The 17 instants of the 16 clock edges and of the first bit's start.
    assert_eq!(ahead.len(), 3 * 17 - 1);
    reads_are::<WIRED>(by_shifter, &[], &ahead);
    reads_are::<BARE>(by_shifter, &[], &ahead);
}

/// The same frame by the core's own writes.
#[test]
fn idr_reads_the_levels_around_each_write() {
    let written = around(|t| t.is_multiple_of(HALF));
    reads_are::<WIRED>(by_writes, &[], &written);
    reads_are::<BARE>(by_writes, &[], &written);
}

/// Pin 0 in its alternate function gives an endless clock of 1 MHz from 10 us until its stop at 13 us.
fn by_clock<const W: u8>(rig: &mut Rig<W>, before: Before<'_, W>) {
    rig.write(PORT[0] + MODE, 0b10, 1_000);
    rig.write(SHIFTER + CLOCK, 1_000_000, START);
    before(rig, START + 3 * BIT);
    rig.write(SHIFTER + CLOCK, 0, START + 3 * BIT);
}

/// An endless clock of 1 MHz from 10 us, high for the first half of each period, and its stop at 13 us, low.
#[test]
fn idr_reads_an_endless_clock_and_its_stop() {
    let reads = [
        (0, 1, 1),
        (0, HALF, 1),
        (0, HALF + 1, 0),
        (1, 0, 0),
        (1, 1, 1),
        (2, HALF, 1),
        (2, HALF + 1, 0),
        (3, 1, 0),
        (9, 1, 0),
    ]
    .map(|(k, part, level)| (0, START + k * BIT + part, level));
    reads_are::<WIRED>(by_clock, &[], &reads);
    reads_are::<BARE>(by_clock, &[], &reads);
}

/// Pin 3 of port A and pin 0 of port B change by one wake-up of the probe: each port reads its own pin.
#[test]
fn each_port_reads_its_own_pins() {
    reads_are::<WIRED>(
        |_, _| {},
        &[(5_000, 3, HIGH), (5_000, 16, HIGH), (6_000, 16, LOW)],
        &[
            (0, 5_000, 0),
            (1, 5_000, 0),
            (0, 5_001, 8),
            (1, 5_001, 1),
            (1, 6_000, 1),
            (1, 6_001, 0),
            (0, 6_001, 8),
        ],
    );
}

/// How many reads the guest's loop makes.
const READS: usize = 24;

/// The pins of the guest's runs, two in each byte of `IDR`.
const FRAME_CLOCK: usize = 0;
const HELD: usize = 3;
const FRAME_DATA: usize = 9;
const ENDLESS: usize = 10;

/// What `READS` loads by the instruction `load` give, on a core at 160 MHz whose first edge is at `first` ps.
///
/// ```text
/// ldr  r1, =A         2 cycles
/// ldr  r2, =RAM       2
/// 0: <load> r3, ..    2, at cycle 4 + 8 k
/// str  r3, [r2]       2
/// adds r2, #4         1
/// b    0b             3
/// ```
///
/// By `costs::m4` [100166 r0p1-04 Table 3-1]. So load `k` is at `first` + 25 000 + 50 000 `k` ps: with `first` 6 250,
/// at `T(k)` = 31 250 + 50 000 `k`.
fn guest(load: u16, first: u64) -> Vec<u32> {
    let clock = |hz, start| Clock::new(Freq::from_hz(hz).expect("a frequency"), ps(start));
    let edge = |k: u64| 31_250 + 50_000 * k;
    let one = core::num::NonZeroU32::MIN;
    let word = Word::new(BYTE.into(), 8).expect("8 bits");
    let mut probe = Probe::new();
    probe.listens = true;
    // The byte from T(2), two loads per bit, and its clock from T(3); an endless clock from T(4); and a pin that
    // changes at T(6) and T(9).
    let data = Digital::bits(clock(10_000_000, edge(2)), one, word, Low, High);
    let eight = core::num::NonZeroU32::new(8);
    let frame = Digital::periodic(clock(20_000_000, edge(3)), one, one, eight, Low);
    probe.plan = vec![
        (ps(1_000), FRAME_DATA, PAD.drive(data)),
        (ps(1_000), FRAME_CLOCK, PAD.drive(frame)),
        (
            ps(1_000),
            ENDLESS,
            PAD.drive(Digital::clock(clock(10_000_000, edge(4)))),
        ),
        (ps(edge(6)), HELD, HIGH),
        (ps(edge(9)), HELD, LOW),
    ];
    let mcu = Mcu::new(Digital::clock(clock(160_000_000, first)));
    let mut bus = Bus::<Desk<WIRED>>::new(Desk::new(mcu, probe));
    let flash = bus.view_mut(FLASH).expect("the flash has a view");
    let mut put = |at: usize, words: &[u32]| {
        for (word, bytes) in words.iter().zip(flash[at..].as_chunks_mut::<4>().0) {
            *bytes = word.to_le_bytes();
        }
    };
    put(0, &[RAM + 0x800, FLASH + 0x101]);
    let program = [0x4A03_4902, 0x6013_0000 | u32::from(load), 0xE7FB_3204];
    put(0x100, &program);
    put(0x10C, &[PORT[0], RAM]);
    let config = CortexMConfig {
        vtor: FLASH,
        halting_debug: true,
    };
    let translator = Translator::new().expect("the translator builds");
    let mut core = CortexM::new(config, bus, translator);
    core.run_until(ps(first + 6_250 * (4 + 8 * READS as u64)));
    assert_eq!(core.stop(), None);
    let ram = core.bus().view(RAM).expect("the RAM has a view");
    let words = ram[..4 * READS].as_chunks::<4>().0.iter();
    words.map(|&word| u32::from_le_bytes(word)).collect()
}

/// `IDR` with the edges at or before `T(n)` taken, for each `n`, by hand from the instants in [`guest`].
fn taken() -> Vec<u32> {
    let lines = [
        (FRAME_CLOCK, "000101010101010101000000"),
        (HELD, "000000111000000000000000"),
        (FRAME_DATA, "001100110000110011111111"),
        (ENDLESS, "000010101010101010101010"),
    ];
    let bit = |line: &str, n| u32::from(line.as_bytes()[n] - b'0');
    (0..READS)
        .map(|n| lines.iter().map(|&(pin, line)| bit(line, n) << pin).sum())
        .collect()
}

/// Translated code reads `IDR` 1 ps before each edge of a frame, of an endless clock, and of a pin that changes, at the
/// edge, and 1 ps after it, by word, halfword, and byte: the first two see the levels before the edge.
#[test]
fn a_guest_s_reads_see_the_levels_around_each_edge() {
    let after = taken();
    let before: Vec<u32> = core::iter::once(0)
        .chain(after[..READS - 1].iter().copied())
        .collect();
    // ldr r3, [r1, #0x14]; ldrh; ldrb; ldrb r3, [r1, #0x15]
    for (load, shift, mask) in [
        (0x694B, 0, u32::MAX),
        (0x8A8B, 0, 0xFFFF),
        (0x7D0B, 0, 0xFF),
        (0x7D4B, 8, 0xFF),
    ] {
        for (first, levels) in [(6_249, &before), (6_250, &before), (6_251, &after)] {
            let expected: Vec<u32> = levels.iter().map(|word| word >> shift & mask).collect();
            assert_eq!(guest(load, first), expected, "{load:#x} from {first}");
        }
    }
}

// ---- the mux ----

/// A signal that enters the chip comes from the pin that firmware selects, on either port: pin 2 of each port has
/// input 0 at its function 0, and pin 1 at its function 1. The probe makes net 2 high at 5 000, and net 18, port B's
/// pin 2, at 8 000.
#[test]
fn the_mux_gives_the_chip_the_pin_that_firmware_selects() {
    let mut rig = Rig::<WIRED>::new(&[(5_000, 2, HIGH), (8_000, 18, HIGH)]);
    rig.write(PORT[0] + MODE, 0b10_00_00, 1_000);
    assert_eq!(rig.entered(0, 5_500), (5_000, Some(High)));
    // No pin: low.
    rig.write(PORT[0] + MODE, 0, 6_000);
    assert_eq!(rig.entered(0, 6_500), (6_000, Some(Low)));
    rig.write(PORT[1] + MODE, 0b10_00_00, 7_000);
    assert_eq!(rig.entered(0, 8_500), (8_000, Some(High)));
    // Of two pins, the lower one: port A's pin 1, whose net is low.
    rig.write(PORT[0] + MUX, 0b01_00, 9_000);
    rig.write(PORT[0] + MODE, 0b10_00, 10_000);
    assert_eq!(rig.entered(0, 10_500), (10_000, Some(Low)));
    // Its function 2 is input 1, so port B's pin is input 0 again.
    rig.write(PORT[0] + MUX, 0b10_00, 11_000);
    assert_eq!(rig.entered(0, 11_500), (11_000, Some(High)));
    assert_eq!(rig.entered(1, 11_500), (0, None));
}

/// Of two pins that firmware gives one input, port A's pin 1, at its function 1, and port B's pin 2, the lower one's
/// change reaches the chip.
#[test]
fn the_lower_of_two_pins_carries_its_changes_into_the_chip() {
    let mut rig = Rig::<WIRED>::new(&[(5_000, 1, HIGH)]);
    rig.write(PORT[0] + MUX, 0b01_00, 1_000);
    rig.write(PORT[0] + MODE, 0b10_00, 2_000);
    rig.write(PORT[1] + MODE, 0b10_00_00, 3_000);
    assert_eq!(rig.entered(0, 5_500), (5_000, Some(High)));
}

/// The chip's last input takes the level that its pin has as firmware selects it: pin 3, high by its pull-up.
#[test]
fn the_last_input_takes_its_pin_s_level_at_the_write() {
    let mut rig = Rig::<BARE>::new(&[]);
    rig.write(PORT[0] + PULL, 0b01_00_00_00, 1_000);
    rig.write(PORT[0] + MODE, 0b10_00_00_00, 2_000);
    assert_eq!(rig.entered(1, 2_500), (2_000, Some(High)));
}

/// The last pin of port B carries a signal too: the shifter's clock, at its function 1.
#[test]
fn the_last_pin_carries_a_signal_of_the_chip() {
    reads_are::<BARE>(
        |rig, before| {
            rig.write(PORT[1] + MUX, 0b01 << 30, 1_000);
            rig.write(PORT[1] + MODE, 0b10 << 30, 2_000);
            before(rig, START);
            rig.write(SHIFTER + DATA, 0, START);
        },
        &[],
        &[
            (1, START, 0),
            (1, START + HALF + 1, 0x8000),
            (1, START + BIT + 1, 0),
        ],
    );
}

/// A signal that leaves the chip goes to each pin that firmware selects, on either port: the shifter's clock to port
/// B's pin 0 at its function 0, its data to that pin at its function 1, and to port A's pin 1.
#[test]
fn the_mux_gives_the_pins_the_signal_that_firmware_selects() {
    let end = START + 20 * BIT;
    let mut clock = Rig::<WIRED>::new(&[]);
    clock.write(PORT[1] + MODE, 0b10, 1_000);
    clock.write(SHIFTER + DATA, BYTE, START);
    assert_eq!(clock.edges(16, end), clock_edges());
    assert_eq!(clock.edges(0, end), vec![]);
    let mut data = Rig::<WIRED>::new(&[]);
    data.write(PORT[1] + MUX, 0b01, 1_000);
    data.write(PORT[1] + MODE, 0b10, 2_000);
    data.write(PORT[0] + MODE, 0b10_00, 3_000);
    data.write(SHIFTER + DATA, BYTE, START);
    for (pad, edges) in [(16, data_edges()), (1, data_edges()), (0, vec![])] {
        assert_eq!(data.edges(pad, end), edges, "pad {pad}");
    }
}

/// A pin with no net gives the chip its own output: its pull, in the alternate function of an input.
#[test]
fn a_pin_with_no_net_gives_the_chip_its_pull() {
    let mut rig = Rig::<BARE>::new(&[]);
    rig.write(PORT[0] + MODE, 0b10_00_00, 1_000);
    assert_eq!(rig.entered(0, 1_500), (0, None));
    rig.write(PORT[0] + PULL, 0b01_00_00, 2_000);
    assert_eq!(rig.entered(0, 2_500), (2_000, Some(High)));
}

// ---- the registers ----

/// The registers read as written; `ODR` as a write of `SETCLR` left it, pin 8, both set and cleared, low; `IDR` and
/// `SETCLR` keep nothing of a write. A write that isn't a word is a bus fault.
#[test]
fn the_registers_read_as_written_by_words() {
    let mut rig = Rig::<BARE>::new(&[]);
    let base = PORT[1];
    for (k, offset) in [MODE, PULL, MUX].into_iter().enumerate() {
        rig.write(base + offset, 0x1111 << k, 1_000);
    }
    rig.write(base + ODR, 0xF_FF00, 2_000);
    rig.write(base + SETCLR, 0x8100_01F1, 3_000);
    rig.write(base + IDR, 0xFFFF, 4_000);
    let read = [MODE, PULL, MUX, ODR, SETCLR, IDR]
        .map(|offset| rig.load(base + offset, Width::W32, 5_000));
    // Pins 0, 2, 4, and 6 are outputs: of `ODR`'s 0x7EF1, pins 0, 4, and 6 are high; pins 8 on are released, low.
    assert_eq!(read, [0x1111, 0x2222, 0x4444, 0x7EF1, 0, 0x51]);
    assert_eq!(rig.load(base + ODR + 1, Width::W8, 6_000), 0x7E);
    let half = Transfer::new(base + ODR, Width::W16).expect("a halfword");
    assert_eq!(
        rig.0.write(half, 0, || ps(7_000)).err(),
        Some(BusFault::new())
    );
    assert_eq!(rig.load(base + ODR, Width::W32, 8_000), 0x7EF1);
}

/// A read takes each byte and halfword of a register from its own lane, whole, and a word with its highest bit; `ODR`
/// keeps its lowest bit too.
#[test]
fn a_read_takes_its_own_bytes_of_a_register() {
    let mut rig = Rig::<BARE>::new(&[]);
    let pull = PORT[0] + PULL;
    rig.write(pull, 0xF1E2_D3C4, 1_000);
    for (at, width, value) in [
        (0, Width::W8, 0xC4),
        (1, Width::W8, 0xD3),
        (2, Width::W8, 0xE2),
        (3, Width::W8, 0xF1),
        (0, Width::W16, 0xD3C4),
        (2, Width::W16, 0xF1E2),
        (0, Width::W32, 0xF1E2_D3C4),
    ] {
        assert_eq!(
            rig.load(pull + at, width, 2_000),
            value,
            "{width:?} at {at}"
        );
    }
    rig.write(PORT[0] + ODR, 0xFFFF_FFFF, 3_000);
    assert_eq!(rig.load(PORT[0] + ODR, Width::W32, 4_000), 0xFFFF);
}

/// Toggled pins, a byte of the peripheral, and reads of `IDR` allocate nothing once warm (coding-guidelines.md,
/// "Runtime hygiene").
#[test]
fn edges_and_reads_of_idr_allocate_nothing() {
    let mut bus = Bus::<Desk<WIRED>>::new(Desk::new(Mcu::new(Digital::LOW), Probe::new()));
    let word = |addr| Transfer::new(addr, Width::W32).expect("a word");
    let run = |bus: &mut Bus<Desk<WIRED>>, k: u64| {
        let (at, value) = (|| ps(100 * BIT * k), 0xFFFF << (16 * (k % 2)));
        assert!(bus.write(word(PORT[0] + SETCLR), value, at).is_ok());
        assert!(bus.write(word(SHIFTER + DATA), BYTE, at).is_ok());
        assert!(bus.read(word(PORT[0] + IDR), at).is_ok());
    };
    assert!(
        bus.write(word(PORT[0] + MODE), 0x5555_555A, || ps(1))
            .is_ok()
    );
    run(&mut bus, 1);
    let edges = bus.state().probe.edges;
    assert_eq!(allocations(|| (2..100).for_each(|k| run(&mut bus, k))), 0);
    // The 14 output pins of the port turn over at each write.
    assert!(bus.state().probe.edges >= edges + 98 * 14);
}
