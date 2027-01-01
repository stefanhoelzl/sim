//! What the table of the channels' cases leaves out: the cases beyond it of the C model's tests
//! (`tools/bench/peripherals/test_dma.c`), the memories' ends against the bus, a request taken back, and the counts.

use sim::memory::{Bus, Chip, Transfer, Width};

use super::super::cases::Op::{L, M, R, S, W};
use super::super::cases::{
    END, NOWHERE, OWN, RAM, RAM4, REFUSED, check, check_refused, counts, descriptor, register,
    start_at,
};
use super::super::{at, bus, read, write};
use super::{
    CFG0, COUNT, CTR_CTRL, CTR_RELOAD, CTRL, D, D1, DST, FIFO_CTRL, FIFO_PERIOD, FIFO_STATUS, LAST,
    MARK, NEXT, RX, SRC, STATUS, TX, counter, fifo, list, start,
};
use crate::cpu_only::{FLASH, FLASH_SIZE, SRAM, SRAM_SIZE};
use crate::machine::MEMORIES;
use crate::{BenchMachine, DmaEvents};

const CTR2: u32 = 0xD000;
const CTR3: u32 = 0xE000;
const FIFO2_CTRL: u32 = 0xC000;
const FIFO2_PERIOD: u32 = 0xC004;
const FIFO2_RX: u32 = 0xC008;
const FIFO2_STATUS: u32 = 0xC00C;
const CTR_VALUE: u32 = 0x1008;

/// Every register of a channel, 0; an offset past them, and one past the 2D unit's, name none.
#[test]
fn reset() {
    let mut ops: Vec<_> = (0..7).map(|k| R(0, D + 4 * k, 0)).collect();
    for free in [D + 0x1C, D1 + 0x1C, D + 0x12C, D + 0x200, D + 0xFFC] {
        ops.extend([W(0, free, 5), R(0, free, 0)]);
    }
    ops.push(L(0, 0));
    check("reset", &[&ops]);
}

/// Each channel is a set of registers of its own, which keep their bits.
#[test]
fn each_channel_s_registers_hold_their_own_values() {
    let registers = || {
        (0..8).flat_map(|n| {
            [SRC, DST, COUNT, NEXT, MARK]
                .map(|r| (D + 0x20 * n + r, 0xF000_0000 | n << 8 | r))
                .into_iter()
                .chain([(D + 0x20 * n + CTRL, 0xF_F7FE - 2 * n)])
        })
    };
    let written: Vec<_> = registers().map(|(r, v)| W(0, r, v)).collect();
    let read: Vec<_> = registers().map(|(r, v)| R(1, r, v)).collect();
    check("the registers", &[&written, &read]);
    let ops = [W(0, D + CTRL, 0xFFFF_FFFE), R(0, D + CTRL, 0xF_F7FE)];
    check("CTRL's bits", &[&ops]);
}

/// `SIZE` 3, `REQ` 8, and a descriptor's `COUNT` of 0.
#[test]
fn starts_that_no_beat_shows_wrong() {
    let ops = [
        W(0, D + STATUS, 4),
        W(0, D + NEXT, RAM + 0x200),
        W(0, D + CTRL, 0x5C1),
        R(0, D + STATUS, 4),
        M(0, 0x210, OWN),
    ];
    check(
        "starts that no beat shows wrong",
        &[
            &descriptor(0x200, [RAM, RAM + 0x100, 0, RAM + 0x220, OWN]),
            &start(0x609, RAM, RAM + 0x100, 1),
            &[R(0, D + STATUS, 4)],
            &start_at(0, D1, 0x8409, (RAM, RAM + 0x100, 1)),
            &[R(0, D1 + STATUS, 4), L(0, 3)],
            &ops,
        ],
    );
}

/// A list of `REQ` 13 waits at a descriptor: counter 0, whose `REQ` is 5, isn't its request, and the block's check
/// refuses the `REQ` once the descriptor is the channel's.
#[test]
fn a_waiting_list_of_no_request_hears_no_counter() {
    let ops = [
        R(80, D + STATUS, 0),
        S(80, 0x210, OWN),
        W(80, D + CTRL, 0xD5C1),
        R(80, D + STATUS, 4),
    ];
    check(
        "a list of REQ 13",
        &[
            &descriptor(0x200, [RAM, RAM + 0x100, 1, 0, 0]),
            &counter(9),
            &list(0xD5C1),
            &ops,
        ],
    );
}

/// A write while `EN` is 1 changes the enables alone, and the flag set before raises the line with its enable.
#[test]
fn writes_while_en_is_1() {
    let ops = [
        W(5, D + SRC, 0x40),
        W(5, D + DST, 0x40),
        W(5, D + COUNT, 9),
        W(5, D + MARK, 2),
        W(5, D + NEXT, 4),
        R(5, D + SRC, RAM + 4),
        R(5, D + DST, RAM + 0x104),
        R(5, D + COUNT, 3),
        R(5, D + MARK, 0),
        R(5, D + NEXT, 0),
        L(8, 0),
        W(9, D + CTRL, 0xF_5005),
        R(9, D + CTRL, 0x585),
        L(9, 1),
        W(10, D + CTRL, 0x581),
        L(10, 0),
        R(16, D + STATUS, 3),
    ];
    check(
        "writes while EN is 1",
        &[&RAM4, &start(0x581, RAM, RAM + 0x100, 4), &ops],
    );
}

/// Each `NEXT` that no descriptor can lie at: not a multiple of 4, in the board's window, in part or all past the RAM's
/// end, and before its start with the status word alone inside.
#[test]
fn descriptors_out_of_place() {
    for next in [
        RAM + 0x202,
        register(CFG0),
        RAM + END - 8,
        RAM + END,
        RAM - 16,
    ] {
        let ops = [
            W(0, D + NEXT, next),
            W(0, D + CTRL, 0x5C1),
            R(0, D + STATUS, 4),
            R(0, D + CTRL, 0x5C0),
        ];
        check(&format!("a descriptor at {next:#x}"), &[&ops]);
    }
}

/// The next descriptor's error comes beside `DONE`, and the finished block's status word stands.
#[test]
fn an_error_of_the_next_descriptor() {
    let ops = [
        R(4, D + STATUS, 7),
        R(4, D + CTRL, 0x5C8),
        M(4, 0x210, 1),
        L(4, 1),
    ];
    check(
        "an error of the next descriptor",
        &[
            &RAM4,
            &descriptor(0x200, [RAM, RAM + 0x100, 1, RAM + 0x222, OWN]),
            &list(0x5C9),
            &ops,
        ],
    );
}

/// `BenchDma`'s own slot, as the first beat and as the one after `CLK`'s last word; and an empty slot.
#[test]
fn a_beat_at_the_window_s_edges() {
    let own = [R(4, D + STATUS, 4), W(4, D + STATUS, 4)];
    let after = [
        R(8, D + COUNT, 1),
        R(8, D + STATUS, 2),
        R(12, D + STATUS, 6),
        R(12, D + COUNT, 1),
        R(12, D + CTRL, 0x508),
    ];
    check(
        "a beat at the window's edges",
        &[
            &start(0x509, RAM, register(D + SRC), 1),
            &own,
            &start_at(4, D, 0x509, (RAM, register(0xAFFC), 2)),
            &after,
            &start_at(12, D1, 0x409, (RAM, register(0x1_2000), 1)),
            &[R(16, D1 + STATUS, 4)],
        ],
    );
    // The last word of `BenchCounter` 2's slot, and of `UART1`'s, the last that has one; the port's last register, and the
    // offset after it; and the window's last word.
    for (offset, status) in [
        (0xEFFC, 3),
        (0x1_0FFC, 3),
        (0x1_1014, 3),
        (0x1_1018, 4),
        (0x1_FFFC, 4),
    ] {
        check(
            "a beat at the window's last slots",
            &[
                &start(0x401, RAM, register(offset), 1),
                &[R(4, D + STATUS, status)],
            ],
        );
    }
}

/// A block that runs out of memory at its third beat.
#[test]
fn a_block_that_leaves_the_bus() {
    let ops = [
        R(8, D + COUNT, 2),
        R(11, D + STATUS, 2),
        R(12, D + STATUS, 6),
        R(12, D + COUNT, 2),
        L(12, 1),
    ];
    check(
        "a block that leaves the bus",
        &[&start(0x58B, RAM, RAM + END - 8, 4), &ops],
    );
}

/// `DMAEN` falls after the request's cycle: its beat comes, and no further one.
#[test]
fn a_request_once_judged_stays() {
    let ops = [
        W(101, FIFO_CTRL, 1),
        R(104, D + COUNT, 2),
        R(204, D + COUNT, 2),
        W(210, FIFO_CTRL, 5),
        R(213, D + COUNT, 2),
        R(214, D + COUNT, 1),
    ];
    check(
        "a request once judged stays",
        &[
            &fifo(100, 5),
            &start(0x1501, register(RX), RAM + 0x100, 3),
            &ops,
        ],
    );
}

/// A burst's later beats are of the same request: a level that falls in the cycle of one, here by `DMAEN` while an item
/// is still held, takes none of them back.
#[test]
fn a_burst_goes_on_over_a_fall() {
    let ops = [
        R(204, FIFO_STATUS, 0x101),
        W(204, FIFO_CTRL, 1),
        R(207, D + COUNT, 4),
        R(208, D + COUNT, 3),
        R(212, D + COUNT, 2),
        R(400, D + COUNT, 2),
        R(400, D + STATUS, 2),
    ];
    check(
        "a burst over a fall",
        &[
            &fifo(100, 5),
            &start_at(200, D, 0x2_1501, (register(RX), RAM + 0x100, 5)),
            &ops,
        ],
    );
}

/// A level that falls and rises again within the request's cycle is a request of that cycle.
#[test]
fn a_level_that_falls_and_rises_in_one_cycle() {
    let ops = [
        W(100, FIFO_CTRL, 1),
        W(100, FIFO_CTRL, 5),
        R(103, D + COUNT, 2),
        R(104, D + COUNT, 1),
    ];
    check(
        "a level that falls and rises",
        &[
            &fifo(100, 5),
            &start(0x1501, register(RX), RAM + 0x100, 2),
            &ops,
        ],
    );
}

/// A start finds a level that is high, and an access of the same cycle takes the request back.
#[test]
fn an_access_takes_back_the_request_of_a_start() {
    let ops = [
        R(150, RX, 0),
        R(154, D + COUNT, 2),
        R(203, D + COUNT, 2),
        R(204, D + COUNT, 1),
    ];
    check(
        "a start and the last item",
        &[
            &fifo(100, 5),
            &start_at(150, D, 0x1501, (register(RX), RAM + 0x100, 2)),
            &ops,
        ],
    );
}

/// A request's last beat looks at the level, and the core that takes the last item in that cycle takes the next
/// request with it.
#[test]
fn an_access_takes_back_the_request_of_a_last_beat() {
    let ops = [
        R(204, FIFO_STATUS, 0x101),
        R(204, RX, 1),
        R(208, D + COUNT, 2),
        R(304, D + COUNT, 1),
        M(304, 0x104, 2),
    ];
    check(
        "a last beat and the last item",
        &[
            &fifo(100, 5),
            &start_at(200, D, 0x1501, (register(RX), RAM + 0x100, 3)),
            &ops,
        ],
    );
}

#[test]
fn the_second_bench_fifo_and_the_other_counters() {
    let on = |t, base| [W(t, base + 4, 9), W(t, base, 1)];
    check(
        "the second BenchFifo and the other counters",
        &[
            &[W(0, FIFO2_PERIOD, 10), W(0, FIFO2_CTRL, 5)],
            &start(0x2401, register(FIFO2_RX), RAM + 0x100, 1),
            &[R(13, D + STATUS, 0), R(14, D + STATUS, 3)],
            &on(20, CTR2),
            &start_at(20, D, 0x6401, (RAM, RAM + 0x100, 2)),
            &[
                R(33, D + COUNT, 2),
                R(34, D + COUNT, 1),
                R(44, D + COUNT, 0),
            ],
            &on(50, CTR3),
            &start_at(50, D1, 0x7401, (RAM, RAM + 0x100, 1)),
            &[R(63, D1 + COUNT, 1), R(64, D1 + COUNT, 0)],
        ],
    );
}

/// `BenchFifo` 1 sends too: its first place frees at 104.
#[test]
fn the_second_bench_fifo_sends() {
    let ops = [
        R(32, D + COUNT, 1),
        R(107, D + COUNT, 1),
        R(108, D + COUNT, 0),
    ];
    check(
        "the second BenchFifo sends",
        &[
            &[W(0, FIFO2_PERIOD, 100), W(0, FIFO2_CTRL, 4)],
            &start(0x4401, RAM, register(0xC010), 9),
            &ops,
        ],
    );
}

/// The order of an arrival and a beat at the second `BenchFifo`, whose slot lies after `BenchDma`'s.
#[test]
fn an_arrival_at_a_beat_s_instant_at_the_second_bench_fifo() {
    check(
        "an arrival at a beat's instant at the second BenchFifo",
        &[
            &[W(0, FIFO2_PERIOD, 10), W(0, FIFO2_CTRL, 5)],
            &start_at(86, D, 0x2501, (register(FIFO2_RX), RAM + 0x100, 2)),
            &[R(90, FIFO2_STATUS, 0x703), M(94, 0x104, 1)],
        ],
    );
}

/// Five beats from the wrap at 10; the wrap at 20 is held, and that at 30 lost, though the last beat at 30 gives the
/// held one its turn: at each counter.
#[test]
fn a_wrap_at_a_request_s_last_beat() {
    for (counter, ctrl) in [(CTR_CTRL, 0x4_5581), (CTR2, 0x4_6581), (CTR3, 0x4_7581)] {
        check(
            &format!("a wrap at a request's last beat, the counter at {counter:#x}"),
            &[
                &[W(0, counter + 4, 9), W(0, counter, 1)],
                &start(ctrl, RAM, RAM + 0x100, 64),
                &[R(29, D + STATUS, 0), R(30, D + STATUS, 0x10)],
            ],
        );
    }
}

/// A read of a register keeps the size's low bits, which show where the beat writes another register, a whole word.
#[test]
fn a_narrow_beat_from_a_register_to_a_register() {
    const CFG4: u32 = 0x3018;
    for (ctrl, want) in [(0x001, 0x78), (0x201, 0x5678), (0x401, 0x1234_5678)] {
        check(
            &format!("a beat between two registers, CTRL {ctrl:#x}"),
            &[
                &[W(0, CFG4, 0x1234_5678), W(0, CFG0, 0xFFFF_FFFF)],
                &start(ctrl, register(CFG4), register(CFG0), 1),
                &[R(3, CFG0, 0xFFFF_FFFF), R(4, CFG0, want)],
            ],
        );
    }
}

/// Without `SINC` and `DINC` each beat reads and writes the same words of memory: the second moves what the core stored
/// between the two.
#[test]
fn a_block_of_fixed_addresses_in_memory() {
    let ops = [
        M(4, 0x100, 1),
        S(5, 0, 9),
        M(8, 0x100, 9),
        M(8, 0x104, 0),
        R(8, D + SRC, RAM),
        R(8, D + DST, RAM + 0x100),
        R(8, D + STATUS, 3),
    ];
    check(
        "a block of fixed addresses",
        &[&RAM4, &start(0x401, RAM, RAM + 0x100, 2), &ops],
    );
}

/// The reload at 20 comes before the beat of that instant.
#[test]
fn a_beat_reads_a_register_at_its_instant() {
    check(
        "a beat reads a register at its instant",
        &[
            &counter(19),
            &start(0x401, register(CTR_VALUE), RAM + 0x100, 5),
            &[M(16, 0x100, 3), M(20, 0x100, 19)],
        ],
    );
}

/// A stop drops a held wrap: the start at 45 has none, and its first beat follows the wrap at 60.
#[test]
fn a_stop_drops_the_held_wrap() {
    let ops = [
        W(41, D + CTRL, 0xF_5580),
        W(45, D + CTRL, 0xF_5581),
        R(63, D + COUNT, 59),
        R(64, D + COUNT, 58),
    ];
    check(
        "a stop drops the held wrap",
        &[&counter(19), &start(0xF_5581, RAM, RAM + 0x100, 64), &ops],
    );
}

/// A write of the counter's `RELOAD` moves the wraps that a channel waits for, and one that clears `EN` ends them.
#[test]
fn a_counter_written_while_a_channel_listens() {
    let ops = [
        W(25, CTR_RELOAD, 9),
        R(38, D + COUNT, 3),
        R(39, D + COUNT, 2),
        W(40, CTR_CTRL, 0),
        R(500, D + COUNT, 2),
        W(500, CTR_CTRL, 1),
        R(513, D + COUNT, 2),
        R(514, D + COUNT, 1),
    ];
    check(
        "a counter written while a channel listens",
        &[
            &counter(19),
            &start(0x5581, RAM, RAM + 0x100, 4),
            &[R(24, D + COUNT, 3)],
            &ops,
        ],
    );
}

/// The refused status word is an error of its own instant, also at the next start.
#[test]
fn a_status_refused_at_a_second_start() {
    let ops = [
        R(4, D + STATUS, 6),
        W(4, D + STATUS, 6),
        W(4, D + NEXT, RAM + REFUSED),
        W(4, D + CTRL, 0x5C1),
        R(8, D + STATUS, 6),
        R(8, D + CTRL, 0x5C0),
    ];
    let list = [W(0, D + NEXT, RAM + REFUSED), W(0, D + CTRL, 0x5C1)];
    let bus = check_refused(
        "a status word refused twice",
        &[
            &RAM4,
            &descriptor(REFUSED, [RAM, RAM + 0x100, 1, 0, OWN]),
            &list,
            &ops,
        ],
    );
    let events = counts(&bus, 8);
    assert_eq!((events.beats[0], events.blocks, events.halves), (2, 0, 2));
}

/// Every target that backs bytes is one of the memories, and no other.
#[test]
fn the_memories_are_the_targets_that_back_bytes() {
    let backed: Vec<_> = BenchMachine::TARGETS
        .iter()
        .filter(|t| t.shape.plain().next().is_some())
        .map(|t| (t.base, t.shape.size()))
        .collect();
    assert_eq!(backed, MEMORIES);
}

/// Channel 0 by software from `src` to `dst`, one word, on a new machine whose RAM starts with `0x0403_0201`: its
/// `STATUS` and its `COUNT` after the beat, and the bus.
fn moved(src: u32, dst: u32) -> ((u32, u32), Bus<BenchMachine>) {
    let mut bus = bus::<BenchMachine>();
    bus.view_mut(RAM).expect("the RAM has a view")[..4].copy_from_slice(&[1, 2, 3, 4]);
    for (register, value) in [(SRC, src), (DST, dst), (COUNT, 1), (CTRL, 0x581)] {
        write(&mut bus, 100, D + register, value).expect("the DMA takes a word");
    }
    let mut register = |r| read(&mut bus, 104, D + r).expect("the DMA answers");
    let done = (register(STATUS), register(COUNT));
    (done, bus)
}

/// At each memory's first word, its last, the word past it, and the one before it, the model and the bus agree: a beat
/// that the bus takes moves, one that no memory has fails before it. A write into flash is one that the bus takes.
#[test]
fn a_beat_and_the_bus_agree_at_each_memory_s_ends() {
    let word = |addr| Transfer::new(addr, Width::W32).expect("an aligned word");
    for (base, size) in [(FLASH, FLASH_SIZE), (SRAM, SRAM_SIZE)] {
        let last = base + (size - 4);
        for (addr, routed) in [
            (base, true),
            (last, true),
            (last + 4, false),
            (base - 4, false),
        ] {
            let mut bus = bus::<BenchMachine>();
            assert_eq!(bus.read(word(addr), || at(0)).is_ok(), routed, "{addr:#x}");
            assert_eq!(
                bus.write(word(addr), 0, || at(0)).is_ok(),
                routed,
                "{addr:#x}"
            );
            let want = if routed { (3, 0) } else { (4, 1) };
            assert_eq!(moved(addr, RAM + 0x100).0, want, "from {addr:#x}");
            assert_eq!(moved(RAM + 0x100, addr).0, want, "to {addr:#x}");
        }
    }
}

/// A beat into flash is no error, as the core's store there, and stores nothing.
#[test]
fn a_beat_into_flash_is_no_error() {
    let (done, bus) = moved(RAM, FLASH);
    assert_eq!(done, (3, 0));
    assert_eq!(bus.fetch(FLASH, Width::W32), Ok(0));
}

/// A request taken back leaves the DMA's slot, 4 cycles after the rise: the one wake-up there moves nothing and finds
/// the next event, none, and the next arrival raises the request anew.
#[test]
fn a_request_taken_back_leaves_one_empty_wake_up() {
    let mut bus = check(
        "a request taken back",
        &[
            &fifo(100, 5),
            &start(0x1401, register(RX), RAM, 1),
            &[R(100, RX, 0)],
        ],
    );
    assert_eq!(bus.head(), Some(at(104)));
    bus.wake(at(104));
    assert_eq!(counts(&bus, 104).beats[0], 0);
    // The source's next item, `BenchFifo`'s own slot.
    assert_eq!(bus.head(), Some(at(200)));
    bus.wake(at(204));
    assert_eq!(counts(&bus, 204).beats[0], 1);
}

/// Nothing wakes for a counter that no channel listens to, for a `BenchFifo` without `DMAEN`, or for a channel that
/// waits; and once the channel that listened is stopped, the counter's wraps are no events again.
#[test]
fn only_what_a_channel_waits_for_is_an_event() {
    let mut bus = check(
        "no event",
        &[&counter(19), &fifo(10, 1), &[R(500, D + STATUS, 0)]],
    );
    assert_eq!(bus.head(), None);
    let bus = &mut bus;
    let mut on = |c, r, value| {
        write(bus, c, r, value).expect("the window takes a word");
        bus.head()
    };
    on(500, D + SRC, RAM);
    on(500, D + DST, RAM + 0x100);
    on(500, D + COUNT, 9);
    // The counter's wraps are at the multiples of 20.
    assert_eq!(on(505, D + CTRL, 0x5581), Some(at(520)));
    assert_eq!(on(507, D + CTRL, 0x5580), None);
}

/// The beats of each channel, their bytes, and the blocks, halves, and marks; the kinds in the C model's order.
#[test]
fn the_counts() {
    let bus = check(
        "the counts",
        &[
            &[W(0, D + MARK, 1)],
            &start(0x583, RAM, RAM + 0x100, 4),
            &start_at(0, D1, 0x1A1, (RAM, RAM + 0x200, 3)),
            &start_at(0, D + 0xE0, 0x381, (RAM, RAM + 0x300, 1)),
            &[R(24, D + STATUS, 0xB)],
        ],
    );
    let events = counts(&bus, 24);
    let want = DmaEvents {
        beats: [4, 6, 0, 0, 0, 0, 0, 1],
        beat_bytes: 16 + 6 + 2,
        blocks: 4,
        halves: 4,
        marks: 1,
        ..DmaEvents::default()
    };
    assert_eq!(events, want);
    assert_eq!(
        events.kinds(),
        [11, 24, 0, 0, 4, 4, 1, 0, 4, 6, 0, 0, 0, 0, 0, 1]
    );
    let each = DmaEvents {
        beats: [1; 8],
        beat_bytes: 2,
        pixels: 3,
        pixel_bytes: 4,
        blocks: 5,
        halves: 6,
        marks: 7,
        idles: 9,
    };
    assert_eq!(
        each.kinds(),
        [8, 2, 3, 4, 5, 6, 7, 9, 1, 1, 1, 1, 1, 1, 1, 1]
    );
}

/// A refused beat counts as no beat, and a block whose status word is refused as no block.
#[test]
fn the_counts_of_refusals() {
    let bus = check_refused(
        "the counts of refusals",
        &[
            &descriptor(REFUSED, [RAM, RAM + 0x100, 2, 0, OWN]),
            &start(0x589, RAM, RAM + REFUSED, 2),
            &start_at(0, D + 0x40, 0x589, (RAM, NOWHERE, 2)),
            &[W(0, D1 + NEXT, RAM + REFUSED), W(0, D1 + CTRL, 0x5C1)],
            &[R(20, D1 + STATUS, 6)],
        ],
    );
    let events = counts(&bus, 20);
    assert_eq!(events.beats, [0, 2, 0, 0, 0, 0, 0, 0]);
    assert_eq!((events.beat_bytes, events.blocks), (8, 0));
}

/// The two ends of the wire: a channel sends from memory by `BenchFifo` 0 and another receives by `BenchFifo` 1, an
/// item a `PERIOD`, each beat 4 cycles after its request.
#[test]
fn two_channels_over_the_wire() {
    check(
        "two channels over the wire",
        &[
            &RAM4,
            &[W(0, FIFO_PERIOD, 10), W(0, FIFO_CTRL, 4)],
            &[W(0, FIFO2_PERIOD, 10), W(0, FIFO2_CTRL, 0xC)],
            &start(0x3483, RAM, register(TX), 4),
            &start_at(0, D1, 0x2503, (register(FIFO2_RX), RAM + 0x100, 4)),
            // Sent at 4, 8, 12, and 16; the items arrive at 14, 24, 34, and 44.
            &[R(15, D + COUNT, 1), L(16, 1), R(17, D1 + COUNT, 4)],
            &[M(18, 0x100, 1), M(28, 0x104, 2), M(38, 0x108, 3)],
            &[L(47, 1), L(48, 3), M(48, 0x10C, 4)],
        ],
    );
}

/// A descriptor that names itself: the channel waits at it after its block, and the core gives it back.
#[test]
fn a_list_of_one_descriptor_that_names_itself() {
    check(
        "a list of one descriptor",
        &[
            &RAM4,
            &descriptor(0x200, [RAM, RAM + 0x100, 1, RAM + 0x200, OWN]),
            &list(0x5C1),
            &[M(4, 0x210, 1), S(9, 0x210, OWN), W(9, D + CTRL, 0x5C1)],
            &[M(12, 0x210, OWN), M(13, 0x210, 0x101)],
        ],
    );
}

/// The number of a block has 16 bits in the status word: a ring of two descriptors, each given back by the core as its
/// block ends, writes 256 into that of the 257th block, at 1028.
#[test]
fn a_block_s_number_past_8_bits() {
    let back: Vec<_> = (0..256u32)
        .map(|k| S(4 * (u64::from(k) + 1), 0x210 + 0x20 * (k % 2), OWN))
        .collect();
    check(
        "the 257th block of a list",
        &[
            &RAM4,
            &descriptor(0x200, [RAM, RAM + 0x100, 1, RAM + 0x220, OWN]),
            &descriptor(0x220, [RAM, RAM + 0x100, 1, RAM + 0x200, OWN]),
            &list(0x5C1),
            &back,
            &[M(1027, 0x210, OWN), M(1028, 0x210, 0x1_0001)],
        ],
    );
}

/// The last block's `NEXT` 0 leaves the channel off: a write of `CTRL` with `EN` starts at `NEXT` 0, an error.
#[test]
fn a_start_after_a_list_s_end() {
    check(
        "a start after a list's end",
        &[
            &RAM4,
            &LAST,
            &list(0x5C1),
            &[R(4, D + STATUS, 3), W(5, D + CTRL, 0x5C1)],
            &[R(5, D + STATUS, 7), R(5, D + CTRL, 0x5C0)],
        ],
    );
}
