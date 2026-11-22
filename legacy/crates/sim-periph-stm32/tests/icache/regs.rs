//! ICACHE-001-register-window..ICACHE-010-cr-reserved-bits, ICACHE-020-monitors-read-zero (storage side), ICACHE-021-crr-fields-storage, ICACHE-022-crr-address-lock, ICACHE-024-unmodeled-offsets: instance, layout, reset values, CR/IER/CRRx storage
//! (crates/sim-periph-stm32/spec/icache/tests.md).

use crate::fixture::*;
use sim_periph::Warning;
use sim_periph_stm32::u585;

#[test]
fn icache_001_window() {
    let id = "ICACHE-001-register-window";
    assert_eq!(u585::ICACHE.base.get(), 0x4003_0400, "{id}: base");
    assert_eq!(u585::ICACHE.size, 0x400, "{id}: size");
    assert_eq!(
        u585::SEC_ICACHE.base.get(),
        0x5003_0400,
        "{id}: secure alias"
    );
    assert_eq!(u585::SEC_ICACHE.size, 0x400, "{id}: alias size");
    // The harness has no bus: the model answers at the window's offset 0 (CR reset value 0x4 as the anchor).
    let mut fx = Fx::new(id);
    fx.is(CR, "anchor at the window base", CR_RESET);
}

#[test]
fn icache_002_register_offsets() {
    let mut fx = Fx::new("ICACHE-002-register-offsets");
    fx.is(CR, "CR at 0x00", 0x4);
    fx.is(SR, "SR at 0x04", 0x2);
    fx.w(IER, 0x6);
    fx.is(0x08, "IER at 0x08", 0x6);
    // FCR at 0x0C: CBSYENDF clears BSYENDF in SR.
    fx.w(0x0C, CBSYENDF);
    fx.is(SR, "FCR at 0x0C cleared BSYENDF", 0);
    // HMONR/MMONR exist: reads give 0 and no unmapped-offset warning.
    fx.is(0x10, "HMONR at 0x10", 0);
    fx.is(0x14, "MMONR at 0x14", 0);
    assert_eq!(
        fx.warnings(),
        [],
        "ICACHE-002-register-offsets: HMONR and MMONR are registers, not unmapped offsets"
    );
    for x in 0..4 {
        let value = ((0x100 + x) << 16) | 0x200;
        fx.w(0x20 + 4 * x, value);
    }
    for x in 0..4 {
        let value = ((0x100 + x) << 16) | 0x200;
        fx.is(
            0x20 + 4 * x,
            &format!("CRR{x} at {:#x}", 0x20 + 4 * x),
            value,
        );
    }
}

#[test]
fn icache_003_cr_reset() {
    let mut fx = Fx::new("ICACHE-003-cr-reset-value");
    fx.is(CR, "reset value (EN = 0, WAYSEL = 1)", 0x0000_0004);
}

#[test]
fn icache_004_ier_reset() {
    let mut fx = Fx::new("ICACHE-004-ier-reset-value");
    fx.is(IER, "reset value", 0);
    fx.w(IER, BSYENDIE | ERRIE);
    fx.is(IER, "anchor: the model stores", 0x6);
}

#[test]
fn icache_005_crr_reset() {
    let mut fx = Fx::new("ICACHE-005-crr-reset-value");
    for x in 0..4 {
        fx.is(crr(x), &format!("CRR{x} reset value"), CRR_RESET);
    }
}

#[test]
fn icache_006_en_readback() {
    let mut fx = Fx::new("ICACHE-006-en-storage");
    fx.w(CR, WAYSEL | EN);
    fx.is(CR, "EN set reads back in the same instant", WAYSEL | EN);
    fx.at_zero("EN set");
    // HAL_ICACHE_Disable / Zephyr cache_instr_disable poll EN == 0 right after clearing it.
    fx.w(CR, WAYSEL);
    fx.is(CR, "EN cleared reads back in the same instant", WAYSEL);
    fx.at_zero("EN cleared");
}

#[test]
fn icache_006_zephyr_enable_flow() {
    // cache_instr_enable with CONFIG_CACHE_STM32_ICACHE_DIRECT_MAPPING (cache_stm32.c:124-137).
    let mut fx = Fx::new(
        "ICACHE-006-en-storage, ICACHE-007-waysel-write-lock, ICACHE-011-reset-invalidate-done, ICACHE-015-fcr-clears-bsyendf",
    );
    let cr = fx.r(CR);
    fx.w(CR, cr & !WAYSEL);
    fx.is(CR, "LL_ICACHE_SetMode(1WAY) at EN = 0", 0);
    let sr = fx.r(SR);
    assert_eq!(
        sr & BUSYF,
        0,
        "ICACHE-011-reset-invalidate-done: the BUSYF wait loop ends at its first read (SR = {sr:#x})"
    );
    fx.w(FCR, CBSYENDF);
    fx.is(SR, "LL_ICACHE_ClearFlag_BSYEND", 0);
    let cr = fx.r(CR);
    fx.w(CR, cr | EN);
    fx.is(CR, "LL_ICACHE_Enable (1-way, enabled)", EN);
    fx.is(SR, "enabling does not start an invalidate", 0);
    fx.at_zero("the whole flow");
}

#[test]
fn icache_007_waysel_locked_while_enabled() {
    let mut fx = Fx::new("ICACHE-007-waysel-write-lock");
    fx.w(CR, 0);
    fx.is(CR, "WAYSEL cleared at EN = 0", 0);
    fx.w(CR, WAYSEL);
    fx.is(CR, "WAYSEL set at EN = 0", WAYSEL);
    fx.w(CR, 0);
    fx.w(CR, EN);
    fx.is(CR, "enabled with WAYSEL = 0", EN);
    fx.w(CR, EN | WAYSEL);
    fx.is(CR, "WAYSEL = 1 ignored while EN = 1", EN);
    fx.w(CR, 0);
    fx.w(CR, WAYSEL);
    fx.w(CR, WAYSEL | EN);
    fx.is(CR, "enabled with WAYSEL = 1", WAYSEL | EN);
    fx.w(CR, EN);
    fx.is(CR, "WAYSEL = 0 ignored while EN = 1", WAYSEL | EN);
}

#[test]
fn icache_008_cacheinv_reads_zero() {
    let mut fx = Fx::new("ICACHE-008-cacheinv-reads-zero");
    fx.w(CR, WAYSEL | CACHEINV);
    fx.is(CR, "CACHEINV is write-only and self-clearing", WAYSEL);
    // A write of 0 to CACHEINV has no effect: with EN = 1 (EN 1 -> 1 starts nothing) SR keeps its cleared BSYENDF.
    fx.w(CR, WAYSEL | EN);
    fx.w(FCR, CBSYENDF);
    fx.is(SR, "precondition: BSYENDF cleared", 0);
    fx.w(CR, WAYSEL | EN);
    fx.is(SR, "a CR write with CACHEINV = 0 starts no invalidate", 0);
}

#[test]
fn icache_009_monitor_bits() {
    let mut fx = Fx::new("ICACHE-009-monitor-bits-storage");
    for (name, bit) in [
        ("HITMEN", HITMEN),
        ("MISSMEN", MISSMEN),
        ("HITMRST", HITMRST),
        ("MISSMRST", MISSMRST),
    ] {
        fx.w(CR, WAYSEL | bit);
        fx.is(CR, name, WAYSEL | bit);
    }
    fx.w(CR, WAYSEL | HITMEN | MISSMEN | HITMRST | MISSMRST);
    fx.is(CR, "all four", 0x000F_0004);
    fx.w(CR, WAYSEL);
    fx.is(CR, "all four cleared", WAYSEL);
}

#[test]
fn icache_010_cr_reserved_bits() {
    let mut fx = Fx::new("ICACHE-010-cr-reserved-bits");
    // EN = 0, CACHEINV = 0, WAYSEL = 0; every reserved bit written 1.
    fx.w(CR, 0xFFFF_FFF8);
    fx.is(CR, "reserved bits read 0 (EN = 0, WAYSEL = 0)", 0x000F_0000);
    fx.w(CR, 0xFFFF_FFFC);
    fx.is(CR, "reserved bits read 0 (WAYSEL = 1)", 0x000F_0004);
    fx.w(CR, 0xFFFF_FFFD);
    fx.is(CR, "reserved bits read 0 (EN = 1)", 0x000F_0005);
}

#[test]
fn icache_021_crr_fields() {
    let mut fx = Fx::new("ICACHE-021-crr-fields-storage");
    // Writable mask 0x97FF_8EFF: HBURST 31, MSTSEL 28, REMAPADDR 26:16, REN 15, RSIZE 11:9, BASEADDR 7:0.
    let writes = [
        (0, 0xFFFF_FFFF, 0x97FF_8EFF),
        (1, 0x1234_5678, 0x1234_0678),
        // Only reserved bits (30:29, 27, 8): nothing sticks.
        (2, 0x6800_0100, 0x0000_0000),
        // Only reserved bits 14:12.
        (3, 0x0000_7000, 0x0000_0000),
    ];
    for (x, value, _) in writes {
        fx.w(crr(x), value);
    }
    for (x, _, want) in writes {
        fx.is(crr(x), &format!("CRR{x}"), want);
    }
}

#[test]
fn icache_022_crr_locked_while_enabled() {
    let mut fx = Fx::new("ICACHE-022-crr-address-lock");
    // BASEADDR = 0xA5, RSIZE = 3, REMAPADDR = 0x2AA.
    fx.w(crr(2), 0x02AA_06A5);
    fx.is(crr(2), "accepted at EN = 0", 0x02AA_06A5);
    fx.w(CR, WAYSEL | EN);
    // BASEADDR = 0x5A, REMAPADDR = 0x155 (plus REN and RSIZE, which this test does not pin).
    fx.w(crr(2), 0x0155_8A5A);
    let got = fx.r(crr(2));
    assert_eq!(
        got & 0x07FF_00FF,
        0x02AA_00A5,
        "ICACHE-022-crr-address-lock: BASEADDR/REMAPADDR unchanged while EN = 1, got {got:#010x}"
    );
    fx.w(CR, WAYSEL);
    fx.w(crr(2), 0x0155_8A5A);
    fx.is(crr(2), "accepted again at EN = 0", 0x0155_8A5A);
}

#[test]
fn icache_024_unmapped_offsets() {
    let mut fx = Fx::new("ICACHE-024-unmodeled-offsets");
    let mut want: Vec<Warning> = Vec::new();
    for offset in [0x18_u32, 0x1C, 0x30, 0x3FC] {
        fx.w(offset, 0xFFFF_FFFF);
        want.push(Warning::Unmapped { offset });
        assert_eq!(
            fx.warnings(),
            want,
            "ICACHE-024-unmodeled-offsets: one warning for the write to {offset:#x}"
        );
        fx.is(offset, "unmapped offset", 0);
        want.push(Warning::Unmapped { offset });
        assert_eq!(
            fx.warnings(),
            want,
            "ICACHE-024-unmodeled-offsets: one warning for the read of {offset:#x}"
        );
    }
    fx.is(CR, "CR untouched by the other writes", CR_RESET);
}
