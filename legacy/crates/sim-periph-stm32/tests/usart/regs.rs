//! Register offsets and bits of the USART (RM0456 r7 §66.8.17 Table 684 pp.2843-2844; SVD field layout;
//! crates/sim-periph-stm32/spec/usart/spec.md USART-004-register-offsets).

// Offsets.
pub(crate) const CR1: u32 = 0x00;
pub(crate) const CR2: u32 = 0x04;
pub(crate) const CR3: u32 = 0x08;
pub(crate) const BRR: u32 = 0x0C;
pub(crate) const GTPR: u32 = 0x10;
pub(crate) const RTOR: u32 = 0x14;
pub(crate) const RQR: u32 = 0x18;
pub(crate) const ISR: u32 = 0x1C;
pub(crate) const ICR: u32 = 0x20;
pub(crate) const RDR: u32 = 0x24;
pub(crate) const TDR: u32 = 0x28;
pub(crate) const PRESC: u32 = 0x2C;
pub(crate) const AUTOCR: u32 = 0x30;

// CR1.
pub(crate) const UE: u32 = 1 << 0;
pub(crate) const RE: u32 = 1 << 2;
pub(crate) const TE: u32 = 1 << 3;
pub(crate) const IDLEIE: u32 = 1 << 4;
/// RXNEIE (FIFOEN=0) / RXFNEIE (FIFOEN=1).
pub(crate) const RXNEIE: u32 = 1 << 5;
pub(crate) const TCIE: u32 = 1 << 6;
/// TXEIE (FIFOEN=0) / TXFNFIE (FIFOEN=1).
pub(crate) const TXEIE: u32 = 1 << 7;
pub(crate) const PEIE: u32 = 1 << 8;
pub(crate) const PS: u32 = 1 << 9;
pub(crate) const PCE: u32 = 1 << 10;
pub(crate) const M0: u32 = 1 << 12;
pub(crate) const CMIE: u32 = 1 << 14;
pub(crate) const OVER8: u32 = 1 << 15;
pub(crate) const RTOIE: u32 = 1 << 26;
pub(crate) const M1: u32 = 1 << 28;
pub(crate) const FIFOEN: u32 = 1 << 29;
pub(crate) const TXFEIE: u32 = 1 << 30;
pub(crate) const RXFFIE: u32 = 1 << 31;

// CR2.
/// STOP = 01: 0.5 stop bit.
pub(crate) const STOP_HALF: u32 = 0b01 << 12;
/// STOP = 10: 2 stop bits.
pub(crate) const STOP_TWO: u32 = 0b10 << 12;
/// STOP = 11: 1.5 stop bits.
pub(crate) const STOP_ONE_HALF: u32 = 0b11 << 12;
pub(crate) const LINEN: u32 = 1 << 14;
pub(crate) const SWAP: u32 = 1 << 15;
pub(crate) const RXINV: u32 = 1 << 16;
pub(crate) const TXINV: u32 = 1 << 17;
pub(crate) const DATAINV: u32 = 1 << 18;
pub(crate) const MSBFIRST: u32 = 1 << 19;
pub(crate) const RTOEN: u32 = 1 << 23;

/// CR2.ADD = `add`.
pub(crate) const fn add(add: u32) -> u32 {
    add << 24
}

// CR3.
pub(crate) const EIE: u32 = 1 << 0;
pub(crate) const DMAR: u32 = 1 << 6;
pub(crate) const DMAT: u32 = 1 << 7;
pub(crate) const OVRDIS: u32 = 1 << 12;
pub(crate) const DDRE: u32 = 1 << 13;
pub(crate) const TXFTIE: u32 = 1 << 23;
pub(crate) const RXFTIE: u32 = 1 << 28;

/// CR3.RXFTCFG = `code`.
pub(crate) const fn rxftcfg(code: u32) -> u32 {
    code << 25
}

/// CR3.TXFTCFG = `code`.
pub(crate) const fn txftcfg(code: u32) -> u32 {
    code << 29
}

// ISR bits (bit numbers).
pub(crate) const B_PE: u32 = 0;
pub(crate) const B_FE: u32 = 1;
pub(crate) const B_ORE: u32 = 3;
pub(crate) const B_IDLE: u32 = 4;
/// RXNE (FIFOEN=0) / RXFNE (FIFOEN=1).
pub(crate) const B_RXNE: u32 = 5;
pub(crate) const B_TC: u32 = 6;
/// TXE (FIFOEN=0) / TXFNF (FIFOEN=1).
pub(crate) const B_TXE: u32 = 7;
pub(crate) const B_RTOF: u32 = 11;
pub(crate) const B_BUSY: u32 = 16;
pub(crate) const B_CMF: u32 = 17;
pub(crate) const B_SBKF: u32 = 18;
pub(crate) const B_TEACK: u32 = 21;
pub(crate) const B_REACK: u32 = 22;
pub(crate) const B_TXFE: u32 = 23;
pub(crate) const B_RXFF: u32 = 24;
pub(crate) const B_RXFT: u32 = 26;
pub(crate) const B_TXFT: u32 = 27;

// ICR.
pub(crate) const PECF: u32 = 1 << 0;
pub(crate) const FECF: u32 = 1 << 1;
pub(crate) const ORECF: u32 = 1 << 3;
pub(crate) const IDLECF: u32 = 1 << 4;
pub(crate) const TXFECF: u32 = 1 << 5;
pub(crate) const TCCF: u32 = 1 << 6;
pub(crate) const RTOCF: u32 = 1 << 11;
pub(crate) const CMCF: u32 = 1 << 17;

// RQR.
pub(crate) const SBKRQ: u32 = 1 << 1;
pub(crate) const RXFRQ: u32 = 1 << 3;
pub(crate) const TXFRQ: u32 = 1 << 4;

// AUTOCR.
pub(crate) const IDLEDIS: u32 = 1 << 18;
pub(crate) const TECLREN: u32 = 1 << 31;

/// ISR after reset on USART1..3 (USART-007-isr-reset-usart).
pub(crate) const ISR_RESET_FULL: u32 = 0x0280_00C0;
/// ISR after reset on UART4/5 (USART-008-isr-reset-uart, C1).
pub(crate) const ISR_RESET_BASIC: u32 = 0x0080_00C0;
