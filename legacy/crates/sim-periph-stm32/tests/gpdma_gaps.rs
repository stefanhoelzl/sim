//! GPDMA-096-destination-bus-error, gap decision G-GPDMA-12 (specs on branch `spec` d2a6272, crates/sim-periph-stm32/spec/gpdma/conflicts.md): a refused
//! destination write ends the transfer at the error instant, and the FIFO is cleared at that instant (FIFOL = 0), by
//! analogy with the other ends of a transfer (completion, channel reset; G-GPDMA-8) [RM0456 r7 §17.4.16 p.728]. A
//! test binary of its own because the files of tests/gpdma/ are frozen; it reuses their fixture.

#[path = "gpdma/fixture.rs"]
#[expect(
    dead_code,
    reason = "shared fixture of the gpdma test binary; this binary uses a part of it"
)]
mod fixture;

use fixture::*;

/// FIFOL field of `CxSR` (bits 31:16 read as the FIFO level; RM0456 r7 §17.8.6, SVD GPDMA.C0SR.FIFOL).
const FIFOL_MASK: u32 = 0xFFFF_0000;

/// Memory-to-memory, word 1 destination unmapped: the word read at @13 sits in the FIFO until the write at @14 is
/// refused; at @14 (the error instant) DTEF and IDLEF are set and FIFOL = 0.
#[test]
fn gpdma_096_write_error_fifo_cleared_m2m() {
    let mut fx = Fx::new("GPDMA-096-destination-bus-error (G-GPDMA-12, m2m)");
    fx.unmap(D + 4, D + 8);
    fx.at(1);
    fx.m2m_cfg(0, 4);
    fx.at(10);
    fx.w(ch(0, CR), 0x401);
    fx.at(13);
    // Positive anchor: before the refusal the read item is in the FIFO (FIFOL = 1 after R@13, GPDMA-030-sr-flags).
    let sr = fx.r(ch(0, SR));
    fx.value_is("SR at @13 (one prefetched item)", sr, 0x0001_0000);
    fx.at(14);
    let sr = fx.r(ch(0, SR));
    fx.bits_are(
        "DTEF and IDLEF at the error instant",
        sr,
        DTEF | IDLEF,
        DTEF | IDLEF,
    );
    fx.bits_are("FIFOL = 0 at the error instant", sr, FIFOL_MASK, 0);
    fx.value_is("whole SR at @14", sr, 0x0000_0401);
    fx.at(100);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("FIFOL stays 0", sr, FIFOL_MASK, 0);
    fx.bits_are("DTEF still set", sr, DTEF, DTEF);
}

/// Hardware request (bench `tdma`), BSRR refused: the item read at @21 is in the FIFO at @21 and gone at the error
/// instant @22.
#[test]
fn gpdma_096_write_error_fifo_cleared_dreq() {
    let mut fx = Fx::new("GPDMA-096-destination-bus-error (G-GPDMA-12, DREQ)");
    fx.unmap(BSRR, BSRR + 4);
    fx.tdma(1, 3, 10);
    fx.ackdrop(60);
    fx.at(20);
    fx.req(60, true);
    fx.at(21);
    let sr = fx.r(ch(1, SR));
    fx.value_is("SR at @21 (one prefetched item)", sr, 0x0001_0000);
    fx.at(22);
    let sr = fx.r(ch(1, SR));
    fx.bits_are("DTEF at the error instant", sr, DTEF | IDLEF, DTEF | IDLEF);
    fx.bits_are("FIFOL = 0 at the error instant", sr, FIFOL_MASK, 0);
    fx.no_ack();
}
