//! Register access rules: the fields only a disabled USART accepts, the clear register, the reset to the values of
//! a disabled USART, the DMA lock-out of erratum 2.21.2 and the warnings.

use super::isr::CTS;
use super::{Dmat, Feature, Model, UsartWarning, isr_reset};
use sim_periph::model::Effects;

/// The write of `written` to a field that holds `old`: `store` stores it only if the two differ, so a field that
/// keeps its value isn't opened for a store.
pub(super) fn store_changed<T: Copy + PartialEq>(old: T, written: T, store: impl FnOnce(T)) {
    if written != old {
        store(written);
    }
}

/// The check of one register write for the fields only a disabled USART accepts
/// (USART-012-ue-protected-fields): while `UE` was 1 before the write, such a field keeps its value, and
/// [`Protected::finish`] reports a write that would have changed one, once per write however many fields it
/// refused (P1).
#[must_use = "`finish` reports a refused write"]
pub(super) struct Protected {
    ue: bool,
    refused: bool,
}

impl Protected {
    /// The check of a write with `UE` = `ue` before it.
    pub(super) const fn new(ue: bool) -> Self {
        Self { ue, refused: false }
    }

    /// The write of `written` to a field only a disabled USART accepts, which holds `old`: a change is stored
    /// through `store` while `UE` was 0, and refused while it was 1 (the field keeps `old`).
    pub(super) fn keep<T: Copy + PartialEq>(&mut self, old: T, written: T, store: impl FnOnce(T)) {
        if written == old {
            return;
        }
        if self.ue {
            self.refused = true;
        } else {
            store(written);
        }
    }

    /// Ends the write: a refused change is reported.
    pub(super) fn finish(self, fx: &mut Effects) {
        if self.refused {
            fx.warn(UsartWarning::ProtectedWhileEnabled);
        }
    }
}

/// `ICR` bits that clear the `ISR` flag at the same bit position (PECF, FECF, NECF, ORECF, IDLECF, TCCF, LBDCF,
/// CTSCF, RTOCF, EOBCF, UDRCF, CMCF) [RM0456 r7 §66.8.12 pp.2839-2840].
const ICR_SAME_POSITION: u32 = 0x0002_3B5F;

/// `ICR.TXFECF`: clears TXFE (bit 23 of `ISR`), which the model keeps as an event flag.
const TXFECF: u32 = 1 << 5;

/// `ICR.TCBGTCF`: clears TCBGT (bit 25 of `ISR`).
const TCBGTCF: u32 = 1 << 7;

/// The `ISR` flags a write of `icr` to `ICR` clears (TXFE: see [`Model::icr_written_txfe`]).
pub(super) const fn icr_clears(icr: u32) -> u32 {
    icr & ICR_SAME_POSITION | (icr & TCBGTCF) << 18
}

impl Model {
    /// `ICR.TXFECF` was written 1: TXFE stays 0 until the TXFIFO empties again (P13).
    pub(super) fn icr_written_txfe(&mut self, icr: u32) {
        *self.txfe &= icr & TXFECF == 0;
    }

    /// `UE` went 0 → 1: the configuration is in use from now on. Settings the model does not carry through the
    /// `uart.md` line interface are reported (U4: TXINV, RXINV, SWAP; a parity bit before the data bits with
    /// MSBFIRST), as are the values the manual excludes and the model takes as given (P9, P10) and the reserved
    /// FIFO thresholds.
    pub(super) fn apply_config(&self, fx: &mut Effects) {
        let cfg = self.cfg();
        let fifo = self.fifoen();
        let brr_bit3 = self.brr() & 8 != 0;
        let checks = [
            (self.word_length_11(), UsartWarning::WordLength11),
            (
                cfg.over8 && (brr_bit3 || cfg.tbit < 8),
                UsartWarning::Over8BrrAsGiven,
            ),
            (self.txinv(), UsartWarning::TxinvNotModeled),
            (self.rxinv(), UsartWarning::RxinvNotModeled),
            (self.swap(), UsartWarning::SwapNotModeled),
            (
                cfg.order.msb_first && cfg.pce,
                UsartWarning::MsbfirstParityAfterData,
            ),
            (fifo && self.txftcfg() > 5, UsartWarning::TxftcfgReserved),
            (fifo && self.rxftcfg() > 5, UsartWarning::RxftcfgReserved),
            (self.scen(), UsartWarning::ScenPartlyModeled),
        ];
        for (hit, what) in checks {
            if hit {
                fx.warn(what);
            }
        }
    }

    /// `UE` went 1 → 0: the prescaler and the outputs stop, ongoing transmission and reception are discarded and
    /// every `ISR` flag but CTS returns to its reset value; the other registers keep theirs [RM0456 r7 §66.8.1
    /// bit 0 p.2809; crates/sim-periph-stm32/spec/usart/spec.md USART-017-ue-clear-stops,
    /// USART-018-ue-clear-isr-reset].
    pub(super) fn stop(&mut self) {
        self.tx_stop();
        self.rx_stop();
        let cts = *self.isr_stored & CTS;
        *self.isr_stored = isr_reset(*self.smartcard) | cts;
        *self.rdr_value = 0;
    }

    /// Follows `DMAT` for erratum 2.21.2 [ES0499 r12 §2.21.2 p.33]: clearing it while `UE` = 1 after it was 1
    /// since `UE` was set locks `usart_tx_dma` out until `UE` is cleared (parameter `erratum_2_21_2`,
    /// USART-116-dmat-clear-erratum). The history moves only where `UE` or `DMAT` changes: a `CR1` write that
    /// changes `UE` and a `CR3` write that changes `DMAT` call it, and with both unchanged it would keep the state
    /// it left (every arm's result is its own fixed point), as after a reset (`UE` = 0, `Fresh`).
    pub(super) fn dmat_track(&mut self, fx: &mut Effects) {
        let erratum = *self.erratum_2_21_2 == Feature::Present;
        *self.dmat_state = match (self.ue(), *self.dmat_state, self.dmat()) {
            (false, _, _) => Dmat::Fresh,
            (true, Dmat::Fresh, true) => Dmat::Armed,
            (true, Dmat::Armed, false) if erratum => {
                fx.warn(UsartWarning::DmatClearedWhileEnabled);
                Dmat::Locked
            }
            (_, state, _) => state,
        };
    }
}
