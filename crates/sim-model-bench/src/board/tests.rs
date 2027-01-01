//! The bench board's models against the C model (crates/sim-model-bench/src/board.rs, "Tests"): a module per peripheral
//! with its hand-worked cases of specs/architecture/bench-peripherals.md, on this harness; and here what belongs to no
//! one peripheral: the window's hand-worked cases of specs/architecture/bench-board.md, the narrow accesses, the empty
//! slots, the shapes, the C model's seeded traces, `tests/data/sig-traces.txt`, replayed, and no allocation in a warmed
//! run of `sigbench`'s work.
//!
//! Each access goes through a `Bus` that wakes to its instant first, as `TrackedBus::wake` does, at the row's bench
//! cycle `c`, `c` × 6 250 ps. "time backwards" has no bus form, since sim's time never runs back (`changes-in-order`).
//! The offsets are the docs', from the window's base, written here as the C tests write them.

mod cases;
mod clock_block;
mod converter;
mod counter;
mod dma;
mod dma_2d;
mod dma_core;
mod dma_lazy;
mod dma_traces;
mod fifo;
mod flag;
mod keyboard;
mod plans;
mod port;
mod slots;
mod timer;
mod uarts;

use sim::memory::{Bus, BusFault, Chip, Shape, Transfer, Width};
use sim::time::{Freq, Instant};
use sim_engine::Translator;
use sim_model_cortex_m::{CortexM, CortexMConfig};
use sim_test_support::allocations;

use super::BENCH_PERIPHERALS;
use crate::BenchMachine;
use crate::cpu_only::{FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine};
use crate::memory::{Absent, Flash, Ram};

// The slots.
const FLAG: u32 = 0x0000;
const COUNTER: u32 = 0x1000;
const FIFO: u32 = 0x2000;
const PORT: u32 = 0x3000;
const PORT2: u32 = 0x4000;
const TIM0: u32 = 0x5000;
const TIM1: u32 = 0x6000;
const TIM2: u32 = 0x7000;
const TIM3: u32 = 0x8000;
const ADC: u32 = 0x9000;
const CLK: u32 = 0xA000;
const DMA: u32 = 0xB000;
const FIFO2: u32 = 0xC000;
const COUNTER2: u32 = 0xD000;
const COUNTER3: u32 = 0xE000;
const UART0: u32 = 0xF000;
const UART1: u32 = 0x1_0000;
const PORTA: u32 = 0x1_1000;
/// The peripherals' slots, in the window's order.
const SLOTS: [u32; 18] = [
    FLAG, COUNTER, FIFO, PORT, PORT2, TIM0, TIM1, TIM2, TIM3, ADC, CLK, DMA, FIFO2, COUNTER2,
    COUNTER3, UART0, UART1, PORTA,
];
// A timer's registers that more than one module reaches; `CTRL` and `SR` the converter's too.
const CTRL: u32 = 0x00;
const ARR: u32 = 0x08;
const CNT: u32 = 0x0C;
const SR: u32 = 0x10;
const CCR: u32 = 0x18;
const CAPT: u32 = 0x1C;
const CAPN: u32 = 0x20;
// The converter's.
const DR: u32 = 0x08;
const COUNT: u32 = 0x0C;
// The clock block's.
const SRC: u32 = 0x00;
const DIV: u32 = 0x04;
const CSR: u32 = 0x08;
const ENR: u32 = 0x0C;
// The registers of the window's cases, from the base.
const FLAG_START: u32 = FLAG + 0x04;
const FLAG_DELAY: u32 = FLAG + 0x08;
const FLAG_STATUS: u32 = FLAG + 0x0C;
const CTR_CTRL: u32 = COUNTER;
const CTR_RELOAD: u32 = COUNTER + 0x04;
const CTR_VALUE: u32 = COUNTER + 0x08;
const CTR_STATUS: u32 = COUNTER + 0x0C;
const CTR_UP: u32 = COUNTER + 0x10;
const FIFO_CTRL: u32 = FIFO;
const FIFO_RX: u32 = FIFO + 0x08;

/// The test machines' core clock, 160 MHz.
// compile-time: 160 MHz is in 1 Hz to 10^12 Hz.
const CLOCK: Freq = match Freq::from_hz(160_000_000) {
    Ok(freq) => freq,
    Err(_) => panic!("160 MHz is a frequency"),
};

/// The picoseconds of a bench cycle.
const PS: u64 = 6_250;

/// The instant of the bench cycle `c`.
const fn at(c: u64) -> Instant {
    Instant::from_ps(c * PS)
}

/// One access of a case: `W` writes, `R` reads and expects its value.
#[derive(Clone, Copy, Debug)]
enum Op {
    W(u64, u32, u32),
    R(u64, u32, u32),
}

use Op::{R, W};

/// The word transfer at `offset` from the window's base.
fn word(offset: u32) -> Transfer {
    Transfer::new(BENCH_PERIPHERALS + offset, Width::W32).expect("an aligned word")
}

/// The bus of the chip `C` of the bench machine's state at reset.
fn bus<C: Chip<State = BenchMachine>>() -> Bus<C> {
    Bus::new(BenchMachine::reset(CLOCK))
}

/// A read of `offset` at the bench cycle `c`, after the models due wake.
fn read<C: Chip<State = BenchMachine>>(
    bus: &mut Bus<C>,
    c: u64,
    offset: u32,
) -> Result<u32, BusFault> {
    bus.wake(at(c));
    bus.read(word(offset), || at(c)).map(|(value, _)| value)
}

/// A write of `value` to `offset` at the bench cycle `c`, after the models due wake.
fn write<C: Chip<State = BenchMachine>>(
    bus: &mut Bus<C>,
    c: u64,
    offset: u32,
    value: u32,
) -> Result<(), BusFault> {
    bus.wake(at(c));
    bus.write(word(offset), value, || at(c)).map(|_| ())
}

/// The accesses `ops` on a new bus of `C`, each read against its value; the bus.
fn run_on<C: Chip<State = BenchMachine>>(name: &str, ops: &[Op]) -> Bus<C> {
    let mut bus = bus::<C>();
    for (k, &op) in ops.iter().enumerate() {
        match op {
            W(c, offset, value) => {
                assert_eq!(
                    write(&mut bus, c, offset, value),
                    Ok(()),
                    "{name}: access {}",
                    k + 1
                );
            }
            R(c, offset, value) => {
                assert_eq!(
                    read(&mut bus, c, offset),
                    Ok(value),
                    "{name}: access {} at +{offset:#x} @{c}",
                    k + 1
                );
            }
        }
    }
    bus
}

/// The accesses `ops` on the bench machine.
fn run(name: &str, ops: &[Op]) -> Bus<BenchMachine> {
    run_on::<BenchMachine>(name, ops)
}

/// The counts of the events on `bus`, in the order of the C model's kinds.
fn events<C: Chip<State = BenchMachine>>(bus: &Bus<C>) -> [u64; 16] {
    bus.state().events().kinds()
}

/// Each register of `registers` reads its value at reset, at 0 and again 100 000 cycles later, nothing having started.
fn unchanged_at_reset(registers: &[(u32, u32)]) {
    let ops: Vec<Op> = [0, 100_000]
        .into_iter()
        .flat_map(|c| {
            registers
                .iter()
                .map(move |&(offset, value)| R(c, offset, value))
        })
        .collect();
    run("reset", &ops);
}

/// Each register of `registers`, on a board of its own, keeps its bits of a write of every bit, then none of a write
/// of 0.
fn keeps(registers: &[(u32, u32)]) {
    for &(register, bits) in registers {
        let ops = [
            W(0, register, 0xFFFF_FFFF),
            R(1, register, bits),
            W(2, register, 0),
            R(3, register, 0),
        ];
        run("a register's bits", &ops);
    }
}

/// A read and a write of `width` at `offset` both fault and change nothing.
fn fault<C: Chip<State = BenchMachine>>(bus: &mut Bus<C>, offset: u32, width: Width) {
    let transfer = Transfer::new(BENCH_PERIPHERALS + offset, width).expect("an aligned transfer");
    let before = bus.state().clone();
    let read = bus.read(transfer, || at(0));
    assert_eq!(read, Err(BusFault::new()), "{offset:#x} {width:?}");
    let written = bus.write(transfer, u32::MAX, || at(0));
    assert_eq!(written, Err(BusFault::new()), "{offset:#x} {width:?}");
    assert_eq!(bus.state(), &before, "{offset:#x} {width:?}");
}

// The window's hand-worked cases (specs/architecture/bench-board.md, "The window's hand-worked cases").

#[test]
fn faults_and_offsets_with_no_register() {
    let mut bus = bus::<BenchMachine>();
    fault(&mut bus, 0x1_2000, Width::W32);
    fault(&mut bus, 0x1_F000, Width::W32);
    fault(&mut bus, 0x1010, Width::W16);
    run(
        "offsets with no register",
        &[R(0, 0x0014, 0), W(1, 0x0FFC, 5), R(2, CTR_UP, 2)],
    );
}

#[test]
fn one_clock_for_every_peripheral() {
    run(
        "one clock",
        &[
            W(0, FLAG_DELAY, 2),
            W(1, FLAG_START, 0),
            R(2, PORT, 0),
            R(3, PORT2, 0),
            R(4, FLAG_STATUS, 0xFF01),
        ],
    );
}

/// Time passes with no access: `F` sets 100 cycles after the `START` at 10; the counter's 1 005 steps since 200 are 100
/// reloads and 5 steps.
#[test]
fn time_that_passes_without_an_access() {
    run(
        "time that passes",
        &[
            W(0, FLAG_DELAY, 100),
            W(10, FLAG_START, 0),
            R(109, FLAG_STATUS, 0),
            R(110, FLAG_STATUS, 0xFF01),
            W(199, CTR_RELOAD, 9),
            W(200, CTR_CTRL, 1),
            R(1205, CTR_VALUE, 4),
            R(1205, CTR_STATUS, 1),
            R(1209, CTR_STATUS, 0),
            R(1210, CTR_STATUS, 1),
            R(5000, CTR_UP, 5000),
        ],
    );
}

/// Accesses at one instant act in their order: `DELAY` 0's `F`, the restart, `WRAP` read once, and the sequence.
#[test]
fn two_accesses_at_one_instant() {
    run(
        "one instant",
        &[
            W(5, FLAG_START, 0),
            R(5, FLAG_STATUS, 0xFF01),
            W(5, CTR_RELOAD, 2),
            W(5, CTR_CTRL, 1),
            R(5, CTR_VALUE, 2),
            R(8, CTR_VALUE, 2),
            R(8, CTR_STATUS, 1),
            R(8, CTR_STATUS, 0),
            R(8, CTR_UP, 8),
            R(8, CTR_UP, 8),
            W(8, FIFO_CTRL, 0x10),
            R(8, FIFO_RX, 0),
            R(8, FIFO_RX, 1),
        ],
    );
}

/// A time-dependent register reads by the access's instant, not by a count of accesses: the same accesses at other
/// instants read other values.
#[test]
fn time_is_the_instant_not_the_count() {
    // Early the counter restarts at 1 and the flags set at 7, late at 1 000 000 and at 3 000 004; the reads follow each
    // other a cycle apart, from 4 and from 10^9.
    run(
        "early",
        &[
            W(0, CTR_RELOAD, 3),
            W(1, CTR_CTRL, 1),
            W(2, FLAG_DELAY, 4),
            W(3, FLAG_START, 0),
            R(4, CTR_VALUE, 0),
            R(5, FLAG_STATUS, 0),
            R(6, CTR_UP, 6),
            R(7, CTR_STATUS, 1),
            R(8, CTR_VALUE, 0),
        ],
    );
    run(
        "late",
        &[
            W(0, CTR_RELOAD, 3),
            W(1_000_000, CTR_CTRL, 1),
            W(2_000_000, FLAG_DELAY, 4),
            W(3_000_000, FLAG_START, 0),
            R(1_000_000_000, CTR_VALUE, 3),
            R(1_000_000_001, FLAG_STATUS, 0xFF01),
            R(1_000_000_002, CTR_UP, 1_000_000_002),
            R(1_000_000_003, CTR_STATUS, 1),
            R(1_000_000_004, CTR_VALUE, 3),
        ],
    );
}

/// An offset in a slot that names no register reads 0 and changes nothing by a write.
#[test]
fn an_offset_that_names_no_register_reads_0_and_ignores_a_write() {
    let free = [
        FLAG + 0x14,
        FLAG + 0xFFC,
        COUNTER + 0x14,
        COUNTER + 0xFFC,
        FIFO + 0x14,
        FIFO + 0xFFC,
        PORT + 0x20,
        PORT + 0xFFC,
        PORT2 + 0x20,
        PORT2 + 0xFFC,
    ];
    for offset in free {
        let mut bus = bus::<BenchMachine>();
        let before = bus.state().clone();
        assert_eq!(write(&mut bus, 0, offset, 0xFFFF_FFFF), Ok(()));
        assert_eq!(read(&mut bus, 1, offset), Ok(0), "{offset:#x}");
        assert_eq!(bus.state(), &before, "{offset:#x}");
    }
}

/// The same at a timer and the clock block; and a write of a register the converter only reads.
#[test]
fn offsets_with_no_register() {
    run(
        "offsets with no register",
        &[
            R(0, TIM0 + 0x28, 0),
            W(0, TIM0 + 0x28, 5),
            R(0, TIM0 + 0x28, 0),
            R(0, CLK + 0xFFC, 0),
            W(0, CLK + 0xFFC, 1),
            W(0, ADC + COUNT, 5),
            R(0, ADC + COUNT, 0),
            W(0, ADC + DR, 5),
            R(0, ADC + DR, 0),
        ],
    );
}

/// A word at the start, the end, and within each slot that no peripheral is planned for, 18 to 31, and past the
/// port's registers in its slot: no target, a bus fault.
#[test]
fn an_empty_slot_is_a_bus_fault() {
    let mut bus = bus::<BenchMachine>();
    for slot in (18..32).map(|slot| slot * 0x1000) {
        for offset in [0, 0x8, 0x10, 0xFFC] {
            fault(&mut bus, slot + offset, Width::W32);
        }
    }
    for offset in [0x18, 0xFFC] {
        fault(&mut bus, PORTA + offset, Width::W32);
    }
}

/// A byte and a halfword at each slot's base but the port's, whose reads take any width, and at any register of the slots 0 to 4: a bus fault, and nothing
/// changes.
#[test]
fn a_narrow_access_is_a_bus_fault() {
    let mut bus = bus::<BenchMachine>();
    for slot in SLOTS {
        if slot != PORTA {
            fault(&mut bus, slot, Width::W8);
            fault(&mut bus, slot, Width::W16);
        }
    }
    for (slot, registers) in [(FLAG, 5), (COUNTER, 5), (FIFO, 5), (PORT, 8), (PORT2, 8)] {
        for register in (0..registers).map(|k| slot + 4 * k) {
            fault(&mut bus, register, Width::W8);
            fault(&mut bus, register + 2, Width::W16);
        }
    }
}

/// `shape-is-the-model-s` of the bench machine: the flash's and the SRAM's shapes are their models', each of the 46
/// dummies' an absent window's of its size (42 of 1 KB, the DMA2D's 3 KB, and 3 of 4 KB), and each of the 18 bench
/// peripherals' its view's.
#[test]
fn each_bench_machine_target_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = BenchMachine::TARGETS.iter().map(|t| t.shape).collect();
    let memories = [
        Shape::of::<Flash<FLASH_SIZE>>(),
        Shape::of::<Ram<SRAM_SIZE>>(),
    ];
    assert_eq!(shapes[..2], memories);
    let (dummies, board) = shapes[2..].split_at(46);
    let absent = [
        Shape::of::<Absent<0x400>>(),
        Shape::of::<Absent<0xC00>>(),
        Shape::of::<Absent<0x1000>>(),
    ];
    let counts = absent.map(|shape| dummies.iter().filter(|&&d| d == shape).count());
    assert_eq!(counts, [42, 1, 3]);
    let (port, timer) = (Shape::of::<super::BenchPort>(), Shape::of::<super::Timer>());
    assert_eq!(
        board,
        [
            Shape::of::<super::BenchFlag>(),
            Shape::of::<super::BenchCounter>(),
            Shape::of::<super::FifoEnd<'_, 0>>(),
            port,
            port,
            timer,
            timer,
            timer,
            timer,
            Shape::of::<super::Converter>(),
            Shape::of::<super::ClockBlock>(),
            Shape::of::<super::BenchDma>(),
            Shape::of::<super::FifoEnd<'_, 1>>(),
            Shape::of::<super::BenchCounter>(),
            Shape::of::<super::BenchCounter>(),
            Shape::of::<super::Uart>(),
            Shape::of::<super::Uart>(),
            Shape::of::<crate::gpio::Port<'_, 0>>(),
        ]
    );
}

/// The C model's seeded traces (`tools/bench/peripherals/sig_traces.c`), which `./x test-tools tools/bench` checks are
/// its output: each replayed on a new bench machine, every read and the event counts at its end the C model's. A trace
/// counts its offsets from `TIM0`'s slot.
#[test]
fn the_c_model_s_traces_replay_exactly() {
    let text = include_str!("../../tests/data/sig-traces.txt");
    let number = |s: &str, radix| u64::from_str_radix(s, radix).expect("a number of the trace");
    let (mut machine, mut name, mut traces) = (bus::<BenchMachine>(), String::new(), 0);
    for (k, line) in text.lines().enumerate() {
        let fields: Vec<&str> = line.split(' ').collect();
        let place = || format!("{name}, line {}", k + 1);
        match fields[..] {
            ["trace", scenario, seed] => {
                (machine, name) = (bus::<BenchMachine>(), format!("{scenario} {seed}"));
                traces += 1;
            }
            [op @ ("W" | "R"), c, offset, value] => {
                let (c, value) = (number(c, 10), number(value, 16));
                let offset = TIM0 + u32::try_from(number(offset, 16)).expect("an offset");
                if op == "W" {
                    let value = u32::try_from(value).expect("a word");
                    assert_eq!(write(&mut machine, c, offset, value), Ok(()), "{}", place());
                } else {
                    assert_eq!(
                        read(&mut machine, c, offset).map(u64::from),
                        Ok(value),
                        "{}",
                        place()
                    );
                }
            }
            ["E", ..] => {
                let counts: Vec<u64> = fields[1..].iter().map(|s| number(s, 10)).collect();
                assert_eq!(events(&machine)[..], counts[..], "{}", place());
            }
            _ => panic!("{}: not a line of a trace: {line}", place()),
        }
    }
    assert_eq!(traces, 72);
}

/// A halfword of a Thumb encoding from `value`, which fits.
fn half(value: u32) -> u16 {
    u16::try_from(value).expect("a field of an encoding")
}

/// `LDR rt, [pc, #4 word]` (T1, §C2.4.77).
fn ldr_lit(rt: u32, word: u32) -> u16 {
    half(0x4800 | rt << 8 | word)
}

/// `STR rt, [rn, #offset]` (T1, §C2.4.183).
fn str_imm(rt: u32, rn: u32, offset: u32) -> u16 {
    half(0x6000 | (offset / 4) << 6 | rn << 3 | rt)
}

/// `LDR rt, [rn, #offset]` (T1, §C2.4.78).
fn ldr_imm(rt: u32, rn: u32, offset: u32) -> u16 {
    half(0x6800 | (offset / 4) << 6 | rn << 3 | rt)
}

/// `MOVS rd, #imm8` (T1, §C2.4.119).
fn movs(rd: u32, imm: u32) -> u16 {
    half(0x2000 | rd << 8 | imm)
}

/// The loop of [`kernels`]: `CLK.SRC` toggled by `EORS r7, r0` (T1, §C2.4.38), so that `TIM3`'s updates switch the
/// bus clock under `TIM0`; `TIM0.CNT`, `TIM2.CAPN` and `CAPT`, `ADC.DR`, and the flags read; `TIM0`'s compare moved
/// earlier.
fn kernels_loop() -> Vec<u16> {
    let mut code = vec![movs(0, 1), 0x4047, str_imm(7, 6, SRC)];
    for (rn, offset) in [
        (1, CNT),
        (3, CAPN),
        (3, CAPT),
        (5, DR),
        (1, SR),
        (6, CSR),
        (3, SR),
        (2, SR),
    ] {
        code.push(ldr_imm(0, rn, offset));
    }
    code.extend([
        movs(0, 25),
        str_imm(0, 1, CCR),
        movs(0, 10),
        str_imm(0, 1, CCR),
    ]);
    code
}

/// A program of each kernel's work, in Thumb (DDI0553 rB.z): r1 to r6 `TIM0`, `TIM1`, `TIM2`, `TIM3`, `ADC`, and `CLK`
/// from a literal pool; `TIM3` on the bench clock updating every 100 cycles, `TIM0` on the bus clock, `TIM1` started by
/// `TIM0`'s updates on 48 MHz, `TIM2` capturing `TIM1`'s output, the converter back to back; then [`kernels_loop`], and
/// `B` back to it (T2, §C2.4.19).
fn kernels() -> Vec<u16> {
    let set: [(u32, u32, u32); 9] = [
        (4, ARR, 99),
        (4, CTRL, 1),
        (1, ARR, 29),
        (1, CTRL, 7),
        (2, ARR, 79),
        (2, CCR, 30),
        (2, CTRL, 0xD),
        (3, CTRL, 0x25),
        (5, CTRL, 5),
    ];
    let body = kernels_loop();
    // The six literals' loads, the setup and `MOVS r7, #0`, the loop, its branch; the pool word-aligned after them.
    let pool = (6 + set.len() * 2 + 1 + body.len() + 1 + 1) & !1;
    let mut code = Vec::new();
    for r in 0..6 {
        // The literal's word from the load's pc + 4, aligned down to a word.
        let pc = (2 * r + 4) & !3;
        let word = (2 * pool + 4 * r - pc) / 4;
        code.push(ldr_lit(
            u32::try_from(r + 1).expect("a register"),
            u32::try_from(word).expect("a word"),
        ));
    }
    for (rn, offset, value) in set {
        code.extend([movs(0, value), str_imm(0, rn, offset)]);
    }
    code.push(movs(7, 0));
    let top = code.len();
    code.extend(body);
    // The branch's offset in halfwords from its pc + 4, 11 bits.
    let back = (top + 0x800 - (code.len() + 2)) & 0x7FF;
    code.push(half(0xE000 | u32::try_from(back).expect("11 bits")));
    code.resize(pool, 0xBF00); // NOP (T1, §C2.4.123)
    for block in [TIM0, TIM1, TIM2, TIM3, ADC, CLK] {
        let base = BENCH_PERIPHERALS + block;
        code.extend([half(base & 0xFFFF), half(base >> 16)]);
    }
    code
}

/// A warmed run of [`kernels`] on the bench machine, its wake-ups, reactions, and callbacks among it, allocates nothing
/// over 200 runs of 300 cycles each.
#[test]
fn a_warmed_run_of_the_kernels_work_allocates_nothing() {
    const ENTRY: u32 = FLASH + 0x100;
    let mut bus = Bus::<BenchMachine>::new(BenchMachine::reset(CLOCK));
    let flash = bus.view_mut(FLASH).expect("the flash has a view");
    flash[0..4].copy_from_slice(&(SRAM + SRAM_SIZE).to_le_bytes());
    flash[4..8].copy_from_slice(&(ENTRY | 1).to_le_bytes());
    for (k, halfword) in kernels().iter().enumerate() {
        let at = (ENTRY - FLASH) as usize + 2 * k;
        flash[at..at + 2].copy_from_slice(&halfword.to_le_bytes());
    }
    let config = CortexMConfig {
        vtor: FLASH,
        halting_debug: true,
    };
    let mut core = CortexM::new(
        config,
        bus,
        Translator::new().expect("the translator builds"),
    );
    core.run_until(at(20_000));
    let warmed = events(core.bus());
    assert!(
        warmed[0] > 0 && warmed[3] > 0 && warmed[10] > 0 && warmed[12] > 0 && warmed[13] > 0,
        "{warmed:?}"
    );
    let mut end = 20_000;
    let counted = allocations(|| {
        for _ in 0..200 {
            end += 300;
            core.run_until(at(end));
        }
    });
    assert_eq!(core.stop(), None);
    assert!(events(core.bus())[13] > warmed[13]);
    assert_eq!(counted, 0);
}
