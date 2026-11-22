//! HSI48 and PLL1: the ready flags (RCC-097-hsi48rdy-set..RCC-101-pll1rdy-clear), the `pll1_r_ck` line
//! (RCC-102-pll1-r-output, RCC-103-pll1-r-off), the configuration lock (RCC-104-pll1cfgr-lock,
//! RCC-105-pll1divr-lock), and the system clock switch (RCC-106-switch-to-pll1..RCC-110-pll1ren-held).

use super::super::{Model, Rcc, RccWarning};
use super::{
    CFGR1, CR, ICSCR1, PLL1CFGR, PLL1DIVR, at, before, clock, hc, icscr1, plus, ps, with_line,
    write,
};
use sim_machine::Harness;
use sim_periph::{Clock, OutputHandle, Warning};

const CR_HSI48ON: u32 = 1 << 12;
const CR_HSI48RDY: u32 = 1 << 13;
/// `CR` after reset plus `PLL1ON`.
const CR_PLL: u32 = 0x0100_0035;
/// `CR.PLL1RDY`.
const CR_PLL1RDY: u32 = 1 << 25;
/// `PLL1CFGR.PLL1REN`.
const PLL1CFGR_REN: u32 = 1 << 18;
/// `PLL1CFGR` of the Zephyr boot: MSIS entry, `QEN`, `REN`, and its dividers (4 MHz x 80 / 2).
const CFG_ZEPHYR: u32 = 0b01 | 1 << 17 | PLL1CFGR_REN;
const DIVR_ZEPHYR: u32 = 0x0101_024F;

/// A harness with the handle of `pll1_r_ck`.
fn pll1() -> (Harness, OutputHandle<Rcc, Clock>) {
    with_line(Rcc::pll1_r_ck)
}

/// PLL1 configured, `PLL1ON` written at `hc(10)` and `hc(11)` reached (locked at 4 MHz).
fn lock(h: &mut Harness) {
    write(h, PLL1CFGR, CFG_ZEPHYR);
    write(h, PLL1DIVR, DIVR_ZEPHYR);
    h.advance_to(hc(10));
    write(h, CR, CR_PLL);
    h.advance_to(hc(11));
}

#[test]
fn hsi48rdy_follows_hsi48on_one_hclk_cycle_later() {
    let mut h = super::harness();
    h.advance_to(hc(4));
    write(&mut h, CR, 0x35 | CR_HSI48ON);
    assert_eq!(at(&mut h, before(hc(5)), CR) & CR_HSI48RDY, 0);
    assert_eq!(at(&mut h, hc(5), CR) & CR_HSI48RDY, CR_HSI48RDY);
    write(&mut h, CR, 0x35);
    assert_eq!(at(&mut h, hc(5), CR) & CR_HSI48RDY, CR_HSI48RDY);
    assert_eq!(at(&mut h, hc(6), CR) & CR_HSI48RDY, 0);
}

#[test]
fn pll1_locks_one_hclk_cycle_after_pll1on_and_the_line_follows_the_formula() {
    let (mut h, line) = pll1();
    lock(&mut h);
    assert_eq!(
        at(&mut h, hc(11), CR) & (CR_PLL | CR_PLL1RDY),
        CR_PLL | CR_PLL1RDY
    );
    assert_eq!(h.history(&line), [(hc(11), clock(160_000_000))]);
    assert_eq!(h.warnings(), []);
    write(&mut h, CR, 0x35);
    assert_eq!(at(&mut h, before(hc(12)), CR) & CR_PLL1RDY, CR_PLL1RDY);
    assert_eq!(at(&mut h, hc(12), CR) & CR_PLL1RDY, 0);
    assert_eq!(h.history(&line).last(), Some(&(hc(12), None)));
}

#[test]
fn pll1_needs_an_entry_clock_and_an_enabled_r_output_for_its_line() {
    let (mut h, line) = pll1();
    write(&mut h, PLL1CFGR, 0b10 | PLL1CFGR_REN);
    write(&mut h, CR, CR_PLL);
    assert_eq!(at(&mut h, hc(20), CR) & CR_PLL1RDY, 0);
    write(&mut h, CR, 0x35);
    h.advance_to(hc(22));
    write(&mut h, PLL1CFGR, 0b01);
    write(&mut h, PLL1DIVR, DIVR_ZEPHYR);
    write(&mut h, CR, CR_PLL);
    assert_eq!(at(&mut h, hc(30), CR) & CR_PLL1RDY, CR_PLL1RDY);
    assert_eq!(h.history(&line), []);
    write(&mut h, PLL1CFGR, 0b01 | PLL1CFGR_REN);
    assert_eq!(h.history(&line), []);
    h.advance_to(hc(31));
    assert_eq!(h.history(&line), [(hc(31), clock(160_000_000))]);
}

#[test]
fn the_pll1_configuration_is_locked_while_pll1_is_on_or_ready() {
    let mut h = super::harness();
    lock(&mut h);
    let others = 0b10 | 0b11 << 2 | 3 << 8 | 1 << 12 | 1 << 16 | 1 << 17;
    write(&mut h, PLL1CFGR, others | PLL1CFGR_REN);
    assert_eq!(at(&mut h, hc(12), PLL1CFGR), CFG_ZEPHYR | 1 << 16);
    write(&mut h, PLL1DIVR, 0x0303_0627);
    assert_eq!(at(&mut h, hc(13), PLL1DIVR), DIVR_ZEPHYR);
    write(&mut h, CR, 0x35);
    write(&mut h, PLL1CFGR, others);
    assert_eq!(
        at(&mut h, hc(13), PLL1CFGR),
        CFG_ZEPHYR & !PLL1CFGR_REN | 1 << 16
    );
    h.advance_to(hc(14));
    write(&mut h, PLL1CFGR, others);
    write(&mut h, PLL1DIVR, 0x0303_0627);
    assert_eq!(at(&mut h, hc(15), PLL1CFGR), others);
    assert_eq!(at(&mut h, hc(15), PLL1DIVR), 0x0303_0627);
}

#[test]
fn sw_selects_pll1_when_it_runs_and_back_to_msis_one_cycle_of_the_pll_clock_later() {
    let (mut h, line) = with_line(Rcc::sysclk);
    write(&mut h, PLL1CFGR, CFG_ZEPHYR);
    write(&mut h, PLL1DIVR, DIVR_ZEPHYR);
    write(&mut h, CFGR1, 3);
    write(&mut h, CR, CR_PLL);
    assert_eq!(at(&mut h, hc(1), CFGR1), 0xF);
    assert_eq!(
        h.history(&line),
        [(ps(0), clock(4_000_000)), (hc(1), clock(160_000_000))],
        "SW = 11 before the lock waits for the lock"
    );
    let t_x = plus(hc(1), 16 * 6_250);
    h.advance_to(t_x);
    write(&mut h, CFGR1, 1);
    assert_eq!(
        at(&mut h, plus(t_x, 6_250), CFGR1),
        0xD,
        "HSI16 is a stub: SWS stays"
    );
    write(&mut h, CFGR1, 0);
    assert_eq!(at(&mut h, plus(t_x, 12_499), CFGR1), 0xC);
    assert_eq!(at(&mut h, plus(t_x, 12_500), CFGR1), 0);
    assert_eq!(
        h.history(&line).last(),
        Some(&(plus(t_x, 12_500), clock(4_000_000)))
    );
    write(&mut h, CFGR1, 0);
    assert_eq!(
        h.inspect(|m: &Model| *m.flags_at),
        None,
        "a write that keeps SW arms nothing"
    );
}

#[test]
fn pll1on_and_pll1ren_stay_set_while_pll1_is_the_system_clock() {
    let (mut h, line) = pll1();
    lock(&mut h);
    write(&mut h, CFGR1, 3);
    h.advance_to(hc(13));
    write(&mut h, CR, 0x35);
    write(&mut h, PLL1CFGR, CFG_ZEPHYR & !PLL1CFGR_REN);
    assert_eq!(at(&mut h, hc(20), CR) >> 24 & 3, 3);
    assert_eq!(at(&mut h, hc(20), PLL1CFGR), CFG_ZEPHYR);
    assert_eq!(h.history(&line), [(hc(11), clock(160_000_000))]);
}

/// The out-of-range PLL1 settings of RCC-102-pll1-r-output: (case, MSIS range, `PLL1CFGR` extra bits, `PLL1DIVR`,
/// the warnings in order).
const LIMITS: [(&str, u32, u32, u32, &[RccWarning]); 8] = [
    ("in range", 4, 0, DIVR_ZEPHYR, &[]),
    (
        "N code 2",
        4,
        0,
        0x0101_0202,
        &[RccWarning::Pll1nReserved, RccWarning::Pll1VcoOutOfRange],
    ),
    (
        "R even code",
        4,
        0,
        0x0201_024F,
        &[RccWarning::Pll1rEvenReserved],
    ),
    (
        "48 MHz entry",
        0,
        0,
        DIVR_ZEPHYR,
        &[
            RccWarning::Pll1ReferenceOutOfRange,
            RccWarning::Pll1rgeMismatch,
            RccWarning::Pll1VcoOutOfRange,
        ],
    ),
    (
        "RGE reserved",
        4,
        1 << 2,
        DIVR_ZEPHYR,
        &[RccWarning::Pll1rgeMismatch],
    ),
    (
        "RGE 8..16 MHz with 4 MHz",
        4,
        0b11 << 2,
        DIVR_ZEPHYR,
        &[RccWarning::Pll1rgeMismatch],
    ),
    (
        "RGE 8..16 MHz with 8 MHz",
        0,
        0b11 << 2 | 5 << 8,
        0x0101_023F,
        &[],
    ),
    (
        "FRACEN",
        4,
        1 << 4,
        DIVR_ZEPHYR,
        &[RccWarning::Pll1FracenNotModeled],
    ),
];

#[test]
fn out_of_range_pll1_settings_warn_once_each_at_the_lock_and_keep_the_formula() {
    for (case, range, extra, divr, keys) in LIMITS {
        let mut h = super::harness();
        write(&mut h, ICSCR1, icscr1(range));
        h.advance_to(hc(5));
        write(&mut h, PLL1CFGR, CFG_ZEPHYR | extra);
        write(&mut h, PLL1DIVR, divr);
        write(&mut h, CR, CR_PLL);
        h.advance_to(hc(50));
        let want: Vec<_> = keys.iter().map(|&k| Warning::from(k)).collect();
        assert_eq!(h.warnings().to_vec(), want, "{case}");
    }
}

#[test]
fn a_locked_pll1_follows_a_reference_change_in_the_instant_it_takes_effect_with_one_warning() {
    let (mut h, line) = pll1();
    write(&mut h, ICSCR1, icscr1(2));
    h.advance_to(hc(5));
    write(&mut h, PLL1CFGR, CFG_ZEPHYR | 3 << 8);
    write(&mut h, PLL1DIVR, 0x0101_0227);
    h.advance_to(hc(10));
    write(&mut h, CR, CR_PLL);
    h.advance_to(hc(20));
    write(&mut h, ICSCR1, icscr1(1));
    // hclk runs at the 16 MHz of MSIS range 2 from hc(1): the cycles of 62.5 ns end at 2 562 500 and 5 062 500 ps.
    h.advance_to(ps(5_062_499));
    assert_eq!(h.warnings().to_vec(), []);
    h.advance_to(ps(5_062_500));
    assert_eq!(
        h.warnings().to_vec(),
        [Warning::from(RccWarning::Pll1ReferenceChangedWhileLocked)]
    );
    h.advance_to(hc(30));
    assert_eq!(
        h.history(&line),
        [
            (ps(2_562_500), clock(80_000_000)),
            (ps(5_062_500), clock(120_000_000))
        ]
    );
    assert_eq!(h.warnings().len(), 1);
    assert_eq!(at(&mut h, hc(31), CR) >> 24 & 3, 3);
}

#[test]
fn the_pll1_line_divides_by_m_multiplies_by_n_and_divides_by_r() {
    // M = 3, N = 79, R = 4: 4 MHz / 4 x 80 / 5 = 16 MHz, locked 1 hclk cycle after PLL1ON.
    let (mut h, line) = pll1();
    write(&mut h, PLL1CFGR, CFG_ZEPHYR | 3 << 8);
    write(&mut h, PLL1DIVR, 4 << 24 | 0x4F);
    write(&mut h, CR, CR_PLL);
    h.advance_to(hc(2));
    assert_eq!(h.history(&line), [(hc(1), clock(16_000_000))]);
}

/// The VCO is the reference times `N + 1`: at 4 MHz, `PLL1N` = 31 gives 128 MHz, the lower bound, and 30 gives
/// 124 MHz, outside (the only warning of either setting).
#[test]
fn the_pll1_vco_is_the_reference_times_n_plus_1() {
    let warnings = |n: u32| {
        let mut h = super::harness();
        write(&mut h, PLL1CFGR, CFG_ZEPHYR);
        write(&mut h, PLL1DIVR, 1 << 24 | n);
        write(&mut h, CR, CR_PLL);
        h.advance_to(hc(2));
        h.warnings().to_vec()
    };
    assert_eq!(warnings(31), []);
    assert_eq!(warnings(30), [Warning::from(RccWarning::Pll1VcoOutOfRange)]);
}
