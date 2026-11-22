//! `ISR`: the flags, the interrupt line and the DMA request lines computed from them.
//!
//! The event flags (PE, FE, ORE, TC, CMF, TCBGT) live in the stored flags (`isr_stored`, the `ISR` fields are
//! read-only); IDLE and RTOF are set by the passing of time and live as the kernel-clock count they are set from
//! (`timed`), BUSY as the count the start bit is validated at (`rx`); the others follow the state of the
//! transmitter, the receiver and the registers. [`Model::isr_timeline`] merges them: the value `ISR` reads over
//! time; the interrupt line and the DMA requests use the flags at hand [RM0456 r7 §66.8.10 pp.2828-2834].

use super::{Dmat, Model};
use sim_periph::Level;
use sim_periph::model::Effects;
use sim_periph::time::{Step, Timeline, TimelineExt};

pub(super) const PE: u32 = 1 << 0;
pub(super) const FE: u32 = 1 << 1;
pub(super) const NE: u32 = 1 << 2;
pub(super) const ORE: u32 = 1 << 3;
pub(super) const IDLE: u32 = 1 << 4;
pub(super) const RXNE: u32 = 1 << 5;
pub(super) const TC: u32 = 1 << 6;
pub(super) const TXE: u32 = 1 << 7;
pub(super) const LBDF: u32 = 1 << 8;
pub(super) const CTSIF: u32 = 1 << 9;
pub(super) const CTS: u32 = 1 << 10;
pub(super) const RTOF: u32 = 1 << 11;
pub(super) const EOBF: u32 = 1 << 12;
pub(super) const UDR: u32 = 1 << 13;
pub(super) const BUSY: u32 = 1 << 16;
pub(super) const CMF: u32 = 1 << 17;
const SBKF: u32 = 1 << 18;
const TEACK: u32 = 1 << 21;
const REACK: u32 = 1 << 22;
pub(super) const TXFE: u32 = 1 << 23;
pub(super) const RXFF: u32 = 1 << 24;
pub(super) const TCBGT: u32 = 1 << 25;
pub(super) const RXFT: u32 = 1 << 26;
pub(super) const TXFT: u32 = 1 << 27;

/// The bits `ISR` computes from the state instead of storing them.
const DERIVED: u32 = RXNE | TXE | BUSY | SBKF | TEACK | REACK | TXFE | RXFF | RXFT | TXFT;

/// The entries of the TXFIFO [RM0456 r7 Table 674 p.2758].
pub(super) const TX_DEPTH: usize = 8;
/// The unread characters the receive side holds with the RXFIFO enabled: the 8 RXFIFO entries and `RDR`
/// [RM0456 r7 §66.8.10 bit 24 p.2829].
pub(super) const RX_DEPTH: usize = 9;

/// The FIFO thresholds of `TXFTCFG` and `RXFTCFG` (000 → 1, 001 → 2, 010 → 4, 011 → 6, 100 → 7, 101 → 8
/// entries) [RM0456 r7 §66.8.4 p.2818]. The reserved codes 110 and 111 ("must not be used", behavior not given) act
/// as 101, with a warning when the USART is enabled with the FIFO (`apply_config`).
const THRESHOLDS: [usize; 8] = [1, 2, 4, 6, 7, 8, 8, 8];

/// `mask` if `set`, else 0.
pub(super) const fn flag(set: bool, mask: u32) -> u32 {
    if set { mask } else { 0 }
}

/// The entries the transmit side holds at most, with the FIFO (`fifo`) or without it.
const fn tx_capacity(fifo: bool) -> usize {
    if fifo { TX_DEPTH } else { 1 }
}

/// The FIFO threshold of a `TXFTCFG` or `RXFTCFG` code.
fn threshold(code: u8) -> usize {
    THRESHOLDS[usize::from(code & 7)]
}

impl Model {
    /// The value of `ISR` over time: the flags at hand, and BUSY, IDLE and RTOF from the kernel-clock counts they
    /// are set from. Without a reception and a scheduled IDLE or RTOF it is constant.
    pub(super) fn isr_timeline(&self) -> impl Timeline<Value = u32> {
        let base = self.isr_flags(u32::MAX);
        if self.reception.is_none() && !self.idle.is_scheduled() && !self.rtof.is_scheduled() {
            return Step::now(base).right();
        }
        let clock = *self.kernel_clock;
        self.busy_timeline(clock)
            .zip(self.idle.timeline(clock))
            .zip(self.rtof.timeline(clock))
            .map(move |((busy, idle), rtof)| {
                base | flag(busy, BUSY) | flag(idle, IDLE) | flag(rtof, RTOF)
            })
            .left()
    }

    /// The flags of `mask` in the value of `ISR` without BUSY, IDLE and RTOF (which depend on the time): the derived
    /// flags are computed only if `mask` holds one. The interrupt and DMA request outputs read through this, so a
    /// line whose enable bits are clear reads no cell of the derived flags, and a change of those doesn't evaluate
    /// the line again.
    pub(super) fn isr_flags(&self, mask: u32) -> u32 {
        let stored = *self.isr_stored & !DERIVED & mask;
        if mask & DERIVED == 0 {
            stored
        } else {
            stored | self.derived() & mask
        }
    }

    /// Sets the stored `ISR` flags `bits`.
    pub(super) fn set_isr(&mut self, bits: u32) {
        *self.isr_stored |= bits;
    }

    /// Clears the stored `ISR` flags `bits`.
    pub(super) fn clear_isr(&mut self, bits: u32) {
        *self.isr_stored &= !bits;
    }

    /// The entries the transmit side holds at most: 8 with the FIFO, the one `TDR` without it.
    pub(super) fn tx_capacity(&self) -> usize {
        tx_capacity(self.fifoen())
    }

    /// The characters the receive side holds at most: `RDR` alone without the FIFO and with `OVRDIS`, which
    /// bypasses the RXFIFO [RM0456 r7 §66.8.10 bit 3 p.2833]; else `RDR` and the RXFIFO.
    pub(super) fn rx_capacity(&self) -> usize {
        if self.fifoen() && !self.ovrdis() {
            RX_DEPTH
        } else {
            1
        }
    }

    /// The flags that follow the state [RM0456 r7 §66.8.10 pp.2828-2834]: bit 7 is TXE or TXFNF and bit 5 RXNE
    /// or RXFNE, both "an entry is free" / "a character is held"; TXFE is TXE without the FIFO and an event flag
    /// with it (P13, P14); the threshold flags exist with the FIFO only, and TXFT, which an empty queue sets, reads
    /// 0 while `UE` = 0 like every flag of a stopped USART (USART-018-ue-clear-isr-reset).
    fn derived(&self) -> u32 {
        let (ue, fifo) = (self.ue(), self.fifoen());
        // `UE` = 0 holds the flags at their reset values; a value written to `TDR` meanwhile waits unseen
        // (USART-018-ue-clear-isr-reset, P11) [RM0456 r7 §66.8.1 bit 0 p.2809].
        let (tx_len, rx_len) = (if ue { self.txq.len() } else { 0 }, self.rxq.len());
        let txfe = if fifo { *self.txfe || !ue } else { tx_len == 0 };
        let tx_free = TX_DEPTH - tx_len;
        flag(rx_len > 0, RXNE)
            | flag(tx_len < tx_capacity(fifo), TXE)
            | flag(txfe, TXFE)
            | flag(rx_len == RX_DEPTH, RXFF)
            | flag(fifo && rx_len >= threshold(self.rxftcfg()), RXFT)
            | flag(ue && fifo && tx_free >= threshold(self.txftcfg()), TXFT)
            | flag(*self.break_req || self.transmitter.is_break_low(), SBKF)
            | flag(ue && self.te(), TEACK)
            | flag(ue && self.re(), REACK)
    }

    /// The interrupt line: one of the flags is set and its enable bit is [RM0456 r7 §66.7 Table 683
    /// pp.2804-2805] (the sources: [`Model::irq_sources`]).
    pub(super) fn irq_asserted(&self) -> bool {
        self.isr_flags(self.irq_sources()) != 0
    }

    /// `usart_tx_dma`: asserted while `DMAT` is set and a character can be written, unless erratum 2.21.2 locked
    /// it out; deasserted while `UE` is 0 [RM0456 r7 §66.5.20 p.2797, §66.8.1 bit 0 p.2809; ES0499 r12 §2.21.2
    /// p.33]. `DMAT` comes first: with it clear, the request reads no other field, so a `CR1` write leaves the
    /// output's value valid.
    pub(super) fn tx_dma_request(&self) -> bool {
        self.dmat() && self.ue() && *self.dmat_state != Dmat::Locked && self.isr_flags(TXE) != 0
    }

    /// `usart_rx_dma`: asserted while `DMAR` is set and a character is held; with `DDRE` it is masked while an
    /// error flag is set [RM0456 r7 §66.5.20 p.2798, §66.8.4 bit 13 p.2819]. `DMAR` comes first, as `DMAT` in
    /// [`Model::tx_dma_request`].
    pub(super) fn rx_dma_request(&self) -> bool {
        if !(self.dmar() && self.ue()) {
            return false;
        }
        let isr = self.isr_flags(RXNE | PE | FE | NE);
        let masked = self.ddre() && isr & (PE | FE | NE) != 0;
        isr & RXNE != 0 && !masked
    }

    /// The interrupt line over time: high if a flag of `isr_flags` is set with its enable bit, else from the
    /// first of IDLE and RTOF that is set from a count with its enable bit (`IDLEIE`, `RTOIE`).
    #[inline]
    pub(super) fn irq_line(&self) -> impl Timeline<Value = Level> {
        let asserted = self.irq_asserted();
        let (idleie, rtoie) = (self.idleie(), self.rtoie());
        // Hot path (the line is evaluated again at every change of a cell it reads): with no rise ahead, the line
        // is one step.
        let idle_ahead = idleie && self.idle.is_scheduled();
        let rtof_ahead = rtoie && self.rtof.is_scheduled();
        if asserted || !(idle_ahead || rtof_ahead) {
            return Step::now(Level::from(asserted)).right();
        }
        let clock = *self.kernel_clock;
        self.idle
            .timeline(clock)
            .zip(self.rtof.timeline(clock))
            .map(move |(idle, rtof)| Level::from((idleie && idle) || (rtoie && rtof)))
            .left()
    }

    /// An `ICR` write of `icr` clears IDLE (`IDLECF`) and RTOF (`RTOCF`) as they stand at the write: a rise still
    /// ahead is not cleared.
    pub(super) fn icr_cleared_timed(&mut self, fx: &mut Effects, icr: u32) {
        let now = self.ticks(fx);
        if icr & IDLE != 0 {
            self.idle.clear(now);
        }
        if icr & RTOF != 0 {
            self.rtof.clear(now);
        }
    }
}
