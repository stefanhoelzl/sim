//! PWR-031-other-svd-registers, PWR-033-svmsr-monitor-warning, PWR-034-boost-vos-warning: model warnings for the HW-CHECK
//! deviations (crates/sim-periph-stm32/spec/pwr/spec.md, unclear-source rule): the first access to a register without
//! behavior, unmodeled supply monitors, and BOOSTEN outside range 1/2.

use crate::fixture::*;
use sim_periph::Warning;
use sim_periph_stm32::pwr::PwrWarning;

/// `SVMCR` monitor enables [RM0456 r7 §10.10.5 pp.451-452] and the warning of their RDY bit (PWR-033-svmsr-monitor-warning).
const MONITORS: [(u32, PwrWarning); 5] = [
    (1 << 24, PwrWarning::VddusbrdyNotModeled),
    (1 << 25, PwrWarning::Vddio2rdyNotModeled),
    (1 << 26, PwrWarning::Vdda1rdyNotModeled),
    (1 << 27, PwrWarning::Vdda2rdyNotModeled),
    (1 << 4, PwrWarning::PvdoNotModeled),
];

const BOOST_MSG: PwrWarning = PwrWarning::BoostOutsideRange12;

#[test]
fn pwr_033_monitor_poll_warns_once_per_monitor() {
    let mut fx = Fx::new("PWR-033-svmsr-monitor-warning");
    // No monitor enabled: SVMSR reads and SVMCR accesses raise nothing.
    fx.is(SVMSR, "SVMSR at reset", 0x0000_8000);
    fx.w(SVMCR, 1 << 29); // IO2SV is isolation, not a monitor
    fx.is(SVMSR, "SVMSR with IO2SV only", 0x0000_8000);
    fx.warnings_are("no monitor enabled: no warning", &[]);
    // One monitor enabled: the SVMCR write and read stay silent, the first SVMSR read warns, a poll loop does not repeat it.
    fx.w(SVMCR, MONITORS[3].0);
    fx.is(SVMCR, "SVMCR read", MONITORS[3].0);
    fx.warnings_are("enable written, SVMSR not yet read", &[]);
    for _ in 0..3 {
        fx.is_m(SVMSR, MONITORS[3].0, "VDDA2RDY reads 0", 0);
        fx.adv(1);
    }
    fx.warnings_are("VDDA2 poll: one warning", &[Warning::from(MONITORS[3].1)]);
    // A second monitor adds its own warning on the next read.
    fx.modify(SVMCR, 0, MONITORS[4].0);
    fx.is_m(SVMSR, MONITORS[4].0, "PVDO reads 0", 0);
    fx.is_m(SVMSR, MONITORS[4].0, "PVDO reads 0 again", 0);
    fx.warnings_are(
        "PVDO adds one warning",
        &[Warning::from(MONITORS[3].1), Warning::from(MONITORS[4].1)],
    );
}

#[test]
fn pwr_033_each_monitor_warns_with_its_message() {
    for (enable, msg) in MONITORS {
        let mut fx = Fx::new("PWR-033-svmsr-monitor-warning");
        fx.w(SVMCR, enable);
        fx.is(SVMSR, "SVMSR read", 0x0000_8000);
        fx.warnings_are("one warning naming the monitor", &[Warning::from(msg)]);
    }
}

#[test]
fn pwr_033_disabled_monitor_and_reset() {
    let mut fx = Fx::new("PWR-033-svmsr-monitor-warning");
    // Enabled and disabled again before any read: no warning.
    fx.w(SVMCR, MONITORS[0].0);
    fx.w(SVMCR, 0);
    fx.is(SVMSR, "SVMSR read", 0x0000_8000);
    fx.warnings_are("enable cleared before the read: no warning", &[]);
    // A reset re-arms the warning.
    fx.w(SVMCR, MONITORS[0].0);
    fx.is(SVMSR, "first read", 0x0000_8000);
    fx.sysreset();
    fx.w(SVMCR, MONITORS[0].0);
    fx.is(SVMSR, "read after reset", 0x0000_8000);
    fx.warnings_are(
        "one warning before and one after the reset",
        &[Warning::from(MONITORS[0].1), Warning::from(MONITORS[0].1)],
    );
}

#[test]
fn pwr_034_boosten_outside_range_1_2_warns() {
    for code in [0b00, 0b01] {
        let mut fx = Fx::new("PWR-034-boost-vos-warning");
        fx.w(VOSR, vos(code) | BOOSTEN);
        fx.warnings_are(
            "BOOSTEN set with range 4 / 3 in the same write",
            &[Warning::from(BOOST_MSG)],
        );
        // BOOSTEN stays 1: a rewrite is silent.
        fx.w(VOSR, vos(code) | BOOSTEN);
        fx.warnings_are(
            "rewrite with BOOSTEN already 1",
            &[Warning::from(BOOST_MSG)],
        );
        // Cleared and set again: a second warning.
        fx.w(VOSR, vos(code));
        fx.w(VOSR, vos(code) | BOOSTEN);
        fx.warnings_are(
            "BOOSTEN set again",
            &[Warning::from(BOOST_MSG), Warning::from(BOOST_MSG)],
        );
    }
}

#[test]
fn pwr_034_boosten_in_range_1_2_is_silent() {
    for code in [0b10, 0b11] {
        let mut fx = Fx::new("PWR-034-boost-vos-warning");
        fx.w(VOSR, vos(code) | BOOSTEN);
        fx.adv(4);
        fx.is_m(
            VOSR,
            BOOSTRDY,
            "booster behaves as in PWR-023-boosten-set-rdy",
            BOOSTRDY,
        );
        fx.warnings_are("BOOSTEN set in range 2 / 1", &[]);
    }
    // Zephyr order: VOS first, then BOOSTEN by RMW.
    let mut fx = Fx::new("PWR-034-boost-vos-warning");
    fx.modify(VOSR, VOS, vos(0b11));
    fx.modify(VOSR, 0, BOOSTEN);
    fx.warnings_are("VOS range 1, then BOOSTEN", &[]);
}

/// `PWR_BDSR` [RM0456 r7 §10.10.17 p.463] and `PWR_WUSR` [§10.10.18 p.464]: every field read-only, reset value 0 (SVD PWR the same).
const BDSR: u32 = 0x40;
const WUSR: u32 = 0x44;

#[test]
fn pwr_031_first_write_to_read_only_register_warns() {
    let mut fx = Fx::new("PWR-031-other-svd-registers");
    // A write is an access: the first access of each register is this write, though it changes no bit.
    fx.w(BDSR, 0xFFFF_FFFF);
    fx.w(WUSR, 0xFFFF_FFFF);
    fx.warnings_are(
        "the first write warns",
        &[
            Warning::Unmodeled { offset: BDSR },
            Warning::Unmodeled { offset: WUSR },
        ],
    );
    fx.is(BDSR, "BDSR read-only, reset value", 0);
    fx.is(WUSR, "WUSR read-only, reset value", 0);
    fx.w(BDSR, 0xFFFF_FFFF);
    fx.warnings_are(
        "later reads and writes do not warn again",
        &[
            Warning::Unmodeled { offset: BDSR },
            Warning::Unmodeled { offset: WUSR },
        ],
    );
}
