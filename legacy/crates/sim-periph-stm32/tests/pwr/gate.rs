//! PWR-003-bus-clock-gate: the PWR behind the RCC's gate of `AHB3ENR.PWREN`, as the board places it
//! (crates/sim-periph-stm32/spec/pwr/tests.md). The RCC and the PWR at their SVD windows in one `Harness`, the PWR's
//! `bus_clock` on the RCC's `pwr_hclk`, the reset clocks (`hc` = 250 ns), privileged word accesses at `hc` edges.

use crate::fixture::{CR3, DBP, DBPR, FSTEN, HC_PS, UCPDR, VOSR, dbp_changes};
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{Instant, Level, OutputHandle};
use sim_periph_stm32::pwr::Pwr;
use sim_periph_stm32::rcc::Rcc;
use sim_periph_stm32::u585;

/// The requirement every failure message names.
const ID: &str = "PWR-003-bus-clock-gate";

/// `RCC_AHB3ENR` [RM0456 r7 §11.8.32 p.561], at its offset in the RCC window.
const AHB3ENR: u32 = u585::RCC.base.get() + 0x094;

/// `AHB3ENR.PWREN` [RM0456 r7 §11.8.32 p.562] and the reset value of `AHB3ENR` with it set (SRAM4EN, bit 31, resets
/// to 1: RCC-023-other-enr-reset).
const PWREN_ON: u32 = 0x8000_0004;
/// `AHB3ENR` with `PWREN` clear: its reset value.
const PWREN_OFF: u32 = 0x8000_0000;

/// The PWR register at `offset` of its nonsecure window.
const fn pwr(offset: u32) -> u32 {
    u585::PWR.base.get() + offset
}

/// Instant `n` cycles of `hc` after power-on.
const fn hc(n: u64) -> Instant {
    Instant::from_ps(n * HC_PS)
}

/// The RCC and the PWR, the PWR behind `rcc.pwr_bus()`, and the PWR's `dbp` output.
struct Gated {
    h: Harness,
    dbp: OutputHandle<Pwr, Level>,
}

impl Gated {
    fn new() -> Self {
        let (rcc, pwr) = (Rcc::default(), Pwr::default());
        let (gate, dbp) = (rcc.pwr_bus(), pwr.dbp());
        rcc.pwr_hclk().to(pwr.bus_clock());
        let base = u585::PWR.base.get();
        let built = Harness::default()
            .at(u585::RCC.base.get(), rcc)
            .at(base, pwr)
            .with(base..base + u585::PWR.size, gate)
            .build();
        let Ok(h) = built else {
            panic!("{ID}: the harness builds")
        };
        Self { h, dbp }
    }

    /// A word write of `value` at `addr` at `t`, which completes without a bus error.
    #[track_caller]
    fn w(&mut self, t: Instant, addr: u32, value: u32) {
        self.h.advance_to(t);
        (self.h.access(Request::write(addr, value)).into_result())
            .unwrap_or_else(|e| panic!("{ID}: write {addr:#x} at {} ps: {e:?}", t.as_ps()));
    }

    /// Asserts that a word read at `addr` at `t` completes without a bus error and gives `want`.
    #[track_caller]
    fn is(&mut self, t: Instant, addr: u32, want: u32, why: &str) {
        self.h.advance_to(t);
        let got = (self.h.access(Request::read(addr)).into_result())
            .unwrap_or_else(|e| panic!("{ID}: read {addr:#x} at {} ps: {e:?}", t.as_ps()));
        assert_eq!(
            got,
            want,
            "{ID}: {why}: read {addr:#x} at {} ps: expected {want:#010x}, got {got:#010x}",
            t.as_ps()
        );
    }

    /// Asserts that `dbp` has not changed since power-on, as [`dbp_changes`] reads its history.
    #[track_caller]
    fn dbp_never_changed(&self, why: &str) {
        let changes = dbp_changes(&self.h, &self.dbp);
        assert_eq!(
            changes,
            [],
            "{ID}: {why}: dbp changes (ps, level): expected none, got {changes:?}"
        );
    }
}

#[test]
fn pwr_003_bus_clock_gate() {
    let mut g = Gated::new();
    // From reset PWREN = 0: the gate answers, reads 0 and ignores writes (RCC-119-gated-access-answer).
    g.is(hc(1), pwr(VOSR), 0, "from reset: VOSR reads 0, not 0x8000");
    g.w(hc(1), pwr(UCPDR), 0x1);
    // The line turns on 2 hc after the enable write (RCC-112-extra-enable-latency), off 1 hc after the clearing write
    // (RCC-113-extra-disable-latency).
    g.w(hc(4), AHB3ENR, PWREN_ON);
    g.is(
        hc(5),
        pwr(VOSR),
        0,
        "1 hc after the enable write: still off",
    );
    g.is(
        hc(6),
        pwr(VOSR),
        0x0000_8000,
        "2 hc after the enable write: on",
    );
    g.is(
        hc(6),
        pwr(UCPDR),
        0,
        "the write from reset never reached UCPDR",
    );
    g.w(hc(6), pwr(UCPDR), 0x1);
    g.w(hc(6), pwr(CR3), FSTEN);
    g.is(
        hc(7),
        pwr(UCPDR),
        0x1,
        "precondition: UCPDR stored, the clock on",
    );
    g.w(hc(8), AHB3ENR, PWREN_OFF);
    g.is(hc(9), pwr(UCPDR), 0, "clock off: UCPDR reads 0");
    g.is(hc(9), pwr(CR3), 0, "clock off: CR3 reads 0");
    g.is(hc(9), pwr(VOSR), 0, "clock off: VOSR reads 0");
    g.w(hc(9), pwr(UCPDR), 0x2);
    g.w(hc(9), pwr(DBPR), DBP);
    g.h.advance_to(hc(10));
    g.dbp_never_changed("clock off: the ignored DBPR write leaves dbp low");
    g.w(hc(10), AHB3ENR, PWREN_ON);
    g.is(
        hc(12),
        pwr(UCPDR),
        0x1,
        "on again: the ignored write left UCPDR at 0x1",
    );
    g.is(hc(12), pwr(CR3), FSTEN, "on again: CR3 kept");
    g.is(hc(12), pwr(VOSR), 0x0000_8000, "on again: VOSR answers");
    g.is(
        hc(12),
        pwr(DBPR),
        0,
        "on again: the ignored write left DBPR at 0",
    );
    g.w(hc(12), pwr(UCPDR), 0x2);
    g.is(hc(13), pwr(UCPDR), 0x2, "on again: a write takes effect");
    g.dbp_never_changed("dbp never changed");
    assert_eq!(g.h.warnings(), [], "{ID}: no trace warning");
}
