//! ICACHE-011-reset-invalidate-done..ICACHE-019-bsyend-interrupt, ICACHE-020-monitors-read-zero, ICACHE-023-system-reset: invalidate, status flags, flag clear, interrupt line, monitors, reset
//! (crates/sim-periph-stm32/spec/icache/tests.md). Invalidates complete in the instant that starts them (decision D-ICACHE-2).

use crate::fixture::*;

#[test]
fn icache_011_sr_after_reset() {
    let mut fx = Fx::new("ICACHE-011-reset-invalidate-done");
    fx.is(
        SR,
        "first read after power-on (BUSYF = 0, BSYENDF = 1)",
        BSYENDF,
    );
    fx.at_zero("first read");
    fx.adv(1000);
    fx.is(SR, "after 1000 hc", BSYENDF);
    fx.is(CR, "the ICACHE stays disabled (EN = 0)", CR_RESET);
    fx.irq_is(
        "BSYENDIE = 0: no interrupt from the post-reset invalidate",
        &[],
    );
}

#[test]
fn icache_012_cacheinv_completes_immediately() {
    let mut fx = Fx::new("ICACHE-012-cacheinv-instant");
    // EN = 0.
    fx.w(FCR, CBSYENDF);
    fx.is(SR, "precondition: BSYENDF cleared", 0);
    fx.w(CR, WAYSEL | CACHEINV);
    fx.is(SR, "EN = 0: invalidate done in the same instant", BSYENDF);
    fx.is(CR, "CACHEINV reads 0", WAYSEL);
    fx.at_zero("EN = 0 case");
    fx.adv(100);
    fx.is(SR, "BUSYF never observed, BSYENDF stays", BSYENDF);
    // EN = 1.
    fx.w(CR, WAYSEL | EN);
    fx.w(FCR, CBSYENDF);
    fx.is(SR, "precondition: BSYENDF cleared, EN = 1", 0);
    fx.w(CR, WAYSEL | EN | CACHEINV);
    fx.is(SR, "EN = 1: invalidate done in the same instant", BSYENDF);
    fx.is(CR, "CACHEINV reads 0, EN kept", WAYSEL | EN);
}

#[test]
fn icache_012_hal_invalidate_flow() {
    // HAL_ICACHE_Invalidate (hal_icache.c:285-299) and WaitForInvalidateComplete (:338-368), started with a
    // cleared BSYENDF.
    let mut fx = Fx::new("ICACHE-012-cacheinv-instant, ICACHE-015-fcr-clears-bsyendf");
    fx.w(FCR, CBSYENDF);
    let sr = fx.r(SR);
    assert_eq!(
        sr & BUSYF,
        0,
        "ICACHE-012-cacheinv-instant: no operation ongoing before the launch (SR = {sr:#x})"
    );
    let cr = fx.r(CR);
    fx.w(CR, cr | CACHEINV);
    let sr = fx.r(SR);
    assert_eq!(
        sr & BUSYF,
        0,
        "ICACHE-012-cacheinv-instant: BUSYF = 0 right after the launch, the wait loop is skipped (SR = {sr:#x})"
    );
    assert_eq!(
        sr & BSYENDF,
        BSYENDF,
        "ICACHE-012-cacheinv-instant: BSYENDF set after the launch (SR = {sr:#x})"
    );
    fx.w(FCR, CBSYENDF);
    fx.is(SR, "BSYENDF cleared by the HAL", 0);
    fx.at_zero("the whole flow");
}

#[test]
fn icache_013_en_clear_invalidates() {
    // HAL_ICACHE_Disable (hal_icache.c:239-268).
    let mut fx = Fx::new("ICACHE-013-disable-invalidate");
    fx.w(CR, WAYSEL | EN);
    fx.w(FCR, CBSYENDF);
    fx.is(SR, "precondition: enabled, BSYENDF cleared", 0);
    fx.w(CR, WAYSEL);
    fx.is(CR, "EN reads 0 at once (the HAL poll ends)", WAYSEL);
    fx.is(SR, "EN 1 -> 0 invalidated in the same instant", BSYENDF);
    fx.at_zero("disable");
}

#[test]
fn icache_014_en_set_does_not_invalidate() {
    let mut fx = Fx::new("ICACHE-014-enable-no-flags");
    fx.w(FCR, CBSYENDF);
    fx.is(SR, "precondition: BSYENDF cleared", 0);
    fx.w(CR, WAYSEL | EN);
    fx.is(CR, "precondition: enabled", WAYSEL | EN);
    fx.is(SR, "EN 0 -> 1 leaves SR alone", 0);
    fx.adv(10);
    fx.is(SR, "and later too", 0);
}

#[test]
fn icache_015_cbsyendf_clears() {
    let mut fx = Fx::new("ICACHE-015-fcr-clears-bsyendf");
    fx.is(SR, "precondition: BSYENDF set after reset", BSYENDF);
    fx.w(FCR, 0);
    fx.is(SR, "a write of 0 to CBSYENDF has no effect", BSYENDF);
    fx.w(FCR, 0xFFFF_FFFD);
    fx.is(SR, "other bits written, CBSYENDF = 0: no effect", BSYENDF);
    fx.w(FCR, CBSYENDF);
    fx.is(SR, "CBSYENDF = 1 clears BSYENDF in the same instant", 0);
    fx.at_zero("clear");
    fx.w(FCR, CBSYENDF);
    fx.is(SR, "clearing a cleared flag", 0);
    fx.w(CR, WAYSEL | CACHEINV);
    fx.is(SR, "precondition: set again by an invalidate", BSYENDF);
    fx.w(FCR, CBSYENDF);
    fx.is(SR, "cleared again", 0);
}

#[test]
fn icache_016_fcr_reads_zero() {
    let mut fx = Fx::new("ICACHE-016-fcr-reads-zero");
    fx.w(FCR, CBSYENDF | CERRF);
    fx.is(
        SR,
        "precondition: the write took effect (BSYENDF cleared)",
        0,
    );
    fx.is(FCR, "FCR reads 0 after a write of ones", 0);
    fx.w(FCR, CERRF);
    fx.is(SR, "CERRF changes nothing (ERRF never set)", 0);
    fx.is(FCR, "FCR still reads 0", 0);
}

#[test]
fn icache_017_sr_read_only() {
    let mut fx = Fx::new("ICACHE-017-sr-read-only");
    fx.is(SR, "precondition: BSYENDF set", BSYENDF);
    fx.w(SR, 0xFFFF_FFFF);
    fx.is(
        SR,
        "ones written: BUSYF, ERRF and reserved bits stay 0",
        BSYENDF,
    );
    fx.w(SR, 0);
    fx.is(SR, "zeros written: BSYENDF stays", BSYENDF);
    fx.w(FCR, CBSYENDF);
    fx.w(SR, 0xFFFF_FFFF);
    fx.is(SR, "ones written with BSYENDF clear: nothing set", 0);
    let sr = fx.r(SR);
    assert_eq!(
        sr & (ERRF | 0xFFFF_FFF8),
        0,
        "ICACHE-017-sr-read-only: ERRF and reserved bits read 0"
    );
}

#[test]
fn icache_018_ier_mask() {
    let mut fx = Fx::new("ICACHE-018-ier-storage");
    fx.w(IER, 0xFFFF_FFFF);
    fx.is(
        IER,
        "all ones: only BSYENDIE and ERRIE stick",
        BSYENDIE | ERRIE,
    );
    fx.w(IER, 1);
    fx.is(IER, "bit 0 reserved", 0);
    fx.w(IER, BSYENDIE);
    fx.is(IER, "BSYENDIE alone", BSYENDIE);
    fx.w(IER, ERRIE);
    fx.is(IER, "ERRIE alone", ERRIE);
    fx.w(IER, 0);
    fx.is(IER, "cleared", 0);
}

#[test]
fn icache_019_irq_follows_flag_and_enable() {
    let mut fx = Fx::new("ICACHE-019-bsyend-interrupt");
    // BSYENDF = 1 after reset, BSYENDIE = 0: line low.
    fx.irq_is("flag set, enable clear", &[]);
    fx.h.advance_to(hc(4));
    fx.w(IER, BSYENDIE);
    fx.irq_is(
        "enable with the flag set raises the line in the write instant",
        &[(hc(4), true)],
    );
    fx.h.advance_to(hc(6));
    fx.w(FCR, CBSYENDF);
    // HAL_ICACHE_Invalidate_IT: flag cleared, enable set, CACHEINV.
    fx.h.advance_to(hc(8));
    fx.w(CR, WAYSEL | CACHEINV);
    // The handler (HAL_ICACHE_IRQHandler): clear the enable, then the flag.
    fx.h.advance_to(hc(9));
    fx.w(IER, 0);
    fx.w(FCR, CBSYENDF);
    // ERRIE alone never raises the line, even with BSYENDF = 1.
    fx.h.advance_to(hc(11));
    fx.w(IER, ERRIE);
    fx.h.advance_to(hc(12));
    fx.w(CR, WAYSEL | CACHEINV);
    fx.is(SR, "precondition: BSYENDF set again", BSYENDF);
    fx.h.advance_to(hc(13));
    fx.w(IER, ERRIE | BSYENDIE);
    fx.h.advance_to(hc(14));
    fx.w(IER, ERRIE);
    fx.irq_is(
        "line = BSYENDF & BSYENDIE",
        &[
            (hc(4), true),
            (hc(6), false),
            (hc(8), true),
            (hc(9), false),
            (hc(13), true),
            (hc(14), false),
        ],
    );
}

#[test]
fn icache_020_monitors_read_zero() {
    let mut fx = Fx::new("ICACHE-020-monitors-read-zero");
    fx.w(CR, WAYSEL | HITMEN | MISSMEN);
    fx.is(CR, "precondition: monitors enabled", 0x0003_0004);
    fx.w(FCR, CBSYENDF);
    fx.w(CR, WAYSEL | HITMEN | MISSMEN | EN);
    fx.is(CR, "precondition: ICACHE enabled", 0x0003_0005);
    fx.adv(1000);
    fx.is(HMONR, "hit monitor", 0);
    fx.is(MMONR, "miss monitor", 0);
    fx.w(HMONR, 0xFFFF_FFFF);
    fx.w(MMONR, 0xFFFF_FFFF);
    fx.is(HMONR, "hit monitor after a write", 0);
    fx.is(MMONR, "miss monitor after a write", 0);
}

#[test]
fn icache_023_reset() {
    let mut fx = Fx::new("ICACHE-023-system-reset");
    // The CRRx are written before EN is set: BASEADDR and REMAPADDR are write-locked while EN = 1 (ICACHE-022-crr-address-lock).
    for x in 0..4 {
        fx.w(crr(x), ((0x155 + x) << 16) | 0x8000 | 0xA00 | 0x5A);
    }
    for x in 0..4 {
        fx.is(
            crr(x),
            &format!("precondition: CRR{x} dirty"),
            ((0x155 + x) << 16) | 0x8000 | 0xA00 | 0x5A,
        );
    }
    fx.w(CR, 0x000F_0000);
    fx.w(CR, 0x000F_0001);
    fx.is(
        CR,
        "precondition: CR dirty (monitor bits, EN, WAYSEL = 0)",
        0x000F_0001,
    );
    fx.w(IER, BSYENDIE | ERRIE);
    fx.w(FCR, CBSYENDF);
    fx.is(SR, "precondition: BSYENDF cleared", 0);
    fx.adv(2);
    fx.w(CR, 0x000F_0001 | CACHEINV);
    fx.is(SR, "precondition: BSYENDF set", BSYENDF);
    assert_eq!(
        fx.irq().last().map(|c| c.1),
        Some(true),
        "ICACHE-023-system-reset: precondition: irq high before the reset"
    );
    fx.sysreset();
    fx.is(CR, "CR after reset", 0x0000_0004);
    fx.is(IER, "IER after reset", 0);
    for x in 0..4 {
        fx.is(crr(x), &format!("CRR{x} after reset"), 0x200);
    }
    fx.is(SR, "post-reset invalidate done", BSYENDF);
    assert_eq!(
        fx.irq().last().map(|c| c.1),
        Some(false),
        "ICACHE-023-system-reset: irq low after the reset"
    );
}
