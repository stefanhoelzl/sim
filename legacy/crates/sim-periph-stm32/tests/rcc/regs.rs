//! Register offsets of the RCC (RM0456 r7 §11.8.53 Table 119 pp.604-609, crates/sim-periph-stm32/spec/rcc/spec.md RCC-002-register-offsets) and the
//! "dirty" values of crates/sim-periph-stm32/spec/rcc/tests.md (inside the U585 masks of RCC-003-reserved-writable-bits).

pub(crate) const CR: u32 = 0x000;
pub(crate) const ICSCR1: u32 = 0x008;
pub(crate) const ICSCR2: u32 = 0x00C;
pub(crate) const ICSCR3: u32 = 0x010;
pub(crate) const CRRCR: u32 = 0x014;
pub(crate) const CFGR1: u32 = 0x01C;
pub(crate) const CFGR2: u32 = 0x020;
pub(crate) const CFGR3: u32 = 0x024;
pub(crate) const PLL1CFGR: u32 = 0x028;
pub(crate) const PLL2CFGR: u32 = 0x02C;
pub(crate) const PLL3CFGR: u32 = 0x030;
pub(crate) const PLL1DIVR: u32 = 0x034;
pub(crate) const PLL1FRACR: u32 = 0x038;
pub(crate) const PLL2DIVR: u32 = 0x03C;
pub(crate) const PLL2FRACR: u32 = 0x040;
pub(crate) const PLL3DIVR: u32 = 0x044;
pub(crate) const PLL3FRACR: u32 = 0x048;
pub(crate) const CIER: u32 = 0x050;
pub(crate) const CIFR: u32 = 0x054;
pub(crate) const CICR: u32 = 0x058;
pub(crate) const AHB1RSTR: u32 = 0x060;
pub(crate) const AHB2RSTR1: u32 = 0x064;
pub(crate) const AHB2RSTR2: u32 = 0x068;
pub(crate) const AHB3RSTR: u32 = 0x06C;
pub(crate) const APB1RSTR1: u32 = 0x074;
pub(crate) const APB1RSTR2: u32 = 0x078;
pub(crate) const APB2RSTR: u32 = 0x07C;
pub(crate) const APB3RSTR: u32 = 0x080;
pub(crate) const AHB1ENR: u32 = 0x088;
pub(crate) const AHB2ENR1: u32 = 0x08C;
pub(crate) const AHB2ENR2: u32 = 0x090;
pub(crate) const AHB3ENR: u32 = 0x094;
pub(crate) const APB1ENR1: u32 = 0x09C;
pub(crate) const APB1ENR2: u32 = 0x0A0;
pub(crate) const APB2ENR: u32 = 0x0A4;
pub(crate) const APB3ENR: u32 = 0x0A8;
pub(crate) const AHB1SMENR: u32 = 0x0B0;
pub(crate) const AHB2SMENR1: u32 = 0x0B4;
pub(crate) const AHB2SMENR2: u32 = 0x0B8;
pub(crate) const AHB3SMENR: u32 = 0x0BC;
pub(crate) const APB1SMENR1: u32 = 0x0C4;
pub(crate) const APB1SMENR2: u32 = 0x0C8;
pub(crate) const APB2SMENR: u32 = 0x0CC;
pub(crate) const APB3SMENR: u32 = 0x0D0;
pub(crate) const SRDAMR: u32 = 0x0D8;
pub(crate) const CCIPR1: u32 = 0x0E0;
pub(crate) const CCIPR2: u32 = 0x0E4;
pub(crate) const CCIPR3: u32 = 0x0E8;
pub(crate) const BDCR: u32 = 0x0F0;
pub(crate) const CSR: u32 = 0x0F4;
pub(crate) const SECCFGR: u32 = 0x110;
pub(crate) const PRIVCFGR: u32 = 0x114;

/// The 52 registers of RCC-002-register-offsets with their offsets.
pub(crate) const ALL: [(&str, u32); 52] = [
    ("CR", CR),
    ("ICSCR1", ICSCR1),
    ("ICSCR2", ICSCR2),
    ("ICSCR3", ICSCR3),
    ("CRRCR", CRRCR),
    ("CFGR1", CFGR1),
    ("CFGR2", CFGR2),
    ("CFGR3", CFGR3),
    ("PLL1CFGR", PLL1CFGR),
    ("PLL2CFGR", PLL2CFGR),
    ("PLL3CFGR", PLL3CFGR),
    ("PLL1DIVR", PLL1DIVR),
    ("PLL1FRACR", PLL1FRACR),
    ("PLL2DIVR", PLL2DIVR),
    ("PLL2FRACR", PLL2FRACR),
    ("PLL3DIVR", PLL3DIVR),
    ("PLL3FRACR", PLL3FRACR),
    ("CIER", CIER),
    ("CIFR", CIFR),
    ("CICR", CICR),
    ("AHB1RSTR", AHB1RSTR),
    ("AHB2RSTR1", AHB2RSTR1),
    ("AHB2RSTR2", AHB2RSTR2),
    ("AHB3RSTR", AHB3RSTR),
    ("APB1RSTR1", APB1RSTR1),
    ("APB1RSTR2", APB1RSTR2),
    ("APB2RSTR", APB2RSTR),
    ("APB3RSTR", APB3RSTR),
    ("AHB1ENR", AHB1ENR),
    ("AHB2ENR1", AHB2ENR1),
    ("AHB2ENR2", AHB2ENR2),
    ("AHB3ENR", AHB3ENR),
    ("APB1ENR1", APB1ENR1),
    ("APB1ENR2", APB1ENR2),
    ("APB2ENR", APB2ENR),
    ("APB3ENR", APB3ENR),
    ("AHB1SMENR", AHB1SMENR),
    ("AHB2SMENR1", AHB2SMENR1),
    ("AHB2SMENR2", AHB2SMENR2),
    ("AHB3SMENR", AHB3SMENR),
    ("APB1SMENR1", APB1SMENR1),
    ("APB1SMENR2", APB1SMENR2),
    ("APB2SMENR", APB2SMENR),
    ("APB3SMENR", APB3SMENR),
    ("SRDAMR", SRDAMR),
    ("CCIPR1", CCIPR1),
    ("CCIPR2", CCIPR2),
    ("CCIPR3", CCIPR3),
    ("BDCR", BDCR),
    ("CSR", CSR),
    ("SECCFGR", SECCFGR),
    ("PRIVCFGR", PRIVCFGR),
];

/// The dirty value of every register that stores what is written (crates/sim-periph-stm32/spec/rcc/tests.md "Fixture"): inside the
/// U585 writable mask, different from the reset value where the register has a non-zero reset value.
pub(crate) const DIRTY: [(&str, u32, u32); 46] = [
    ("CR", CR, 0x0000_0037),
    ("ICSCR1", ICSCR1, 0x4440_0000),
    ("ICSCR2", ICSCR2, 0x0008_4211),
    ("ICSCR3", ICSCR3, 0x0011_0000),
    ("CFGR1", CFGR1, 0x0000_0010),
    ("CFGR2", CFGR2, 0x0004_0000),
    ("CFGR3", CFGR3, 0x0000_0040),
    ("PLL1CFGR", PLL1CFGR, 0x0007_FF1F),
    ("PLL2CFGR", PLL2CFGR, 0x0007_0F1F),
    ("PLL3CFGR", PLL3CFGR, 0x0007_0F1F),
    ("PLL1DIVR", PLL1DIVR, 0x0101_0281),
    ("PLL1FRACR", PLL1FRACR, 0x0000_FFF8),
    ("PLL2DIVR", PLL2DIVR, 0x0101_0281),
    ("PLL2FRACR", PLL2FRACR, 0x0000_FFF8),
    ("PLL3DIVR", PLL3DIVR, 0x0101_0281),
    ("PLL3FRACR", PLL3FRACR, 0x0000_FFF8),
    ("CIER", CIER, 0x0000_19FF),
    ("AHB1RSTR", AHB1RSTR, 0x0000_0002),
    ("AHB2RSTR1", AHB2RSTR1, 0x0000_0002),
    ("AHB2RSTR2", AHB2RSTR2, 0x0000_0001),
    ("AHB3RSTR", AHB3RSTR, 0x0000_0001),
    ("APB1RSTR1", APB1RSTR1, 0x0000_0008),
    ("APB1RSTR2", APB1RSTR2, 0x0000_0002),
    ("APB2RSTR", APB2RSTR, 0x0000_0800),
    ("APB3RSTR", APB3RSTR, 0x0000_0002),
    ("AHB1ENR", AHB1ENR, 0xD000_0102),
    ("AHB2ENR1", AHB2ENR1, 0xC000_0002),
    ("AHB2ENR2", AHB2ENR2, 0x0000_0001),
    ("AHB3ENR", AHB3ENR, 0x8000_0004),
    ("APB1ENR1", APB1ENR1, 0x0000_0008),
    ("APB1ENR2", APB1ENR2, 0x0000_0002),
    ("APB2ENR", APB2ENR, 0x0000_0800),
    ("APB3ENR", APB3ENR, 0x0000_0002),
    ("AHB1SMENR", AHB1SMENR, 0),
    ("AHB2SMENR1", AHB2SMENR1, 0),
    ("AHB2SMENR2", AHB2SMENR2, 0),
    ("AHB3SMENR", AHB3SMENR, 0),
    ("APB1SMENR1", APB1SMENR1, 0),
    ("APB1SMENR2", APB1SMENR2, 0),
    ("APB2SMENR", APB2SMENR, 0),
    ("APB3SMENR", APB3SMENR, 0),
    ("SRDAMR", SRDAMR, 0x0000_00E0),
    ("CCIPR1", CCIPR1, 0x0555_5555),
    ("CCIPR2", CCIPR2, 0x0000_0021),
    ("CCIPR3", CCIPR3, 0x0000_0041),
    ("PRIVCFGR", PRIVCFGR, 0x0000_0003),
];
