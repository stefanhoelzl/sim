//! L3 requirement tests of the RCC acceptance-boot amendment (crates/sim-periph-stm32/spec/rcc/spec-acceptance-boot.md,
//! plan crates/sim-periph-stm32/spec/rcc/tests-acceptance-boot.md): HSI48 ready flag (RCC-097-hsi48rdy-set, RCC-098-hsi48rdy-clear), PLL1 lock, output
//! and configuration lock (RCC-099-pll1rdy-set..RCC-105-pll1divr-lock), the SW/SWS switch between MSIS and PLL1 (RCC-106-switch-to-pll1..RCC-110-pll1ren-held), the system reset
//! from the PLL1 clock (RCC-010-system-reset) and the Zephyr clock sequence (RCC-116-zephyr-clock-sequence, `derived:`). Register stimulus on a
//! `Harness`, no firmware, exact timing. Expected values and instants come from RM0456 r7 and the timing
//! rule of the amendment (OPEN-T-RCC-1/-2: `t_w` + 1 hc), never from running the model.
//! The tests that need ports the model does not have yet (`dbp` input, the new gated lines; accepted by the human
//! 2026-10-29) are in the plan, tagged `[skeleton]`, and are written against the interface skeleton.
//! A test binary of its own because the files of tests/rcc/ are add-only; it reuses their fixture.

#[path = "rcc/fixture.rs"]
#[expect(
    dead_code,
    reason = "shared fixture of the rcc test binary; this binary uses a part of it"
)]
mod fixture;
#[path = "rcc/regs.rs"]
#[expect(
    dead_code,
    reason = "shared register constants of the rcc test binary; this binary uses a part of them"
)]
mod regs;

use fixture::{Fx, Line, hc, hz, mhz4, plus_hc};
use regs::{CFGR1, CFGR2, CFGR3, CR, ICSCR1, PLL1CFGR, PLL1DIVR, PLL2CFGR, PLL3CFGR};
use sim_periph::{Freq, Instant, Warning};

/// `CR` after reset: MSISON, MSISRDY, MSIKON, MSIKRDY [RM0456 r7 §11.8.1 p.512].
const CR_RESET: u32 = 0x0000_0035;
/// `CR` bits [RM0456 r7 §11.8.1 pp.512-515].
const MSISRDY: u32 = 1 << 2;
const HSI48ON: u32 = 1 << 12;
const HSI48RDY: u32 = 1 << 13;
const PLL1ON: u32 = 1 << 24;
const PLL1RDY: u32 = 1 << 25;

/// `CFGR1.SW` = 11 (PLL1) and `CFGR1.SWS` [RM0456 r7 §11.8.6 pp.521-522].
const SW_PLL1: u32 = 0b11;
const SWS: u32 = 0b11 << 2;
const SWS_PLL1: u32 = 0b11 << 2;

/// `PLL1CFGR` fields [RM0456 r7 §11.8.9 pp.525-527].
const SRC_MSIS: u32 = 0b01;
const SRC_HSI16: u32 = 0b10;
const RGE_8_16: u32 = 0b11 << 2;
const PEN: u32 = 1 << 16;
const QEN: u32 = 1 << 17;
const REN: u32 = 1 << 18;

/// `ICSCR1.MSIRGSEL` [RM0456 r7 §11.8.2 p.517].
const MSIRGSEL: u32 = 1 << 23;

/// The Zephyr PLL1 configuration (image 0x08000fe4-0x080010ac): MSIS entry, M = 0, RGE = 00, MBOOST = 0,
/// FRACEN = 0, QEN, REN.
const CFG_ZEPHYR: u32 = SRC_MSIS | QEN | REN;
/// The Zephyr PLL1 dividers: N field 0x4F (x80), P 1 (reset), Q 1, R 1 (/2): 4 MHz x 80 / 2 = 160 MHz.
const DIVR_ZEPHYR: u32 = 0x0101_024F;
/// `PLL1DIVR` after reset [RM0456 r7 §11.8.12 p.530].
const DIVR_RESET: u32 = 0x0101_0280;

/// One `hclk` cycle at 160 MHz, in picoseconds.
const HC160_PS: u64 = 6_250;

/// One `hclk` cycle at 16 MHz (MSISRANGE 2), in picoseconds.
const HC16_PS: u64 = 62_500;

/// `PLL1DIVR` with the field values `n`, `p`, `q`, `r` [RM0456 r7 §11.8.12 pp.530-531].
const fn divr(n: u32, p: u32, q: u32, r: u32) -> u32 {
    r << 24 | q << 16 | p << 9 | n
}

/// The last picosecond before `t`.
const fn before(t: Instant) -> Instant {
    Instant::from_ps(t.as_ps() - 1)
}

/// `t` plus `ps` picoseconds.
const fn plus_ps(t: Instant, ps: u64) -> Instant {
    Instant::from_ps(t.as_ps() + ps)
}

/// A clock of `n` MHz.
fn mhz(n: u64) -> Option<Freq> {
    hz(n * 1_000_000)
}

const SYSCLK: Line = |p| &p.sysclk;
const HCLK: Line = |p| &p.hclk;
const PLL1_R: Line = |p| &p.pll1_r_ck;

/// The lines that follow `sysclk` with prescalers 1 (RCC-041-hclk-divider, RCC-042-pclk-dividers) and `systick_ref_ck` = `hclk` / 8 (RCC-044-systick-ref-clock).
const FOLLOWERS: [(&str, Line, u64); 6] = [
    ("sysclk", |p| &p.sysclk, 1),
    ("hclk", |p| &p.hclk, 1),
    ("pclk1", |p| &p.pclk1, 1),
    ("pclk2", |p| &p.pclk2, 1),
    ("pclk3", |p| &p.pclk3, 1),
    ("systick_ref_ck", |p| &p.systick_ref_ck, 8),
];

/// `REG = (REG & !clear) | set`, as the firmware's read-modify-write.
fn rmw(fx: &mut Fx, reg: u32, clear: u32, set: u32) {
    let v = fx.r(reg);
    fx.w(reg, v & !clear | set);
}

/// PLL1 configured as Zephyr, PLL1ON written at hc(10); precondition: PLL1RDY = 1 at hc(11) (RCC-099-pll1rdy-set).
fn pll1_locked(id: &'static str) -> Fx {
    let mut fx = Fx::new(id);
    fx.w(PLL1CFGR, CFG_ZEPHYR);
    fx.w(PLL1DIVR, DIVR_ZEPHYR);
    fx.h.advance_to(hc(10));
    fx.w(CR, CR_RESET | PLL1ON);
    fx.h.advance_to(hc(11));
    fx.is_masked(CR, PLL1RDY, PLL1RDY);
    fx
}

/// As `pll1_locked`, then SW = 11 at hc(20); precondition: SWS = 11 at hc(21) (RCC-106-switch-to-pll1).
fn pll1_sysclk(id: &'static str) -> Fx {
    let mut fx = pll1_locked(id);
    fx.h.advance_to(hc(20));
    fx.w(CFGR1, SW_PLL1);
    fx.h.advance_to(hc(21));
    fx.is_masked(CFGR1, SWS, SWS_PLL1);
    fx
}

/// The `pll1_r_ck` frequency now.
fn pll1_r_now(fx: &Fx) -> Option<Freq> {
    fx.at(PLL1_R, fx.h.now())
}

#[test]
fn rcc_097_hsi48rdy_sets_one_cycle_after_hsi48on() {
    let mut fx = Fx::new("RCC-097-hsi48rdy-set");
    fx.h.advance_to(hc(4));
    fx.w(CR, CR_RESET | HSI48ON);
    fx.is_masked(CR, HSI48RDY, 0);
    fx.h.advance_to(before(hc(5)));
    fx.is_masked(CR, HSI48RDY, 0);
    fx.h.advance_to(hc(5));
    fx.is_masked(CR, HSI48ON | HSI48RDY, HSI48ON | HSI48RDY);
    fx.h.advance_to(hc(400));
    fx.is_masked(CR, HSI48RDY, HSI48RDY);
}

#[test]
fn rcc_098_hsi48rdy_clears_one_cycle_after_hsi48on_cleared() {
    let mut fx = Fx::new("RCC-098-hsi48rdy-clear");
    fx.w(CR, CR_RESET | HSI48ON);
    fx.h.advance_to(hc(10));
    fx.is_masked(CR, HSI48RDY, HSI48RDY); // precondition (RCC-097-hsi48rdy-set)
    fx.w(CR, CR_RESET);
    fx.is_masked(CR, HSI48ON | HSI48RDY, HSI48RDY);
    fx.h.advance_to(before(hc(11)));
    fx.is_masked(CR, HSI48RDY, HSI48RDY);
    fx.h.advance_to(hc(11));
    fx.is_masked(CR, HSI48RDY, 0);
}

#[test]
fn rcc_099_pll1rdy_sets_one_cycle_after_pll1on() {
    let mut fx = Fx::new("RCC-099-pll1rdy-set");
    fx.w(PLL1CFGR, CFG_ZEPHYR);
    fx.w(PLL1DIVR, DIVR_ZEPHYR);
    fx.h.advance_to(hc(10));
    fx.w(CR, CR_RESET | PLL1ON);
    fx.is_masked(CR, PLL1RDY, 0);
    fx.h.advance_to(before(hc(11)));
    fx.is_masked(CR, PLL1RDY, 0);
    fx.h.advance_to(hc(11));
    fx.is_masked(CR, PLL1ON | PLL1RDY, PLL1ON | PLL1RDY);
    fx.h.advance_to(hc(500));
    fx.is_masked(CR, PLL1RDY, PLL1RDY);
}

#[test]
fn rcc_100_no_entry_clock_no_lock() {
    // PLL1SRC = 00: no clock sent to PLL1.
    let mut fx = Fx::new("RCC-100-pll1-no-input");
    fx.w(PLL1CFGR, REN);
    fx.w(PLL1DIVR, DIVR_ZEPHYR);
    fx.h.advance_to(hc(10));
    fx.w(CR, CR_RESET | PLL1ON);
    fx.h.advance_to(hc(500));
    fx.is_masked(CR, PLL1RDY, 0);
    fx.line_is("pll1_r_ck", PLL1_R, hc(500), None);
    // Anchor: with PLL1 off and unlocked the entry can be set to MSIS, and the PLL then locks (RCC-099-pll1rdy-set).
    fx.w(CR, CR_RESET);
    fx.h.advance_to(hc(501));
    fx.w(PLL1CFGR, CFG_ZEPHYR);
    fx.is(PLL1CFGR, CFG_ZEPHYR);
    fx.w(CR, CR_RESET | PLL1ON);
    fx.h.advance_to(hc(502));
    fx.is_masked(CR, PLL1RDY, PLL1RDY);

    // PLL1SRC = 10 (HSI16) while HSION = 0: the entry oscillator is not ready.
    let mut fx = Fx::new("RCC-100-pll1-no-input");
    fx.w(PLL1CFGR, SRC_HSI16 | REN);
    fx.w(PLL1DIVR, DIVR_ZEPHYR);
    fx.h.advance_to(hc(10));
    fx.w(CR, CR_RESET | PLL1ON);
    fx.h.advance_to(hc(500));
    fx.is_masked(CR, PLL1RDY | (1 << 10), 0);
    fx.line_is("pll1_r_ck", PLL1_R, hc(500), None);
}

#[test]
fn rcc_101_pll1rdy_clears_one_cycle_after_pll1on_cleared() {
    let mut fx = pll1_locked("RCC-101-pll1rdy-clear");
    fx.h.advance_to(hc(20));
    fx.w(CR, CR_RESET);
    fx.is_masked(CR, PLL1ON | PLL1RDY, PLL1RDY);
    fx.h.advance_to(before(hc(21)));
    fx.is_masked(CR, PLL1RDY, PLL1RDY);
    fx.h.advance_to(hc(21));
    fx.is_masked(CR, PLL1RDY, 0);
    fx.line_is("pll1_r_ck", PLL1_R, before(hc(21)), mhz(160));
    fx.line_is("pll1_r_ck", PLL1_R, hc(21), None);
}

/// The cases of RCC-102-pll1-r-output: (case, MSIS range written with MSIRGSEL = 1 or `None` for the reset 4 MHz, PLL1CFGR,
/// PLL1DIVR, expected `pll1_r_ck` in Hz) [RM0456 r7 §11.4.6 pp.494-495; Table 113 p.490].
const PLL_CASES: [(&str, Option<u32>, u32, u32, u64); 8] = [
    (
        "M = 11 (/12) from MSIS 48 MHz: 4 MHz reference, x80 / 2",
        Some(0),
        CFG_ZEPHYR | 11 << 8,
        DIVR_ZEPHYR,
        160_000_000,
    ),
    (
        "Zephyr 4 MHz x80 /2",
        None,
        CFG_ZEPHYR,
        DIVR_ZEPHYR,
        160_000_000,
    ),
    (
        "R = 0 (/1)",
        None,
        CFG_ZEPHYR,
        divr(0x4F, 1, 1, 0),
        320_000_000,
    ),
    (
        "R = 3 (/4)",
        None,
        CFG_ZEPHYR,
        divr(0x4F, 1, 1, 3),
        80_000_000,
    ),
    (
        "R = 127 (/128)",
        None,
        CFG_ZEPHYR,
        divr(0x4F, 1, 1, 127),
        2_500_000,
    ),
    (
        "N = 32 (VCO 128 MHz)",
        None,
        CFG_ZEPHYR,
        divr(31, 1, 1, 0),
        128_000_000,
    ),
    (
        "N = 136 (VCO 544 MHz)",
        None,
        CFG_ZEPHYR,
        divr(135, 1, 1, 1),
        272_000_000,
    ),
    (
        "MSIS 48 MHz, M = 5 (/6), N = 40",
        Some(0),
        CFG_ZEPHYR | RGE_8_16 | 5 << 8,
        divr(39, 1, 1, 1),
        160_000_000,
    ),
];

#[test]
fn rcc_102_pll1_r_frequency() {
    for (case, range, cfg, dividers, want) in PLL_CASES {
        let mut fx = Fx::new("RCC-102-pll1-r-output");
        if let Some(range) = range {
            fx.w(ICSCR1, range << 28 | 4 << 24 | MSIRGSEL);
            fx.adv(10);
        }
        fx.w(PLL1CFGR, cfg);
        fx.w(PLL1DIVR, dividers);
        fx.w(CR, CR_RESET | PLL1ON);
        fx.adv(400);
        let got = pll1_r_now(&fx);
        assert_eq!(
            got,
            hz(want),
            "RCC-102-pll1-r-output: {case}: f(pll1_r_ck): expected {want} Hz, got {got:?}"
        );
    }
}

/// RCC-102-pll1-r-output, reference change while locked (CONFLICT-RCC-19, decided 2026-10-29 by the unclear-source rule, HW-CHECK):
/// `pll1_r_ck` follows its reference in the instant the MSIS range takes effect (RCC-063-msi-range: `t_w` + 1 hc), PLL1RDY
/// stays 1, and the RCC emits exactly one trace warning, in that instant. Every setting stays inside the RM limits
/// before and after the change (reference 4..8 MHz with RGE = 00, VCO 128..544 MHz), so no out-of-range warning of
/// RCC-102-pll1-r-output can occur: MSISRANGE = 2 (16 MHz, Table 113 p.490), M = 3 (/4): reference 4 MHz, N field 39 (x40), R = 1
/// (/2): VCO 160 MHz, 80 MHz out; MSISRANGE = 1 (24 MHz) at hc(20): reference 6 MHz, VCO 240 MHz, 120 MHz out.
/// Timing: the first range write (t = 0) takes effect at hc(1), so `hclk` runs at 16 MHz (62 500 ps cycles) from
/// hc(1); RCC-099-pll1rdy-set (PLL1ON at hc(10), PLL1RDY + 1 hclk cycle) and RCC-063-msi-range (range write at hc(20), + 1 hclk cycle)
/// count in those cycles: lock at 2 562 500 ps, reference change at 5 062 500 ps.
#[test]
fn rcc_102_pll1_follows_reference_change_while_locked() {
    let t_lock = plus_ps(hc(10), HC16_PS);
    let t_chg = plus_ps(hc(20), HC16_PS);
    let mut fx = Fx::new("RCC-102-pll1-r-output");
    fx.w(ICSCR1, 2 << 28 | 4 << 24 | MSIRGSEL);
    fx.h.advance_to(hc(5));
    fx.w(PLL1CFGR, CFG_ZEPHYR | 3 << 8);
    fx.w(PLL1DIVR, divr(39, 1, 1, 1));
    fx.h.advance_to(hc(10));
    fx.w(CR, CR_RESET | PLL1ON);
    fx.h.advance_to(t_lock);
    fx.is_masked(CR, PLL1RDY, PLL1RDY);
    fx.line_is("pll1_r_ck", PLL1_R, t_lock, mhz(80));
    fx.h.advance_to(hc(20));
    fx.w(ICSCR1, 1 << 28 | 4 << 24 | MSIRGSEL);
    // The harness keeps no instants with its warnings: the count at the last picosecond before the change and the
    // count at its instant give the instant.
    fx.h.advance_to(before(t_chg));
    let before_chg = fx.h.warnings().len();
    fx.h.advance_to(t_chg);
    let at_chg = fx.h.warnings().len();
    fx.line_is("pll1_r_ck", PLL1_R, before(t_chg), mhz(80));
    fx.line_is("pll1_r_ck", PLL1_R, t_chg, mhz(120));
    fx.is_masked(CR, PLL1ON | PLL1RDY, PLL1ON | PLL1RDY);
    fx.h.advance_to(hc(500));
    fx.is_masked(CR, PLL1RDY, PLL1RDY);
    let changes = fx.changes_from(PLL1_R, hc(1));
    assert_eq!(
        changes,
        vec![(t_lock, mhz(80)), (t_chg, mhz(120))],
        "RCC-102-pll1-r-output: pll1_r_ck changes: on at the lock, then once at the reference change (PLL1RDY stays 1)"
    );
    let warnings = fx.h.warnings().to_vec();
    assert!(
        matches!(warnings.as_slice(), [Warning::Model { .. }]) && (before_chg, at_chg) == (0, 1),
        "RCC-102-pll1-r-output: exactly one model trace warning, at the reference change ({} ps); got {warnings:?}, \
         {before_chg} before the change and {at_chg} at it",
        t_chg.as_ps()
    );
}

#[test]
fn rcc_103_pll1_r_off_until_locked_and_enabled() {
    // Off before the lock, on in the lock instant.
    let fx = pll1_locked("RCC-103-pll1-r-off");
    fx.line_is("pll1_r_ck", PLL1_R, hc(10), None);
    fx.line_is("pll1_r_ck", PLL1_R, before(hc(11)), None);
    fx.line_is("pll1_r_ck", PLL1_R, hc(11), mhz(160));

    // PLL1REN = 0: locked, but no R output; setting PLL1REN at t_w turns it on at t_w + 1 hc.
    let mut fx = Fx::new("RCC-103-pll1-r-off");
    fx.w(PLL1CFGR, SRC_MSIS | QEN);
    fx.w(PLL1DIVR, DIVR_ZEPHYR);
    fx.h.advance_to(hc(10));
    fx.w(CR, CR_RESET | PLL1ON);
    fx.h.advance_to(hc(500));
    fx.is_masked(CR, PLL1RDY, PLL1RDY);
    fx.line_is("pll1_r_ck", PLL1_R, hc(500), None);
    fx.w(PLL1CFGR, SRC_MSIS | QEN | REN);
    fx.is(PLL1CFGR, SRC_MSIS | QEN | REN);
    fx.h.advance_to(hc(501));
    fx.line_is("pll1_r_ck", PLL1_R, before(hc(501)), None);
    fx.line_is("pll1_r_ck", PLL1_R, hc(501), mhz(160));
}

#[test]
fn rcc_104_pll1cfgr_locked_while_on_or_ready() {
    let locked_fields = SRC_HSI16 | RGE_8_16 | 3 << 8 | 1 << 12;
    let mut fx = pll1_locked("RCC-104-pll1cfgr-lock");
    fx.h.advance_to(hc(20));
    // SRC, RGE, M, MBOOST ignored; PLL1PEN (not locked) taken.
    fx.w(PLL1CFGR, locked_fields | PEN | QEN | REN);
    fx.is(PLL1CFGR, CFG_ZEPHYR | PEN);
    // PLL1ON cleared at hc(30): PLL1RDY is still 1 in that instant, so the write is still ignored.
    fx.h.advance_to(hc(30));
    fx.w(CR, CR_RESET);
    fx.w(PLL1CFGR, locked_fields | QEN | REN);
    fx.is(PLL1CFGR, CFG_ZEPHYR);
    // PLL1ON = 0 and PLL1RDY = 0 from hc(31): the write is taken.
    fx.h.advance_to(hc(31));
    fx.w(PLL1CFGR, locked_fields | QEN | REN);
    fx.is(PLL1CFGR, locked_fields | QEN | REN);
}

#[test]
fn rcc_105_pll1divr_locked_while_on_or_ready() {
    let other = divr(0x27, 3, 3, 3);
    let mut fx = pll1_locked("RCC-105-pll1divr-lock");
    fx.h.advance_to(hc(20));
    fx.w(PLL1DIVR, other);
    fx.is(PLL1DIVR, DIVR_ZEPHYR);
    fx.adv(10);
    let got = pll1_r_now(&fx);
    assert_eq!(
        got,
        mhz(160),
        "RCC-105-pll1divr-lock: f(pll1_r_ck) after an ignored PLL1DIVR write = {got:?}"
    );
    fx.h.advance_to(hc(40));
    fx.w(CR, CR_RESET);
    fx.w(PLL1DIVR, other);
    fx.is(PLL1DIVR, DIVR_ZEPHYR);
    fx.h.advance_to(hc(41));
    fx.w(PLL1DIVR, other);
    fx.is(PLL1DIVR, other);
}

#[test]
fn rcc_106_sw_pll1_switches_sysclk() {
    let mut fx = pll1_locked("RCC-106-switch-to-pll1");
    fx.h.advance_to(hc(20));
    fx.w(CFGR1, SW_PLL1);
    fx.is_masked(CFGR1, SWS, 0);
    fx.h.advance_to(before(hc(21)));
    fx.is_masked(CFGR1, SWS, 0);
    fx.h.advance_to(hc(21));
    fx.is(CFGR1, SWS_PLL1 | SW_PLL1);
    for (name, line, div) in FOLLOWERS {
        fx.line_is(name, line, before(hc(21)), hz(4_000_000 / div));
        fx.line_is(name, line, hc(21), hz(160_000_000 / div));
    }
    let changes = fx.changes_from(SYSCLK, hc(1));
    assert_eq!(
        changes,
        vec![(hc(21), mhz(160))],
        "RCC-106-switch-to-pll1: sysclk changes exactly once, at t_w + 1 hc"
    );
}

#[test]
fn rcc_107_sw_waits_for_pll1() {
    let mut fx = Fx::new("RCC-107-switch-pll1-not-running");
    fx.w(PLL1CFGR, CFG_ZEPHYR);
    fx.w(PLL1DIVR, DIVR_ZEPHYR);
    fx.h.advance_to(hc(4));
    fx.w(CFGR1, SW_PLL1);
    fx.h.advance_to(hc(20));
    fx.is(CFGR1, SW_PLL1);
    fx.line_is("sysclk", SYSCLK, hc(20), mhz4());
    fx.w(CR, CR_RESET | PLL1ON);
    fx.h.advance_to(before(hc(21)));
    fx.is_masked(CFGR1, SWS, 0);
    fx.h.advance_to(hc(21));
    fx.is_masked(CR, PLL1RDY, PLL1RDY);
    fx.is(CFGR1, SWS_PLL1 | SW_PLL1);
    fx.line_is("sysclk", SYSCLK, before(hc(21)), mhz4());
    fx.line_is("sysclk", SYSCLK, hc(21), mhz(160));
    let changes = fx.changes_from(SYSCLK, hc(1));
    assert_eq!(
        changes,
        vec![(hc(21), mhz(160))],
        "RCC-107-switch-pll1-not-running: sysclk changes exactly once, when pll1_r_ck starts"
    );
}

#[test]
fn rcc_108_sw_back_to_msis() {
    let mut fx = pll1_sysclk("RCC-108-switch-to-msis");
    let t_x = plus_ps(hc(21), 16 * HC160_PS);
    fx.h.advance_to(t_x);
    fx.w(CFGR1, 0);
    fx.is_masked(CFGR1, SWS, SWS_PLL1);
    let t_s = plus_ps(t_x, HC160_PS);
    fx.h.advance_to(before(t_s));
    fx.is_masked(CFGR1, SWS, SWS_PLL1);
    fx.h.advance_to(t_s);
    fx.is(CFGR1, 0);
    fx.line_is("sysclk", SYSCLK, before(t_s), mhz(160));
    fx.line_is("sysclk", SYSCLK, t_s, mhz4());
    fx.line_is("hclk", HCLK, t_s, mhz4());
    // PLL1 keeps running (it was not switched off).
    fx.line_is("pll1_r_ck", PLL1_R, t_s, mhz(160));
}

#[test]
fn rcc_109_pll1on_kept_while_sysclk() {
    let mut fx = pll1_sysclk("RCC-109-pll1on-held");
    fx.h.advance_to(hc(30));
    fx.w(CR, CR_RESET | HSI48ON);
    fx.is_masked(CR, PLL1ON | HSI48ON, PLL1ON | HSI48ON);
    fx.h.advance_to(hc(60));
    fx.is_masked(CR, PLL1ON | PLL1RDY, PLL1ON | PLL1RDY);
    fx.line_is("pll1_r_ck", PLL1_R, hc(60), mhz(160));
    fx.line_is("sysclk", SYSCLK, hc(60), mhz(160));
}

#[test]
fn rcc_110_pll1ren_kept_while_sysclk() {
    let mut fx = pll1_sysclk("RCC-110-pll1ren-held");
    fx.h.advance_to(hc(30));
    fx.w(PLL1CFGR, CFG_ZEPHYR & !REN | PEN);
    fx.is(PLL1CFGR, CFG_ZEPHYR | PEN);
    fx.h.advance_to(hc(60));
    fx.line_is("pll1_r_ck", PLL1_R, hc(60), mhz(160));
    fx.line_is("sysclk", SYSCLK, hc(60), mhz(160));
}

#[test]
fn rcc_010_system_reset_from_pll1_sysclk() {
    let mut fx = pll1_sysclk("RCC-010-system-reset");
    fx.w(CR, CR_RESET | PLL1ON | HSI48ON);
    fx.h.advance_to(hc(30));
    fx.sysreset();
    fx.adv(1);
    fx.is(CR, CR_RESET);
    fx.is(CFGR1, 0);
    fx.is(PLL1CFGR, 0);
    fx.is(PLL1DIVR, DIVR_RESET);
    let now = fx.h.now();
    fx.line_is("sysclk", SYSCLK, now, mhz4());
    fx.line_is("hclk", HCLK, now, mhz4());
    fx.line_is("pll1_r_ck", PLL1_R, now, None);
}

#[test]
/// The 160 MHz values use the nominal MSIS 4 MHz with MSIPLLEN = 1 (CONFLICT-RCC-15 decided 2026-10-29, HW-CHECK).
fn rcc_116_zephyr_clock_sequence() {
    let mut fx = Fx::new("RCC-116-zephyr-clock-sequence");
    // MSIS range 4 selected by ICSCR1 (0x08000f58-0x08000f6a).
    rmw(&mut fx, ICSCR1, 0, MSIRGSEL);
    fx.adv(1);
    rmw(&mut fx, ICSCR1, 0xF000_0000, 0x4000_0000);
    fx.adv(1);
    // MSIPLLSEL, MSIPLLEN, MSISON; poll MSISRDY (0x08000f6c-0x08000f8a).
    rmw(&mut fx, CR, 0, 1 << 6);
    rmw(&mut fx, CR, 0, 1 << 3);
    rmw(&mut fx, CR, 0, 1);
    fx.adv(1);
    fx.is_masked(CR, MSISRDY, MSISRDY);
    // HSI48ON; poll HSI48RDY (0x08000f8c-0x08000f98).
    rmw(&mut fx, CR, 0, HSI48ON);
    fx.adv(1);
    fx.is_masked(CR, HSI48RDY, HSI48RDY);
    fx.is_masked(CFGR1, SWS, 0);
    // PLL1 off and configured (0x08000fda-0x080010ac); the PWR boost steps are PWR registers, not replayed.
    rmw(&mut fx, CR, PLL1ON, 0);
    rmw(&mut fx, PLL1CFGR, 0x3, SRC_MSIS);
    rmw(&mut fx, PLL1CFGR, 0xF000, 0);
    rmw(&mut fx, PLL1CFGR, 0xF00, 0);
    rmw(&mut fx, PLL1CFGR, 0xC, 0);
    rmw(&mut fx, PLL1DIVR, 0x1FF, 0x4F);
    rmw(&mut fx, PLL1CFGR, 0x10, 0);
    rmw(&mut fx, PLL1DIVR, 0x007F_0000, 0x0001_0000);
    rmw(&mut fx, PLL1CFGR, 0, QEN);
    rmw(&mut fx, PLL1DIVR, 0x7F00_0000, 0x0100_0000);
    rmw(&mut fx, PLL1CFGR, 0, REN);
    fx.is(PLL1CFGR, CFG_ZEPHYR);
    fx.is(PLL1DIVR, DIVR_ZEPHYR);
    // PLL1ON; poll PLL1RDY (0x080010ae-0x080010ba).
    rmw(&mut fx, CR, 0, PLL1ON);
    fx.adv(1);
    fx.is_masked(CR, PLL1RDY, PLL1RDY);
    // PLL2/PLL3 entries off, prescalers 1 (0x080010bc-0x080010ea).
    rmw(&mut fx, PLL2CFGR, 0x3, 0);
    rmw(&mut fx, PLL3CFGR, 0x3, 0);
    rmw(&mut fx, CFGR2, 0xF, 0);
    rmw(&mut fx, CFGR2, 0x70, 0);
    rmw(&mut fx, CFGR2, 0x700, 0);
    rmw(&mut fx, CFGR3, 0x70, 0);
    // SW = PLL1; poll SWS = 11 (0x080010ec-0x080010fe).
    let t_sw = fx.h.now();
    rmw(&mut fx, CFGR1, 0, SW_PLL1);
    fx.adv(1);
    fx.is_masked(CFGR1, SWS, SWS_PLL1);
    let now = fx.h.now();
    for (name, line, div) in FOLLOWERS {
        fx.line_is(name, line, now, hz(160_000_000 / div));
    }
    // The range-4 step changed nothing: sysclk stays 4 MHz until the switch.
    let changes = fx.changes_from(SYSCLK, hc(1));
    assert_eq!(
        changes,
        vec![(plus_hc(t_sw, 1), mhz(160))],
        "RCC-116-zephyr-clock-sequence: the only sysclk change is the switch to 160 MHz, 1 hc after the SW write"
    );
}
