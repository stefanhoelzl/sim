//! GPDMA-020-lbar-storage..GPDMA-031-fcr-clear-flags: the channel registers (crates/sim-periph-stm32/spec/gpdma/tests.md "Channel registers").

use crate::fixture::*;

#[test]
fn gpdma_020_lbar() {
    let mut fx = Fx::new("GPDMA-020-lbar-storage");
    fx.w(ch(0, LBAR), 0xFFFF_FFFF);
    fx.is(ch(0, LBAR), 0xFFFF_0000);
    fx.anchor();
}

#[test]
fn gpdma_021_cr_fields() {
    let mut fx = Fx::new("GPDMA-021-cr-fields");
    fx.w(ch(0, CR), 0x00C3_7F04);
    fx.is(ch(0, CR), 0x00C3_7F04);
    // RESET reads 0 and clears SUSP (and EN, which was 0).
    fx.w(ch(0, CR), 0x00C3_7F06);
    fx.is(ch(0, CR), 0x00C3_7F00);
}

#[test]
fn gpdma_022_prio_locked() {
    let mut fx = Fx::new("GPDMA-022-cr-locked-fields");
    fx.at(1);
    fx.w(ch(0, CR), 0x0040_0000);
    fx.tdma_cfg(0, 2);
    fx.at(10);
    fx.w(ch(0, CR), 0x0040_0101);
    fx.at(20);
    let before = fx.nwarn();
    fx.w(ch(0, CR), 0x00C0_0101);
    fx.is(ch(0, CR), 0x0040_0101);
    fx.new_warnings(
        before,
        1,
        "a write that would change PRIO of the enabled channel",
    );
    fx.at(21);
    let before = fx.nwarn();
    fx.w(ch(0, CR), 0x0040_0301);
    fx.is(ch(0, CR), 0x0040_0301);
    fx.new_warnings(before, 0, "a write that stores HTIE and keeps PRIO");
}

#[test]
fn gpdma_023_readonly_while_enabled() {
    let mut fx = Fx::new("GPDMA-023-config-locked-while-enabled");
    fx.at(1);
    fx.tdma_cfg(0, 2);
    fx.tdma_cfg(12, 2);
    fx.w(ch(12, TR2), 0x43D);
    fx.at(10);
    fx.w_all(&[(ch(0, CR), 0x101), (ch(12, CR), 0x101)]);
    fx.at(20);
    let before = fx.nwarn();
    let changes = [
        (ch(0, LBAR), 0x0001_0000, 0),
        (ch(0, TR1), 0x0002_0002, 0x0002_000A),
        (ch(0, TR2), 0x0000_043D, 0x43C),
        (ch(0, BR1), 0x10, 8),
        (ch(0, SAR), S + 4, S),
        (ch(0, DAR), D + 4, BSRR),
        (ch(0, LLR), 0x0000_0100, 0),
    ];
    for &(off, value, kept) in &changes {
        fx.w(off, value);
        fx.is(off, kept);
    }
    fx.new_warnings(
        before,
        7,
        "seven changing writes to registers read-only while EN = 1",
    );
    // The same value is silent.
    let before = fx.nwarn();
    fx.w(ch(0, SAR), S);
    fx.new_warnings(before, 0, "a write of the current SAR");
    // Channel 12: TR3 and BR2.
    let before = fx.nwarn();
    fx.w(ch(12, TR3), 0x0000_0004);
    fx.is(ch(12, TR3), 0);
    fx.w(ch(12, BR2), 0x0000_0008);
    fx.is(ch(12, BR2), 0);
    fx.new_warnings(
        before,
        2,
        "changing writes to TR3 and BR2 of the enabled channel 12",
    );

    // Positive: once a transfer is complete (EN = 0) a TR1 write is accepted.
    let mut fx = Fx::new("GPDMA-023-config-locked-while-enabled");
    fx.m2m(1, 1, 10);
    fx.at(20);
    fx.irq_is(1, &[(12, true)]);
    let before = fx.nwarn();
    fx.w(ch(1, TR1), 0x0001_0001);
    fx.is(ch(1, TR1), 0x0001_0001);
    fx.new_warnings(before, 0, "a TR1 write of the disabled channel");
}

#[test]
fn gpdma_024_ie_writable() {
    let mut fx = Fx::new("GPDMA-024-interrupt-enable-writes");
    fx.tdma(0, 2, 10);
    fx.at(20);
    let before = fx.nwarn();
    fx.w(ch(0, CR), 0x0000_7F01);
    fx.is(ch(0, CR), 0x0000_7F01);
    fx.new_warnings(before, 0, "enables written while EN = 1");

    // A single write from idle stores TCIE and starts the transfer.
    let mut fx = Fx::new("GPDMA-024-interrupt-enable-writes");
    fx.m2m(0, 1, 10);
    fx.is(ch(0, CR), 0x101);
    fx.at(13);
    fx.irq_is(0, &[(12, true)]);
}

#[test]
fn gpdma_025_tr1() {
    let mut fx = Fx::new("GPDMA-025-tr1-fields");
    fx.w(ch(0, TR1), 0xFFFF_FFFF);
    fx.is(ch(0, TR1), 0x4FFB_7BFB);
    fx.anchor();
}

#[test]
fn gpdma_026_tr2() {
    let mut fx = Fx::new("GPDMA-026-tr2-fields");
    fx.w(ch(0, TR2), 0xFFFF_FFFF);
    fx.is(ch(0, TR2), 0xC33F_CE7F);
    fx.anchor();
}

#[test]
fn gpdma_027_br1_tr3_br2() {
    let mut fx = Fx::new("GPDMA-027-br1-fields");
    fx.w(ch(0, BR1), 0xFFFF_FFFF);
    fx.is(ch(0, BR1), 0x0000_FFFF);
    fx.w(ch(12, BR1), 0xFFFF_FFFF);
    fx.is(ch(12, BR1), 0xF7FF_FFFF);
    fx.w(ch(12, TR3), 0xFFFF_FFFF);
    fx.is(ch(12, TR3), 0x1FFF_1FFF);
    fx.w(ch(12, BR2), 0xFFFF_FFFF);
    fx.is(ch(12, BR2), 0xFFFF_FFFF);
    fx.anchor();
}

#[test]
fn gpdma_028_llr() {
    let mut fx = Fx::new("GPDMA-028-llr-fields");
    fx.w(ch(0, LLR), 0xFFFF_FFFF);
    fx.is(ch(0, LLR), 0xF801_FFFC);
    fx.w(ch(12, LLR), 0xFFFF_FFFF);
    fx.is(ch(12, LLR), 0xFE01_FFFC);
    fx.anchor();
}

#[test]
fn gpdma_029_sar_dar() {
    let mut fx = Fx::new("GPDMA-029-sar-dar-storage");
    for v in [0x1234_5678, 0xFFFF_FFFF] {
        fx.w(ch(0, SAR), v);
        fx.is(ch(0, SAR), v);
        fx.w(ch(0, DAR), v);
        fx.is(ch(0, DAR), v);
    }
    fx.anchor();
}

#[test]
fn gpdma_030_sr_fifol() {
    // Word items on channel 1: one prefetched item after the first beat.
    let mut fx = Fx::new("GPDMA-030-sr-flags");
    fx.tdma(1, 3, 10);
    fx.ackdrop(60);
    fx.at(20);
    fx.req(60, true);
    fx.at(30);
    fx.is(ch(1, SR), 0x0001_0000);

    // Byte items on channel 2 (gpdma_051): the FIFO is full at four bytes.
    let mut fx = Fx::new("GPDMA-030-sr-flags");
    fx.bytes_dreq(2);
    fx.ackdrop(25);
    fx.at(20);
    fx.req(25, true);
    fx.at(30);
    fx.is(ch(2, SR), 0x0004_0000);
}

#[test]
fn gpdma_031_fcr() {
    let mut fx = Fx::new("GPDMA-031-fcr-clear-flags");
    fx.at(1);
    fx.m2m_cfg(0, 1);
    fx.at(10);
    fx.w(ch(0, CR), 0x301);
    fx.at(12);
    fx.is(ch(0, SR), 0x301);
    fx.at(13);
    fx.w(ch(0, FCR), 0);
    fx.is(ch(0, SR), 0x301);
    fx.at(14);
    fx.w(ch(0, FCR), 0x100);
    fx.is(ch(0, SR), 0x201);
    fx.irq_level(0, true);
    fx.at(15);
    fx.w(ch(0, FCR), 0x7F00);
    fx.is(ch(0, SR), 0x001);
    fx.irq_is(0, &[(12, true), (15, false)]);
}
