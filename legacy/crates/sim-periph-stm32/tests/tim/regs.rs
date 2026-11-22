//! Register offsets and bits of the TIM (RM0456 r7 §55.5.25 Table 575 pp.2346-2348; SVD field layout;
//! crates/sim-periph-stm32/spec/tim/spec.md TIM-004-register-offsets).

// Offsets.
pub(crate) const CR1: u32 = 0x00;
pub(crate) const CR2: u32 = 0x04;
pub(crate) const SMCR: u32 = 0x08;
pub(crate) const DIER: u32 = 0x0C;
pub(crate) const SR: u32 = 0x10;
pub(crate) const EGR: u32 = 0x14;
pub(crate) const CCMR1: u32 = 0x18;
pub(crate) const CCMR2: u32 = 0x1C;
pub(crate) const CCER: u32 = 0x20;
pub(crate) const CNT: u32 = 0x24;
pub(crate) const PSC: u32 = 0x28;
pub(crate) const ARR: u32 = 0x2C;
pub(crate) const CCR1: u32 = 0x34;
pub(crate) const CCR2: u32 = 0x38;
pub(crate) const CCR3: u32 = 0x3C;
pub(crate) const CCR4: u32 = 0x40;
pub(crate) const ECR: u32 = 0x58;
pub(crate) const TISEL: u32 = 0x5C;
pub(crate) const AF1: u32 = 0x60;
pub(crate) const AF2: u32 = 0x64;
pub(crate) const DCR: u32 = 0x3DC;
pub(crate) const DMAR: u32 = 0x3E0;

/// Every register of TIM-004-register-offsets with its reset value (TIM-010-reset-values).
pub(crate) const ALL: [(u32, u32); 22] = [
    (CR1, 0),
    (CR2, 0),
    (SMCR, 0),
    (DIER, 0),
    (SR, 0),
    (EGR, 0),
    (CCMR1, 0),
    (CCMR2, 0),
    (CCER, 0),
    (CNT, 0),
    (PSC, 0),
    (ARR, 0xFFFF_FFFF),
    (CCR1, 0),
    (CCR2, 0),
    (CCR3, 0),
    (CCR4, 0),
    (ECR, 0),
    (TISEL, 0),
    (AF1, 0),
    (AF2, 0),
    (DCR, 0),
    (DMAR, 0),
];

// CR1.
pub(crate) const CEN: u32 = 1 << 0;
pub(crate) const UDIS: u32 = 1 << 1;
pub(crate) const URS: u32 = 1 << 2;
pub(crate) const ARPE: u32 = 1 << 7;

// DIER.
pub(crate) const UIE: u32 = 1 << 0;
pub(crate) const UDE: u32 = 1 << 8;

// SR.
pub(crate) const UIF: u32 = 1 << 0;
