//! L3 requirement tests of the LSE ready flags across a system reset (crates/sim-periph-stm32/spec/rcc/spec.md
//! RCC-010-system-reset, crates/sim-periph-stm32/spec/rcc/spec-acceptance-boot.md RCC-092-lserdy-set,
//! RCC-094-lserdy-clear, RCC-095-lsesysrdy-set, RCC-096-lsesysrdy-clear; decisions.md "A system reset during the LSE
//! ready latency"): register stimulus on a `Harness`, no firmware, exact timing. A test binary of its own (the
//! existing `tests/rcc/` binary is protected and has no `lse` or `dbp` handles).
//!
//! A system reset has no effect on `RCC_BDCR` [RM0456 r7 §11.8.49 p.597], and the LSE oscillator sits with
//! `RCC_BDCR` in the backup domain [§10.4 Figure 32 p.404, §10.4.7 p.408], so a flag change that a `BDCR` write
//! started before the reset lands at the instant the requirement gives from that write. Time in `hc` (one `hclk` cycle
//! at reset, 4 MHz, 250 ns) and in `lse` edges (32 768 Hz driven at zero; the framework's cycle grid rounds up).
//! Expected values come from the spec and the RM register page, never from running the model.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{Freq, InputHandle, Instant, Level, Reset};
use sim_periph_stm32::rcc::Rcc;

/// One cycle of `hclk` at reset, in picoseconds.
const HC_PS: u64 = 250_000;

/// `RCC_BDCR` [RM0456 r7 §11.8.49 p.597].
const BDCR: u32 = 0x0F0;
/// `BDCR.LSEON` (bit 0).
const LSEON: u32 = 1;
/// `BDCR.LSERDY` (bit 1).
const LSERDY: u32 = 1 << 1;
/// `BDCR.LSESYSEN` (bit 7).
const LSESYSEN: u32 = 1 << 7;
/// `BDCR.LSESYSRDY` (bit 11).
const LSESYSRDY: u32 = 1 << 11;

const fn hc(n: u64) -> Instant {
    Instant::from_ps(n * HC_PS)
}

/// The start of cycle `k` of the 32 768 Hz `lse` input driven at zero.
const fn lse_edge(k: u64) -> Instant {
    Instant::from_ps((k * 1_000_000_000_000).div_ceil(32_768))
}

/// `t` plus `ps` picoseconds.
const fn plus(t: Instant, ps: u64) -> Instant {
    Instant::from_ps(t.as_ps() + ps)
}

/// The last picosecond before `t`.
const fn before(t: Instant) -> Instant {
    Instant::from_ps(t.as_ps() - 1)
}

/// An RCC in a harness with `lse` at 32 768 Hz and `dbp` high from zero, and its `reset` handle.
struct Rig {
    h: Harness,
    reset: InputHandle<Rcc, Reset>,
    id: &'static str,
}

impl Rig {
    fn new(id: &'static str) -> Self {
        let rcc = Rcc::default();
        let (lse, dbp, reset) = (rcc.lse(), rcc.dbp(), rcc.reset());
        let Ok(mut h) = Harness::of(rcc) else {
            panic!("{id}: the harness builds")
        };
        let Ok(freq) = Freq::hz(32_768) else {
            panic!("{id}: 32 768 Hz is a frequency")
        };
        h.clock(&lse, Some(freq));
        h.drive(&dbp, Level::High);
        Self { h, reset, id }
    }

    /// Runs to `t`, which must not lie before now: each step names the instant it acts at, and `advance_to` never
    /// goes back.
    #[track_caller]
    fn to(&mut self, t: Instant) {
        let now = self.h.now();
        assert!(
            now <= t,
            "{}: test stimulus out of order: step at {} ps, harness already at {} ps",
            self.id,
            t.as_ps(),
            now.as_ps()
        );
        self.h.advance_to(t);
    }

    /// A word write of `BDCR` at `t` by privileged software.
    #[track_caller]
    fn w(&mut self, t: Instant, value: u32) {
        self.to(t);
        let id = self.id;
        self.h
            .access(Request::write(BDCR, value))
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: write BDCR failed: {e:?}"));
    }

    /// The system reset asserted at `t`, released `len_ps` picoseconds later.
    #[track_caller]
    fn sysreset(&mut self, t: Instant, len_ps: u64) {
        self.to(t);
        self.h.drive(&self.reset, Reset::Asserted);
        self.to(plus(t, len_ps));
        self.h.drive(&self.reset, Reset::Released);
    }

    /// Asserts that `BDCR & mask` reads `want` at `t`.
    #[track_caller]
    fn is(&mut self, t: Instant, mask: u32, want: u32, what: &str) {
        self.to(t);
        let id = self.id;
        let got = self
            .h
            .access(Request::read(BDCR))
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: read BDCR failed: {e:?}"))
            & mask;
        assert_eq!(
            got,
            want,
            "{id}: {what}: BDCR & {mask:#06x} at {} ps: expected {want:#06x}, got {got:#06x}",
            t.as_ps()
        );
    }
}

#[test]
fn rcc_092_lserdy_rises_through_a_system_reset() {
    let mut r = Rig::new("RCC-092-lserdy-set");
    let t_w = hc(4);
    r.w(t_w, LSEON);
    // Asserted 50 ns after the write and released 100 ns later, inside the latency: each check reads at its instant.
    r.sysreset(plus(t_w, 50_000), 100_000);
    let mask = LSEON | LSERDY;
    r.is(
        before(hc(5)),
        mask,
        LSEON,
        "LSERDY still 0 one ps before t_w + 1 hc",
    );
    r.is(
        hc(5),
        mask,
        LSEON | LSERDY,
        "LSERDY 1 at t_w + 1 hc, the reset between",
    );
    r.is(
        hc(4000),
        mask,
        LSEON | LSERDY,
        "LSERDY stays 1 while LSEON = 1",
    );
}

#[test]
fn rcc_094_lserdy_falls_through_a_system_reset() {
    let mut r = Rig::new("RCC-094-lserdy-clear");
    r.w(hc(4), LSEON);
    r.is(
        hc(5),
        LSEON | LSERDY,
        LSEON | LSERDY,
        "precondition: LSERDY 1",
    );
    let t_x = plus(lse_edge(10), 1);
    r.w(t_x, 0);
    r.sysreset(plus(t_x, HC_PS), HC_PS);
    let mask = LSEON | LSERDY;
    r.is(
        before(lse_edge(16)),
        mask,
        LSERDY,
        "LSERDY still 1 before the sixth lse cycle",
    );
    r.is(
        lse_edge(16),
        mask,
        0,
        "LSERDY 0 at the sixth lse cycle after t_x, the reset between",
    );
    r.is(
        plus(lse_edge(16), 4000 * HC_PS),
        mask,
        0,
        "LSERDY stays 0 while LSEON = 0",
    );
}

#[test]
fn rcc_095_lsesysrdy_rises_through_a_system_reset() {
    let mut r = Rig::new("RCC-095-lsesysrdy-set");
    r.w(hc(4), LSEON);
    let t_w = plus(lse_edge(10), 1);
    r.w(t_w, LSEON | LSESYSEN);
    r.sysreset(plus(t_w, HC_PS), HC_PS);
    let mask = LSEON | LSERDY | LSESYSEN | LSESYSRDY;
    let on = LSEON | LSERDY | LSESYSEN;
    r.is(
        before(lse_edge(12)),
        mask,
        on,
        "LSESYSRDY still 0 before the second lse cycle",
    );
    r.is(
        lse_edge(12),
        mask,
        on | LSESYSRDY,
        "LSESYSRDY 1 at the second lse cycle after t_w, the reset between",
    );
    r.is(
        plus(lse_edge(12), 4000 * HC_PS),
        mask,
        on | LSESYSRDY,
        "LSESYSRDY stays 1",
    );
}

#[test]
fn rcc_096_lsesysrdy_falls_through_a_system_reset() {
    let mut r = Rig::new("RCC-096-lsesysrdy-clear");
    r.w(hc(4), LSEON);
    r.w(plus(lse_edge(10), 1), LSEON | LSESYSEN);
    let mask = LSEON | LSERDY | LSESYSEN | LSESYSRDY;
    r.is(lse_edge(12), mask, mask, "precondition: LSESYSRDY 1");
    let t_x = hc(1500);
    r.w(t_x, LSEON);
    // Asserted 50 ns after the write and released 100 ns later, inside the latency: each check reads at its instant.
    r.sysreset(plus(t_x, 50_000), 100_000);
    r.is(
        before(hc(1501)),
        mask,
        mask & !LSESYSEN,
        "LSESYSRDY still 1 before t_x + 1 hc",
    );
    r.is(
        hc(1501),
        mask,
        LSEON | LSERDY,
        "LSESYSRDY 0 at t_x + 1 hc, the reset between",
    );
    r.is(
        hc(6000),
        mask,
        LSEON | LSERDY,
        "LSESYSRDY stays 0 while LSESYSEN = 0",
    );
}
