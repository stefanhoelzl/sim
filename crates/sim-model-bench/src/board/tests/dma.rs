//! `BenchDma`'s channels: their hand-worked cases (specs/architecture/bench-dma.md, "The channels' cases"), a test
//! each, in the table's order and with its values; [`more`] has what the table leaves out.

mod more;

use super::cases::Op::{L, M, R, S, W};
use super::cases::{
    END, NOWHERE, OWN, Op, RAM, RAM4, REFUSED, check, check_refused, descriptor, register, start_at,
};

/// The channels 0 and 1.
const D: u32 = 0xB000;
const D1: u32 = D + 0x20;
// A channel's registers.
const CTRL: u32 = 0x00;
const SRC: u32 = 0x04;
const DST: u32 = 0x08;
const COUNT: u32 = 0x0C;
const STATUS: u32 = 0x10;
const NEXT: u32 = 0x14;
const MARK: u32 = 0x18;
// The registers of the peripherals that pace a channel, or that a beat reaches.
const FIFO_CTRL: u32 = 0x2000;
const FIFO_PERIOD: u32 = 0x2004;
const RX: u32 = 0x2008;
const FIFO_STATUS: u32 = 0x200C;
const TX: u32 = 0x2010;
const FIFO2_CTRL: u32 = 0xC000;
const FIFO2_PERIOD: u32 = 0xC004;
const CTR_CTRL: u32 = 0x1000;
const CTR_RELOAD: u32 = 0x1004;
const CTR_STATUS: u32 = 0x100C;
const CFG0: u32 = 0x3008;
const CFG3: u32 = 0x3014;
const BURST: u32 = 0x3040;

/// Channel 0 started at 0.
const fn start(ctrl: u32, src: u32, dst: u32, n: u32) -> [Op; 4] {
    start_at(0, D, ctrl, (src, dst, n))
}

/// `BenchFifo` 0 with `PERIOD` `period` and `CTRL` `ctrl` from 0 on.
const fn fifo(period: u32, ctrl: u32) -> [Op; 2] {
    [W(0, FIFO_PERIOD, period), W(0, FIFO_CTRL, ctrl)]
}

/// Counter 0 wrapping every `reload` + 1 cycles from 0 on.
const fn counter(reload: u32) -> [Op; 2] {
    [W(0, CTR_RELOAD, reload), W(0, CTR_CTRL, 1)]
}

/// The list at 0x200, of channel 0, started with `ctrl` at 0.
const fn list(ctrl: u32) -> [Op; 2] {
    [W(0, D + NEXT, RAM + 0x200), W(0, D + CTRL, ctrl)]
}

#[test]
fn a_block() {
    let ops = [
        R(7, D + STATUS, 0),
        R(8, D + STATUS, 2),
        R(15, D + COUNT, 1),
        M(15, 0x10C, 0),
        L(15, 0),
        R(16, D + COUNT, 0),
        R(16, D + STATUS, 3),
        M(16, 0x10C, 4),
        L(16, 1),
        R(16, D + CTRL, 0x582),
    ];
    check(
        "a block",
        &[&RAM4, &start(0x583, RAM, RAM + 0x100, 4), &ops],
    );
}

#[test]
fn a_clear_lowers_the_line() {
    let ops = [
        L(16, 1),
        W(16, D + STATUS, 1),
        L(16, 0),
        R(16, D + STATUS, 2),
    ];
    check(
        "a clear lowers the line",
        &[&RAM4, &start(0x583, RAM, RAM + 0x100, 4), &ops],
    );
}

#[test]
fn the_half_of_5() {
    let ops = [R(11, D + STATUS, 0), R(12, D + STATUS, 2)];
    check("the half of 5", &[&start(0x581, RAM, RAM + 0x100, 5), &ops]);
}

#[test]
fn bytes() {
    check(
        "bytes",
        &[
            &[S(0, 0, 0x4433_2211)],
            &start(0x181, RAM + 1, RAM + 0x102, 2),
            &[M(8, 0x100, 0x3322_0000)],
        ],
    );
}

#[test]
fn a_stop_then_on() {
    let ops = [
        W(9, D + CTRL, 0x582),
        R(20, D + COUNT, 2),
        R(20, D + SRC, RAM + 8),
        R(20, D + DST, RAM + 0x108),
        W(20, D + CTRL, 0x583),
        M(23, 0x108, 0),
        M(24, 0x108, 3),
        R(28, D + STATUS, 3),
    ];
    check(
        "a stop, then on",
        &[&RAM4, &start(0x583, RAM, RAM + 0x100, 4), &ops],
    );
}

#[test]
fn a_halfword() {
    let ops = [
        M(4, 0x100, 0x4433_0000),
        R(4, D + SRC, RAM + 4),
        R(4, D + DST, RAM + 0x104),
    ];
    check(
        "a halfword",
        &[
            &[S(0, 0, 0x4433_2211)],
            &start(0x381, RAM + 2, RAM + 0x102, 1),
            &ops,
        ],
    );
}

#[test]
fn mark() {
    let ops = [R(3, D + STATUS, 0), R(4, D + STATUS, 8), L(4, 1)];
    check(
        "MARK",
        &[
            &[W(0, D + MARK, 1)],
            &start(0x591, RAM, RAM + 0x100, 3),
            &ops,
        ],
    );
}

#[test]
fn a_refused_beat() {
    let ops = [
        R(4, D + STATUS, 4),
        R(4, D + COUNT, 2),
        R(4, D + CTRL, 0x588),
        L(4, 1),
    ];
    check("a refused beat", &[&start(0x589, RAM, NOWHERE, 2), &ops]);
}

#[test]
fn a_write_refused_by_state() {
    let ops = [
        R(4, D + STATUS, 4),
        R(4, D + COUNT, 1),
        R(4, D + SRC, RAM + 4),
        R(4, D + DST, RAM + REFUSED),
        R(8, D + COUNT, 1),
    ];
    check_refused(
        "a write refused by state",
        &[&start(0x589, RAM, RAM + REFUSED, 2), &ops],
    );
}

/// The item 0 goes, the item 1 stays.
#[test]
fn the_same_from_a_bench_fifo() {
    let ops = [
        R(103, FIFO_STATUS, 0x101),
        R(104, FIFO_STATUS, 0),
        R(104, D + STATUS, 4),
        R(104, D + COUNT, 1),
        R(104, D + DST, RAM + REFUSED),
        R(104, D + CTRL, 0x1508),
        L(104, 1),
        R(204, FIFO_STATUS, 0x101),
    ];
    check_refused(
        "a write refused by state, from a BenchFifo",
        &[
            &fifo(100, 5),
            &start(0x1509, register(RX), RAM + REFUSED, 2),
            &ops,
        ],
    );
}

/// The second beat, planned to fail, doesn't read.
#[test]
fn no_route_for_a_write() {
    let ops = [
        M(4, END - 4, 7),
        R(7, D + STATUS, 2),
        R(8, D + STATUS, 6),
        R(8, D + COUNT, 1),
        R(8, D + SRC, RAM + 0xC004),
    ];
    check(
        "no route for a write",
        &[
            &[S(0, 0xC000, 7)],
            &start(0x589, RAM + 0xC000, RAM + END - 4, 2),
            &ops,
        ],
    );
}

#[test]
fn a_refused_start() {
    let ops = [R(0, D + STATUS, 4), R(0, D + CTRL, 0x582)];
    check(
        "a refused start",
        &[&start(0x583, RAM, RAM + 0x100, 0), &ops],
    );
}

#[test]
fn two_channels_at_one_instant() {
    check(
        "two channels at one instant",
        &[
            &RAM4,
            &start(0x401, RAM, RAM + 0x100, 1),
            &start_at(0, D1, 0x401, (RAM + 4, RAM + 0x100, 1)),
            &[M(4, 0x100, 2)],
        ],
    );
}

#[test]
fn a_source_that_isn_t_aligned() {
    let ops = [R(3, D + STATUS, 0), R(4, D + STATUS, 4), R(4, D + COUNT, 1)];
    check(
        "a source that isn't aligned",
        &[&start(0x589, RAM + 2, RAM + 0x100, 1), &ops],
    );
}

#[test]
fn a_byte_address_that_advances_in_the_window() {
    let ops = [
        R(4, CFG0, 0x11),
        R(4, D + STATUS, 2),
        R(8, D + STATUS, 6),
        R(8, D + COUNT, 1),
        L(8, 1),
    ];
    check(
        "a byte address that advances in the window",
        &[
            &[S(0, 0, 0x2211)],
            &start(0x189, RAM, register(CFG0), 2),
            &ops,
        ],
    );
}

#[test]
fn a_circle_from_the_source() {
    let ops = [
        R(103, D + COUNT, 4),
        R(104, D + COUNT, 3),
        L(204, 1),
        R(404, D + COUNT, 4),
        R(404, D + STATUS, 3),
        M(404, 0x10C, 3),
        M(504, 0x100, 4),
    ];
    check(
        "a circle from the source",
        &[
            &fifo(100, 5),
            &start(0x1527, register(RX), RAM + 0x100, 4),
            &ops,
        ],
    );
}

#[test]
fn a_burst_per_wrap() {
    let words = [S(0, 16, 5), S(0, 20, 6), S(0, 24, 7), S(0, 28, 8)];
    let ops = [
        R(115, CFG3, 0),
        R(116, CFG3, 4),
        R(203, CFG0, 1),
        R(204, CFG0, 5),
        L(216, 1),
    ];
    check(
        "a burst per wrap",
        &[
            &RAM4,
            &words,
            &counter(99),
            &start(0x3_5483, RAM, register(BURST), 8),
            &ops,
        ],
    );
}

/// The core gets the item 0, the channel no request; the item 1 moves.
#[test]
fn the_core_takes_the_item_of_a_request() {
    let ops = [
        R(100, FIFO_STATUS, 0x101),
        R(100, RX, 0),
        R(100, FIFO_STATUS, 0),
        R(104, D + COUNT, 2),
        R(203, D + COUNT, 2),
        R(204, D + COUNT, 1),
        M(204, 0x100, 1),
    ];
    check(
        "the core takes the item of a request",
        &[
            &fifo(100, 5),
            &start(0x1501, register(RX), RAM + 0x100, 2),
            &ops,
        ],
    );
}

/// The place free at 104 is the core's, the one free at 204 the channel's.
#[test]
fn the_core_takes_the_place_of_a_request() {
    let ops = [
        R(104, FIFO_STATUS, 0x7000),
        W(104, TX, 0x55),
        R(104, FIFO_STATUS, 0x8000),
        R(108, D + COUNT, 4),
        R(207, D + COUNT, 4),
        R(208, D + COUNT, 3),
        R(208, FIFO_STATUS, 0x8000),
    ];
    check(
        "the core takes the place of a request",
        &[
            &fifo(100, 4),
            &[W(0, FIFO2_PERIOD, 1000), W(0, FIFO2_CTRL, 8)],
            &start(0x3083, RAM, register(TX), 12),
            &ops,
        ],
    );
}

#[test]
fn dmaen_cleared_as_a_request_rises() {
    let ops = [
        W(100, FIFO_CTRL, 1),
        R(104, D + COUNT, 2),
        W(150, FIFO_CTRL, 5),
        R(153, D + COUNT, 2),
        R(154, D + COUNT, 1),
    ];
    check(
        "DMAEN cleared as a request rises",
        &[
            &fifo(100, 5),
            &start(0x1501, register(RX), RAM + 0x100, 2),
            &ops,
        ],
    );
}

/// The wrap's request stays on channel 0; the stop drops it on channel 1.
#[test]
fn the_core_at_a_wrap() {
    let ops = [
        R(20, CTR_STATUS, 1),
        R(20, CTR_STATUS, 0),
        W(20, CTR_CTRL, 0),
        W(20, D1 + CTRL, 0x5580),
        R(23, D + COUNT, 2),
        R(24, D + COUNT, 1),
        R(24, D1 + COUNT, 2),
    ];
    check(
        "the core at a wrap",
        &[
            &RAM4,
            &counter(19),
            &start(0x5581, RAM, RAM + 0x100, 2),
            &start_at(0, D1, 0x5581, (RAM, RAM + 0x200, 2)),
            &ops,
        ],
    );
}

/// The wraps before the start and that at 60 aren't its requests.
#[test]
fn a_start_beside_a_counter_that_runs() {
    let ops = [
        R(83, D + COUNT, 2),
        R(84, D + COUNT, 1),
        R(103, D + COUNT, 1),
        R(104, D + COUNT, 0),
    ];
    check(
        "a start beside a counter that runs",
        &[
            &counter(19),
            &start_at(60, D, 0x5581, (RAM, RAM + 0x100, 2)),
            &ops,
        ],
    );
}

#[test]
fn ready_makes_no_request() {
    let ops = [
        R(30, FIFO_STATUS, 0x101),
        R(30, D + COUNT, 2),
        R(30, D1 + COUNT, 2),
        W(30, FIFO_CTRL, 4),
        R(33, D + COUNT, 2),
        R(34, D + COUNT, 1),
        R(34, D1 + COUNT, 2),
    ];
    check(
        "READY makes no request",
        &[
            &[W(0, FIFO_CTRL, 0x14)],
            &start(0x3083, RAM, register(TX), 2),
            &start_at(0, D1, 0x1501, (register(RX), RAM + 0x100, 2)),
            &ops,
        ],
    );
}

/// The channel holds the wrap at 40 and loses that at 60.
#[test]
fn a_lost_request() {
    let ops = [
        R(59, D + STATUS, 0),
        R(60, D + STATUS, 0x10),
        R(84, D + COUNT, 48),
        R(88, D + COUNT, 47),
    ];
    check(
        "a lost request",
        &[&counter(19), &start(0xF_5581, RAM, RAM + 0x100, 64), &ops],
    );
}

/// The channel holds the wrap at 60 and loses that at 90.
#[test]
fn a_wrap_held_over_a_wait() {
    let ops = [
        M(34, 0x210, 1),
        R(89, D + STATUS, 3),
        R(90, D + STATUS, 0x13),
        S(100, 0x230, OWN),
        W(100, D + CTRL, 0x55C1),
        M(104, 0x108, 3),
    ];
    check(
        "a wrap held over a wait",
        &[
            &RAM4,
            &descriptor(0x200, [RAM, RAM + 0x100, 1, RAM + 0x220, OWN]),
            &descriptor(0x220, [RAM + 8, RAM + 0x108, 1, RAM + 0x200, 0]),
            &counter(29),
            &list(0x55C1),
            &ops,
        ],
    );
}

/// `RAM4` and the two descriptors of 2 beats each of the lists that follow, the second's status word `second`.
fn two_blocks(second: u32) -> Vec<Op> {
    [
        &RAM4[..],
        &descriptor(0x200, [RAM, RAM + 0x100, 2, RAM + 0x220, OWN]),
        &descriptor(0x220, [RAM + 8, RAM + 0x108, 2, RAM + 0x200, second]),
    ]
    .concat()
}

/// The accesses of the list that waits, whose second block isn't moved.
const WAITS: [Op; 7] = [
    M(7, 0x210, OWN),
    M(8, 0x210, 1),
    R(8, D + STATUS, 3),
    L(8, 1),
    M(99, 0x108, 0),
    R(99, D + NEXT, RAM + 0x220),
    R(99, D + CTRL, 0x5C3),
];

#[test]
fn a_list_that_waits() {
    check("a list that waits", &[&two_blocks(0), &list(0x5C3), &WAITS]);
}

#[test]
fn and_goes_on() {
    let ops = [
        W(100, D + STATUS, 3),
        S(100, 0x230, OWN),
        W(100, D + CTRL, 0x5C3),
        R(100, D + STATUS, 0),
        M(108, 0x230, 0x101),
        M(108, 0x10C, 4),
        R(108, D + STATUS, 3),
    ];
    check(
        "a list that waits goes on",
        &[&two_blocks(0), &list(0x5C3), &WAITS, &ops],
    );
}

/// The one descriptor of the lists that end.
const LAST: [Op; 5] = descriptor(0x200, [RAM, RAM + 0x100, 1, 0, OWN]);

#[test]
fn a_list_that_ends() {
    let ops = [M(4, 0x210, 1), R(4, D + CTRL, 0x5C2), R(4, D + STATUS, 3)];
    check("a list that ends", &[&RAM4, &LAST, &list(0x5C3), &ops]);
}

/// The blocks count from 0 again.
#[test]
fn a_list_started_again() {
    let ops = [
        M(16, 0x210, 1),
        M(16, 0x230, 0x101),
        W(20, D + CTRL, 0x5C0),
        S(20, 0x210, OWN),
        W(20, D + NEXT, RAM + 0x200),
        W(20, D + CTRL, 0x5C1),
        M(28, 0x210, 1),
    ];
    check(
        "a list started again",
        &[&two_blocks(OWN), &list(0x5C1), &ops],
    );
}

#[test]
fn a_list_with_circ() {
    let ops = [
        R(4, D + CTRL, 0x5E0),
        R(4, D + COUNT, 0),
        R(4, D + SRC, RAM + 4),
    ];
    check("a list with CIRC", &[&RAM4, &LAST, &list(0x5E1), &ops]);
}

/// The descriptor's status word lies past the RAM's last one.
#[test]
fn a_status_without_a_route_for_its_write() {
    let a = END - 16;
    let words = [
        S(0, a, RAM),
        S(0, a + 4, RAM + 0x100),
        S(0, a + 8, 1),
        S(0, a + 12, 0),
        W(0, D + NEXT, RAM + a),
        W(0, D + CTRL, 0x5C9),
    ];
    let ops = [
        R(0, D + STATUS, 4),
        R(0, D + CTRL, 0x5C8),
        L(0, 1),
        M(8, 0x100, 0),
    ];
    check(
        "a status without a route for its write",
        &[&RAM4, &words, &ops],
    );
}

/// `HALF` from the first beat; no `DONE`, no second block.
#[test]
fn a_status_refused_by_state() {
    let ops = [
        W(0, D + NEXT, RAM + REFUSED),
        W(0, D + CTRL, 0x5CB),
        R(7, D + STATUS, 2),
        R(8, D + STATUS, 6),
        R(8, D + CTRL, 0x5CA),
        L(8, 1),
        R(8, D + COUNT, 0),
        R(8, D + NEXT, RAM + 0x220),
        M(8, 0x104, 2),
        M(8, REFUSED + 0x10, OWN),
        M(20, 0x108, 0),
    ];
    check_refused(
        "a status refused by state",
        &[
            &RAM4,
            &descriptor(REFUSED, [RAM, RAM + 0x100, 2, RAM + 0x220, OWN]),
            &descriptor(0x220, [RAM + 8, RAM + 0x108, 2, 0, OWN]),
            &ops,
        ],
    );
}

#[test]
fn a_start_with_next_0() {
    let ops = [
        W(0, D + CTRL, 0x5C1),
        R(0, D + STATUS, 4),
        R(0, D + CTRL, 0x5C0),
    ];
    check("a start with NEXT 0", &[&ops]);
}

#[test]
fn a_list_stopped_in_mid_block() {
    let ops = [
        W(5, D + CTRL, 0x5C0),
        R(5, D + COUNT, 1),
        R(5, D + NEXT, RAM + 0x220),
        W(6, D + CTRL, 0x5C1),
        R(10, D + SRC, RAM + 0xC),
        M(10, 0x210, OWN),
    ];
    check(
        "a list stopped in mid-block",
        &[&two_blocks(OWN), &list(0x5C1), &ops],
    );
}

/// The level is high already at the load.
#[test]
fn a_paced_list_that_waits() {
    let ops = [
        M(24, 0x210, 1),
        R(60, FIFO_STATUS, 0x401),
        S(60, 0x230, OWN),
        W(60, D + CTRL, 0x1541),
        R(63, D + COUNT, 2),
        R(64, D + COUNT, 1),
        M(68, 0x230, 0x101),
        M(68, 0x10C, 3),
    ];
    check(
        "a paced list that waits",
        &[
            &descriptor(0x200, [register(RX), RAM + 0x100, 2, RAM + 0x220, OWN]),
            &descriptor(0x220, [register(RX), RAM + 0x108, 2, RAM + 0x200, 0]),
            &fifo(10, 5),
            &list(0x1541),
            &ops,
        ],
    );
}

/// The item 1 goes to channel 0.
#[test]
fn two_channels_on_one_item() {
    let ops = [
        R(104, D + COUNT, 1),
        R(104, D1 + COUNT, 1),
        M(204, 0x104, 1),
        M(204, 0x204, 0),
    ];
    check(
        "two channels on one item",
        &[
            &fifo(100, 5),
            &start(0x1501, register(RX), RAM + 0x100, 2),
            &start_at(0, D1, 0x1501, (register(RX), RAM + 0x200, 2)),
            &ops,
        ],
    );
}

/// 8 places are full at 32, the first free at 104.
#[test]
fn a_channel_that_sends() {
    let ops = [
        R(32, D + COUNT, 4),
        R(32, FIFO_STATUS, 0x8000),
        R(107, D + COUNT, 4),
        R(108, D + COUNT, 3),
        R(408, D + STATUS, 3),
    ];
    check(
        "a channel that sends",
        &[
            &fifo(100, 4),
            &[W(0, FIFO2_CTRL, 8)],
            &start(0x3083, RAM, register(TX), 12),
            &ops,
        ],
    );
}

/// The item 8 gets lost, then the beat takes the item 0.
#[test]
fn an_arrival_at_a_beat_s_instant_full() {
    let ops = [
        R(89, FIFO_STATUS, 0x801),
        R(90, FIFO_STATUS, 0x703),
        M(90, 0x100, 0),
        M(94, 0x104, 1),
    ];
    check(
        "an arrival at a beat's instant, full",
        &[
            &fifo(10, 5),
            &start_at(86, D, 0x1501, (register(RX), RAM + 0x100, 2)),
            &ops,
        ],
    );
}
