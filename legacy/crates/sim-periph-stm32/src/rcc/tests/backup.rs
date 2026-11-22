//! The backup domain: the `dbp` gate (RCC-090-bdcr-dbp-gate), the LSE configuration lock (RCC-091-lse-config-lock),
//! and the LSE ready flags (RCC-092-lserdy-set..RCC-096-lsesysrdy-clear, RCC-117-lsesysen-before-lserdy,
//! RCC-118-lseon-clear-sysrdy).

use super::super::{Rcc, RccWarning};
use super::{BDCR, at, before, clock, harness, hc, plus, write};
use sim_machine::Harness;
use sim_periph::{Instant, Level, Warning};

/// The start of cycle `k` of the 32 768 Hz `lse` input driven at zero (the framework rounds up).
const fn lse_edge(k: u64) -> Instant {
    Instant::from_ps((k * 1_000_000_000_000).div_ceil(32_768))
}

/// The `BDCR` bits `LSEON`, `LSEBYP`, `LSEDRV` and `LSEGFON`.
const LSE_CONFIG: u32 = 0x101D;

/// An RCC with `dbp` high and, when `lse`, the `lse` input at 32 768 Hz, at zero.
fn backup(lse: bool) -> Harness {
    let rcc = Rcc::default();
    let (lse_in, dbp) = (rcc.lse(), rcc.dbp());
    let mut h = Harness::of(rcc).expect("the harness builds");
    if lse {
        h.clock(&lse_in, clock(32_768));
    }
    h.drive(&dbp, Level::High);
    h
}

#[test]
fn bdcr_writes_need_dbp_and_leave_the_status_bits() {
    let rcc = Rcc::default();
    let dbp = rcc.dbp();
    let mut h = Harness::of(rcc).expect("the harness builds");
    write(&mut h, BDCR, 0x10); // dbp unconnected: low
    assert_eq!(at(&mut h, hc(1), BDCR), 0);
    h.drive(&dbp, Level::High);
    write(&mut h, BDCR, 0x1300_933C | 0x842 | 0x0800_0000);
    assert_eq!(at(&mut h, hc(2), BDCR), 0x1300_933C);
    h.drive(&dbp, Level::Low);
    write(&mut h, BDCR, 0);
    assert_eq!(at(&mut h, hc(3), BDCR), 0x1300_933C);
    assert_eq!(harness().peek(BDCR), Some(0), "the power-on value");
}

#[test]
fn lse_config_is_locked_while_lseon_or_lserdy() {
    let mut h = backup(true);
    write(&mut h, BDCR, 0x08);
    write(&mut h, BDCR, 0x09);
    h.advance_to(plus(lse_edge(10), 1));
    write(&mut h, BDCR, 0x1015); // LSEON and LSERDY set: the configuration is kept
    assert_eq!(at(&mut h, hc(5), BDCR) & LSE_CONFIG, 0x09);
    write(&mut h, BDCR, 0x08); // LSEON cleared; LSERDY stays 1 for six lse cycles
    let t_x = h.now();
    write(&mut h, BDCR, 0x14);
    assert_eq!(at(&mut h, plus(t_x, 1), BDCR) & LSE_CONFIG, 0x08);
    assert_eq!(at(&mut h, lse_edge(16), BDCR) & 0x2, 0);
    write(&mut h, BDCR, 0x14);
    assert_eq!(at(&mut h, plus(lse_edge(16), 1), BDCR) & LSE_CONFIG, 0x14);
    // Without an lse input LSERDY stays 0 but LSEON alone locks the configuration.
    let mut h = backup(false);
    write(&mut h, BDCR, 0x1);
    write(&mut h, BDCR, 0x1015);
    assert_eq!(at(&mut h, hc(4000), BDCR) & LSE_CONFIG, 0x1);
}

#[test]
fn the_lse_lock_sees_bdcr_as_before_the_write() {
    // A write that sets LSEON and LSEBYP together stores LSEBYP: the lock samples LSEON before the edge (H6 (2),
    // RM0456 r7 §11.8.49 LSEBYP).
    let mut h = backup(true);
    write(&mut h, BDCR, 0x05);
    assert_eq!(at(&mut h, hc(1), BDCR) & LSE_CONFIG, 0x05);
    // A write while LSERDY = 1 with LSEON cleared before it does not reach LSEBYP.
    h.advance_to(plus(lse_edge(10), 1));
    write(&mut h, BDCR, 0x04); // LSEON cleared, LSEBYP kept as 1
    write(&mut h, BDCR, 0x00); // LSERDY still 1: LSEBYP stays
    assert_eq!(h.peek(BDCR).map(|v| v & 0x6), Some(0x6));
}

#[test]
fn lserdy_follows_lseon_one_hclk_cycle_later_and_falls_after_six_lse_cycles() {
    let mut h = backup(true);
    h.advance_to(hc(4));
    write(&mut h, BDCR, 1);
    assert_eq!(at(&mut h, before(hc(5)), BDCR), 1);
    assert_eq!(at(&mut h, hc(5), BDCR), 3);
    h.advance_to(plus(lse_edge(10), 1));
    write(&mut h, BDCR, 0);
    assert_eq!(at(&mut h, before(lse_edge(16)), BDCR), 2);
    assert_eq!(at(&mut h, lse_edge(16), BDCR), 0);
    let mut h = backup(false);
    write(&mut h, BDCR, 1);
    assert_eq!(at(&mut h, hc(4000), BDCR), 1);
}

#[test]
fn lsesysrdy_sets_two_lse_cycles_after_lsesysen_and_clears_one_hclk_cycle_after_it_is_cleared() {
    let mut h = backup(true);
    write(&mut h, BDCR, 1);
    h.advance_to(plus(lse_edge(10), 1));
    write(&mut h, BDCR, 0x81);
    assert_eq!(at(&mut h, before(lse_edge(12)), BDCR), 0x83);
    assert_eq!(at(&mut h, lse_edge(12), BDCR), 0x883);
    h.advance_to(hc(1500));
    write(&mut h, BDCR, 0x01);
    assert_eq!(at(&mut h, before(hc(1501)), BDCR), 0x803);
    assert_eq!(at(&mut h, hc(1501), BDCR), 0x03);
    assert_eq!(h.warnings(), []);
}

#[test]
fn lsesysen_before_lserdy_waits_for_lserdy_with_a_warning() {
    let mut h = backup(true);
    h.advance_to(hc(4));
    assert_eq!(h.warnings(), []);
    write(&mut h, BDCR, 0x81);
    assert_eq!(
        h.warnings(),
        [Warning::from(RccWarning::LsesysenBeforeLseReady)],
        "at the write"
    );
    assert_eq!(at(&mut h, hc(5), BDCR), 0x83);
    assert_eq!(at(&mut h, before(lse_edge(2)), BDCR), 0x83);
    assert_eq!(at(&mut h, lse_edge(2), BDCR), 0x883);
    assert_eq!(h.warnings().len(), 1);
}

#[test]
fn lseon_set_again_before_the_lserdy_fall_keeps_lserdy() {
    let mut h = backup(true);
    write(&mut h, BDCR, 1);
    h.advance_to(plus(lse_edge(10), 1));
    write(&mut h, BDCR, 0);
    h.advance_to(plus(lse_edge(12), 1));
    write(&mut h, BDCR, 1);
    assert_eq!(at(&mut h, lse_edge(16), BDCR), 3);
    assert_eq!(at(&mut h, hc(4000), BDCR), 3);
}

#[test]
fn lsesysen_cleared_before_lsesysrdy_rises_leaves_lsesysrdy_clear() {
    let mut h = backup(true);
    write(&mut h, BDCR, 1);
    h.advance_to(plus(lse_edge(10), 1));
    write(&mut h, BDCR, 0x81);
    h.advance_to(plus(lse_edge(10), 2));
    write(&mut h, BDCR, 0x01);
    assert_eq!(at(&mut h, lse_edge(12), BDCR), 3);
    assert_eq!(at(&mut h, hc(4000), BDCR), 3);
}

#[test]
fn lsesysrdy_clears_with_lserdy_with_a_warning() {
    let mut h = backup(true);
    write(&mut h, BDCR, 1);
    h.advance_to(plus(lse_edge(10), 1));
    write(&mut h, BDCR, 0x81);
    h.advance_to(plus(lse_edge(20), 1));
    assert_eq!(h.warnings(), []);
    write(&mut h, BDCR, 0x80);
    assert_eq!(
        h.warnings(),
        [Warning::from(RccWarning::LseonClearedWhileSysReady)],
        "at the write"
    );
    assert_eq!(at(&mut h, before(lse_edge(26)), BDCR), 0x882);
    assert_eq!(at(&mut h, lse_edge(26), BDCR), 0x80);
    assert_eq!(h.warnings().len(), 1);
}

#[test]
fn the_lse_flags_survive_a_system_reset() {
    let rcc = Rcc::default();
    let (lse, dbp, reset) = (rcc.lse(), rcc.dbp(), rcc.reset());
    let mut h = Harness::of(rcc).expect("the harness builds");
    h.clock(&lse, clock(32_768));
    h.drive(&dbp, Level::High);
    write(&mut h, BDCR, 0x81);
    h.advance_to(plus(lse_edge(4), 1));
    assert_eq!(h.peek(BDCR), Some(0x883));
    h.drive(&reset, sim_periph::Reset::Asserted);
    h.advance_to(plus(lse_edge(4), 2));
    assert_eq!(
        h.peek(BDCR),
        Some(0x883),
        "RCC-010-system-reset: BDCR keeps its bits"
    );
}
