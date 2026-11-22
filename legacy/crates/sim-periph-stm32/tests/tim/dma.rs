//! TIM-060-dma-request-raise..TIM-064-ude-gating: the update DMA request, held until acknowledged (ESC-1; crates/sim-periph-stm32/spec/tim/tests.md "Update DMA
//! request"). The acknowledge is a `Strobe` on `upd_dma_ack` (`dack@t`).

use crate::fixture::Fx;
use crate::regs::*;

#[test]
fn tim_060_dma_held() {
    let mut fx = Fx::new("TIM-060-dma-request-raise");
    fx.run(39, 0, 0, UDE);
    fx.at(200);
    fx.dma_is(&[(51, true)]);
    fx.dma_level_is(true);
    // CEN = 0 does not drop the request; only the acknowledge does.
    let mut fx = Fx::new("TIM-060-dma-request-raise (CEN = 0 at @150)");
    fx.run(39, 0, 0, UDE);
    fx.w_at(150, CR1, 0);
    fx.at(200);
    fx.dma_is(&[(51, true)]);
    fx.dma_level_is(true);
    fx.dack(210);
    fx.dma_is(&[(51, true), (210, false)]);
}

#[test]
fn tim_061_ack() {
    let mut fx = Fx::new("TIM-061-dma-ack-lower");
    fx.run(39, 0, 0, UDE);
    fx.dack(52);
    fx.dma_is(&[(51, true), (52, false)]);
    fx.at(91);
    fx.dack(91);
    fx.dma_is(&[(51, true), (52, false), (91, true)]);
    fx.at(92);
    fx.dma_level_is(true);
    fx.dack(95);
    fx.dma_is(&[(51, true), (52, false), (91, true), (95, false)]);
    fx.dack(100);
    fx.dma_is(&[(51, true), (52, false), (91, true), (95, false)]);
    fx.at(131);
    fx.dma_is(&[
        (51, true),
        (52, false),
        (91, true),
        (95, false),
        (131, true),
    ]);
}

/// How a test places the UG write and the acknowledge at @60.
#[derive(Clone, Copy)]
enum AtSixty {
    /// One instant (`Harness::same_instant`), as in a machine: one commit after both.
    OneInstant,
    /// Two harness calls, each an instant of its own at @60 (instants.md "Details and edge cases"): UG first.
    UgThenDack,
    /// Two harness calls, the acknowledge first.
    DackThenUg,
}

/// The UEV at the acknowledge's time comes from a bus write (UG, TIM-046-ug-sets-uif): the new request survives,
/// whichever of the two comes first, so the line is high after @60 until the next acknowledge (decisions.md
/// "Acknowledge and update event at one time"). The history at @60 is each instant's net change: with the
/// acknowledge in an instant of its own before the UG's, that instant commits the drop of the old request, and the
/// UG's instant commits the new one (a zero-length low at @60).
#[test]
fn tim_061_ack_with_ug() {
    for order in [
        AtSixty::OneInstant,
        AtSixty::UgThenDack,
        AtSixty::DackThenUg,
    ] {
        let (id, at_sixty): (_, &[(u64, bool)]) = match order {
            AtSixty::OneInstant => (
                "TIM-061-dma-ack-lower (UG and dack in one instant at @60)",
                &[],
            ),
            AtSixty::UgThenDack => ("TIM-061-dma-ack-lower (UG then dack at @60)", &[]),
            AtSixty::DackThenUg => (
                "TIM-061-dma-ack-lower (dack then UG at @60)",
                &[(60, false), (60, true)],
            ),
        };
        let mut fx = Fx::new(id);
        fx.run(39, 0, 0, UDE);
        fx.at(60);
        match order {
            AtSixty::OneInstant => fx.ug_and_dack_in_one_instant(),
            AtSixty::UgThenDack => {
                fx.w(EGR, 1);
                fx.dack(60);
            }
            AtSixty::DackThenUg => {
                fx.dack(60);
                fx.w(EGR, 1);
            }
        }
        fx.at(61);
        let mut want = vec![(51, true)];
        want.extend_from_slice(at_sixty);
        fx.dma_is(&want);
        fx.dma_level_is(true);
        fx.dack(70);
        want.push((70, false));
        fx.dma_is(&want);
    }
}

#[test]
fn tim_062_one_request() {
    let mut fx = Fx::new("TIM-062-dma-request-merge");
    fx.run(39, 0, 0, UDE);
    fx.dack(200);
    fx.at(210);
    fx.dma_is(&[(51, true), (200, false)]);
    fx.at(211);
    fx.dma_is(&[(51, true), (200, false), (211, true)]);
}

#[test]
fn tim_063_independent_of_uif() {
    for dier in [UDE, UIE | UDE] {
        let mut fx = Fx::new("TIM-063-dma-independent-uif");
        fx.run(39, 0, 0, dier);
        for m in 0..5 {
            fx.dack(51 + 40 * m + 1);
        }
        let want: Vec<(u64, bool)> = (0..5)
            .flat_map(|m| [(51 + 40 * m, true), (52 + 40 * m, false)])
            .collect();
        fx.dma_is(&want);
        fx.is(SR, 1);
        if dier == UIE | UDE {
            fx.irq_is(&[(51, true)]);
        }
    }
}

#[test]
fn tim_064_ude() {
    let mut fx = Fx::new("TIM-064-ude-gating");
    fx.run(39, 0, 0, 0);
    fx.at(51);
    fx.dma_is(&[]);
    fx.w_at(60, DIER, UDE);
    fx.dma_is(&[]);
    fx.at(91);
    fx.dma_is(&[(91, true)]);
    fx.w_at(100, DIER, 0);
    fx.dma_is(&[(91, true), (100, false)]);
    fx.w_at(110, DIER, UDE);
    fx.dma_is(&[(91, true), (100, false)]);
    fx.at(131);
    fx.dma_is(&[(91, true), (100, false), (131, true)]);
}

/// TIM-064-ude-gating: a UEV sees the UDE written before it. The writes are at @90 and @130, one kernel cycle
/// before the overflows at @91 and @131. A write at the overflow's own instant comes first by the machine's order
/// (instants.md "The order of actions in one instant"); a `sim_machine::Harness` runs an instant's due changes before
/// the test's next write, so that order is not testable here, and board and firmware runs cover it.
#[test]
fn tim_064_ude_write_before_overflow() {
    // UDE cleared at @90 ends the held request at @90, and the UEV at @91 requests nothing; UDE set at @130 restores
    // no request, and the UEV at @131 requests.
    let mut fx = Fx::new("TIM-064-ude-gating (UDE written before the overflow)");
    fx.run(39, 0, 0, UDE);
    fx.w_at(90, DIER, 0);
    fx.at(130);
    fx.dma_is(&[(51, true), (90, false)]);
    fx.w_at(130, DIER, UDE);
    fx.dma_is(&[(51, true), (90, false)]);
    fx.at(170);
    fx.dma_is(&[(51, true), (90, false), (131, true)]);
}
