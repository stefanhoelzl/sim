//! PWR-001-register-window, PWR-002-register-offsets, PWR-004-privilege-access, PWR-006-cr3-power-on..PWR-011-svmsr-power-on, PWR-014-cr3-storage, PWR-017-vosr-storage, PWR-018-vos-readback, PWR-025-dbp-storage, PWR-027-ucpdr-storage..PWR-032-past-svd-offsets: window, layout, access, reset values, storage, the rest of
//! the window (crates/sim-periph-stm32/spec/pwr/tests.md).

use crate::fixture::*;
use sim_periph::Warning;
use sim_periph::access::NeutralAttrs;
use sim_periph_stm32::u585;

#[test]
fn pwr_001_window() {
    let id = "PWR-001-register-window";
    assert_eq!(u585::PWR.base.get(), 0x4602_0800, "{id}: base");
    assert_eq!(u585::PWR.size, 0x400, "{id}: size");
    assert_eq!(u585::SEC_PWR.base.get(), 0x5602_0800, "{id}: secure alias");
    assert_eq!(u585::SEC_PWR.size, 0x400, "{id}: alias size");
    // The harness has no bus: the model answers at the window's offsets (VOSR reset value as the anchor).
    let mut fx = Fx::new(id);
    fx.is(
        VOSR,
        "anchor: VOSR at its offset in the window",
        0x0000_8000,
    );
}

#[test]
fn pwr_002_register_offsets() {
    let mut fx = Fx::new("PWR-002-register-offsets");
    fx.w(CR3, FSTEN);
    fx.is(0x08, "CR3 at 0x08", FSTEN);
    fx.is(0x0C, "VOSR at 0x0C", 0x0000_8000);
    fx.w(0x10, 1 << 29);
    fx.is(0x10, "SVMCR at 0x10", 1 << 29);
    fx.w(0x28, DBP);
    fx.is(0x28, "DBPR at 0x28", DBP);
    fx.w(0x2C, 0x2);
    fx.is(0x2C, "UCPDR at 0x2C", 0x2);
    fx.is(0x3C, "SVMSR at 0x3C", 0x0000_8000);
    fx.warnings_are("in-scope registers raise no warning", &[]);
}

#[test]
fn pwr_004_unprivileged_access() {
    let mut fx = Fx::new("PWR-004-privilege-access");
    let u = NeutralAttrs::UNPRIVILEGED;
    fx.w_as(DBPR, DBP, u);
    assert_eq!(
        fx.r_as(DBPR, u),
        DBP,
        "PWR-004-privilege-access: DBPR unprivileged"
    );
    fx.w_as(UCPDR, 0x1, u);
    assert_eq!(
        fx.r_as(UCPDR, u),
        0x1,
        "PWR-004-privilege-access: UCPDR unprivileged"
    );
    fx.w_as(SVMCR, 1 << 29, u);
    assert_eq!(
        fx.r_as(SVMCR, u),
        1 << 29,
        "PWR-004-privilege-access: SVMCR unprivileged"
    );
    fx.w_as(CR3, FSTEN, u);
    assert_eq!(
        fx.r_as(CR3, u),
        FSTEN,
        "PWR-004-privilege-access: CR3 unprivileged"
    );
    fx.w_as(VOSR, vos(0b01), u);
    assert_eq!(
        fx.r_as(VOSR, u) & VOS,
        vos(0b01),
        "PWR-004-privilege-access: VOSR.VOS unprivileged"
    );
    assert_eq!(
        fx.r_as(SVMSR, u) & 0x2,
        0,
        "PWR-004-privilege-access: SVMSR unprivileged read"
    );
}

#[test]
fn pwr_006_cr3_reset() {
    let mut fx = Fx::new("PWR-006-cr3-power-on");
    fx.is(CR3, "power-on value", 0);
    fx.w(CR3, FSTEN);
    fx.is(CR3, "anchor: FSTEN stored", FSTEN);
}

#[test]
fn pwr_007_vosr_reset() {
    let mut fx = Fx::new("PWR-007-vosr-power-on");
    fx.is(VOSR, "power-on value (range 4, VOSRDY = 1)", 0x0000_8000);
}

#[test]
fn pwr_008_svmcr_reset() {
    let mut fx = Fx::new("PWR-008-svmcr-power-on");
    fx.is(SVMCR, "power-on value", 0);
    fx.w(SVMCR, 0x10);
    fx.is(SVMCR, "anchor: PVDE stored", 0x10);
}

#[test]
fn pwr_009_dbpr_reset() {
    let mut fx = Fx::new("PWR-009-dbpr-power-on");
    fx.is(DBPR, "power-on value (protected)", 0);
    assert!(!fx.dbp_high(), "PWR-009-dbpr-power-on: dbp low at power-on");
    fx.w(DBPR, DBP);
    fx.is(DBPR, "anchor: DBP stored", DBP);
}

#[test]
fn pwr_010_ucpdr_reset() {
    let mut fx = Fx::new("PWR-010-ucpdr-power-on");
    fx.is(UCPDR, "power-on value", 0);
    fx.w(UCPDR, 0x1);
    fx.is(UCPDR, "anchor: UCPD_DBDIS stored", 0x1);
}

#[test]
fn pwr_011_svmsr_reset() {
    let mut fx = Fx::new("PWR-011-svmsr-power-on");
    fx.is(
        SVMSR,
        "power-on value (ACTVOS range 4, ACTVOSRDY = 1, REGS = LDO)",
        0x0000_8000,
    );
}

#[test]
fn pwr_014_cr3_storage() {
    let mut fx = Fx::new("PWR-014-cr3-storage");
    // FSTEN alone: stored, no effect on REGS or the voltage scaling.
    fx.w(CR3, FSTEN);
    fx.is(CR3, "FSTEN read back in the write instant", FSTEN);
    fx.adv(400);
    fx.is(SVMSR, "FSTEN changes nothing in SVMSR", 0x0000_8000);
    fx.is(VOSR, "FSTEN changes nothing in VOSR", 0x0000_8000);
    // Reserved bits (REGSEL kept 0, so no regulator switch) read 0.
    fx.w(CR3, 0xFFFF_FFFD);
    fx.is(CR3, "all bits but REGSEL: FSTEN only", FSTEN);
    fx.w(CR3, 0xFFFF_FFF9);
    fx.is(CR3, "reserved bits only: 0", 0);
    // REGSEL stored in the write instant; full mask 0x6.
    fx.w(CR3, REGSEL);
    fx.is(CR3, "REGSEL read back in the write instant", REGSEL);
    fx.w(CR3, 0xFFFF_FFFF);
    fx.is(CR3, "writable mask 0x6", 0x0000_0006);
}

#[test]
fn pwr_017_vosr_mask() {
    let mut fx = Fx::new("PWR-017-vosr-storage");
    // Everything but VOS (kept at range 4, so no transition): BOOSTEN stored, USB bits 21:19 and reserved read 0.
    fx.w(VOSR, 0xFFFC_FFFF);
    fx.is_m(
        VOSR,
        !(VOSRDY | BOOSTRDY),
        "writable bits (VOS = 00)",
        BOOSTEN,
    );
    fx.w(VOSR, 0x0038_0000);
    fx.is_m(
        VOSR,
        !(VOSRDY | BOOSTRDY),
        "bits 21:19 are reserved on the U585",
        0,
    );
    // Writing 0 to the read-only flags does not clear VOSRDY (range 4, settled).
    fx.w(VOSR, 0);
    fx.adv(1);
    fx.is(VOSR, "VOSRDY ignores a write of 0", VOSRDY);
}

#[test]
fn pwr_018_vos_readback() {
    let mut fx = Fx::new("PWR-018-vos-readback");
    for code in [0b01, 0b10, 0b11, 0b00] {
        fx.modify(VOSR, VOS, vos(code));
        fx.is_m(
            VOSR,
            VOS,
            &format!("VOS {code:02b} in the write instant"),
            vos(code),
        );
    }
}

#[test]
fn pwr_025_dbp_storage() {
    let mut fx = Fx::new("PWR-025-dbp-storage");
    fx.adv(3);
    let t = fx.now_ps();
    // HAL_PWR_EnableBkUpAccess / LL_PWR_EnableBkUpAccess: SET_BIT, then the poll's first read.
    fx.modify(DBPR, 0, DBP);
    fx.is(DBPR, "DBP read back in the write instant", DBP);
    assert_eq!(fx.now_ps(), t, "PWR-025-dbp-storage: no time passed");
    fx.w(DBPR, 0xFFFF_FFFF);
    fx.is(DBPR, "bits 31:1 read 0", DBP);
    fx.w(DBPR, 0xFFFF_FFFE);
    fx.is(DBPR, "DBP cleared", 0);
}

#[test]
fn pwr_027_ucpdr_storage() {
    let mut fx = Fx::new("PWR-027-ucpdr-storage");
    fx.modify(UCPDR, 0, 0x1); // LL_PWR_DisableUCPDDeadBattery
    fx.is(UCPDR, "UCPD_DBDIS", 0x1);
    fx.w(UCPDR, 0x2);
    fx.is(UCPDR, "UCPD_STBY", 0x2);
    fx.w(UCPDR, 0xFFFF_FFFF);
    fx.is(UCPDR, "writable mask 0x3", 0x3);
    fx.adv(40);
    fx.is(UCPDR, "no further effect: unchanged later", 0x3);
}

#[test]
fn pwr_028_svmcr_storage() {
    let mut fx = Fx::new("PWR-028-svmcr-storage");
    // stm32_gpioport_init: LL_PWR_EnableVddIO2 (SET_BIT IO2SV) repeatedly.
    for _ in 0..3 {
        fx.modify(SVMCR, 0, 1 << 29);
    }
    fx.is(SVMCR, "IO2SV", 1 << 29);
    fx.w(SVMCR, 0xFFFF_FFFF);
    fx.is(SVMCR, "writable mask 0x7F00_00F0", 0x7F00_00F0);
    fx.w(SVMCR, 0x8000_000F);
    fx.is(SVMCR, "reserved bits only: 0", 0);
    fx.w(SVMCR, 0x0000_00A0);
    fx.is(SVMCR, "PVDLS = 101", 0x0000_00A0);
}

#[test]
fn pwr_029_svmsr_read_only() {
    let mut fx = Fx::new("PWR-029-svmsr-read-only");
    fx.w(SVMSR, 0xFFFF_FFFF);
    fx.adv(1);
    fx.is(SVMSR, "a write of ones changes nothing", 0x0000_8000);
    fx.w(SVMSR, 0);
    fx.adv(1);
    fx.is(SVMSR, "a write of zeros changes nothing", 0x0000_8000);
}

#[test]
fn pwr_030_monitor_bits_read_zero() {
    let mut fx = Fx::new("PWR-030-svmsr-ready-zero");
    // All monitors and the PVD enabled, isolation removed.
    fx.w(SVMCR, 0x7F00_00F0);
    fx.adv(4000); // 1 ms
    fx.is_m(
        SVMSR,
        0x0F00_0010,
        "VDDA2RDY, VDDA1RDY, VDDIO2RDY, VDDUSBRDY, PVDO",
        0,
    );
    fx.is(SVMSR, "rest of SVMSR at reset (anchor)", 0x0000_8000);
}

#[test]
fn pwr_031_other_registers_stub_storage() {
    let mut fx = Fx::new("PWR-031-other-svd-registers");
    fx.is(CR1, "CR1 reset value", 0);
    fx.w(CR1, 0xFFFF_FFFF);
    fx.is(CR1, "CR1 SVD mask 0xFE7", 0x0000_0FE7);
    // SR: SBF/STOPF read-only (0), CSSF write-only (reads 0).
    fx.w(SR, 0x7);
    fx.is(SR, "SR stays 0", 0);
    fx.w(PUCRA, 0xFFFF_FFFF);
    fx.is(PUCRA, "PUCRA SVD mask 0xBFFF", 0x0000_BFFF);
    fx.w(PDCRI, 0xFFFF_FFFF);
    fx.is(PDCRI, "PDCRI SVD mask 0xFF", 0x0000_00FF);
    // BDCR1 is writable with DBP = 0 (ES0499 §2.2.13).
    fx.w(BDCR1, 0xFFFF_FFFF);
    fx.is(BDCR1, "BDCR1 SVD mask 0x11", 0x0000_0011);
    fx.warnings_are(
        "one Unmodeled warning per register, on its first access",
        &[
            Warning::Unmodeled { offset: CR1 },
            Warning::Unmodeled { offset: SR },
            Warning::Unmodeled { offset: PUCRA },
            Warning::Unmodeled { offset: PDCRI },
            Warning::Unmodeled { offset: BDCR1 },
        ],
    );
}

#[test]
fn pwr_032_unmapped_offsets() {
    let mut fx = Fx::new("PWR-032-past-svd-offsets");
    let mut want = Vec::new();
    for offset in [0x98, 0xA8, 0x100, 0x3FC] {
        assert_eq!(
            fx.r(offset),
            0,
            "PWR-032-past-svd-offsets: {offset:#x} reads 0"
        );
        fx.w(offset, 0xFFFF_FFFF);
        assert_eq!(
            fx.r(offset),
            0,
            "PWR-032-past-svd-offsets: {offset:#x} write ignored"
        );
        want.extend([Warning::Unmapped { offset }; 3]);
    }
    fx.warnings_are("one Unmapped warning per access", &want);
    fx.is(VOSR, "in-scope registers intact", 0x0000_8000);
}
