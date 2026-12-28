//! `BenchFifo`'s hand-worked cases (specs/architecture/bench-peripherals.md, "`BenchFifo`"), each read the C model's
//! (`tools/bench/peripherals/test_fifo.c`), and the bits that each register keeps.

use super::Op::{R, W};
use super::cases::{counts, lines};
use super::{FIFO, FIFO_CTRL, FIFO_RX, FIFO2, Op, read, run, unchanged_at_reset, write};

const FIFO_PERIOD: u32 = FIFO + 0x04;
const FIFO_STATUS: u32 = FIFO + 0x0C;
const FIFO_TX: u32 = FIFO + 0x10;

/// 0 each.
#[test]
fn reset() {
    unchanged_at_reset(&[
        (FIFO_CTRL, 0),
        (FIFO_PERIOD, 0),
        (FIFO_RX, 0),
        (FIFO_STATUS, 0),
        (FIFO_TX, 0),
    ]);
}

#[test]
fn ready_and_the_sequence() {
    run(
        "READY and the sequence",
        &[
            R(0, FIFO_RX, 0),
            R(1, FIFO_STATUS, 0),
            W(2, FIFO_CTRL, 0x10),
            R(3, FIFO_STATUS, 0x101),
            R(4, FIFO_RX, 0),
            R(5, FIFO_RX, 1),
            W(6, FIFO_CTRL, 0x10),
            R(7, FIFO_RX, 2),
            W(8, FIFO_CTRL, 0),
            R(9, FIFO_RX, 0),
            R(10, FIFO_STATUS, 0),
            W(11, FIFO_CTRL, 0x10),
            R(12, FIFO_RX, 3),
        ],
    );
}

#[test]
fn bench_fifo_s_bits() {
    run(
        "BenchFifo's bits",
        &[
            W(0, FIFO_CTRL, 0xFFFF_FFFF),
            R(1, FIFO_CTRL, 0x1F),
            W(2, FIFO_PERIOD, 0xFFFF_FFFF),
            R(3, FIFO_PERIOD, 0xFFFF_FFFF),
            W(4, FIFO_TX, 7),
            W(5, FIFO_STATUS, 0xFFFF_FFFF),
            R(6, FIFO_STATUS, 0x101),
            R(7, FIFO_RX, 0),
        ],
    );
}

/// Each storing register keeps its bits; `TX` and `STATUS` ignore a write, their rules are the cases above.
#[test]
fn each_storing_register_keeps_its_bits() {
    super::keeps(&[(FIFO_CTRL, 0x1F), (FIFO_PERIOD, 0xFFFF_FFFF)]);
}

// The timed side: `BenchFifo` 0's registers are those above, `BenchFifo` 1's follow.

const FIFO2_CTRL: u32 = FIFO2;
const FIFO2_PERIOD: u32 = FIFO2 + 0x04;
const FIFO2_RX: u32 = FIFO2 + 0x08;
const FIFO2_STATUS: u32 = FIFO2 + 0x0C;
const FIFO2_TX: u32 = FIFO2 + 0x10;

#[test]
fn the_source() {
    run(
        "the source",
        &[
            W(0, FIFO_PERIOD, 100),
            W(0, FIFO_CTRL, 1),
            R(99, FIFO_STATUS, 0),
            R(100, FIFO_STATUS, 0x101),
            R(200, FIFO_STATUS, 0x201),
            R(200, FIFO_RX, 0),
            R(200, FIFO_RX, 1),
            R(200, FIFO_RX, 0),
            R(200, FIFO_STATUS, 0),
        ],
    );
}

#[test]
fn an_overrun() {
    run(
        "an overrun",
        &[
            W(0, FIFO_PERIOD, 10),
            W(0, FIFO_CTRL, 1),
            R(89, FIFO_STATUS, 0x801),
            R(90, FIFO_STATUS, 0x803),
            W(90, FIFO_STATUS, 2),
            R(90, FIFO_STATUS, 0x801),
        ],
    );
}

#[test]
fn a_source_rewritten_and_stopped() {
    run(
        "a source rewritten and stopped",
        &[
            W(0, FIFO_PERIOD, 100),
            W(0, FIFO_CTRL, 1),
            W(50, FIFO_CTRL, 5),
            R(100, FIFO_STATUS, 0x101),
            W(150, FIFO_CTRL, 0),
            R(250, FIFO_STATUS, 0x101),
            W(250, FIFO_CTRL, 1),
            R(250, FIFO_RX, 0),
            R(349, FIFO_STATUS, 4),
            R(350, FIFO_STATUS, 0x105),
            R(350, FIFO_RX, 0),
        ],
    );
}

#[test]
fn a_new_period_and_queued_items() {
    run(
        "a new PERIOD and queued items",
        &[
            W(0, FIFO_PERIOD, 100),
            W(0, FIFO2_PERIOD, 1000),
            W(0, FIFO2_CTRL, 8),
            W(0, FIFO_TX, 1),
            W(0, FIFO_TX, 2),
            W(0, FIFO_PERIOD, 10),
            W(0, FIFO_TX, 3),
            R(199, FIFO2_STATUS, 0x101),
            R(200, FIFO2_STATUS, 0x201),
            R(209, FIFO2_STATUS, 0x201),
            R(210, FIFO2_STATUS, 0x301),
        ],
    );
}

/// `BenchFifo` 1's idle time from an item that arrives at 100, both `PERIOD`s 100, its line enabled.
const IDLE: [Op; 4] = [
    W(0, FIFO_PERIOD, 100),
    W(0, FIFO2_PERIOD, 100),
    W(0, FIFO2_CTRL, 0xA),
    W(0, FIFO_TX, 7),
];

#[test]
fn the_idle_event() {
    let ops = [
        R(99, FIFO2_STATUS, 0),
        R(299, FIFO2_STATUS, 0x101),
        R(300, FIFO2_STATUS, 0x105),
    ];
    let mut bus = run("the idle event", &[&IDLE[..], &ops].concat());
    assert_eq!(lines(&mut bus, 300), 0x200);
    assert_eq!(write(&mut bus, 300, FIFO2_STATUS, 4), Ok(()));
    assert_eq!(lines(&mut bus, 300), 0);
    assert_eq!(read(&mut bus, 900, FIFO2_STATUS), Ok(0x101));
}

/// The line rises at the event's instant with no access before it, and follows its enable.
#[test]
fn the_idle_line_without_an_access() {
    let mut bus = run("the idle line", &IDLE);
    assert_eq!(lines(&mut bus, 299), 0);
    assert_eq!(lines(&mut bus, 300), 0x200);
    assert_eq!(write(&mut bus, 301, FIFO2_CTRL, 8), Ok(()));
    assert_eq!(lines(&mut bus, 301), 0);
    assert_eq!(write(&mut bus, 302, FIFO2_CTRL, 0xA), Ok(()));
    assert_eq!(lines(&mut bus, 302), 0x200);
}

#[test]
fn an_item_at_the_idle_instant() {
    let ops = [
        W(200, FIFO_TX, 8),
        R(300, FIFO2_STATUS, 0x201),
        R(499, FIFO2_STATUS, 0x201),
        R(500, FIFO2_STATUS, 0x205),
    ];
    run("an item at the idle instant", &[&IDLE[..], &ops].concat());
}

#[test]
fn nine_items_sent_at_once() {
    let mut ops = vec![W(0, FIFO_PERIOD, 100)];
    ops.extend((0..9).map(|item| W(0, FIFO_TX, item)));
    ops.extend([
        R(0, FIFO_STATUS, 0x8008),
        R(100, FIFO_STATUS, 0x7008),
        R(800, FIFO_STATUS, 8),
    ]);
    run("nine items sent at once", &ops);
}

#[test]
fn ready_stands_apart() {
    run(
        "READY stands apart",
        &[
            W(0, FIFO_CTRL, 0x10),
            W(0, FIFO_TX, 7),
            R(0, FIFO_STATUS, 0x101),
            R(0, FIFO_RX, 0),
            R(0, FIFO_RX, 1),
            W(0, FIFO_CTRL, 0),
            R(0, FIFO_STATUS, 0),
        ],
    );
}

/// `TX` and an offset that names no register read 0 in either mode.
#[test]
fn an_unreadable_register_reads_0_while_ready() {
    run(
        "TX read",
        &[
            W(0, FIFO_CTRL, 0x10),
            R(0, FIFO_TX, 0),
            R(0, FIFO + 0x14, 0),
            W(0, FIFO_CTRL, 1),
            R(5, FIFO_TX, 0),
            R(5, FIFO + 0x14, 0),
        ],
    );
}

#[test]
fn an_item_at_an_end_with_ready() {
    run(
        "an item at an end with READY",
        &[
            W(0, FIFO_PERIOD, 10),
            W(0, FIFO2_PERIOD, 10),
            W(0, FIFO2_CTRL, 0x18),
            W(0, FIFO_TX, 7),
            R(9, FIFO_STATUS, 0x1000),
            R(10, FIFO_STATUS, 0),
            W(20, FIFO2_CTRL, 8),
            R(20, FIFO2_STATUS, 0),
            R(100, FIFO2_STATUS, 0),
        ],
    );
}

#[test]
fn ready_ends_a_running_idle_time() {
    run(
        "READY ends a running idle time",
        &[
            W(0, FIFO_PERIOD, 100),
            W(0, FIFO_TX, 7),
            W(0, FIFO2_PERIOD, 100),
            W(0, FIFO2_CTRL, 0xA),
            R(100, FIFO2_STATUS, 0x101),
            W(150, FIFO2_CTRL, 0x1A),
            W(150, FIFO2_CTRL, 0xA),
            R(150, FIFO2_STATUS, 0),
            R(400, FIFO2_STATUS, 0),
        ],
    );
}

// Beyond the table, as the C model's tests have it.

/// `PERIOD` 0 acts as 1, `WIRE` leaves `SRC` out, and the write that clears `WIRE` starts the source.
#[test]
fn period_0_and_src_under_wire() {
    run(
        "PERIOD 0, and SRC under WIRE",
        &[
            W(0, FIFO_CTRL, 9),
            R(5, FIFO_STATUS, 0),
            W(5, FIFO_CTRL, 1),
            R(6, FIFO_STATUS, 0x101),
            R(8, FIFO_STATUS, 0x301),
            R(8, FIFO_RX, 0),
            R(8, FIFO_RX, 1),
            R(8, FIFO_RX, 2),
        ],
    );
}

/// A write that sets `READY` drops the items and the flags, and the source starts from its clear.
#[test]
fn ready_puts_the_timed_side_at_reset() {
    run(
        "READY puts the timed side at reset",
        &[
            W(0, FIFO_PERIOD, 10),
            W(0, FIFO_CTRL, 1),
            R(90, FIFO_STATUS, 0x803),
            W(95, FIFO_CTRL, 0x11),
            R(95, FIFO_STATUS, 0x101),
            W(95, FIFO_CTRL, 1),
            R(95, FIFO_STATUS, 0),
            R(104, FIFO_STATUS, 0),
            R(105, FIFO_STATUS, 0x101),
            R(105, FIFO_RX, 0),
        ],
    );
}

/// The wire back, from `BenchFifo` 1's `TX` into `BenchFifo` 0, whose idle event has no line.
#[test]
fn the_wire_back() {
    let mut bus = run(
        "the wire back",
        &[
            W(0, FIFO_PERIOD, 50),
            W(0, FIFO2_PERIOD, 100),
            W(0, FIFO_CTRL, 0xA),
            W(0, FIFO2_TX, 7),
            W(0, FIFO2_TX, 8),
            R(100, FIFO_STATUS, 0x101),
            R(200, FIFO_STATUS, 0x201),
            R(200, FIFO_RX, 7),
            R(200, FIFO_RX, 8),
            R(300, FIFO_STATUS, 4),
        ],
    );
    assert_eq!(lines(&mut bus, 300), 0);
    assert_eq!(counts(&bus, 300).idles, 1);
}

/// An item whose other end has no `WIRE` at its arrival is lost, without an overrun or an idle event.
#[test]
fn an_item_nobody_receives() {
    run(
        "an item nobody receives",
        &[
            W(0, FIFO_PERIOD, 10),
            W(0, FIFO2_PERIOD, 10),
            W(0, FIFO_TX, 7),
            R(9, FIFO_STATUS, 0x1000),
            R(10, FIFO_STATUS, 0),
            W(10, FIFO2_CTRL, 8),
            R(100, FIFO2_STATUS, 0),
            R(100, FIFO2_RX, 0),
        ],
    );
}

/// The queues go around their 8 places, in the order of the items.
#[test]
fn many_items_keep_their_order() {
    let mut ops = vec![W(0, FIFO_PERIOD, 1), W(0, FIFO2_CTRL, 8)];
    for k in 0..20 {
        let t = 10 * u64::from(k);
        ops.extend([2 * k, 2 * k + 1].map(|item| W(t, FIFO_TX, 100 + item)));
        ops.extend([2 * k, 2 * k + 1].map(|item| R(t + 2, FIFO2_RX, 100 + item)));
    }
    run("many items", &ops);
}

/// An idle event that no slot was needed for counts from its instant on: `BenchFifo` 0's. Its source stops after one
/// item, at 110, so the event is at 130.
#[test]
fn an_idle_event_without_a_slot_counts_from_its_instant() {
    let bus = run(
        "an idle event without a slot",
        &[
            W(50, FIFO_PERIOD, 10),
            W(100, FIFO_CTRL, 1),
            W(115, FIFO_CTRL, 0),
        ],
    );
    assert_eq!(bus.head(), None);
    let idles = [115, 129, 130, 500].map(|c| counts(&bus, c).idles);
    assert_eq!(idles, [0, 0, 1, 1]);
}

/// A source that nobody reads costs no time per item: 10^9 items later the first 8 are held, the others lost, no idle
/// event came, and the next item has its own number.
#[test]
fn a_source_that_nobody_reads_for_long() {
    const LATE: u64 = 1_000_000_000;
    let mut ops = vec![W(0, FIFO_CTRL, 1), R(LATE, FIFO_STATUS, 0x803)];
    ops.extend((0..8).map(|item| R(LATE, FIFO_RX, item)));
    ops.extend([
        R(LATE, FIFO_RX, 0),
        R(LATE + 1, FIFO_RX, 1_000_000_000),
        W(LATE + 1, FIFO_CTRL, 0),
        R(LATE + 2, FIFO_STATUS, 2),
        R(LATE + 3, FIFO_STATUS, 6),
    ]);
    let bus = run("a source that nobody reads", &ops);
    assert_eq!(counts(&bus, LATE + 3).idles, 1);
}
