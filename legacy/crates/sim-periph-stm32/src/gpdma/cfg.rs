//! The register bits the model acts on and the decoded transfer configuration of a channel (`CxTR1`, `CxTR2`).

use super::GpdmaPort;
use sim_periph::Size;

// `CxCR` [RM0456 r7 §17.8.9 pp.740-742].
/// Channel enable.
pub(super) const EN: u32 = 1 << 0;
/// Channel reset (write-only).
pub(super) const RESET: u32 = 1 << 1;
/// Channel suspend.
pub(super) const SUSP: u32 = 1 << 2;
/// Linked-list step mode.
const LSM: u32 = 1 << 16;
/// Linked-list allocated port.
pub(super) const LAP: u32 = 1 << 17;
/// Priority level, 2 bits.
const PRIO_SHIFT: u32 = 22;
/// The fields written only while `EN` = 0 (GPDMA-022-cr-locked-fields).
pub(super) const CR_LOCKED: u32 = 0b11 << PRIO_SHIFT | LAP | LSM;

// `CxSR` / `CxFCR` [RM0456 r7 §17.8.7-§17.8.8 pp.738-740]; the event flags sit at the positions of their interrupt
// enables in `CxCR` and of their clear bits in `CxFCR` (Table 143 p.732).
/// Idle.
pub(super) const IDLEF: u32 = 1 << 0;
/// Transfer complete.
pub(super) const TCF: u32 = 1 << 8;
/// Half transfer.
pub(super) const HTF: u32 = 1 << 9;
/// The half-transfer interrupt enable in `CxCR`, at the position of its flag.
pub(super) const HTIE: u32 = HTF;
/// Data transfer error.
pub(super) const DTEF: u32 = 1 << 10;
/// User setting error.
pub(super) const USEF: u32 = 1 << 12;
/// Completed suspension.
pub(super) const SUSPF: u32 = 1 << 13;
/// The event flags TCF..TOF (and the interrupt enables TCIE..TOIE in `CxCR`).
pub(super) const FLAGS: u32 = 0x7F00;

/// `CxBR1.BNDT` [RM0456 r7 §17.8.12 p.751].
pub(super) const BNDT: u32 = 0xFFFF;

// `CxTR1` [RM0456 r7 §17.8.10 pp.742-746].
const SINC: u32 = 1 << 3;
const SBL_1: u32 = 0x3F << 4;
const PAM_SHIFT: u32 = 11;
const SBX: u32 = 1 << 13;
const SAP: u32 = 1 << 14;
const DINC: u32 = 1 << 19;
const DBL_1: u32 = 0x3F << 20;
const DBX: u32 = 1 << 26;
const DHX: u32 = 1 << 27;
const DAP: u32 = 1 << 30;

// `CxTR2` [RM0456 r7 §17.8.11 pp.746-749].
const REQSEL: u32 = 0x7F;
const SWREQ: u32 = 1 << 9;
pub(super) const DREQ: u32 = 1 << 10;
const BREQ: u32 = 1 << 11;
const TRIGPOL_SHIFT: u32 = 24;

/// The priority `PRIO` of a `CxCR` value (GPDMA-081-high-priority-wins..GPDMA-083-low-priority-queues).
pub(super) const fn prio(cr: u32) -> u32 {
    cr >> PRIO_SHIFT & 0b11
}

/// The bus access size of `bytes` (1, 2 or 4).
pub(super) const fn size(bytes: u32) -> Size {
    match bytes {
        1 => Size::Byte,
        2 => Size::Half,
        _ => Size::Word,
    }
}

/// The transfer configuration of a channel: its `CxTR1` and `CxTR2` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Cfg {
    pub(super) tr1: u32,
    pub(super) tr2: u32,
}

impl Cfg {
    /// `SDW_LOG2`.
    const fn sdw_log2(self) -> u32 {
        self.tr1 & 0b11
    }

    /// `DDW_LOG2`.
    const fn ddw_log2(self) -> u32 {
        self.tr1 >> 16 & 0b11
    }

    /// The source data width `sw` in bytes.
    pub(super) const fn sw(self) -> u32 {
        1 << self.sdw_log2()
    }

    /// The destination data width `dw` in bytes.
    pub(super) const fn dw(self) -> u32 {
        1 << self.ddw_log2()
    }

    /// `SINC`: the source address advances after each read (GPDMA-053-address-increment).
    pub(super) const fn sinc(self) -> bool {
        self.tr1 & SINC != 0
    }

    /// `DINC`: the destination address advances after each write (GPDMA-053-address-increment).
    pub(super) const fn dinc(self) -> bool {
        self.tr1 & DINC != 0
    }

    /// The master port of the source reads, `SAP` (GPDMA-084-master-ports; RM0456 r7 §17.8.10 SAP p.744).
    pub(super) const fn source_port(self) -> GpdmaPort {
        GpdmaPort::of(self.tr1 & SAP != 0)
    }

    /// The master port of the destination writes, `DAP` (GPDMA-084-master-ports; RM0456 r7 §17.8.10 DAP p.743).
    pub(super) const fn destination_port(self) -> GpdmaPort {
        GpdmaPort::of(self.tr1 & DAP != 0)
    }

    /// `PAM`.
    const fn pam(self) -> u32 {
        self.tr1 >> PAM_SHIFT & 0b11
    }

    /// The request line `REQSEL` (GPDMA-011-request-indexing, GPDMA-070-request-line-select).
    pub(super) const fn reqsel(self) -> usize {
        (self.tr2 & REQSEL) as usize
    }

    /// The channel works on hardware requests (`SWREQ` = 0, GPDMA-052-software-request, GPDMA-070-request-line-select).
    pub(super) const fn hardware(self) -> bool {
        self.tr2 & SWREQ == 0
    }

    /// `DREQ`: the hardware requests come from the destination peripheral (GPDMA-073-source-request,
    /// GPDMA-074-destination-request).
    pub(super) const fn dreq(self) -> bool {
        self.tr2 & DREQ != 0
    }

    /// Whether an enable with block size `bndt`, source address `sar` and destination address `dar` is valid
    /// (GPDMA-044-invalid-config-rules) [RM0456 r7 §17.4.16 pp.729-730].
    pub(super) const fn valid(self, bndt: u32, sar: u32, dar: u32) -> bool {
        let widths = self.sdw_log2() != 0b11 && self.ddw_log2() != 0b11;
        let aligned = bndt.is_multiple_of(self.sw())
            && sar.is_multiple_of(self.sw())
            && dar.is_multiple_of(self.dw());
        widths && bndt != 0 && aligned
    }

    /// The destination data of a source item (GPDMA-054-equal-width-copy, GPDMA-055-width-conversion): equal widths
    /// unchanged; a wider destination gets the item zero-extended (`PAM` = 00, also the stubbed 1x,
    /// GPDMA-117-stub-feature-use) or sign-extended (01); a narrower one its low (00) or high (01) bytes [RM0456 r7
    /// Table 141 pp.718-720, §17.8.10 PAM p.745].
    pub(super) const fn convert(self, item: u32) -> u32 {
        let (src_bits, dst_bits) = (8 * self.sw(), 8 * self.dw());
        let value = if self.pam() != 0b01 {
            item
        } else if dst_bits >= src_bits {
            ((item << (32 - src_bits)).cast_signed() >> (32 - src_bits)).cast_unsigned()
        } else {
            item >> (src_bits - dst_bits)
        };
        value & u32::MAX >> (32 - dst_bits)
    }

    /// Whether the configuration uses a feature v1 does not model (GPDMA-117-stub-feature-use): bursts
    /// (GPDMA-112-burst-beats), packing (GPDMA-114-packing-exchange), byte or half-word exchange where it would act
    /// (GPDMA-114-packing-exchange; `SBX` with word sources, `DBX` with half-word or word destinations, `DHX` with
    /// word destinations, RM0456 r7 §17.8.10 pp.743-745), triggers (GPDMA-113-trigger-gating), block requests
    /// (GPDMA-077-block-request).
    pub(super) const fn stubbed(self) -> bool {
        let (sw, dw) = (self.sw(), self.dw());
        let bursts = self.tr1 & (SBL_1 | DBL_1) != 0;
        let packing = self.pam() & 0b10 != 0 && sw != dw;
        let exchange = self.tr1 & SBX != 0 && sw == 4
            || self.tr1 & DBX != 0 && dw >= 2
            || self.tr1 & DHX != 0 && dw == 4;
        let trigger = matches!(self.tr2 >> TRIGPOL_SHIFT & 0b11, 0b01 | 0b10);
        let block = self.tr2 & BREQ != 0 && self.hardware();
        bursts || packing || exchange || trigger || block
    }
}
