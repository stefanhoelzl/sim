//! RCC-001-register-window..RCC-009-plain-storage: instance, register layout, reserved bits, access rules (crates/sim-periph-stm32/spec/rcc/tests.md "Instances, layout,
//! access").

use crate::fixture::{ALL_LINES, Fx, mhz4};
use crate::regs::*;
use sim_periph_stm32::regs::rcc::RccInstance;

#[test]
fn rcc_001_base_and_alias() {
    // The harness has no bus: the window base is the instance's, the secure alias a mapping of the machine
    // (deferred, tests/DEFERRED.md). The registers are the same at the same offsets.
    assert_eq!(
        RccInstance::Rcc.base(),
        0x4602_0C00,
        "RCC-001-register-window: base address"
    );
    let mut fx = Fx::new("RCC-001-register-window");
    fx.w(CCIPR1, 1);
    fx.is(CCIPR1, 1);
    fx.w(APB1ENR1, 0x8);
    fx.is(APB1ENR1, 0x8);
}

#[test]
fn rcc_002_register_offsets() {
    let mut fx = Fx::new("RCC-002-register-offsets");
    assert_eq!(ALL.len(), 52, "RCC-002-register-offsets: 52 registers");
    for (name, offset, dirty) in DIRTY {
        fx.w(offset, dirty);
        let got = fx.r(offset);
        assert_eq!(
            got, dirty,
            "RCC-002-register-offsets: {name} at {offset:#x}: expected {dirty:#x}, got {got:#x}"
        );
    }
    // Read-only and write-only registers: CRRCR unchanged, CIFR reads 0 after a write, CSR ranges.
    fx.w(CRRCR, 0x1FF);
    fx.is(CRRCR, 0);
    fx.w(CIFR, 0x1DFF);
    fx.is(CIFR, 0);
    fx.w(ICSCR1, 0x4480_0000);
    fx.w(CSR, 0x0000_5800);
    fx.is_masked(CSR, 0xFF00, 0x5800);
    reset_reads_at_their_offsets();
}

/// The non-zero reset reads at their offsets (a fresh model).
fn reset_reads_at_their_offsets() {
    let mut fx = Fx::new("RCC-002-register-offsets");
    for (offset, want) in [
        (CR, 0x35),
        (ICSCR2, 0x0008_4210),
        (PLL1DIVR, 0x0101_0280),
        (AHB1ENR, 0xD000_0100),
        (AHB3ENR, 0x8000_0000),
        (CSR, 0x0C00_4400),
    ] {
        fx.is(offset, want);
    }
}

#[test]
fn rcc_003_reserved_bits() {
    let mut fx = Fx::new("RCC-003-reserved-writable-bits");
    for (name, offset, mask) in [
        ("AHB1ENR", AHB1ENR, 0xD107_110F),
        ("AHB2ENR1", AHB2ENR1, 0xD9BF_55FF),
        ("APB1ENR1", APB1ENR1, 0x017E_483F),
        ("APB2ENR", APB2ENR, 0x0067_7800),
        ("CFGR3", CFGR3, 0x0003_0070),
        ("CIER", CIER, 0x0000_19FF),
        ("CFGR2", CFGR2, 0x001F_077F),
    ] {
        fx.w(offset, 0xFFFF_FFFF);
        let got = fx.r(offset);
        assert_eq!(
            got, mask,
            "RCC-003-reserved-writable-bits: {name}: expected mask {mask:#x}, got {got:#x}"
        );
    }
    for offset in [AHB1ENR, AHB2ENR1, APB2ENR] {
        fx.w(offset, 0);
        fx.is(offset, 0);
    }
    fx.w(APB1ENR1, 0);
    fx.is(APB1ENR1, 0x0000_0800); // WWDGEN is set-only (RCC-006-set-only-bits)
    absent_device_bits_read_zero();
}

/// DCACHE2EN, USART6EN and USBEN: peripherals the U585 does not have (decisions.md D-RCC-7).
fn absent_device_bits_read_zero() {
    for (name, offset, bit) in [
        ("AHB1ENR.DCACHE2EN", AHB1ENR, 21),
        ("APB1ENR1.USART6EN", APB1ENR1, 25),
        ("APB2ENR.USBEN", APB2ENR, 24),
    ] {
        let mut fx = Fx::new("RCC-003-reserved-writable-bits");
        let anchor = fx.r(offset);
        fx.w(offset, anchor | 1 << bit);
        let got = fx.r(offset);
        assert_eq!(
            got, anchor,
            "RCC-003-reserved-writable-bits: {name} written 1 must read 0: expected {anchor:#x}, got {got:#x}"
        );
        fx.is(CR, 0x35);
    }
}

#[test]
fn rcc_004_read_only_fields() {
    let mut fx = Fx::new("RCC-004-read-only-fields");
    // (a) SWS is read-only, STOPWUCK takes the write.
    fx.w(CFGR1, 0x0000_001C);
    fx.is(CFGR1, 0x10);
    // (b) the ready flags are read-only, MSIKERON takes the write.
    fx.w(CR, 0x0000_2437);
    fx.is_masked(CR, 0x2A02_A424, 0x24);
    fx.is_masked(CR, 0x2, 0x2);
    // (c) MSICAL0..3 are read-only; MSIRGSEL takes the write.
    fx.w(ICSCR1, 0x4480_0000 | 0x000F_FFFF);
    fx.is(ICSCR1, 0x4480_0000);
    // (d) the reset flags are read-only.
    fx.w(CSR, 0xFE00_0000);
    fx.is_masked(CSR, 0xFE00_0000, 0x0C00_0000);
    // (e) CICR reads 0; anchor: CR keeps the stored MSIKERON.
    fx.w(CICR, 0x1DFF);
    fx.is(CICR, 0);
    fx.is(CR, 0x37);
}

#[test]
fn rcc_005_subword_access() {
    let mut fx = Fx::new("RCC-005-access-widths");
    fx.w(APB1ENR1, 0x0100_0001);
    fx.w8(APB1ENR1 + 1, 0x40);
    fx.is(APB1ENR1, 0x0100_4001);
    fx.w16(APB1ENR1 + 2, 0x0020);
    fx.is(APB1ENR1, 0x0020_4001);
    fx.w8(APB1ENR1, 0x00);
    fx.is(APB1ENR1, 0x0020_4000);
    assert_eq!(
        fx.r16(APB1ENR1 + 2),
        0x0020,
        "RCC-005-access-widths: half-word read of the upper lanes"
    );
    assert_eq!(
        fx.r8(APB1ENR1 + 1),
        0x40,
        "RCC-005-access-widths: byte read of lane 1"
    );
    assert!(
        fx.h.warnings().is_empty(),
        "RCC-005-access-widths: allowed sub-word accesses warn: {:?}",
        fx.h.warnings()
    );
    // PLL1FRACR: the RM lists only word and half-word access and states no consequence of a byte access. A byte
    // write acts on its lane, without a bus error (the fixture fails on one) and without a warning.
    fx.w8(PLL1FRACR, 0xF8);
    fx.is(PLL1FRACR, 0xF8);
    fx.w8(PLL1FRACR + 1, 0x12);
    fx.is(PLL1FRACR, 0x12F8);
    assert!(
        fx.h.warnings().is_empty(),
        "RCC-005-access-widths: byte writes to PLL1FRACR: expected no warning, got {:?}",
        fx.h.warnings()
    );
}

#[test]
fn rcc_006_set_only_bits() {
    let mut fx = Fx::new("RCC-006-set-only-bits");
    fx.w(ICSCR1, 0x4480_0000);
    fx.is_masked(ICSCR1, 1 << 23, 1 << 23);
    fx.w(ICSCR1, 0x4400_0000);
    fx.is_masked(ICSCR1, 1 << 23, 1 << 23);
    fx.w(APB1ENR1, 0x800);
    fx.is(APB1ENR1, 0x800);
    fx.w(APB1ENR1, 0);
    fx.is(APB1ENR1, 0x800);
    fx.w(CR, 0x0008_0035);
    fx.is_masked(CR, 1 << 19, 1 << 19);
    fx.w(CR, 0x35);
    fx.is_masked(CR, 1 << 19, 1 << 19);
    fx.sysreset();
    fx.is_masked(ICSCR1, 1 << 23, 0);
    fx.is(APB1ENR1, 0);
    fx.is(CR, 0x35);
}

#[test]
fn rcc_007_csr_range_write_rule() {
    let mut fx = Fx::new("RCC-007-csr-range-write-gate");
    fx.w(CSR, 0x0000_5500);
    fx.is_masked(CSR, 0xFF00, 0x4400);
    fx.w(ICSCR1, 0x4480_0000);
    fx.w(CSR, 0x0000_8500);
    fx.is_masked(CSR, 0xFF00, 0x8500);
    fx.adv(10);
    for n in 0..=10 {
        let t = crate::fixture::hc(n);
        fx.line_is("sysclk", |p| &p.sysclk, t, mhz4());
    }
}

#[test]
fn rcc_008_seccfgr_raz_wi() {
    let mut fx = Fx::new("RCC-008-seccfgr-tzen0");
    fx.is(CR, 0x35);
    fx.is(SECCFGR, 0);
    fx.w(SECCFGR, 0x1FFF);
    fx.is(SECCFGR, 0);
    fx.is(CR, 0x35);
}

#[test]
fn rcc_009_plain_storage() {
    let mut fx = Fx::new("RCC-009-plain-storage");
    // The value of every clock output before the first write.
    let before: Vec<_> = ALL_LINES
        .iter()
        .map(|&(_, line)| fx.h.output(line(&fx.ports)))
        .collect();
    fx.w(CR, 0x37);
    fx.is(CR, 0x37);
    fx.w(CFGR1, 0x30);
    fx.is(CFGR1, 0x30);
    for (offset, value) in [
        (CCIPR2, 0x21),
        (CCIPR3, 0x41),
        (SRDAMR, 0xE0),
        (PRIVCFGR, 3),
        (CIER, 0x19FF),
        (AHB1SMENR, 0),
    ] {
        fx.w(offset, value);
        fx.is(offset, value);
    }
    fx.w(PLL1DIVR, 0x0101_0281);
    fx.is(PLL1DIVR, 0x0101_0281);
    fx.adv(10);
    // No register above changes any clock output: every line keeps its value from before the writes through
    // 10 hc after them, and sysclk and hclk are at 4 MHz throughout.
    for n in 0..=10 {
        let t = crate::fixture::hc(n);
        fx.line_is("sysclk", |p| &p.sysclk, t, mhz4());
        fx.line_is("hclk", |p| &p.hclk, t, mhz4());
        for (&(name, line), &was) in ALL_LINES.iter().zip(&before) {
            fx.line_is(name, line, t, was);
        }
    }
    for (name, line) in ALL_LINES {
        let changes = fx.changes_from(line, crate::fixture::hc(1));
        assert!(
            changes.is_empty(),
            "RCC-009-plain-storage: {name} must not change after the writes: {changes:?}"
        );
    }
}
