//! The built registers: the only ones a program names, as a register that isn't built is a bus fault in sim.

use crate::format::programs::{Bank, Need, SYST_CSR};

/// A built register, or an array of them, and its block.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Register {
    /// Its name, its address, how many there are, and the value each starts a program with.
    pub(crate) bank: Bank,
    /// Its block.
    pub(crate) block: Need,
}

/// The built registers, by address [DDI0553 rB.z §D1.2]; of an array those of the board's 126 interrupts.
pub(crate) const REGISTERS: [Register; 12] = [
    Register {
        bank: Bank {
            start: 1 << 2,
            ..Bank::new("SYST_CSR", SYST_CSR, 1)
        },
        block: Need::Systick,
    },
    built("SYST_RVR", 0xE000_E014, 1, Need::Systick),
    built("SYST_CVR", 0xE000_E018, 1, Need::Systick),
    built("NVIC_ISER", 0xE000_E100, 4, Need::Nvic),
    built("NVIC_ICER", 0xE000_E180, 4, Need::Nvic),
    built("NVIC_ISPR", 0xE000_E200, 4, Need::Nvic),
    built("NVIC_ICPR", 0xE000_E280, 4, Need::Nvic),
    built("NVIC_IPR", 0xE000_E400, 32, Need::Nvic),
    built("ICSR", 0xE000_ED04, 1, Need::Scb),
    built("SHPR1", 0xE000_ED18, 1, Need::Scb),
    built("SHPR2", 0xE000_ED1C, 1, Need::Scb),
    built("SHPR3", 0xE000_ED20, 1, Need::Scb),
];

/// The register `name`, or the array, of `count` from `addr` in `block`.
pub(super) const fn built(name: &'static str, addr: u32, count: u32, block: Need) -> Register {
    Register {
        bank: Bank::new(name, addr, count),
        block,
    }
}

/// The block of the built register `name`, an array's with its number.
pub(crate) fn block(name: &str) -> Option<Need> {
    let named = |r: &&Register| r.bank.registers().any(|(n, _)| n == name);
    REGISTERS.iter().find(named).map(|r| r.block)
}
