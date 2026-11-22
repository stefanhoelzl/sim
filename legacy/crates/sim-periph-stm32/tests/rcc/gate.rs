//! RCC-119-gated-access-answer: the RCC's gate in front of a peripheral whose bus clock is off
//! (crates/sim-periph-stm32/spec/rcc/tests.md "Peripheral clock gating", `the_rcc_gate_answers_by_its_requirement`).

use crate::fixture::{hc, plus_hc};
use crate::regs::APB2ENR;
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{Clock, Instant, OutputHandle};
use sim_periph_stm32::rcc::Rcc;

/// The register list of the test model: one read-write register at offset 0 that resets to [`V`].
macro_rules! target_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DR @ 0x0 reset 0x1234_5678 { V @ 0:32 rw; }
        } }
    };
}

/// A test model with one plain register and no bus-clock input: only the RCC's gate stands between it and the bus.
#[sim_regs_macro::model(regs = target_regs)]
pub mod target {
    /// The description.
    pub struct Target {}

    struct Model {}
}

/// The reset value of the test model's register.
const V: u32 = 0x1234_5678;

/// A value other than [`V`].
const W: u32 = 0x0BAD_F00D;

/// The base of the test model, behind the gate; the RCC sits at 0.
const M: u32 = 0x4001_3800;

/// The RCC at 0 and the test model at [`M`] behind `rcc.usart1_bus()`, and the RCC's `usart1_pclk`.
struct Gated {
    h: Harness,
    usart1_pclk: OutputHandle<Rcc, Clock>,
}

impl Gated {
    fn new() -> Self {
        let rcc = Rcc::default();
        let (gate, usart1_pclk) = (rcc.usart1_bus(), rcc.usart1_pclk());
        let built = Harness::default()
            .at(0, rcc)
            .at(M, target::Target::default())
            .with(M..M + 4, gate)
            .build();
        let Ok(h) = built else {
            panic!("RCC-119-gated-access-answer: the harness builds")
        };
        Self { h, usart1_pclk }
    }

    /// A word read at `addr` at `t`, which completes at `t` without a bus error.
    #[track_caller]
    fn r(&mut self, t: Instant, addr: u32) -> u32 {
        self.h.advance_to(t);
        let value = (self.h.access(Request::read(addr)).into_result())
            .unwrap_or_else(|e| panic!("RCC-119-gated-access-answer: read {addr:#x}: {e:?}"));
        assert_eq!(
            self.h.now(),
            t,
            "RCC-119-gated-access-answer: read {addr:#x} waited"
        );
        value
    }

    /// A word write of `value` at `addr` at `t`, which completes at `t` without a bus error.
    #[track_caller]
    fn w(&mut self, t: Instant, addr: u32, value: u32) {
        self.h.advance_to(t);
        (self.h.access(Request::write(addr, value)).into_result())
            .unwrap_or_else(|e| panic!("RCC-119-gated-access-answer: write {addr:#x}: {e:?}"));
        assert_eq!(
            self.h.now(),
            t,
            "RCC-119-gated-access-answer: write {addr:#x} waited"
        );
    }

    /// Asserts that a read of the test model at `t` gives `want`.
    #[track_caller]
    fn is(&mut self, t: Instant, want: u32, why: &str) {
        let got = self.r(t, M);
        assert_eq!(
            got,
            want,
            "RCC-119-gated-access-answer: r(M) at {} ps, {why}",
            t.as_ps()
        );
    }
}

#[test]
fn the_rcc_gate_answers_by_its_requirement() {
    let mut g = Gated::new();
    // From reset, USART1EN = 0: the gate answers without waiting for the line.
    g.is(hc(0), 0, "from reset");
    g.w(hc(0), M, W);
    let off = g.h.output(&g.usart1_pclk);
    assert_eq!(
        off, None,
        "RCC-119-gated-access-answer: usart1_pclk stays off"
    );
    // The line turns on 2 hc after the enable write (RCC-051-clock-enable-latency); the gated write never reached M.
    let t_w = hc(2);
    g.w(t_w, APB2ENR, 0x4000);
    g.is(plus_hc(t_w, 1), 0, "1 hc after the enable write");
    g.is(
        plus_hc(t_w, 2),
        V,
        "2 hc after the enable write: the gated write did not reach M",
    );
    g.w(plus_hc(t_w, 2), M, W);
    g.is(plus_hc(t_w, 2), W, "the line runs: the write reached M");
    // The line turns off 1 hc after the clearing write (RCC-052-clock-disable-latency); the next gated write is lost.
    let t_x = hc(8);
    g.w(t_x, APB2ENR, 0);
    g.is(plus_hc(t_x, 1), 0, "1 hc after the clearing write");
    g.w(plus_hc(t_x, 1), M, V);
    let t_on = plus_hc(t_x, 2);
    g.w(t_on, APB2ENR, 0x4000);
    g.is(
        plus_hc(t_on, 2),
        W,
        "on again: the second gated write did not reach M either",
    );
    assert_eq!(
        g.h.warnings(),
        [],
        "RCC-119-gated-access-answer: no warning"
    );
}
