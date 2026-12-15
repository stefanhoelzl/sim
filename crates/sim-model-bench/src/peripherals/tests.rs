//! The bench peripherals through their five targets: every register at reset, written and read back, the accesses that
//! fault and don't count, the offsets that name no register, and the hand-worked cases of
//! specs/planned/memory-access/bench-peripherals-competitors.md ("Hand-worked cases"), which the C model's test runs too.
//! The register offsets from the base are bench-board.md's, written here as the tables give them. An access reaches its
//! block's view as the bus makes it, by `sim::memory::read` and `write` over the block's bytes, none; a gap between the
//! blocks is no target's, so its access goes through the bench machine's bus.

use sim::memory::{Access, Bus, BusFault, Chip, Shape, Transfer, View, Width};
use sim::time::{Freq, Instant};

use super::{
    AccessCount, BENCH_PERIPHERALS, BLOCK, BenchPeripherals, Block, BlockView, COUNTER, FIFO, FLAG,
    PORT, PORT2,
};
use crate::BenchMachine;
use crate::cpu_only::{FLASH_SIZE, SRAM_SIZE, TestMachine};
use crate::memory::{Absent, Flash, Ram};

const FLAG_CTRL: u32 = FLAG;
const FLAG_START: u32 = FLAG + 0x04;
const FLAG_DELAY: u32 = FLAG + 0x08;
const FLAG_STATUS: u32 = FLAG + 0x0C;
const FLAG_DATA: u32 = FLAG + 0x10;
const CTR_CTRL: u32 = COUNTER;
const CTR_RELOAD: u32 = COUNTER + 0x04;
const CTR_VALUE: u32 = COUNTER + 0x08;
const CTR_STATUS: u32 = COUNTER + 0x0C;
const CTR_UP: u32 = COUNTER + 0x10;
const FIFO_CTRL: u32 = FIFO;
const FIFO_PERIOD: u32 = FIFO + 0x04;
const FIFO_RX: u32 = FIFO + 0x08;
const FIFO_STATUS: u32 = FIFO + 0x0C;
const FIFO_TX: u32 = FIFO + 0x10;
const PORT_OUT: u32 = PORT;
const PORT_SETCLR: u32 = PORT + 0x04;
const PORT_CFG5: u32 = PORT + 0x1C;
const PORT2_OUT: u32 = PORT2;

/// Every register of a `BenchPort` at `base`: `OUT`, `SETCLR`, `CFG0` to `CFG5`.
fn port_registers(base: u32) -> impl Iterator<Item = u32> {
    (0..8).map(move |k| base + 4 * k)
}

/// Every register of the five blocks, in address order.
fn registers() -> Vec<u32> {
    let five = |base: u32| (0..5).map(move |k| base + 4 * k);
    five(FLAG)
        .chain(five(COUNTER))
        .chain(five(FIFO))
        .chain(port_registers(PORT))
        .chain(port_registers(PORT2))
        .collect()
}

/// The `UP` cases' count, 2^32 - 1.
const UP_LAST: u64 = (1 << 32) - 1;

/// One step of a case: `W` writes a word, `R` reads one at the count t and expects its value, `Fault` is a read and a
/// write of the width at the offset that both fault.
#[derive(Clone, Copy, Debug)]
enum Op {
    W(u32, u32),
    R(u32, u64, u32),
    Fault(u32, Width),
}

use Op::{Fault, R, W};

/// The test machines' core clock, 160 MHz.
// compile-time: 160 MHz is in 1 Hz to 10^12 Hz.
const CLOCK: Freq = match Freq::from_hz(160_000_000) {
    Ok(freq) => freq,
    Err(_) => panic!("160 MHz is a frequency"),
};

/// The block that holds `offset` from the base and the offset in it; `None` in a gap between the blocks.
fn block(offset: u32) -> Option<(Block, u32)> {
    let block = match offset & !(BLOCK - 1) {
        FLAG => Block::Flag,
        COUNTER => Block::Counter,
        FIFO => Block::Fifo,
        PORT => Block::Port,
        PORT2 => Block::Port2,
        _ => return None,
    };
    Some((block, offset & (BLOCK - 1)))
}

/// The access of `width` at `offset` in its block, its block; the instant plays no part, so each access gets another.
fn access(offset: u32, width: Width, at: u64) -> (Block, Access) {
    let (block, offset) = block(offset).expect("the offset is inside a block");
    let access = Access::new(offset, width, Instant::from_ps(at * 6_250 + 17));
    (block, access)
}

/// The read of `width` at `offset` from the base on `p`, at the instant of `at`, through its block's view.
fn read(p: &mut BenchPeripherals, offset: u32, width: Width, at: u64) -> Result<u32, BusFault> {
    let (block, access) = access(offset, width, at);
    sim::memory::read(&mut p.block(block), &mut View::of(&mut []), access)
}

/// The write of `value`, as [`read`].
fn write(
    p: &mut BenchPeripherals,
    offset: u32,
    width: Width,
    at: u64,
    value: u32,
) -> Result<(), BusFault> {
    let (block, access) = access(offset, width, at);
    sim::memory::write(&mut p.block(block), &mut View::of(&mut []), access, value)
}

/// Step `k` of a case on `p`, `op` at the instant of `at`.
fn step(p: &mut BenchPeripherals, k: usize, op: Op, at: u64) {
    let before = p.count;
    match op {
        W(offset, value) => {
            let written = write(p, offset, Width::W32, at, value);
            assert_eq!(written, Ok(()), "op {k}: {op:?}");
            assert_eq!(p.count, AccessCount::new(before.get() + 1), "op {k}");
        }
        R(offset, t, value) => {
            assert_eq!(before, AccessCount::new(t), "op {k}: {op:?}, its t");
            let read = read(p, offset, Width::W32, at);
            assert_eq!(read, Ok(value), "op {k}: {op:?}");
            assert_eq!(p.count, AccessCount::new(t + 1), "op {k}");
        }
        Fault(offset, width) => fault(p, offset, width),
    }
}

/// A read and a write of `width` at `offset` both fault and change nothing, the count included: in a block, through
/// its view; in a gap, through the bench machine's bus, whose state is the bench peripherals' with the memories'.
fn fault(p: &mut BenchPeripherals, offset: u32, width: Width) {
    let what = format!("{width:?} at {offset:#x}");
    if block(offset).is_none() {
        return gap(offset, width, &what);
    }
    let state = p.clone();
    assert_eq!(read(p, offset, width, 0), Err(BusFault::new()), "{what}");
    let written = write(p, offset, width, 0, u32::MAX);
    assert_eq!(written, Err(BusFault::new()), "{what}");
    assert_eq!(*p, state, "{what} changed the state");
}

/// A read and a write of `width` at `offset` from the base, in a gap between the blocks, through the bench machine's
/// bus: both fault and change nothing.
fn gap(offset: u32, width: Width, what: &str) {
    let mut bus = Bus::<BenchMachine>::new(BenchMachine::reset(CLOCK));
    let transfer = Transfer::new(BENCH_PERIPHERALS + offset, width)
        .expect("the gap's offset is aligned to its width");
    let at = || Instant::from_ps(0);
    assert_eq!(bus.read(transfer, at), Err(BusFault::new()), "{what}");
    let written = bus.write(transfer, u32::MAX, at);
    assert_eq!(written, Err(BusFault::new()), "{what}");
    assert_eq!(
        bus,
        Bus::new(BenchMachine::reset(CLOCK)),
        "{what} changed the state"
    );
    // The count is still 0: `UP` reads it, the bus's instant then taken.
    let up = Transfer::new(BENCH_PERIPHERALS + CTR_UP, Width::W32)
        .expect("the address of UP is word-aligned");
    assert_eq!(bus.read(up, at), Ok((0, None)), "{what} counted");
}

/// Runs `ops` on `p`: each access that counts takes the next count, a faulting one none and changes nothing.
fn run(p: &mut BenchPeripherals, ops: &[Op]) {
    for (k, &op) in ops.iter().enumerate() {
        step(
            p,
            k,
            op,
            u64::try_from(k).expect("the op's index fits a u64"),
        );
    }
}

/// Runs `ops` from reset.
fn case(ops: &[Op]) {
    run(&mut BenchPeripherals::default(), ops);
}

#[test]
fn reset_is_the_count_zero() {
    assert_eq!(
        BenchPeripherals::default(),
        BenchPeripherals::at(AccessCount::new(0))
    );
    assert_eq!(BenchPeripherals::default().count, AccessCount::default());
}

// ---------------------------------------------------------------------------------------- the hand-worked cases

/// Case "reset": every register reads 0, but `Ctr.UP`, which reads its t.
#[test]
fn reset() {
    let ops: Vec<Op> = registers()
        .into_iter()
        .zip(0..)
        .map(|(r, t)| {
            R(
                r,
                t,
                if r == CTR_UP {
                    u32::try_from(t).expect("the instant fits a u32")
                } else {
                    0
                },
            )
        })
        .collect();
    assert_eq!(ops.len(), 31);
    case(&ops);
}

#[test]
fn f_at_start_plus_delay() {
    case(&[
        W(FLAG_DELAY, 3),
        W(FLAG_START, 0),
        R(FLAG_STATUS, 2, 0),
        R(FLAG_STATUS, 3, 0),
        R(FLAG_STATUS, 4, 0xFF01),
    ]);
}

#[test]
fn delay_0() {
    case(&[W(FLAG_START, 0), R(FLAG_STATUS, 1, 0xFF01)]);
}

#[test]
fn a_w1c_before_f_sets() {
    case(&[
        W(FLAG_DELAY, 3),
        W(FLAG_START, 0),
        W(FLAG_STATUS, 1),
        R(FLAG_STATUS, 3, 0),
        R(FLAG_STATUS, 4, 0xFF01),
    ]);
}

#[test]
fn a_w1c_after_f_sets() {
    case(&[
        W(FLAG_START, 0),
        W(FLAG_STATUS, 0x101),
        R(FLAG_STATUS, 2, 0xFE00),
    ]);
}

#[test]
fn a_start_while_pending() {
    case(&[
        W(FLAG_DELAY, 2),
        W(FLAG_START, 0),
        W(FLAG_START, 0),
        R(FLAG_STATUS, 3, 0),
        R(FLAG_STATUS, 4, 0xFF01),
    ]);
}

#[test]
fn bench_flag_s_bits() {
    case(&[
        W(FLAG_CTRL, 0xFFFF_FFFF),
        R(FLAG_CTRL, 1, 1),
        W(FLAG_DELAY, 0xFFFF_FFFF),
        R(FLAG_DELAY, 3, 0x01FF_FFFF),
        W(FLAG_DATA, 0x1234_5678),
        R(FLAG_DATA, 5, 0x1234_5678),
        R(FLAG_START, 6, 0),
    ]);
}

#[test]
fn a_reload_wrap_read_once() {
    case(&[
        W(CTR_RELOAD, 2),
        W(CTR_CTRL, 1),
        R(CTR_VALUE, 2, 1),
        R(CTR_VALUE, 3, 0),
        R(CTR_VALUE, 4, 2),
        R(CTR_STATUS, 5, 1),
        R(CTR_STATUS, 6, 0),
    ]);
}

#[test]
fn two_reloads_one_wrap_read() {
    case(&[
        W(CTR_RELOAD, 1),
        W(CTR_CTRL, 1),
        R(CTR_VALUE, 2, 0),
        R(CTR_VALUE, 3, 1),
        R(CTR_VALUE, 4, 0),
        R(CTR_STATUS, 5, 1),
        R(CTR_STATUS, 6, 0),
    ]);
}

#[test]
fn a_reload_write_restarts_and_clears_wrap() {
    case(&[
        W(CTR_RELOAD, 1),
        W(CTR_CTRL, 1),
        R(CTR_VALUE, 2, 0),
        R(CTR_VALUE, 3, 1),
        W(CTR_RELOAD, 5),
        R(CTR_STATUS, 5, 0),
        R(CTR_VALUE, 6, 3),
    ]);
}

#[test]
fn en_held_set_and_other_ctrl_writes() {
    case(&[
        W(CTR_RELOAD, 5),
        W(CTR_CTRL, 1),
        R(CTR_VALUE, 2, 4),
        W(CTR_CTRL, 3),
        R(CTR_VALUE, 4, 2),
        W(CTR_CTRL, 0),
        R(CTR_VALUE, 6, 1),
        R(CTR_VALUE, 7, 1),
        W(CTR_CTRL, 1),
        R(CTR_VALUE, 9, 4),
        R(CTR_CTRL, 10, 1),
    ]);
}

#[test]
fn up_modulo_2_32() {
    let mut p = BenchPeripherals::at(AccessCount::new(UP_LAST));
    run(
        &mut p,
        &[R(CTR_UP, UP_LAST, 0xFFFF_FFFF), R(CTR_UP, UP_LAST + 1, 0)],
    );
}

#[test]
fn ready_and_the_sequence() {
    case(&[
        R(FIFO_RX, 0, 0),
        R(FIFO_STATUS, 1, 0),
        W(FIFO_CTRL, 0x10),
        R(FIFO_STATUS, 3, 0x101),
        R(FIFO_RX, 4, 0),
        R(FIFO_RX, 5, 1),
        W(FIFO_CTRL, 0x10),
        R(FIFO_RX, 7, 2),
        W(FIFO_CTRL, 0),
        R(FIFO_RX, 9, 0),
        R(FIFO_STATUS, 10, 0),
        W(FIFO_CTRL, 0x10),
        R(FIFO_RX, 12, 3),
    ]);
}

#[test]
fn bench_fifo_s_bits() {
    case(&[
        W(FIFO_CTRL, 0xFFFF_FFFF),
        R(FIFO_CTRL, 1, 0x1F),
        W(FIFO_PERIOD, 0xFFFF_FFFF),
        R(FIFO_PERIOD, 3, 0xFFFF_FFFF),
        W(FIFO_TX, 7),
        W(FIFO_STATUS, 0xFFFF_FFFF),
        R(FIFO_STATUS, 6, 0x101),
        R(FIFO_RX, 7, 0),
    ]);
}

#[test]
fn bench_port() {
    case(&[
        W(PORT_OUT, 0xFFFF_00F0),
        R(PORT_OUT, 1, 0xF0),
        W(PORT_SETCLR, 0x0001_0003),
        R(PORT_OUT, 3, 0xF2),
        R(PORT_SETCLR, 4, 0),
        W(PORT_CFG5, 0xFFFF_FFFF),
        R(PORT_CFG5, 6, 0xFFFF_FFFF),
        R(PORT2_OUT, 7, 0),
    ]);
}

#[test]
fn faults_and_offsets_with_no_register() {
    case(&[
        Fault(0x0000, Width::W32),
        Fault(0x5000, Width::W32),
        Fault(0x2010, Width::W16),
        R(0x1014, 0, 0),
        W(0x1FFC, 5),
        R(CTR_UP, 2, 2),
    ]);
}

#[test]
fn one_count_for_the_five() {
    case(&[
        W(FLAG_DELAY, 2),
        W(FLAG_START, 0),
        R(PORT_OUT, 2, 0),
        R(PORT2_OUT, 3, 0),
        R(FLAG_STATUS, 4, 0xFF01),
    ]);
}

// ------------------------------------------------------------------------------------------- per peripheral

/// Each register written with every bit set, then read back: what it keeps. `START`, `TX`, `SETCLR`, and the
/// `STATUS` and `VALUE` registers act or read their state instead; their rules are the cases above.
#[test]
fn each_storing_register_keeps_its_bits() {
    let kept = [
        (FLAG_CTRL, 1),
        (FLAG_DELAY, 0x01FF_FFFF),
        (FLAG_DATA, 0xFFFF_FFFF),
        (CTR_CTRL, 3),
        (CTR_RELOAD, 0xFFFF_FFFF),
        (FIFO_CTRL, 0x1F),
        (FIFO_PERIOD, 0xFFFF_FFFF),
        (PORT_OUT, 0xFFFF),
        (PORT2_OUT, 0xFFFF),
    ];
    let cfgs = port_registers(PORT)
        .skip(2)
        .chain(port_registers(PORT2).skip(2))
        .map(|r| (r, 0xFFFF_FFFF));
    for (register, bits) in kept.into_iter().chain(cfgs) {
        let mut p = BenchPeripherals::default();
        run(&mut p, &[W(register, 0xFFFF_FFFF), R(register, 1, bits)]);
        run(&mut p, &[W(register, 0), R(register, 3, 0)]);
    }
}

/// The two ports are two instances: a write to one leaves the other.
#[test]
fn the_two_ports_are_apart() {
    let mut p = BenchPeripherals::default();
    let writes: Vec<Op> = port_registers(PORT).map(|r| W(r, 0xFFFF_FFFF)).collect();
    run(&mut p, &writes);
    let reads: Vec<Op> = port_registers(PORT2)
        .zip(8..)
        .map(|(r, t)| R(r, t, 0))
        .collect();
    run(&mut p, &reads);
}

/// A byte or a halfword at any register of the five, and a word in each gap and in the gap's last word, faults and
/// doesn't count.
#[test]
fn a_narrower_access_and_a_gap_fault_without_counting() {
    let mut ops: Vec<Op> = registers()
        .into_iter()
        .flat_map(|r| [Fault(r, Width::W8), Fault(r + 2, Width::W16)])
        .collect();
    for gap in [
        0x0000, 0x5000, 0x6000, 0x7000, 0x8000, 0x9000, 0xA000, 0xB000, 0xC000,
    ] {
        ops.extend([Fault(gap, Width::W32), Fault(gap + 0xFFC, Width::W32)]);
    }
    ops.push(R(CTR_UP, 0, 0));
    case(&ops);
}

/// An offset inside a block that names no register reads 0, ignores a write, and counts.
#[test]
fn an_offset_that_names_no_register_reads_0_ignores_a_write_and_counts() {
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
        let mut p = BenchPeripherals::default();
        run(&mut p, &[W(offset, 0xFFFF_FFFF), R(offset, 1, 0)]);
        assert_eq!(p, BenchPeripherals::at(AccessCount::new(2)), "{offset:#x}");
    }
}

/// `UP` reads the count modulo 2^32 far past it too, and a time-dependent register reads by the count, not by the
/// access's instant: the same accesses at other instants read the same.
#[test]
fn time_is_the_count_not_the_instant() {
    let writes = [
        (CTR_RELOAD, 3),
        (CTR_CTRL, 1),
        (FLAG_DELAY, 4),
        (FLAG_START, 0),
    ];
    let mut early = BenchPeripherals::default();
    let mut late = BenchPeripherals::default();
    for (k, (offset, value)) in writes.into_iter().enumerate() {
        let k = u64::try_from(k).expect("the write's index fits a u64");
        write(&mut early, offset, Width::W32, k, value).expect("the early write is answered");
        write(&mut late, offset, Width::W32, 1_000_000 * k, value)
            .expect("the late write is answered");
    }
    for (k, register) in [CTR_VALUE, FLAG_STATUS, CTR_UP, CTR_STATUS, CTR_VALUE]
        .into_iter()
        .enumerate()
    {
        let k = u64::try_from(k).expect("the read's index fits a u64");
        assert_eq!(
            read(&mut early, register, Width::W32, k),
            read(&mut late, register, Width::W32, 1_000_000_000 + k),
            "{register:#x}"
        );
    }
    assert_eq!(early, late);
    let mut far = BenchPeripherals::at(AccessCount::new(5 << 32 | 7));
    run(&mut far, &[R(CTR_UP, 5 << 32 | 7, 7)]);
}

/// A `CTRL` write that clears `EN` holds `WRAP` with `VALUE`: a `STATUS` read returns it once, and the count goes on
/// without a reload.
#[test]
fn wrap_is_held_with_value_while_en_is_clear() {
    case(&[
        W(CTR_RELOAD, 1),
        W(CTR_CTRL, 1),
        R(CTR_VALUE, 2, 0),
        W(CTR_CTRL, 0),
        R(CTR_VALUE, 4, 1),
        R(CTR_STATUS, 5, 1),
        R(CTR_STATUS, 6, 0),
        R(CTR_VALUE, 7, 1),
        R(CTR_CTRL, 8, 0),
    ]);
}

/// `shape-is-the-model-s` of the bench machine: the flash's and the SRAM's shapes are their models', each of the 46
/// dummies' an absent window's of its size (42 of 1 KB, the DMA2D's 3 KB, and 3 of 4 KB), and each of the five blocks'
/// the block's view's.
#[test]
fn each_bench_machine_target_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = BenchMachine::TARGETS.iter().map(|t| t.shape).collect();
    let memories = [
        Shape::of::<Flash<FLASH_SIZE>>(),
        Shape::of::<Ram<SRAM_SIZE>>(),
    ];
    assert_eq!(shapes[..2], memories);
    let (dummies, rest) = shapes[2..].split_at(46);
    let (blocks, sig) = rest.split_at(5);
    let absent = [
        Shape::of::<Absent<0x400>>(),
        Shape::of::<Absent<0xC00>>(),
        Shape::of::<Absent<0x1000>>(),
    ];
    let counts = absent.map(|shape| dummies.iter().filter(|&&d| d == shape).count());
    assert_eq!(counts, [42, 1, 3]);
    assert_eq!(blocks, [Shape::of::<BlockView<'static>>(); 5]);
    let timer = Shape::of::<crate::sig::Timer>();
    let (converter, clock) = (
        Shape::of::<crate::sig::Converter>(),
        Shape::of::<crate::sig::ClockBlock>(),
    );
    assert_eq!(sig, [timer, timer, timer, timer, converter, clock]);
}

/// Each of `CFG0` to `CFG5` of both ports holds its own value: six values written, each read back from its register.
#[test]
fn each_port_s_cfg_registers_hold_their_own_values() {
    let mut p = BenchPeripherals::default();
    for base in [PORT, PORT2] {
        let cfgs = || (0..6u32).map(|k| (base + 0x08 + 4 * k, 0x1000 * (k + 1) + base));
        for (at, (offset, value)) in (0..).zip(cfgs()) {
            assert_eq!(write(&mut p, offset, Width::W32, at, value), Ok(()));
        }
        for (at, (offset, value)) in (10..).zip(cfgs()) {
            assert_eq!(
                read(&mut p, offset, Width::W32, at),
                Ok(value),
                "{offset:#x}"
            );
        }
    }
}

/// `SETCLR` sets the pins of its bits 15:0 whether or not they're set: a pin set twice stays set, beside one set once.
#[test]
fn setclr_keeps_a_pin_that_is_set_already_set() {
    let mut p = BenchPeripherals::default();
    assert_eq!(write(&mut p, PORT_SETCLR, Width::W32, 0, 0b01), Ok(()));
    assert_eq!(write(&mut p, PORT_SETCLR, Width::W32, 1, 0b11), Ok(()));
    assert_eq!(read(&mut p, PORT_OUT, Width::W32, 2), Ok(0b11));
}
