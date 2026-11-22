//! `SysTick` on the core bench: counting on the selected clock, COUNTFLAG and its clears, the `SysTick` exception
//! pended at each step into 0, reload changes, and clock changes.
//!
//! The exception's trigger follows `reaches(0)` of the counter, which changes at the step into 0 and at the step out
//! of it (the reload on the next edge); only the step into 0 pends. So while TICKINT is set and the counter is at 0,
//! the next timer is the step out of 0, one edge later.

use proptest::prelude::*;
use sim_periph::time::check::{check_seek, check_timeline};
use sim_periph::{Freq, Instant, Reset};

use super::*;
use crate::core::cortex_m::tests::{Bench, PROCESSOR, REFERENCE, System, bench};
use crate::{CortexM, CortexMSpec};

const CSR: u32 = 0xE010;
const RVR: u32 = 0xE014;
const CVR: u32 = 0xE018;
const CALIB: u32 = 0xE01C;
/// `ICSR`: PENDSTSET [26], PENDSTCLR [25].
const ICSR: u32 = 0xED04;
const COUNTFLAG: u32 = 1 << 16;

fn systick() -> System {
    bench(CortexMSpec::CORTEX_M33)
}

/// The core with a 1 MHz processor clock, `SYST_RVR` = `reload`, and `SYST_CSR` = `csr` from time 0.
fn running(reload: u32, csr: u32) -> System {
    let mut h = systick();
    h.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    write(&mut h, RVR, reload);
    write(&mut h, CSR, csr);
    h
}

/// The word at `offset` in the core's window.
fn read(h: &mut System, offset: u32) -> u32 {
    h.load(CortexM::BASE + offset)
}

/// A word write at `offset` in the core's window.
fn write(h: &mut System, offset: u32, v: u32) {
    h.store(CortexM::BASE + offset, v);
}

/// The word at `offset` in the core's window, as a debugger peeks.
fn peek(h: &System, offset: u32) -> Option<u32> {
    h.peek(CortexM::BASE + offset)
}

/// `SYST_CSR` read at `t` (which clears a set COUNTFLAG): COUNTFLAG.
fn countflag_at(h: &mut System, t: Instant) -> bool {
    h.advance_to(t);
    read(h, CSR) & COUNTFLAG != 0
}

/// `SYST_CVR` read at `t`.
fn cvr_at(h: &mut System, t: Instant) -> u32 {
    h.advance_to(t);
    read(h, CVR)
}

fn us_d(n: u64) -> SimDuration {
    SimDuration::from_ns(n * 1_000).unwrap()
}

fn t_ns(n: u64) -> Instant {
    Instant::from_ps(n * 1_000)
}

fn us(n: u64) -> Instant {
    t_ns(n * 1_000)
}

/// Whether `SysTick` is pending; clears the pending state (`ICSR.PENDSTCLR`).
fn take_pended(h: &mut System) -> bool {
    let pended = read(h, ICSR) >> 26 & 1 == 1;
    write(h, ICSR, 1 << 25);
    pended
}

/// Whether `SysTick` pends exactly at `t`: not up to 1 ps before it, and at it.
fn pends_at(h: &mut System, t: Instant) -> bool {
    h.advance_to(Instant::from_ps(t.as_ps() - 1));
    let early = take_pended(h);
    h.advance_to(t);
    !early && take_pended(h)
}

#[test]
fn systick_counts_down_reloads_and_flags_zero() {
    let mut h = running(9, 0b101);
    assert_eq!(cvr_at(&mut h, us(0)), 0);
    assert_eq!(cvr_at(&mut h, us(1)), 9, "reload on the tick after 0");
    assert_eq!(cvr_at(&mut h, us(10)), 0);
    let mut flags = running(9, 0b101);
    assert!(!countflag_at(&mut flags, Instant::from_ps(9_999_999)));
    assert!(countflag_at(&mut flags, us(12)));
    assert_eq!(cvr_at(&mut flags, us(13)), 7);
    assert!(!countflag_at(&mut flags, us(19)), "cleared by the read");
    assert!(countflag_at(&mut flags, us(20)));
}

#[test]
fn a_reload_change_takes_effect_at_the_next_wrap() {
    let mut h = running(9, 0b101);
    assert_eq!(cvr_at(&mut h, us(3)), 7);
    h.advance_to(t_ns(3_500));
    write(&mut h, RVR, 99);
    assert_eq!(cvr_at(&mut h, us(4)), 6, "keeps counting the old period");
    assert_eq!(cvr_at(&mut h, us(10)), 0);
    assert_eq!(cvr_at(&mut h, us(11)), 99);
    write(&mut h, CSR, 0b100);
    assert_eq!(cvr_at(&mut h, us(50)), 99, "ENABLE clear: held");
    assert!(
        countflag_at(&mut h, us(50)),
        "the earlier zero is remembered"
    );
}

/// With `SYST_RVR` = 0 the counter stays at 0 after the next step into 0: one pend, and no more.
#[test]
fn reload_zero_stops_after_the_next_wrap_with_one_pend() {
    let mut h = running(9, 0b111);
    h.advance_to(us(5));
    write(&mut h, RVR, 0);
    assert!(pends_at(&mut h, us(10)));
    assert_eq!(h.next_event(), None, "reaches(0) stays true");
    assert_eq!(cvr_at(&mut h, us(20)), 0);
    h.advance_to(us(1_000));
    assert!(!take_pended(&mut h), "no more pends");
    let mut held = running(9, 0b100);
    assert_eq!(
        (cvr_at(&mut held, us(5)), countflag_at(&mut held, us(5))),
        (0, false),
        "never enabled"
    );
}

#[test]
fn a_clock_that_is_off_freezes_the_count() {
    let mut h = running(99, 0b111);
    h.advance_to(us(4));
    h.clock(PROCESSOR, None);
    assert_eq!(cvr_at(&mut h, us(1_000)), 99 - 3, "frozen after 4 cycles");
    assert_eq!(h.next_event(), None, "off: no step into 0");
}

/// The exception pends at the instant COUNTFLAG sets: the step into 0, one edge before the reload.
#[test]
fn the_pend_instant_is_the_countflag_instant() {
    let mut h = running(4, 0b111);
    assert!(pends_at(&mut h, us(5)));
    let mut flags = running(4, 0b111);
    assert!(!countflag_at(&mut flags, Instant::from_ps(4_999_999)));
    assert!(countflag_at(&mut flags, us(5)));
}

#[test]
fn countflag_stays_set_across_two_reload_changes() {
    let mut h = running(4, 0b101);
    h.advance_to(t_ns(5_500));
    write(&mut h, RVR, 9);
    h.advance_to(t_ns(6_500));
    write(&mut h, RVR, 6);
    assert!(countflag_at(&mut h, us(7)));
    assert!(!countflag_at(&mut h, us(7)), "the read cleared it");
}

#[test]
fn countflag_cleared_by_a_read_stays_clear_across_a_reload_change() {
    let mut h = running(4, 0b101);
    assert!(countflag_at(&mut h, t_ns(5_500)));
    h.advance_to(t_ns(6_500));
    write(&mut h, RVR, 9);
    assert!(!countflag_at(&mut h, us(7)));
}

/// A read at the instant of the step into 0 returns COUNTFLAG and clears it: a second read in that instant and
/// later ones see it clear.
#[test]
fn a_read_at_the_step_into_0_clears_countflag() {
    let mut h = running(4, 0b101);
    assert!(countflag_at(&mut h, us(5)));
    assert!(!countflag_at(&mut h, us(5)), "the same instant");
    assert!(!countflag_at(&mut h, us(9)));
    assert!(countflag_at(&mut h, us(10)));
}

/// A peek of `SYST_CSR` is `None`: a deviation of phase 2 from the design's peek through read views, which the human
/// agreed to until phase 4's access attributes. Its read method clears COUNTFLAG (a `&mut self` method, which a peek
/// never calls). The peek leaves COUNTFLAG set for the next read.
#[test]
fn a_peek_of_csr_is_none_and_leaves_countflag_set() {
    let mut h = running(4, 0b101);
    h.advance_to(us(5));
    assert_eq!(peek(&h, CSR), None);
    assert!(countflag_at(&mut h, us(6)), "the peek cleared nothing");
    assert_eq!(peek(&h, CSR), None, "also with COUNTFLAG clear");
}

/// A `SYST_CVR` write loads 0, which is no step into 0: it pends nothing and leaves COUNTFLAG clear. At the instant
/// of a step into 0, that step comes after the write, a bus access (instants.md "The order of actions in one
/// instant"): it pended the exception and leaves COUNTFLAG set, which the next read reports once.
#[test]
fn a_cvr_write_with_tickint_set_pends_nothing_and_clears_countflag() {
    let mut h = running(4, 0b111);
    h.advance_to(t_ns(3_500));
    write(&mut h, CVR, 7);
    assert!(!countflag_at(&mut h, t_ns(3_500)));
    assert!(pends_at(&mut h, t_ns(8_000)), "5 edges after the load");
    let mut at_zero = running(4, 0b111);
    assert!(pends_at(&mut at_zero, us(5)));
    write(&mut at_zero, CVR, 0);
    assert!(
        countflag_at(&mut at_zero, us(5)),
        "the step into 0 comes after the write"
    );
    assert!(!countflag_at(&mut at_zero, us(5)), "reported once");
    assert!(pends_at(&mut at_zero, us(10)), "the next step into 0");
}

/// A `SYST_CVR` write clears a COUNTFLAG set at an earlier instant [DDI0553 rB.z §B11.1 p.290]: the flag set by the
/// step into 0 at 5 us reads 0 after a write at 6.5 us, and sets again at the next step into 0 (the reload at the
/// edge of 7 us, then 4 edges).
#[test]
fn a_cvr_write_clears_a_countflag_set_before_it() {
    let mut h = running(4, 0b101);
    h.advance_to(t_ns(6_500));
    write(&mut h, CVR, 3);
    assert!(!countflag_at(&mut h, t_ns(6_500)), "cleared by the write");
    assert!(!countflag_at(&mut h, Instant::from_ps(10_999_999)));
    assert!(countflag_at(&mut h, us(11)));
}

#[test]
fn the_counter_and_countflag_keep_the_timeline_contract_across_their_reanchors() {
    let mut h = running(4, 0b111);
    let steps: [(u64, u32, u32); 5] = [
        (2_500, RVR, 9),
        (6_500, CVR, 0),
        (8_200, CSR, 0b011),
        (9_100, CSR, 0b111),
        (12_700, RVR, 0),
    ];
    for (t, reg, value) in steps {
        h.advance_to(t_ns(t));
        write(&mut h, reg, value);
        let core = h.core();
        let cvr = core.cvr();
        check_timeline(&cvr);
        check_seek(&cvr);
        check_seek(&cvr.reaches(0));
        check_timeline(&core.countflag());
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(1),
        ..ProptestConfig::default()
    })]

    /// Counting through a re-anchor equals counting in one go (no drift): a CLKSOURCE switch mid-cycle to a reference
    /// clock with the same edges changes no value.
    #[test]
    fn restarts_do_not_drift(split in 0u64..1_000, total in 1_000u64..5_000, reload in 1u32..50) {
        let one = |switch: bool| {
            let mut h = running(reload, 0b101);
            h.clock(REFERENCE, Freq::hz(1_000_000).ok());
            if switch {
                h.advance_to(t_ns(split * 1_000 + 500));
                write(&mut h, CSR, 0b001);
            }
            h.advance_to(us(total));
            (read(&mut h, CVR), read(&mut h, CSR) & COUNTFLAG)
        };
        prop_assert_eq!(one(true), one(false));
    }
}

#[test]
fn systick_counts_the_selected_clock() {
    let mut h = systick();
    h.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    write(&mut h, RVR, 99);
    write(&mut h, CSR, 0b101);
    h.advance(us_d(10));
    assert_eq!(read(&mut h, CVR), 90, "count from 0: reload, then down");
    assert_eq!(h.next_event(), None, "no TICKINT: no event");
    h.advance(us_d(91));
    assert_eq!(read(&mut h, CSR), 0x0001_0005, "COUNTFLAG");
    assert_eq!(read(&mut h, CSR), 0x0000_0005, "cleared by the read");
    write(&mut h, CSR, 0b001);
    h.advance(us_d(5));
    assert_eq!(read(&mut h, CVR), 99, "no reference clock: held");
    h.clock(REFERENCE, Freq::hz(500_000).ok());
    h.advance(us_d(4));
    assert_eq!(read(&mut h, CVR), 97);
    write(&mut h, CVR, 1234);
    assert_eq!(read(&mut h, CVR), 0, "a CVR write clears the counter");
    assert_eq!(peek(&h, CALIB), Some(0x3E8), "CALIB");
    assert!(!take_pended(&mut h));
}

#[test]
fn systick_interrupts_each_period_and_reload_changes_apply_at_the_wrap() {
    let mut h = running(9, 0b111);
    assert_eq!(h.next_event(), Some(us(1)), "the step out of 0");
    assert!(pends_at(&mut h, us(10)));
    write(&mut h, RVR, 19);
    assert_eq!(h.next_event(), Some(us(11)), "the step out of 0");
    h.advance_to(us(15));
    assert_eq!(h.next_event(), Some(us(30)), "reloads 19 next");
    write(&mut h, RVR, 99);
    assert_eq!(h.next_event(), Some(us(30)), "count runs out first");
    assert!(pends_at(&mut h, us(30)));
    h.advance_to(us(31));
    assert_eq!(h.next_event(), Some(us(130)));
    write(&mut h, CSR, 0);
    assert_eq!(h.next_event(), None);
}

#[test]
fn reset_restores_registers_and_cancels_the_timer() {
    let mut h = running(9, 0b111);
    h.set_reset(Reset::Asserted);
    // The reset is root-sampled (`k = 1`): read 1 ps after the instant of its sampling.
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.next_event(), None);
    assert_eq!((read(&mut h, CSR), read(&mut h, RVR)), (0, 0));
}

#[test]
fn systick_schedules_nothing_once_a_zero_reload_stopped_it() {
    let h = running(0, 0b111);
    assert_eq!(h.next_event(), None, "RVR 0 at a zero count: stopped");
}

/// `SysTick` counts cycles of its clock: a frequency change mid-cycle keeps the count reached (the partial
/// cycle restarts at the new speed), the interrupt keeps its remaining cycles, and a clock that is off
/// freezes both until it runs again.
#[test]
fn systick_counts_cycles_across_clock_changes() {
    let mut h = running(99, 0b111);
    assert_eq!(h.next_event(), Some(t_ns(1_000)), "the step out of 0");
    h.advance_to(t_ns(10_500));
    h.clock(PROCESSOR, Freq::hz(2_000_000).ok());
    assert_eq!(read(&mut h, CVR), 90, "10 cycles counted");
    assert_eq!(
        h.next_event(),
        Some(t_ns(10_500 + 90 * 500)),
        "90 cycles left at 2 MHz"
    );
    h.advance_to(t_ns(20_500));
    assert_eq!(read(&mut h, CVR), 70);
    h.clock(PROCESSOR, None);
    assert_eq!(h.next_event(), None, "off: frozen");
    h.advance_to(t_ns(200_000));
    assert_eq!(read(&mut h, CVR), 70);
    h.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    assert_eq!(h.next_event(), Some(t_ns(270_000)), "resumes from 70");
    assert!(pends_at(&mut h, t_ns(270_000)));
}

/// CLKSOURCE switches `SysTick` between the reference and the processor clock without losing the count.
#[test]
fn systick_runs_on_both_clocks() {
    let mut h = systick();
    h.clock(PROCESSOR, Freq::hz(4_000_000).ok());
    h.clock(REFERENCE, Freq::hz(1_000_000).ok());
    write(&mut h, RVR, 9);
    write(&mut h, CSR, 0b011);
    assert!(pends_at(&mut h, t_ns(10_000)), "reference clock");
    h.advance_to(t_ns(13_000));
    assert_eq!(read(&mut h, CVR), 7);
    write(&mut h, CSR, 0b111);
    assert_eq!(read(&mut h, CVR), 7, "the count is kept");
    assert_eq!(
        h.next_event(),
        Some(t_ns(13_000 + 7 * 250)),
        "7 processor cycles"
    );
    assert!(pends_at(&mut h, t_ns(14_750)));
    h.advance_to(t_ns(15_000));
    assert_eq!(h.next_event(), Some(t_ns(14_750 + 10 * 250)));
    h.clock(REFERENCE, None);
    assert_eq!(
        h.next_event(),
        Some(t_ns(17_250)),
        "the unselected clock does not matter"
    );
    write(&mut h, CSR, 0b011);
    assert_eq!(h.next_event(), None, "the selected reference clock is off");
}

/// The read classes, seen through a peek, which serves only a read that changes nothing: `SYST_CSR`'s read method
/// clears COUNTFLAG (no peek), `SYST_CVR`'s computes the counter's value without a change (a peek of the count).
#[test]
fn read_classes_follow_the_hooks() {
    let mut h = running(9, 0b101);
    h.advance_to(us(3));
    assert_eq!(peek(&h, CSR), None, "COUNTFLAG read-clear");
    assert_eq!(peek(&h, CVR), Some(7), "the current value: a pure read");
}
