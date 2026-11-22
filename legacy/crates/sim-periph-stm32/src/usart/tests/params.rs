//! The description's parameters: the errata 2.21.2 and 2.21.7, each on and off, and the UART's `ISR` reset value
//! without the smartcard mode.

use super::*;
use crate::usart::Feature;

const DMAT: u32 = 1 << 7;
const ONEBIT: u32 = 1 << 11;

/// A running transmitter (`TE`, `UE`) of a USART1 with erratum 2.21.2 `erratum`.
fn transmitter(erratum: Feature) -> Rig {
    let mut h = running_from(Usart::usart().erratum_2_21_2(erratum));
    h.w(CR1, TE | UE);
    h
}

/// The transmit DMA request now.
fn dma_tx(h: &Rig) -> DmaRequest {
    let partner = h.h.partner(&h.dma_tx);
    h.h.output(partner.input())
}

/// `DMAT` set, cleared and set again while `UE` = 1: with erratum 2.21.2 the request stays off until `UE` is
/// cleared, with a warning (USART-116-dmat-clear-erratum); without it, it comes back (USART-087-tx-dma-request).
#[test]
fn erratum_2_21_2_locks_the_transmit_request_after_a_dmat_clear() {
    for (erratum, back) in [(Feature::Present, false), (Feature::Absent, true)] {
        let mut h = transmitter(erratum);
        h.w(CR3, DMAT);
        assert_eq!(
            dma_tx(&h),
            DmaRequest::from(Level::High),
            "{erratum:?}: TXE"
        );
        h.w(CR3, 0);
        assert_eq!(dma_tx(&h), DmaRequest::from(Level::Low));
        h.w(CR3, DMAT);
        assert_eq!(
            dma_tx(&h) == DmaRequest::from(Level::High),
            back,
            "{erratum:?}"
        );
        assert_eq!(h.warned(UsartWarning::DmatClearedWhileEnabled), !back);
        h.w(CR1, 0);
        h.w(CR1, TE | UE);
        assert_eq!(
            dma_tx(&h),
            DmaRequest::from(Level::High),
            "{erratum:?}: UE cleared"
        );
    }
}

/// The `DMAT` history of erratum 2.21.2 moves only where `UE` or `DMAT` changes: a `CR1` write that keeps `UE`
/// and a `CR3` write that keeps `DMAT` leave it, so a later clear still locks the request out, and the lock holds
/// over such writes until `UE` is cleared (USART-116-dmat-clear-erratum).
#[test]
fn the_dmat_history_moves_only_with_ue_and_dmat() {
    const EIE: u32 = 1;
    const TXEIE: u32 = 1 << 7;
    let mut h = transmitter(Feature::Present);
    h.w(CR3, DMAT);
    h.w(CR1, TE | UE | TXEIE);
    h.w(CR3, DMAT | EIE);
    h.w(CR3, EIE);
    assert_eq!(h.count(UsartWarning::DmatClearedWhileEnabled), 1, "armed");
    h.w(CR1, TE | UE);
    h.w(CR3, DMAT | EIE);
    assert_eq!(dma_tx(&h), DmaRequest::from(Level::Low), "locked");
    assert_eq!(h.count(UsartWarning::DmatClearedWhileEnabled), 1);
}

/// Erratum 2.21.7 (NE on start-bit noise with `ONEBIT`) changes nothing in v1: a `Symbol` carries no noise, so a
/// character is received without NE with the erratum on and off.
#[test]
fn erratum_2_21_7_on_and_off_receive_alike() {
    for erratum in [Feature::Present, Feature::Absent] {
        let mut h = running_from(Usart::usart().erratum_2_21_7(erratum));
        h.w(CR3, ONEBIT);
        h.w(CR1, RE | UE);
        deliver(&mut h, 1880, ch(0x5A));
        h.advance_to(t(1800 + 1540));
        assert_eq!(h.r(ISR) & (isr::RXNE | isr::NE), isr::RXNE, "{erratum:?}");
        assert_eq!(h.r(RDR), 0x5A);
    }
}

/// A UART4/5 has no smartcard mode: its `ISR` resets without TCBGT (USART-008-isr-reset-uart), also after a
/// `UE` clear.
#[test]
fn a_uart_resets_isr_without_tcbgt() {
    let mut h = running_from(Usart::uart());
    assert_eq!(h.r(ISR), 0x0080_00C0);
    h.w(CR1, UE);
    h.w(CR1, 0);
    assert_eq!(h.r(ISR), 0x0080_00C0);
}
