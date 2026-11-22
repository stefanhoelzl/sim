//! The Zephyr and HAL PWR sequences of the boot path, polled once per `hc` (the fastest a loop can poll), each
//! named after the requirement whose poll it depends on (crates/sim-periph-stm32/spec/pwr/spec.md "HAL / Zephyr flag
//! sequences").

use crate::fixture::*;

/// HAL poll budget at 4 MHz: `PWR_FLAG_SETTING_DELAY * (SystemCoreClock / 1000) / 1000 + 1` loop iterations
/// (`stm32u5xx_hal_pwr_ex.c` lines 238, 379).
const HAL_POLLS: u32 = 50 * (4_000_000 / 1000) / 1000 + 1;
/// Zephyr polls without a timeout; the bound here only stops a hanging loop (VOSRDY is already 1 at the first read).
const ZEPHYR_VOS_POLLS: u32 = 4;

#[test]
fn pwr_019_zephyr_boot_flow() {
    let id = "PWR-019-vos-increase-rdy";
    let mut fx = Fx::new(id);
    // soc_early_init_hook: LL_PWR_DisableUCPDDeadBattery, LL_PWR_SetRegulatorSupply(LDO).
    fx.modify(UCPDR, 0, 0x1);
    fx.modify(CR3, REGSEL, 0);
    // stm32_clock_control_init -> set_regu_voltage(160 MHz): range 1, wait VOSRDY.
    fx.modify(VOSR, VOS, vos(0b11));
    assert_eq!(
        fx.poll(VOSR, VOSRDY, VOSRDY, ZEPHYR_VOS_POLLS),
        Some(0),
        "{id}: VOSRDY poll passes at its first read"
    );
    fx.adv(1);
    fx.is_m(
        SVMSR,
        ACTVOS,
        "PWR-021-actvos-follows-vos: range 1 applied",
        vos(0b11),
    );
    // stm32_backup_domain_enable_access: SET DBP, wait DBP (PWR-025-dbp-storage).
    fx.modify(DBPR, 0, DBP);
    assert_eq!(
        fx.poll(DBPR, DBP, DBP, 1),
        Some(0),
        "PWR-025-dbp-storage: DBP poll passes at its first read"
    );
    assert!(fx.dbp_high(), "PWR-026-dbp-output: dbp high for the RCC");
    // stm32_gpioport_init: LL_PWR_EnableVddIO2 (PWR-028-svmcr-storage).
    fx.modify(SVMCR, 0, 1 << 29);
    // set_epod_booster: clear BOOSTEN, wait BOOSTRDY = 0 (PWR-024-boosten-clear-rdy), set BOOSTEN, wait BOOSTRDY = 1 (PWR-023-boosten-set-rdy).
    fx.modify(VOSR, BOOSTEN, 0);
    assert_eq!(
        fx.poll(VOSR, BOOSTRDY, 0, 2),
        Some(0),
        "PWR-024-boosten-clear-rdy: BOOSTRDY already 0"
    );
    fx.modify(VOSR, 0, BOOSTEN);
    assert_eq!(
        fx.poll(VOSR, BOOSTRDY, BOOSTRDY, 3),
        Some(1),
        "PWR-023-boosten-set-rdy: BOOSTRDY at the poll one hc after BOOSTEN"
    );
    fx.is(VOSR, "final VOSR", BOOSTEN | vos(0b11) | VOSRDY | BOOSTRDY);
    fx.is(UCPDR, "final UCPDR", 0x1);
    fx.is(SVMCR, "final SVMCR", 1 << 29);
    fx.warnings_are("the boot path raises no warning", &[]);
}

#[test]
fn pwr_022_hal_voltage_scaling_flow() {
    let id = "PWR-022-actvosrdy-always-one";
    let mut fx = Fx::new(id);
    // HAL_PWREx_ControlVoltageScaling(PWR_REGULATOR_VOLTAGE_SCALE1).
    let vos_old = fx.r(SVMSR) & ACTVOS;
    assert_eq!(
        vos_old,
        vos(0b00),
        "PWR-011-svmsr-power-on: ACTVOS reads range 4 before the change"
    );
    fx.modify(VOSR, VOS | BOOSTEN, vos(0b11) | BOOSTEN);
    fx.adv(1);
    assert_eq!(
        fx.poll(VOSR, VOSRDY, VOSRDY, HAL_POLLS),
        Some(0),
        "PWR-019-vos-increase-rdy: VOSRDY at the first poll"
    );
    fx.adv(1);
    assert_eq!(
        fx.poll(SVMSR, ACTVOSRDY, ACTVOSRDY, HAL_POLLS),
        Some(0),
        "{id}: ACTVOSRDY at the first poll"
    );
    fx.is_m(
        SVMSR,
        ACTVOS,
        "PWR-021-actvos-follows-vos: ACTVOS = range 1",
        vos(0b11),
    );
    // HAL_RCC_ClockConfig with PLL: BOOSTEN set -> wait BOOSTRDY (PWR-023-boosten-set-rdy).
    assert_eq!(
        fx.poll(VOSR, BOOSTRDY, BOOSTRDY, HAL_POLLS),
        Some(0),
        "PWR-023-boosten-set-rdy: BOOSTRDY set at the first poll"
    );
}

#[test]
fn pwr_015_hal_config_supply_flow() {
    let id = "PWR-015-regsel-set-regs";
    let mut fx = Fx::new(id);
    // HAL_PWREx_ConfigSupply(PWR_SMPS_SUPPLY): SET REGSEL, wait REGS = 1.
    fx.modify(CR3, 0, REGSEL);
    assert_eq!(
        fx.poll(SVMSR, REGS, REGS, HAL_POLLS),
        Some(1),
        "{id}: REGS = SMPS at the poll one hc after the write"
    );
    // HAL_PWREx_ConfigSupply(PWR_LDO_SUPPLY): CLEAR REGSEL, wait REGS = 0 (PWR-016-regsel-clear-regs).
    fx.modify(CR3, REGSEL, 0);
    assert_eq!(
        fx.poll(SVMSR, REGS, 0, HAL_POLLS),
        Some(1),
        "PWR-016-regsel-clear-regs: REGS = LDO at the poll one hc after the write"
    );
}
