//! GPDMA-001-register-window..GPDMA-011-request-indexing: windows, interrupt lines, register layout, masks, access sizes, reset values, reset input, clock and
//! request indexing (crates/sim-periph-stm32/spec/gpdma/tests.md "Layout, access, reset").

use crate::fixture::*;
use sim_periph::Reset;
use sim_periph_stm32::u585::{GPDMA1, SEC_GPDMA1};

/// The channel registers of channel `x` with the writable mask of each (GPDMA-005-reserved-writable-masks).
fn masks(x: u32) -> Vec<(u32, u32)> {
    let hi = x >= 12;
    let mut v = vec![
        (ch(x, LBAR), 0xFFFF_0000),
        (ch(x, TR1), 0x4FFB_7BFB),
        (ch(x, TR2), 0xC33F_CE7F),
        (ch(x, BR1), if hi { 0xF7FF_FFFF } else { 0x0000_FFFF }),
        (ch(x, SAR), 0xFFFF_FFFF),
        (ch(x, DAR), 0xFFFF_FFFF),
        (ch(x, LLR), if hi { 0xFE01_FFFC } else { 0xF801_FFFC }),
    ];
    if hi {
        v.push((ch(x, TR3), 0x1FFF_1FFF));
        v.push((ch(x, BR2), 0xFFFF_FFFF));
    }
    v
}

#[test]
fn gpdma_001_window() {
    // The machine part (the same registers through both aliases) is in DEFERRED.md; here: the SVD windows of the
    // block and the registers at their offsets, with a transfer as the anchor.
    let mut fx = Fx::new("GPDMA-001-register-window");
    assert_eq!(
        GPDMA1.base.get(),
        0x4002_0000,
        "GPDMA-001-register-window: base"
    );
    assert_eq!(GPDMA1.size, 0x1000, "GPDMA-001-register-window: size");
    assert_eq!(
        SEC_GPDMA1.base.get(),
        0x5002_0000,
        "GPDMA-001-register-window: secure alias"
    );
    assert_eq!(
        SEC_GPDMA1.size, 0x1000,
        "GPDMA-001-register-window: secure alias size"
    );
    fx.is(0x60, 1);
    fx.w(0x9C, 0x1234_5678);
    fx.is(0x9C, 0x1234_5678);
    fx.m2m(1, 1, 10);
    fx.at(12);
    fx.irq_is(1, &[(12, true)]);
}

#[test]
fn gpdma_002_irq_per_channel() {
    for x in [0_u32, 7, 8, 15] {
        let mut fx = Fx::new("GPDMA-002-channel-interrupts");
        fx.m2m(x, 1, 10);
        fx.at(13);
        for y in 0..16 {
            if y == x as usize {
                fx.irq_is(y, &[(12, true)]);
            } else {
                fx.irq_quiet(y);
            }
        }
    }
}

#[test]
fn gpdma_003_global_offsets() {
    let mut fx = Fx::new("GPDMA-003-global-offsets");
    fx.at(1);
    fx.w(0x04, 0xA5A5);
    fx.is(0x04, 0xA5A5);
    fx.m2m_cfg(0, 1);
    fx.at(10);
    fx.w(ch(0, CR), 0x101);
    fx.at(12);
    fx.is(0x0C, 1);
    fx.is(0x00, 0);
    fx.is(0x08, 0);
    fx.is(0x10, 0);
}

/// A value inside `mask` that is unique per (channel, register index).
fn unique(x: u32, k: u32, mask: u32) -> u32 {
    0x0101_0101_u32.wrapping_mul(1 + 7 * x + 3 * k) & mask
}

#[test]
fn gpdma_004_channel_offsets() {
    let mut fx = Fx::new("GPDMA-004-channel-offsets");
    let mut want: Vec<(u32, u32)> = Vec::new();
    for x in 0..16 {
        for (k, &(off, mask)) in masks(x).iter().enumerate() {
            let v = unique(x, n32(k), mask);
            assert_ne!(v, 0, "test bug: value of C{x} register {off:#x}");
            fx.w(off, v);
            want.push((off, v));
        }
    }
    for x in 0..16 {
        fx.is(ch(x, SR), 1);
        fx.is(ch(x, CR), 0);
        fx.is(ch(x, FCR), 0);
    }
    for &(off, v) in &want {
        fx.is(off, v);
    }
    // The documented offsets of channel 0 and 12 spelled out (RM0456 r7 §17.8, Table 135).
    assert_eq!(
        [LBAR, TR1, TR2, BR1, SAR, DAR, LLR].map(|o| ch(0, o)),
        [0x50, 0x90, 0x94, 0x98, 0x9C, 0xA0, 0xCC],
        "GPDMA-004-channel-offsets: offsets of channel 0"
    );
    assert_eq!(
        [ch(12, TR3), ch(12, BR2)],
        [0x6A4, 0x6A8],
        "GPDMA-004-channel-offsets: offsets of channel 12"
    );
    fx.anchor();
}

#[test]
fn gpdma_005_masks() {
    let mut fx = Fx::new("GPDMA-005-reserved-writable-masks");
    for (off, mask) in masks(0).into_iter().chain(masks(12)) {
        fx.w(off, 0xFFFF_FFFF);
        fx.is(off, mask);
    }
    fx.w(PRIVCFGR, 0xFFFF_FFFF);
    fx.is(PRIVCFGR, 0x0000_FFFF);
    fx.w(ch(0, CR), 0xFFFF_FFFC);
    fx.is(ch(0, CR), 0x00C3_7F04);
    for off in [0x14, 0x4C, 0x54, 0x58, 0xA4, 0xA8, 0x60C, 0x850, 0xFFC] {
        fx.w(off, 0xFFFF_FFFF);
        fx.is(off, 0);
    }
    fx.is(ch(0, SR), 1);
    fx.anchor();
}

#[test]
fn gpdma_006_subword() {
    let mut fx = Fx::new("GPDMA-006-byte-lane-access");
    let before = fx.nwarn();
    fx.w8(0x9D, 0xAB);
    fx.is(0x9C, 0x0000_AB00);
    fx.w16(0x9E, 0x1234);
    fx.is(0x9C, 0x1234_AB00);
    let b = fx.r8(0x9F);
    fx.value_is("byte read 0x9F", b, 0x12);
    let h = fx.r16(0x9C);
    fx.value_is("half-word read 0x9C", h, 0xAB00);
    fx.new_warnings(
        before,
        0,
        "four sub-word accesses (no warning on a byte lane)",
    );
    fx.anchor();
}

#[test]
fn gpdma_007_readonly_writeonly() {
    let mut fx = Fx::new("GPDMA-007-fcr-misr-access");
    fx.w(ch(0, FCR), 0x7F00);
    fx.is(ch(0, FCR), 0);
    fx.w(ch(0, SR), 0);
    fx.is(ch(0, SR), 1);
    fx.m2m(0, 1, 10);
    fx.at(20);
    fx.w(ch(0, SR), 0);
    fx.is(ch(0, SR), 0x301);
    fx.w(MISR, 0);
    fx.is(MISR, 1);
}

#[test]
fn gpdma_008_reset_values() {
    let mut fx = Fx::new("GPDMA-008-reset-values");
    for off in [SECCFGR, PRIVCFGR, RCFGLOCKR, MISR, SMISR] {
        fx.is(off, 0);
    }
    for x in 0..16 {
        fx.is(ch(x, SR), 1);
        for reg in [LBAR, FCR, CR, TR1, TR2, BR1, SAR, DAR, LLR] {
            fx.is(ch(x, reg), 0);
        }
        if x >= 12 {
            fx.is(ch(x, TR3), 0);
            fx.is(ch(x, BR2), 0);
        }
    }
    fx.anchor();
}

#[test]
fn gpdma_009_reset_input() {
    let mut fx = Fx::new("GPDMA-009-reset-input");
    fx.m2m(0, 8, 10);
    fx.at_ps(c(13) + 125_000);
    fx.reset(Reset::Asserted);
    fx.at(20);
    fx.reset(Reset::Released);
    fx.is(ch(0, SR), 1);
    for reg in [CR, TR1, TR2, BR1, SAR, DAR, LLR] {
        fx.is(ch(0, reg), 0);
    }
    fx.at(100);
    fx.acc_is(
        "up to the reset, nothing after",
        &[rd(11, S), wr(12, D, 0xA000_0000), rd(13, S + 4)],
    );
    fx.irq_quiet(0);
}

#[test]
fn gpdma_010_clock() {
    // Clock off after W@12, on at @50.
    let mut fx = Fx::new("GPDMA-010-clock-off");
    fx.m2m(0, 4, 10);
    fx.at(12);
    fx.clock(None);
    fx.at(50);
    fx.clock(Some(mhz(4)));
    fx.at(60);
    fx.acc_is(
        "clock off @12..@50",
        &[
            rd(11, S),
            wr(12, D, 0xA000_0000),
            rd(51, S + 4),
            wr(52, D + 4, 0xA000_0001),
            rd(53, S + 8),
            wr(54, D + 8, 0xA000_0002),
            rd(55, S + 12),
            wr(56, D + 12, 0xA000_0003),
        ],
    );
    fx.irq_is(0, &[(56, true)]);

    // Rate change: 8 MHz from @12, the remaining six accesses at 3.125, 3.25, .., 3.75 us.
    let mut fx = Fx::new("GPDMA-010-clock-off");
    fx.m2m(0, 4, 10);
    fx.at(12);
    fx.clock(Some(mhz(8)));
    fx.at_ps(5_000_000);
    let t = |k: u64| 3_125_000 + 125_000 * k;
    fx.acc_is(
        "8 MHz from @12",
        &[
            rd(11, S),
            wr(12, D, 0xA000_0000),
            rd_ps(t(0), S + 4, 4),
            wr_ps(t(1), D + 4, 4, 0xA000_0001),
            rd_ps(t(2), S + 8, 4),
            wr_ps(t(3), D + 8, 4, 0xA000_0002),
            rd_ps(t(4), S + 12, 4),
            wr_ps(t(5), D + 12, 4, 0xA000_0003),
        ],
    );
}

#[test]
fn gpdma_011_request_index() {
    // Channel 3: REQSEL 24, bytes, one byte; line 25 does nothing, line 24 starts the read at the next slot.
    let mut fx = Fx::new("GPDMA-011-request-indexing");
    fx.at(1);
    fx.w(ch(3, TR1), 0);
    fx.w(ch(3, TR2), 24);
    fx.w(ch(3, BR1), 1);
    fx.w(ch(3, SAR), S);
    fx.w(ch(3, DAR), D);
    fx.at(10);
    fx.w(ch(3, CR), 0x101);
    fx.at(20);
    fx.req(25, true);
    fx.at(40);
    fx.no_acc("line 25 is not REQSEL 24");
    fx.req(24, true);
    fx.at(43);
    fx.acc_is(
        "line 24 at @40",
        &[rds(41, S, 1), wrs(42, D, 1, u32::from(src_byte(S)))],
    );

    // Channel 4: REQSEL 125 is the last line.
    let mut fx = Fx::new("GPDMA-011-request-indexing");
    fx.at(1);
    fx.w(ch(4, TR1), 0);
    fx.w(ch(4, TR2), 125);
    fx.w(ch(4, BR1), 1);
    fx.w(ch(4, SAR), S);
    fx.w(ch(4, DAR), D);
    fx.at(10);
    fx.w(ch(4, CR), 0x101);
    fx.at(20);
    fx.req(125, true);
    fx.at(23);
    fx.acc_is(
        "line 125 at @20",
        &[rds(21, S, 1), wrs(22, D, 1, u32::from(src_byte(S)))],
    );
}
