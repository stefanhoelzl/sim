//! TIM-041-arr-immediate, gap decisions G-TIM-11 and G-TIM-12 (specs on branch `spec` d2a6272, crates/sim-periph-stm32/spec/tim/conflicts.md "Gap
//! decisions"): with ARPE = 0 the transparent ARR transfer at `t_w + 1 k` is suppressed while UDIS = 1 (UDIS is
//! sampled at the transfer instant, not at `t_w`), and `ARR_act` keeps its value until the next UEV, also after UDIS
//! returns to 0 or ARPE goes 1 -> 0 with ARR != `ARR_act` [RM0456 r7 §55.4.3 p.2242; §55.5.1 p.2315 (UDIS: shadow
//! registers keep their value)]. A test binary of its own because the files of tests/tim/ are frozen; it reuses their
//! fixture. All runs: `ARR_act` = 39 loaded by the UG at @1 (UDIS = 0), counter enabled at @10 (E0 = @11, CNT = j at
//! @(11 + j)), a pending ARR = 19 written at @20.

#[path = "tim/fixture.rs"]
#[expect(
    dead_code,
    reason = "shared fixture of the tim test binary; this binary uses a part of it"
)]
mod fixture;
#[path = "tim/regs.rs"]
#[expect(
    dead_code,
    reason = "shared register constants of the tim test binary; this binary uses a part of them"
)]
mod regs;

use fixture::Fx;
use regs::*;

/// `run(39, 0, c, UIE)` with the final CR1 write `cr1` at @10 instead of `c | 1`.
fn started(id: &'static str, c: u32, cr1: u32) -> Fx {
    let mut fx = Fx::new(id);
    fx.prep(39, 0, c);
    fx.w_at(2, SR, 0);
    fx.w_at(3, DIER, UIE);
    fx.w_at(10, CR1, cr1);
    fx
}

/// Counter still counts to `ARR_act` = 39: CNT = 20 at @31 (an `ARR_act` of 19 would have wrapped at @31).
fn old_period_until_51(fx: &mut Fx) {
    fx.is_at(31, CNT, 20);
    fx.is_at(50, CNT, 39);
}

#[test]
fn tim_041_udis_suppresses_arr_transfer() {
    // G-TIM-11: UDIS = 1 throughout: the written ARR reads back, `ARR_act` stays 39, no UEV at the wrap.
    let mut fx = started(
        "TIM-041-arr-immediate (G-TIM-11, UDIS stays 1)",
        0,
        CEN | UDIS,
    );
    fx.w_at(20, ARR, 19);
    fx.is(ARR, 19);
    fx.is_at(30, CNT, 19);
    old_period_until_51(&mut fx);
    fx.is_at(51, CNT, 0);
    fx.is_at(51, SR, 0);
    fx.is_at(500, SR, 0);
    fx.irq_is(&[]);
    // Positive part: the same run with UDIS = 0 takes the new `ARR_act` at @21 (tim_041_arpe0_immediate).
    let mut fx = started("TIM-041-arr-immediate (G-TIM-11, UDIS = 0 anchor)", 0, CEN);
    fx.w_at(20, ARR, 19);
    fx.is_at(31, CNT, 0);
    fx.irq_is(&[(31, true)]);
}

#[test]
fn tim_041_udis_sampled_at_transfer() {
    // UDIS = 1 at the write, cleared in the same instant (after the ARR write): the transfer at @21 sees UDIS = 0.
    let mut fx = started(
        "TIM-041-arr-immediate (G-TIM-11, UDIS cleared in t_w)",
        0,
        CEN | UDIS,
    );
    fx.w_at(20, ARR, 19);
    fx.w(CR1, CEN);
    fx.is_at(30, CNT, 19);
    fx.is_at(31, CNT, 0);
    fx.irq_is(&[(31, true)]);

    // UDIS = 0 at the write, set in the same instant (after the ARR write): the transfer at @21 sees UDIS = 1.
    let mut fx = started("TIM-041-arr-immediate (G-TIM-11, UDIS set in t_w)", 0, CEN);
    fx.w_at(20, ARR, 19);
    fx.w(CR1, CEN | UDIS);
    fx.is_at(30, CNT, 19);
    old_period_until_51(&mut fx);
    fx.is_at(51, CNT, 0);
    fx.is_at(500, SR, 0);
    fx.irq_is(&[]);

    // UDIS cleared by a write at t_w + 2 k, one cycle after the transfer at t_w + 1 k: the transfer saw UDIS = 1. A
    // write at the transfer's own instant comes first by the machine's order (instants.md "The order of actions in
    // one instant"), which a `sim_machine::Harness` cannot place before the instant's due changes.
    let mut fx = started(
        "TIM-041-arr-immediate (G-TIM-11, UDIS cleared in t_w + 2 k)",
        0,
        CEN | UDIS,
    );
    fx.w_at(20, ARR, 19);
    fx.w_at(22, CR1, CEN);
    fx.is_at(30, CNT, 19);
    old_period_until_51(&mut fx);
    fx.is_at(51, CNT, 0);
    fx.irq_is(&[(51, true)]);
}

#[test]
fn tim_041_udis_release_keeps_arr_act() {
    // G-TIM-12: UDIS 1 -> 0 at @30 with ARR = 19 pending: `ARR_act` changes only at the next UEV (@51).
    let mut fx = started(
        "TIM-041-arr-immediate (G-TIM-12, UDIS 1 -> 0)",
        0,
        CEN | UDIS,
    );
    fx.w_at(20, ARR, 19);
    fx.w_at(30, CR1, CEN);
    old_period_until_51(&mut fx);
    fx.irq_is(&[]);
    fx.is_at(51, CNT, 0);
    fx.irq_is(&[(51, true)]);
    fx.ack(60);
    fx.is_at(70, CNT, 19);
    fx.is_at(71, CNT, 0);
    fx.irq_is(&[(51, true), (60, false), (71, true)]);
}

#[test]
fn tim_041_arpe_release_keeps_arr_act() {
    // G-TIM-12: ARPE 1 -> 0 at @30 with ARR = 19 pending (ARPE = 1: written to the shadow at the next UEV only):
    // `ARR_act` changes only at the next UEV (@51).
    let mut fx = started(
        "TIM-041-arr-immediate (G-TIM-12, ARPE 1 -> 0)",
        ARPE,
        ARPE | CEN,
    );
    fx.w_at(20, ARR, 19);
    fx.is(ARR, 19);
    fx.w_at(30, CR1, CEN);
    old_period_until_51(&mut fx);
    fx.irq_is(&[]);
    fx.is_at(51, CNT, 0);
    fx.irq_is(&[(51, true)]);
    fx.ack(60);
    fx.is_at(70, CNT, 19);
    fx.is_at(71, CNT, 0);
    fx.irq_is(&[(51, true), (60, false), (71, true)]);
}
