//! L0 tests of the slot action's timeline: `plan` sets the slot after the cycle running at the instant it plans
//! in, on the anchored clock's own queries, also after a frequency change inside a cycle, and the action runs at
//! that slot's edge.

use super::{Gpdma, Model};
use sim_machine::{Harness, Memory};
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::time::Timeline;
use sim_periph::{Freq, Instant, SimDuration, Ticks};

/// Where the harness places the GPDMA's registers.
const BASE: u32 = 0x4002_0000;

/// Channel 0's word copy of 4 words on a software request (`CxTR1`, `CxTR2`, `CxBR1`, `CxSAR`, `CxDAR`), then
/// `CxCR` with `EN`.
const SETUP: [(u32, u32); 6] = [
    (0x90, 0x000A_000A),
    (0x94, 0x200),
    (0x98, 16),
    (0x9C, 0x2000_0000),
    (0xA0, 0x2000_1000),
    (0x64, 1),
];

fn mhz(n: u64) -> Freq {
    Freq::hz(n * 1_000_000).expect("a frequency")
}

/// A GPDMA with its clock at 4 MHz from `Instant::ZERO`, at `t`, its clock changed to `change` there if given,
/// then at `t + 1 ns`, channel 0 enabled.
fn enabled_at(t: Instant, change: Option<Freq>) -> Harness {
    let gpdma = Gpdma::default();
    let clock = gpdma.clock();
    let mut h = Harness::default()
        .at(BASE, gpdma)
        .at(0x2000_0000, Memory::new(0x2000))
        .build()
        .expect("the harness builds");
    h.clock(&clock, mhz(4));
    h.advance_to(t);
    if let Some(freq) = change {
        h.clock(&clock, freq);
    }
    h.advance(SimDuration::from_ps(1_000));
    for (offset, value) in SETUP {
        assert_eq!(h.access(Request::write(BASE + offset, value)), Reply::ok(0));
    }
    h
}

/// The cycle the slot action is set to.
fn slot_at(h: &Harness) -> Option<u64> {
    h.inspect(|m: &Model| m.slot_at.map(Ticks::get))
}

/// The instant of the slot the action is set to.
fn slot_instant(h: &Harness) -> Instant {
    h.inspect(|m: &Model| {
        let at = m.slot_at.expect("a slot is set after the enable");
        m.clock.edge_instant(at.get()).expect("a running clock")
    })
}

#[test]
fn a_slot_is_set_after_the_cycle_running_at_the_instant_it_is_planned_in() {
    let ns = |n: u64| Instant::from_ps(n * 1_000);
    for (t, change) in [
        (ns(0), None),
        (ns(249), None),
        (ns(300), None),
        (ns(410), Some(mhz(1))),
        (ns(1_100), Some(mhz(16))),
    ] {
        let h = enabled_at(t, change);
        let running = h.inspect(|m: &Model| m.clock.value_at(h.now()));
        let next = h.inspect(|m: &Model| m.next.map(Ticks::get));
        assert_eq!(next, Some(running + 1), "the next cycle, at {t:?}");
        assert_eq!(slot_at(&h), Some(running + 1), "the slot, at {t:?}");
        assert!(slot_instant(&h) > h.now(), "after the instant, at {t:?}");
    }
}

#[test]
fn the_slot_action_runs_at_the_edge_of_its_slot() {
    let mut h = enabled_at(Instant::from_ps(300_000), Some(mhz(1)));
    let (at, first) = (slot_at(&h), slot_instant(&h));
    h.advance_to(Instant::from_ps(first.as_ps() - 1));
    assert_eq!(slot_at(&h), at, "not before the edge");
    h.advance_to(first);
    assert_ne!(slot_at(&h), at, "the action ran and planned the next slot");
}
