//! The slots of `BenchFifo`, its wake-ups by time alone (specs/architecture/bench-board.md, "`BenchDma` in sim": only a
//! line that time alone changes is an event), and the events of it and of `BenchFlag` whose cycle no access met.

use sim::memory::Bus;
use sim::signal::Digital;
use sim::time::Instant;

use super::Op::{R, W};
use super::cases::lines;
use super::{FIFO, FIFO2, FLAG_DELAY, FLAG_START, FLAG_STATUS, at, run};
use crate::BenchMachine;
use crate::board::{BenchCycle, fifo};

const PERIOD: u32 = 0x04;
const STATUS: u32 = 0x0C;
const TX: u32 = 0x10;
// `CTRL`'s bits.
const SRC: u32 = 1;
const IE: u32 = 1 << 1;
const DMAEN: u32 = 1 << 2;
const WIRE: u32 = 1 << 3;

/// The next wake-up after every one up to the cycle `c`.
fn head_after(bus: &mut Bus<BenchMachine>, c: u64) -> Option<Instant> {
    bus.wake(at(c));
    bus.head()
}

/// The source's first item, at 100, raises the request line, so it is an event; the second, behind it, is none.
#[test]
fn an_item_behind_another_is_no_event() {
    let mut bus = run(
        "a source with DMAEN",
        &[W(0, FIFO + PERIOD, 100), W(0, FIFO, SRC | DMAEN)],
    );
    assert_eq!(head_after(&mut bus, 0), Some(at(100)));
    assert_eq!(head_after(&mut bus, 100), None);
}

/// A place that frees while all 8 are taken is an event of the request line, which stays low without `DMAEN`.
#[test]
fn a_place_that_frees_is_an_event_with_dmaen_alone() {
    for (ctrl, head) in [(0, None), (DMAEN, Some(at(100)))] {
        let mut ops = vec![W(0, FIFO + PERIOD, 100), W(0, FIFO, ctrl)];
        ops.extend((0..8).map(|item| W(0, FIFO + TX, item)));
        let mut bus = run("8 items sent", &ops);
        assert_eq!(head_after(&mut bus, 0), head, "{ctrl:#x}");
    }
}

/// `BenchFifo` 0's idle event has no line: with `IE` it is no wake-up, and its output stays low once `IDLE` is set. The
/// item of 100 is the last, so `IDLE` sets at 300.
#[test]
fn the_idle_event_of_bench_fifo_0_has_no_line() {
    let start = [W(0, FIFO + PERIOD, 100), W(0, FIFO, SRC | IE)];
    let mut bus = run("a source with IE", &start);
    assert_eq!(head_after(&mut bus, 0), None);
    let idle = [
        W(150, FIFO, IE),
        R(300, FIFO + STATUS, 0x105),
        W(300, FIFO, IE),
    ];
    let bus = run("its idle event", &[&start[..], &idle].concat());
    assert_eq!(
        bus.state().chip.board.fifo.ends[0].outs.values()[fifo::IDLE_LINE],
        Digital::LOW
    );
}

/// `BenchFifo` 1's line rises two `PERIOD`s after the item's arrival, a `PERIOD` of the sender after its `TX`, and the
/// wake-up is at that cycle alone: 100 + 2 x 100, and for the shortest period 1 + 2 x 1.
#[test]
fn the_idle_event_s_wake_up_is_at_its_cycle() {
    for (period, idle) in [(100, 300), (1, 3)] {
        let mut bus = run(
            "an item over the wire",
            &[
                W(0, FIFO + PERIOD, period),
                W(0, FIFO2 + PERIOD, period),
                W(0, FIFO2, WIRE | IE),
                W(0, FIFO + TX, 7),
            ],
        );
        assert_eq!(head_after(&mut bus, 0), Some(at(idle)), "{period}");
        assert_eq!(lines(&mut bus, idle - 1), 0, "{period}");
        assert_eq!(lines(&mut bus, idle), 0x200, "{period}");
    }
}

/// An item that is lost starts the idle time anew, also where it is taken in at its own cycle: with `PERIOD` 1 the items
/// come at 1 to 9, the last into a full `BenchFifo`, and the idle time after it ends at 11.
#[test]
fn a_lost_item_taken_in_at_its_cycle_starts_the_idle_time() {
    run(
        "a lost item",
        &[
            W(0, FIFO + PERIOD, 1),
            W(0, FIFO, SRC),
            R(9, FIFO + STATUS, 0x803),
            W(9, FIFO, 0),
            R(10, FIFO + STATUS, 0x803),
            R(11, FIFO + STATUS, 0x807),
        ],
    );
}

/// `BenchFlag`'s flags set at 2 with no access there; a W1C of `F` at 5 clears it and leaves `AUX`.
#[test]
fn a_clear_finds_the_flags_that_set_before_it() {
    run(
        "a clear with no read before it",
        &[
            W(0, FLAG_DELAY, 2),
            W(0, FLAG_START, 0),
            W(5, FLAG_STATUS, 1),
            R(5, FLAG_STATUS, 0xFF00),
        ],
    );
}

/// The bench cycle of an instant is the clock's first edge at or after it, an edge every 6 250 ps.
#[test]
fn a_bench_cycle_is_the_first_edge_at_or_after_an_instant() {
    for (ps, cycle) in [(0, 0), (1, 1), (6_250, 1), (6_251, 2), (31_250, 5)] {
        let of = BenchCycle::of(Instant::from_ps(ps));
        assert_eq!(of, BenchCycle::new(cycle), "{ps}");
    }
}
