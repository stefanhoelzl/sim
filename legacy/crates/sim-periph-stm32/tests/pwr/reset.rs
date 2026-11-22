//! PWR-012-system-reset, PWR-013-cr3-reset-fsten: the system reset (crates/sim-periph-stm32/spec/pwr/tests.md).

use crate::fixture::*;

/// Every in-scope register away from its reset value, transitions settled.
fn configure(fx: &mut Fx) {
    fx.w(CR3, FSTEN | REGSEL);
    fx.w(VOSR, BOOSTEN | vos(0b11));
    fx.w(SVMCR, 0x7F00_00F0);
    fx.w(DBPR, DBP);
    fx.w(UCPDR, 0x3);
    // Every change completes one hc after its write; 1 ms is long after.
    fx.adv(4000);
}

#[test]
fn pwr_012_system_reset_values() {
    let mut fx = Fx::new("PWR-012-system-reset");
    configure(&mut fx);
    fx.is(
        VOSR,
        "precondition: VOSR configured",
        BOOSTEN | vos(0b11) | VOSRDY | BOOSTRDY,
    );
    fx.sysreset();
    let t_r = fx.now_ps();
    fx.is(VOSR, "VOSR after reset", 0x0000_8000);
    fx.is(SVMCR, "SVMCR after reset", 0);
    fx.is(DBPR, "DBPR after reset", 0);
    fx.is(UCPDR, "UCPDR after reset", 0);
    fx.is(SVMSR, "SVMSR after reset (range 4, LDO)", 0x0000_8000);
    assert!(!fx.dbp_high(), "PWR-012-system-reset: dbp low after reset");
    // The rise was at the DBP write (t = 0); the fall in the reset instant (`reset` asserted one hc before release,
    // taken 1 ps after it asserts).
    let t_assert = t_r - HC_PS + 1;
    fx.dbp_is(
        "dbp: rise at the write, fall at the reset",
        &[(0, true), (t_assert, false)],
    );
}

#[test]
fn pwr_012_reset_drops_pending_transition() {
    let mut fx = Fx::new("PWR-012-system-reset");
    fx.adv(2);
    let t_w = fx.now_ps();
    fx.w(VOSR, BOOSTEN | vos(0b11));
    fx.w(CR3, REGSEL);
    // Reset asserted half an hc after the writes, before their effects at t_w + 1 hc.
    fx.at_ps(t_w + HC_PS / 2);
    fx.is(
        SVMSR,
        "precondition: VOS and REGSEL changes still pending",
        0x0000_8000,
    );
    fx.is_m(VOSR, BOOSTRDY, "precondition: booster change pending", 0);
    fx.sysreset();
    fx.is(VOSR, "VOSR at reset", 0x0000_8000);
    fx.adv(4000); // 1 ms
    fx.is(VOSR, "no late VOS/booster change after reset", 0x0000_8000);
    fx.is(SVMSR, "no late ACTVOS/REGS change after reset", 0x0000_8000);
}

#[test]
fn pwr_013_cr3_on_system_reset() {
    let mut fx = Fx::new("PWR-013-cr3-reset-fsten");
    configure(&mut fx);
    fx.is(CR3, "precondition", FSTEN | REGSEL);
    fx.sysreset();
    fx.is(CR3, "REGSEL cleared, FSTEN kept", FSTEN);
}

/// `PWR_BDCR2` (Default-Stub storage, PWR-031-other-svd-registers) [§10.10.10 p.457].
const BDCR2: u32 = 0x24;
/// `PWR_BDSR` (Default-Stub storage, PWR-031-other-svd-registers) [§10.10.17 p.463].
const BDSR: u32 = 0x40;
/// `BDCR1.BREN` (bit 0) and `BDCR1.MONEN` (bit 4) [§10.10.9 p.456].
const BDCR1_SET: u32 = 1 | (1 << 4);
/// `BDCR2.VBE` (bit 0) and `BDCR2.VBRS` (bit 1) [§10.10.10 p.457].
const BDCR2_SET: u32 = 0b11;
/// `SR.SBF` [§10.10.15 p.462].
const SBF: u32 = 1 << 2;

#[test]
fn pwr_035_system_reset_keeps_backup_registers() {
    let mut fx = Fx::new("PWR-035-system-reset-keeps");
    fx.w(BDCR1, BDCR1_SET);
    fx.w(BDCR2, BDCR2_SET);
    fx.is(BDCR1, "precondition: BDCR1 stored", BDCR1_SET);
    fx.is(BDCR2, "precondition: BDCR2 stored", BDCR2_SET);
    fx.sysreset();
    fx.is(BDCR1, "BDCR1 kept by the system reset", BDCR1_SET);
    fx.is(BDCR2, "BDCR2 kept by the system reset", BDCR2_SET);
    fx.is(
        BDSR,
        "BDSR (set by hardware only) still at its reset value",
        0,
    );
    fx.is_m(
        SR,
        SBF,
        "SBF (set by hardware only) still at its reset value",
        0,
    );
}
