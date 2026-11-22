//! PWR-005-state-retention, PWR-015-regsel-set-regs, PWR-016-regsel-clear-regs, PWR-019-vos-increase-rdy..PWR-024-boosten-clear-rdy: regulator, voltage-scaling and booster handshakes, their instants, and their
//! independence of the bus clock (crates/sim-periph-stm32/spec/pwr/tests.md). The RM gives no instant for these
//! changes and DS13086 gives typ/max bands only, so every change takes effect at `t_w` + 1 hc (timing convention 1b;
//! CONFLICT-PWR-01): the old value up to `t_w` + 1 hc - 1 ps, the new value from `t_w` + 1 hc. Writes are on the `hc`
//! grid.

use crate::fixture::*;

/// Brings VOS to range 1 from reset; the change is complete one `hc` after the write.
fn settle_range1(fx: &mut Fx) {
    fx.modify(VOSR, VOS, vos(0b11));
    fx.adv(1);
}

#[test]
fn pwr_015_regs_ldo_to_smps() {
    let mut fx = Fx::new("PWR-015-regsel-set-regs");
    fx.adv(2);
    let t_w = fx.now_ps();
    fx.modify(CR3, 0, REGSEL);
    fx.is_m(SVMSR, REGS, "REGS = LDO in the write instant", 0);
    fx.at_ps(t_w + HC_PS - 1);
    fx.is_m(SVMSR, REGS, "REGS = LDO 1 ps before t_w + 1 hc", 0);
    fx.at_ps(t_w + HC_PS);
    fx.is_m(SVMSR, REGS, "REGS = SMPS at t_w + 1 hc", REGS);
    fx.adv(400);
    fx.is_m(SVMSR, REGS, "REGS stays SMPS", REGS);
    // Same value again: no change.
    fx.modify(CR3, 0, REGSEL);
    fx.adv(1);
    fx.is_m(SVMSR, REGS, "rewriting REGSEL = 1 keeps REGS", REGS);
    fx.is(CR3, "CR3 holds REGSEL", REGSEL);
}

#[test]
fn pwr_016_regs_smps_to_ldo() {
    let mut fx = Fx::new("PWR-016-regsel-clear-regs");
    fx.modify(CR3, 0, REGSEL);
    fx.adv(2);
    fx.is_m(SVMSR, REGS, "precondition: SMPS", REGS);
    let t_w = fx.now_ps();
    fx.modify(CR3, REGSEL, 0);
    fx.is_m(SVMSR, REGS, "REGS = SMPS in the write instant", REGS);
    fx.at_ps(t_w + HC_PS - 1);
    fx.is_m(SVMSR, REGS, "REGS = SMPS 1 ps before t_w + 1 hc", REGS);
    fx.at_ps(t_w + HC_PS);
    fx.is_m(SVMSR, REGS, "REGS = LDO at t_w + 1 hc", 0);
    fx.adv(400);
    fx.is_m(SVMSR, REGS, "REGS stays LDO", 0);
}

#[test]
fn pwr_019_vosrdy_after_increase() {
    let mut fx = Fx::new("PWR-019-vos-increase-rdy");
    // Range 4 -> 1 (Zephyr, HAL SCALE1), LDO.
    fx.adv(2);
    let t_w = fx.now_ps();
    fx.modify(VOSR, VOS, vos(0b11));
    fx.is_m(
        VOSR,
        VOSRDY,
        "4 -> 1: VOSRDY = 1 in the write instant",
        VOSRDY,
    );
    fx.at_ps(t_w + HC_PS - 1);
    fx.is_m(VOSR, VOSRDY, "4 -> 1: VOSRDY = 1 before t_w + 1 hc", VOSRDY);
    fx.at_ps(t_w + HC_PS);
    fx.is_m(VOSR, VOSRDY, "4 -> 1: VOSRDY = 1 at t_w + 1 hc", VOSRDY);
    fx.is_m(
        SVMSR,
        ACTVOS,
        "4 -> 1: range 1 applied at t_w + 1 hc",
        vos(0b11),
    );
    fx.adv(400);
    fx.is_m(VOSR, VOSRDY | VOS, "4 -> 1: settled", VOSRDY | vos(0b11));

    // Range 4 -> 3 on a fresh model, on the SMPS (the regulator in use does not matter).
    let mut fx = Fx::new("PWR-019-vos-increase-rdy");
    fx.modify(CR3, 0, REGSEL);
    fx.adv(2);
    let t_w = fx.now_ps();
    fx.modify(VOSR, VOS, vos(0b01));
    fx.is_m(
        VOSR,
        VOSRDY,
        "4 -> 3: VOSRDY = 1 in the write instant",
        VOSRDY,
    );
    fx.at_ps(t_w + HC_PS);
    fx.is_m(VOSR, VOSRDY, "4 -> 3: VOSRDY = 1 at t_w + 1 hc", VOSRDY);
    fx.is_m(
        SVMSR,
        ACTVOS,
        "4 -> 3: range 3 applied at t_w + 1 hc",
        vos(0b01),
    );
}

#[test]
fn pwr_020_vosrdy_same_or_lower() {
    let mut fx = Fx::new("PWR-020-vos-decrease-rdy");
    // Same range (4) written: no transition.
    fx.modify(VOSR, VOS, vos(0b00));
    for n in [1, 4, 400] {
        fx.adv(n);
        fx.is_m(VOSR, VOSRDY, "same range 4: VOSRDY stays 1", VOSRDY);
    }
    // Lower range after a settled range 1: 1 -> 3, then 3 -> 4.
    settle_range1(&mut fx);
    fx.is_m(VOSR, VOSRDY, "precondition: range 1 settled", VOSRDY);
    fx.modify(VOSR, VOS, vos(0b01));
    fx.is_m(
        VOSR,
        VOSRDY,
        "1 -> 3: VOSRDY = 1 in the write instant",
        VOSRDY,
    );
    for n in [1, 4, 400] {
        fx.adv(n);
        fx.is_m(VOSR, VOSRDY, "1 -> 3: VOSRDY stays 1", VOSRDY);
    }
    fx.modify(VOSR, VOS, vos(0b00));
    fx.adv(1);
    fx.is_m(VOSR, VOSRDY, "3 -> 4: VOSRDY stays 1", VOSRDY);
    fx.modify(VOSR, VOS, vos(0b00));
    fx.adv(1);
    fx.is_m(VOSR, VOSRDY, "4 -> 4 again: VOSRDY stays 1", VOSRDY);
    fx.is_m(SVMSR, ACTVOS, "anchor: range 4 applied", vos(0b00));
}

#[test]
fn pwr_021_actvos_follows_vos() {
    let mut fx = Fx::new("PWR-021-actvos-follows-vos");
    fx.adv(2);
    let t_w = fx.now_ps();
    fx.modify(VOSR, VOS, vos(0b11));
    fx.is_m(
        SVMSR,
        ACTVOS,
        "ACTVOS = range 4 in the write instant",
        vos(0b00),
    );
    fx.at_ps(t_w + HC_PS - 1);
    fx.is_m(
        SVMSR,
        ACTVOS,
        "ACTVOS = range 4 before t_w + 1 hc",
        vos(0b00),
    );
    fx.at_ps(t_w + HC_PS);
    fx.is_m(SVMSR, ACTVOS, "ACTVOS = range 1 at t_w + 1 hc", vos(0b11));
    fx.adv(400);
    fx.is_m(SVMSR, ACTVOS, "ACTVOS stays range 1", vos(0b11));
    let t_x = fx.now_ps();
    fx.modify(VOSR, VOS, vos(0b10));
    fx.at_ps(t_x + HC_PS - 1);
    fx.is_m(
        SVMSR,
        ACTVOS,
        "decrease: range 1 before t_x + 1 hc",
        vos(0b11),
    );
    fx.at_ps(t_x + HC_PS);
    fx.is_m(SVMSR, ACTVOS, "decrease: range 2 at t_x + 1 hc", vos(0b10));
}

#[test]
fn pwr_022_actvosrdy_with_vosrdy() {
    let mut fx = Fx::new("PWR-022-actvosrdy-always-one");
    fx.adv(2);
    // Increase 4 -> 1: ACTVOSRDY = 1 at every instant (the change completes at t_w + 1 hc).
    let t_w = fx.now_ps();
    fx.modify(VOSR, VOS, vos(0b11));
    fx.is_m(
        SVMSR,
        ACTVOSRDY,
        "increase: 1 in the write instant",
        ACTVOSRDY,
    );
    fx.at_ps(t_w + HC_PS - 1);
    fx.is_m(SVMSR, ACTVOSRDY, "increase: 1 before t_w + 1 hc", ACTVOSRDY);
    fx.at_ps(t_w + HC_PS);
    fx.is_m(
        SVMSR,
        ACTVOSRDY | ACTVOS,
        "increase: 1 with range 1 applied",
        ACTVOSRDY | vos(0b11),
    );
    fx.adv(4);
    // Decrease 1 -> 4: the same.
    let t_x = fx.now_ps();
    fx.modify(VOSR, VOS, vos(0b00));
    fx.is_m(
        SVMSR,
        ACTVOSRDY,
        "decrease: 1 in the write instant",
        ACTVOSRDY,
    );
    fx.at_ps(t_x + HC_PS);
    fx.is_m(
        SVMSR,
        ACTVOSRDY | ACTVOS,
        "decrease: 1 with range 4 applied",
        ACTVOSRDY | vos(0b00),
    );
}

#[test]
fn pwr_023_boostrdy_follows_boosten_set() {
    let mut fx = Fx::new("PWR-023-boosten-set-rdy");
    settle_range1(&mut fx);
    // VOS writes alone never set BOOSTRDY.
    fx.adv(400);
    fx.is_m(VOSR, BOOSTRDY, "BOOSTEN = 0: BOOSTRDY stays 0", 0);
    let t_w = fx.now_ps();
    fx.modify(VOSR, 0, BOOSTEN);
    fx.is_m(VOSR, BOOSTRDY, "BOOSTRDY = 0 in the write instant", 0);
    fx.at_ps(t_w + HC_PS - 1);
    fx.is_m(VOSR, BOOSTRDY, "BOOSTRDY = 0 before t_w + 1 hc", 0);
    fx.at_ps(t_w + HC_PS);
    fx.is_m(VOSR, BOOSTRDY, "BOOSTRDY = 1 at t_w + 1 hc", BOOSTRDY);
    fx.is_m(VOSR, BOOSTEN, "BOOSTEN stored", BOOSTEN);
    fx.adv(400);
    fx.is_m(VOSR, BOOSTRDY, "BOOSTRDY stays 1", BOOSTRDY);
}

#[test]
fn pwr_024_boostrdy_clears() {
    let mut fx = Fx::new("PWR-024-boosten-clear-rdy");
    settle_range1(&mut fx);
    fx.modify(VOSR, 0, BOOSTEN);
    fx.adv(4);
    fx.is_m(VOSR, BOOSTRDY, "precondition: booster ready", BOOSTRDY);
    let t_x = fx.now_ps();
    fx.modify(VOSR, BOOSTEN, 0);
    fx.is_m(
        VOSR,
        BOOSTRDY,
        "BOOSTRDY = 1 in the write instant",
        BOOSTRDY,
    );
    fx.at_ps(t_x + HC_PS - 1);
    fx.is_m(VOSR, BOOSTRDY, "BOOSTRDY = 1 before t_x + 1 hc", BOOSTRDY);
    fx.at_ps(t_x + HC_PS);
    fx.is_m(VOSR, BOOSTRDY, "BOOSTRDY = 0 at t_x + 1 hc", 0);
    fx.adv(400);
    fx.is_m(VOSR, BOOSTRDY, "stays 0", 0);
}

#[test]
fn pwr_005_state_kept_while_bus_clock_off() {
    let mut fx = Fx::new("PWR-005-state-retention");
    fx.w(DBPR, DBP);
    fx.adv(2);
    let t_w = fx.now_ps();
    // HAL_RCC_OscConfig: BOOSTEN (with range 1 and the SMPS here), then the PWR clock off before t_w + 1 hc.
    fx.modify(VOSR, VOS, vos(0b11) | BOOSTEN);
    fx.modify(CR3, 0, REGSEL);
    fx.at_ps(t_w + HC_PS / 2);
    fx.bus_clock(false);
    fx.at_ps(t_w + 10 * US_PS);
    assert!(
        fx.dbp_high(),
        "PWR-005-state-retention: dbp stays high while the bus clock is off"
    );
    // HAL_RCC_ClockConfig: the PWR clock on again, then the BOOSTRDY poll.
    fx.bus_clock(true);
    fx.adv(1);
    fx.is(
        VOSR,
        "the VOS and booster changes completed while the clock was off",
        BOOSTEN | vos(0b11) | VOSRDY | BOOSTRDY,
    );
    fx.is(
        SVMSR,
        "ACTVOS, ACTVOSRDY and REGS completed while the clock was off",
        vos(0b11) | ACTVOSRDY | REGS,
    );
    fx.is(CR3, "CR3 kept", REGSEL);
    fx.is(DBPR, "DBPR kept", DBP);
    fx.dbp_is("dbp: one rise only", &[(0, true)]);
}
