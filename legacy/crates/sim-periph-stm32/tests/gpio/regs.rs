//! Register offsets of a GPIO port (RM0456 r7 §13.4.14 Table 129 pp.641-642, crates/sim-periph-stm32/spec/gpio/spec.md GPIO-002-register-offsets) and the
//! reset values per port (GPIO-010-moder-reset..GPIO-012-pupdr-reset).

pub(crate) const MODER: u32 = 0x00;
pub(crate) const OTYPER: u32 = 0x04;
pub(crate) const OSPEEDR: u32 = 0x08;
pub(crate) const PUPDR: u32 = 0x0C;
pub(crate) const IDR: u32 = 0x10;
pub(crate) const ODR: u32 = 0x14;
pub(crate) const BSRR: u32 = 0x18;
pub(crate) const LCKR: u32 = 0x1C;
pub(crate) const AFRL: u32 = 0x20;
pub(crate) const AFRH: u32 = 0x24;
pub(crate) const BRR: u32 = 0x28;
pub(crate) const HSLVR: u32 = 0x2C;
pub(crate) const SECCFGR: u32 = 0x30;

/// MODER reset value of port `n` (0 = A): GPIO-010-moder-reset.
pub(crate) const fn moder_reset(n: usize) -> u32 {
    match n {
        0 => 0xABFF_FFFF,
        1 => 0xFFFF_FEBF,
        8 => 0x0000_FFFF,
        _ => 0xFFFF_FFFF,
    }
}

/// OSPEEDR reset value of port `n`: GPIO-011-ospeedr-reset.
pub(crate) const fn ospeedr_reset(n: usize) -> u32 {
    match n {
        0 => 0x0C00_0000,
        1 => 0x0000_00C0,
        _ => 0,
    }
}

/// PUPDR reset value of port `n`: GPIO-012-pupdr-reset.
pub(crate) const fn pupdr_reset(n: usize) -> u32 {
    match n {
        0 => 0x6400_0000,
        1 => 0x0000_0100,
        _ => 0,
    }
}
