//! RCC-010-system-reset..RCC-027-bdcr-privcfgr-power-on: system reset and reset values (crates/sim-periph-stm32/spec/rcc/tests.md "Reset").

use crate::fixture::{Fx, mhz4};
use crate::regs::*;

/// The dirty value of the register at `offset` (crates/sim-periph-stm32/spec/rcc/tests.md "Fixture").
fn dirty(offset: u32) -> u32 {
    let Some((_, _, value)) = DIRTY.iter().find(|(_, o, _)| *o == offset) else {
        panic!("no dirty value for {offset:#x}")
    };
    *value
}

/// `rst_check(R, expect, mask)`: a fresh model, the dirty value stored (precondition), a system reset, then
/// `r(R) & mask == expect`.
#[track_caller]
fn rst_check(id: &'static str, offset: u32, expect: u32, mask: u32) {
    let mut fx = Fx::new(id);
    let dirty = dirty(offset);
    fx.w(offset, dirty);
    let stored = fx.r(offset);
    assert_eq!(
        stored, dirty,
        "{id}: precondition: the dirty value {dirty:#x} of {offset:#x} must be stored"
    );
    fx.sysreset();
    let got = fx.r(offset) & mask;
    assert_eq!(
        got, expect,
        "{id}: {offset:#x} after reset: expected {expect:#010x}, got {got:#010x}"
    );
}

#[test]
fn rcc_010_system_reset_restores() {
    let mut fx = Fx::new("RCC-010-system-reset");
    fx.w(ICSCR1, 0x4480_0000);
    fx.w(CSR, 0x0000_5500);
    fx.w(AHB2ENR1, 0xC000_0001);
    fx.w(APB2ENR, 0x4000);
    fx.adv(4);
    let now = fx.h.now();
    fx.line_is("gpioa_hclk (precondition)", |p| &p.gpioa_hclk, now, mhz4());
    fx.line_is(
        "usart1_ker_ck (precondition)",
        |p| &p.usart1_ker_ck,
        now,
        mhz4(),
    );
    fx.w(CCIPR1, 1);
    fx.w(CFGR3, 0x40);
    fx.w(APB1ENR1, 0x807);
    fx.sysreset();
    for (offset, want) in [
        (ICSCR1, 0x4400_0000),
        (CSR, 0x0C00_4400),
        (AHB2ENR1, 0xC000_0000),
        (APB2ENR, 0),
        (CCIPR1, 0),
        (CFGR3, 0),
        (APB1ENR1, 0),
    ] {
        fx.is(offset, want);
    }
    let now = fx.h.now();
    fx.line_is("gpioa_hclk", |p| &p.gpioa_hclk, now, None);
    fx.line_is("usart1_ker_ck", |p| &p.usart1_ker_ck, now, None);
    fx.line_is("hclk", |p| &p.hclk, now, mhz4());
    fx.line_is("pclk2", |p| &p.pclk2, now, mhz4());
}

/// CR.HSEBYP (bit 18) and CR.HSEEXT (bit 20): cleared only by a power-on reset [RM0456 r7 §11.8.1 p.512].
const HSE_BYPASS: u32 = 1 << 18 | 1 << 20;

#[test]
fn rcc_010_system_reset_keeps_hse_bypass() {
    let mut fx = Fx::new("RCC-010-system-reset");
    // HSEON = 0, so HSEBYP and HSEEXT are writable (RCC-066-hse-oscillator); MSIKERON (bit 1) is a field the reset
    // restores.
    let dirty = 0x0000_0035 | HSE_BYPASS | 1 << 1;
    fx.w(CR, dirty);
    let stored = fx.r(CR);
    assert_eq!(
        stored, dirty,
        "RCC-010-system-reset: precondition: CR must store {dirty:#010x}, got {stored:#010x}"
    );
    fx.sysreset();
    let got = fx.r(CR);
    let want = 0x0000_0035 | HSE_BYPASS;
    assert_eq!(
        got, want,
        "RCC-010-system-reset: CR after a system reset keeps HSEBYP and HSEEXT and restores the rest: expected \
         {want:#010x}, got {got:#010x}"
    );
}

#[test]
fn rcc_011_reset_cr() {
    rst_check("RCC-011-cr-reset", CR, 0x35, 0xFFFF_FFFF);
}

#[test]
fn rcc_012_reset_icscr1() {
    rst_check("RCC-012-icscr1-reset", ICSCR1, 0x4400_0000, 0xFFFF_FFFF);
}

#[test]
fn rcc_013_reset_icscr2() {
    rst_check("RCC-013-icscr2-reset", ICSCR2, 0x0008_4210, 0xFFFF_FFFF);
}

#[test]
fn rcc_014_reset_icscr3_crrcr() {
    rst_check(
        "RCC-014-icscr3-crrcr-reset",
        ICSCR3,
        0x0010_0000,
        0xFFFF_FFFF,
    );
    let mut fx = Fx::new("RCC-014-icscr3-crrcr-reset");
    fx.is(ICSCR3, 0x0010_0000);
    fx.is(CRRCR, 0);
}

#[test]
fn rcc_015_reset_cfgr1_cfgr3() {
    rst_check("RCC-015-cfgr1-cfgr3-reset", CFGR1, 0, !0);
    rst_check("RCC-015-cfgr1-cfgr3-reset", CFGR3, 0, !0);
}

#[test]
fn rcc_016_reset_cfgr2() {
    rst_check("RCC-016-cfgr2-reset", CFGR2, 0, !0);
}

#[test]
fn rcc_017_reset_pll() {
    for offset in [
        PLL1CFGR, PLL2CFGR, PLL3CFGR, PLL1FRACR, PLL2FRACR, PLL3FRACR,
    ] {
        rst_check("RCC-017-pll-regs-reset", offset, 0, !0);
    }
    for offset in [PLL1DIVR, PLL2DIVR, PLL3DIVR] {
        rst_check("RCC-017-pll-regs-reset", offset, 0x0101_0280, !0);
    }
}

#[test]
fn rcc_018_reset_cier_cifr() {
    rst_check("RCC-018-cier-cifr-reset", CIER, 0, !0);
    let mut fx = Fx::new("RCC-018-cier-cifr-reset");
    fx.is(CR, 0x35);
    fx.is(CIFR, 0);
}

#[test]
fn rcc_019_reset_rstr() {
    for offset in [
        AHB1RSTR, AHB2RSTR1, AHB2RSTR2, AHB3RSTR, APB1RSTR1, APB1RSTR2, APB2RSTR, APB3RSTR,
    ] {
        rst_check("RCC-019-rstr-reset", offset, 0, !0);
    }
}

#[test]
fn rcc_020_reset_ahb1enr() {
    rst_check("RCC-020-ahb1enr-reset", AHB1ENR, 0xD000_0100, !0);
}

#[test]
fn rcc_021_reset_ahb2enr1() {
    rst_check("RCC-021-ahb2enr1-reset", AHB2ENR1, 0xC000_0000, !0);
}

#[test]
fn rcc_022_reset_ahb2enr2() {
    rst_check("RCC-022-ahb2enr2-reset", AHB2ENR2, 0, !0);
}

#[test]
fn rcc_023_reset_ahb3_apb_enr() {
    rst_check("RCC-023-other-enr-reset", AHB3ENR, 0x8000_0000, !0);
    for offset in [APB1ENR1, APB1ENR2, APB2ENR, APB3ENR] {
        rst_check("RCC-023-other-enr-reset", offset, 0, !0);
    }
}

#[test]
fn rcc_024_reset_smenr() {
    for (offset, mask) in [
        (AHB1SMENR, 0xF107_110F),
        (AHB2SMENR1, 0xD9BF_55FF),
        (AHB2SMENR2, 0x0000_0111),
        (AHB3SMENR, 0x8000_1665),
        (APB1SMENR1, 0x017E_483F),
        (APB1SMENR2, 0x0080_0222),
        (APB2SMENR, 0x0067_7800),
        (APB3SMENR, 0x0030_F8E2),
    ] {
        // Dirty 0: the register reads 0 under the mask (precondition), then every defined bit is 1 again.
        rst_check("RCC-024-smenr-reset", offset, mask, mask);
    }
}

#[test]
fn rcc_025_reset_ccipr_srdamr() {
    for offset in [SRDAMR, CCIPR1, CCIPR2, CCIPR3] {
        rst_check("RCC-025-ccipr-srdamr-reset", offset, 0, !0);
    }
}

#[test]
fn rcc_026_reset_csr() {
    let mut fx = Fx::new("RCC-026-csr-power-on");
    fx.is(CSR, 0x0C00_4400);
    fx.w(ICSCR1, 0x4480_0000);
    fx.w(CSR, 0x0000_5500);
    fx.is_masked(CSR, 0xFF00, 0x5500);
    fx.sysreset();
    fx.is(CSR, 0x0C00_4400);
}

#[test]
fn rcc_027_bdcr_privcfgr() {
    let mut fx = Fx::new("RCC-027-bdcr-privcfgr-power-on");
    fx.is(CR, 0x35);
    fx.is(BDCR, 0);
    fx.w(BDCR, 0x0000_0001);
    fx.is(BDCR, 0);
    fx.is(CR, 0x35);
    rst_check("RCC-027-bdcr-privcfgr-power-on", PRIVCFGR, 0, !0);
}
