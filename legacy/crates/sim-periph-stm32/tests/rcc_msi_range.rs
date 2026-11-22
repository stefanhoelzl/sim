//! L3 requirement test of the RCC, RCC-063-msi-range promoted from stub (human decision 2026-10-21: the u585 S3 timer
//! benchmarks run at 48 MHz; crates/sim-periph-stm32/spec/rcc/tests.md `rcc_063_msi_ranges`): the MSIS range selected by
//! `ICSCR1.MSIRGSEL` (ICSCR1.MSISRANGE while 1, CSR.MSISSRANGE while 0) sets the `sysclk` frequency from
//! `t_w` + 1 hc, and the derived lines follow. Ranges 6 and 14 are exact fractions (OPEN-RCC-S1, `derived:`).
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

use fixture::{Fx, Line, hz, mhz4, plus_hc};
use regs::{APB1ENR1, CSR, ICSCR1};
use sim_periph::{Freq, Instant};
use std::num::NonZeroU64;

/// `t` plus `ps` picoseconds.
const fn plus_ps(t: Instant, ps: u64) -> Instant {
    Instant::from_ps(t.as_ps() + ps)
}

/// The last picosecond before `t`.
const fn before(t: Instant) -> Instant {
    Instant::from_ps(t.as_ps() - 1)
}

/// `ICSCR1.MSIRGSEL` (bit 23) [RM0456 r7 §11.8.2 p.517].
const MSIRGSEL: u32 = 1 << 23;

/// The MSIS frequency of each range 0..15 [RM0456 r7 §11.4.3 Table 113 p.490], as (numerator, denominator) in
/// hertz: ranges 6 and 14 are 4 MHz / 3 and 400 kHz / 3 (OPEN-RCC-S1).
const RANGES: [(u64, u64); 16] = [
    (48_000_000, 1),
    (24_000_000, 1),
    (16_000_000, 1),
    (12_000_000, 1),
    (4_000_000, 1),
    (2_000_000, 1),
    (4_000_000, 3),
    (1_000_000, 1),
    (3_072_000, 1),
    (1_536_000, 1),
    (1_024_000, 1),
    (768_000, 1),
    (400_000, 1),
    (200_000, 1),
    (400_000, 3),
    (100_000, 1),
];

/// The clock of range `r`.
fn range(r: usize) -> Option<Freq> {
    let (num, den) = RANGES[r];
    let freq = Freq::new(num, den).ok();
    assert!(
        freq.is_some(),
        "range {r}: {num}/{den} Hz is not a valid frequency"
    );
    freq
}

/// `ICSCR1` with MSISRANGE = `r`, MSIKRANGE = 4 and MSIRGSEL = `rgsel`.
fn icscr1(r: usize, rgsel: bool) -> u32 {
    let r = u32::try_from(r).unwrap_or_else(|_| panic!("range {r}"));
    r << 28 | 4 << 24 | if rgsel { MSIRGSEL } else { 0 }
}

/// The lines that follow `sysclk` with the reset prescalers (RCC-041-hclk-divider..RCC-043-timer-clock-x1).
const FOLLOWERS: [(&str, Line); 5] = [
    ("sysclk", |p| &p.sysclk),
    ("hclk", |p| &p.hclk),
    ("pclk1", |p| &p.pclk1),
    ("pclk2", |p| &p.pclk2),
    ("pclk3", |p| &p.pclk3),
];

#[test]
fn rcc_063_msi_ranges() {
    for r in 0..16 {
        let mut fx = Fx::new("RCC-063-msi-range");
        fx.adv(3);
        let t_w = fx.h.now();
        fx.w(ICSCR1, icscr1(r, true));
        fx.adv(10);
        let t_on = plus_hc(t_w, 1);
        for (name, line) in FOLLOWERS {
            fx.line_is(name, line, t_w, mhz4());
            fx.line_is(name, line, before(t_on), mhz4());
            fx.line_is(name, line, t_on, range(r));
            fx.line_is(name, line, plus_hc(t_w, 10), range(r));
        }
        fx.line_is(
            "systick_ref_ck",
            |p| &p.systick_ref_ck,
            t_on,
            range(r).and_then(|f| f.checked_div(NonZeroU64::MIN.saturating_add(7)).ok()),
        );
        let changes = fx.changes_from(|p| &p.sysclk, plus_ps(t_w, 1));
        let want = if r == 4 {
            vec![]
        } else {
            vec![(t_on, range(r))]
        };
        assert_eq!(
            changes, want,
            "RCC-063-msi-range range {r}: sysclk changes after t_w"
        );
        let read = fx.r(ICSCR1) & 0xFF80_0000;
        assert_eq!(
            read,
            icscr1(r, true),
            "RCC-063-msi-range range {r}: ICSCR1 read-back"
        );
    }
}

#[test]
fn rcc_063_msi_range_reaches_the_gated_lines() {
    let mut fx = Fx::new("RCC-063-msi-range");
    fx.w(APB1ENR1, 1);
    fx.adv(4);
    fx.line_is("tim2_ker_ck", |p| &p.tim2_ker_ck, fx.h.now(), mhz4());
    let t_w = fx.h.now();
    fx.w(ICSCR1, icscr1(0, true));
    fx.adv(4);
    let t_on = plus_hc(t_w, 1);
    fx.line_is("tim2_ker_ck", |p| &p.tim2_ker_ck, t_w, mhz4());
    fx.line_is("tim2_ker_ck", |p| &p.tim2_ker_ck, t_on, hz(48_000_000));
    fx.line_is("tim2_pclk", |p| &p.tim2_pclk, t_on, hz(48_000_000));
}

#[test]
fn rcc_063_msirgsel_selects_the_range_register() {
    let mut fx = Fx::new("RCC-063-msi-range");
    // MSIRGSEL = 0: the CSR range (4 after reset) stays in use whatever ICSCR1.MSISRANGE says.
    fx.w(ICSCR1, icscr1(0, false));
    fx.adv(10);
    fx.line_is("sysclk (MSIRGSEL = 0)", |p| &p.sysclk, fx.h.now(), mhz4());
    assert_eq!(
        fx.changes_from(|p| &p.sysclk, Instant::from_ps(1)),
        vec![],
        "RCC-063-msi-range: MSIRGSEL = 0 keeps the CSR range"
    );
    // MSIRGSEL = 1: the ICSCR1 range from t_w + 1 hc.
    let t_w = fx.h.now();
    fx.w(ICSCR1, icscr1(2, true));
    fx.adv(10);
    fx.line_is(
        "sysclk (MSIRGSEL = 1)",
        |p| &p.sysclk,
        plus_hc(t_w, 1),
        hz(16_000_000),
    );
    // A CSR range written while MSIRGSEL = 1 is stored (RCC-007-csr-range-write-gate) but not used: ICSCR1 stays selected.
    let t_c = fx.h.now();
    fx.w(CSR, 0x0000_8400);
    fx.adv(10);
    let csr = fx.r(CSR) & 0xFF00;
    assert_eq!(csr, 0x8400, "RCC-063-msi-range: CSR range stored");
    assert_eq!(
        fx.changes_from(|p| &p.sysclk, t_c),
        vec![],
        "RCC-063-msi-range: a CSR range write with MSIRGSEL = 1 does not change sysclk"
    );
    // Writing MSIRGSEL = 0 has no effect (set-only, RCC-006-set-only-bits): ICSCR1 stays selected, its new range applies
    // one cycle of the old `hclk` (16 MHz: 62.5 ns) after the write.
    let t_x = fx.h.now();
    fx.w(ICSCR1, icscr1(1, false));
    fx.adv(10);
    let t_on = plus_ps(t_x, 62_500);
    fx.line_is(
        "sysclk (MSIRGSEL write 0)",
        |p| &p.sysclk,
        before(t_on),
        hz(16_000_000),
    );
    fx.line_is(
        "sysclk (MSIRGSEL write 0)",
        |p| &p.sysclk,
        t_on,
        hz(24_000_000),
    );
}
