//! The built registers with their fields: the only ones a program names, as a register that isn't built is a bus fault
//! in sim. The sweep ([`super::sweep`]) is generated from this table.

use super::rules::INTERRUPTS;
use crate::format::programs::{Bank, Need, SYSTEM};

/// What a field does with a store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// It holds what the store writes.
    Held,
    /// A 1 sets its bit.
    Set,
    /// A 1 clears the bit that it names; it reads as the field of that bit's [`Kind::Set`], or as 0 in `ICSR`.
    Clear,
    /// Any store sets it to 0.
    Zeroed,
    /// It ignores a store.
    ReadOnly,
    /// No program changes it: the store of its other value asks for a part that isn't built.
    Kept,
}

/// A field of a register.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Field {
    /// The manual's name; of an array's register without the interrupt's number.
    pub(crate) name: &'static str,
    /// Its last and its first bit.
    pub(crate) bits: (u32, u32),
    /// What a store does.
    pub(crate) kind: Kind,
}

impl Field {
    /// Its bits as a mask.
    pub(crate) const fn mask(&self) -> u32 {
        let (last, first) = self.bits;
        (u32::MAX >> (31 - last)) & (u32::MAX << first)
    }
}

/// A built register, or an array of them, and its block.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Register {
    /// Its name, its address, how many there are, and the value each starts a program with.
    pub(crate) bank: Bank,
    /// Its block.
    pub(crate) block: Need,
    /// Whether the manual lets a byte and a halfword reach it; else such an access is UNPREDICTABLE.
    pub(crate) narrow: bool,
    /// Its fields, but the reserved ones.
    pub(crate) fields: &'static [Field],
    /// The bits that the board implements of a word: all, or the upper 4 of each priority.
    implemented: u32,
    /// How many interrupts a word of an array has.
    interrupts: u32,
}

impl Register {
    /// The bits of the array's register `n` that the board implements: none of an interrupt that it doesn't have.
    pub(crate) fn implemented(&self, n: u32) -> u32 {
        let has = match self.interrupts {
            0 => 32,
            // #[gamma::skip(literal.int_increment, reason = "the same quotient for 4 and for 32 interrupts of a word")]
            per => INTERRUPTS.saturating_sub(n * per).min(per) * (32 / per),
        };
        self.implemented & u32::MAX.checked_shr(32 - has).unwrap_or(0)
    }

    /// The bits of the fields of `kind` in the array's register `n`.
    pub(crate) fn of_kind(&self, kind: Kind, n: u32) -> u32 {
        let fields = self.fields.iter().filter(|f| f.kind == kind);
        fields.fold(0, |all, f| all | f.mask()) & self.implemented(n)
    }
}

/// The field `name` of the bits `last` to `first`.
const fn field(name: &'static str, last: u32, first: u32, kind: Kind) -> Field {
    Field {
        name,
        bits: (last, first),
        kind,
    }
}

/// `SYST_CSR`'s fields [DDI0553 rB.z §D1.2.241 p.1854-1856]. CLKSOURCE 0 selects the reference clock, which isn't
/// built.
const CSR: [Field; 4] = [
    field("COUNTFLAG", 16, 16, Kind::ReadOnly),
    field("CLKSOURCE", 2, 2, Kind::Kept),
    field("TICKINT", 1, 1, Kind::Held),
    field("ENABLE", 0, 0, Kind::Held),
];

/// `ICSR`'s fields [DDI0553 rB.z §D1.2.126 p.1675-1679]: STTNS, bit 24, is reserved on a core with the Main Extension.
/// The NMI's bits aren't built.
const CONTROL_STATE: [Field; 11] = [
    field("PENDNMISET", 31, 31, Kind::Kept),
    field("PENDNMICLR", 30, 30, Kind::Kept),
    field("PENDSVSET", 28, 28, Kind::Set),
    field("PENDSVCLR", 27, 27, Kind::Clear),
    field("PENDSTSET", 26, 26, Kind::Set),
    field("PENDSTCLR", 25, 25, Kind::Clear),
    field("ISRPREEMPT", 23, 23, Kind::ReadOnly),
    field("ISRPENDING", 22, 22, Kind::ReadOnly),
    field("VECTPENDING", 20, 12, Kind::ReadOnly),
    field("RETTOBASE", 11, 11, Kind::ReadOnly),
    field("VECTACTIVE", 8, 0, Kind::ReadOnly),
];

/// `FPCCR`'s fields that Non-secure state has [DDI0553 rB.z §D1.2.100 p.1633-1638]; LSPENS, CLRONRETS, TS, SFRDY, and S
/// are RAZ/WI there.
const CONTEXT_CONTROL: [Field; 12] = [
    field("ASPEN", 31, 31, Kind::Held),
    field("LSPEN", 30, 30, Kind::Held),
    field("CLRONRET", 28, 28, Kind::Held),
    field("UFRDY", 10, 10, Kind::Held),
    field("SPLIMVIOL", 9, 9, Kind::Held),
    field("MONRDY", 8, 8, Kind::Held),
    field("BFRDY", 6, 6, Kind::Held),
    field("MMRDY", 5, 5, Kind::Held),
    field("HFRDY", 4, 4, Kind::Held),
    field("THREAD", 3, 3, Kind::Held),
    field("USER", 1, 1, Kind::Held),
    field("LSPACT", 0, 0, Kind::Held),
];

/// The built registers, by address [DDI0553 rB.z §D1.2]; of an array those of the board's 126 interrupts.
///
/// A priority is a field of 8 bits, of which the board implements the upper 4: the rest is RAZ/WI [§B3.9 RGGCP p.82].
/// `SHPR1`'s `PRI_7` is `SecureFault`'s, reserved without the Security Extension; the other bytes of `SHPR2` and
/// `SHPR3` are reserved too.
///
/// The banks that an outcome holds are its [`SYSTEM`]'s. A register that reads a constant, `MVFR0` to `MVFR2`, starts
/// with it, and its fields are read-only.
pub(crate) const REGISTERS: [Register; 19] = [
    // [§D1.2.241 p.1854]
    row(SYSTEM[0], Need::Systick, &CSR),
    // [§D1.2.243 p.1859]
    row(
        SYSTEM[1],
        Need::Systick,
        &[field("RELOAD", 23, 0, Kind::Held)],
    ),
    // [§D1.2.242 p.1857-1858]
    Register {
        fields: &[field("CURRENT", 23, 0, Kind::Zeroed)],
        ..built("SYST_CVR", 0xE000_E018, 1, Need::Systick)
    },
    // [§D1.2.186 p.1770], [§D1.2.183 p.1767], [§D1.2.187 p.1771], [§D1.2.184 p.1768]
    bits(SYSTEM[2], &[field("SETENA", 31, 0, Kind::Set)]),
    bits(
        Bank::new("NVIC_ICER", 0xE000_E180, 4),
        &[field("CLRENA", 31, 0, Kind::Clear)],
    ),
    bits(SYSTEM[3], &[field("SETPEND", 31, 0, Kind::Set)]),
    bits(
        Bank::new("NVIC_ICPR", 0xE000_E280, 4),
        &[field("CLRPEND", 31, 0, Kind::Clear)],
    ),
    // [§D1.2.185 p.1769]
    Register {
        interrupts: 4,
        ..priorities(
            SYSTEM[5],
            Need::Nvic,
            &[
                field("PRI_N3", 31, 24, Kind::Held),
                field("PRI_N2", 23, 16, Kind::Held),
                field("PRI_N1", 15, 8, Kind::Held),
                field("PRI_N0", 7, 0, Kind::Held),
            ],
        )
    },
    // [§D1.2.126 p.1675]
    row(SYSTEM[6], Need::Scb, &CONTROL_STATE),
    // [§D1.2.234 p.1844-1845], [§D1.2.235 p.1846], [§D1.2.236 p.1847-1848]
    priorities(
        SYSTEM[7],
        Need::Scb,
        &[
            field("PRI_6", 23, 16, Kind::Held),
            field("PRI_5", 15, 8, Kind::Held),
            field("PRI_4", 7, 0, Kind::Held),
        ],
    ),
    priorities(SYSTEM[8], Need::Scb, &[field("PRI_11", 31, 24, Kind::Held)]),
    priorities(
        SYSTEM[9],
        Need::Scb,
        &[
            field("PRI_15", 31, 24, Kind::Held),
            field("PRI_14", 23, 16, Kind::Held),
            field("PRI_12", 7, 0, Kind::Held),
        ],
    ),
    // [§D1.2.14 p.1483-1484]: the two are one field here, since CPACR is UNKNOWN where they differ; CP0 to CP7 are
    // RAZ/WI, as the board has none.
    row(
        SYSTEM[15],
        Need::Fp,
        &[field("CP11 and CP10", 23, 20, Kind::Held)],
    ),
    row(SYSTEM[16], Need::Fp, &CONTEXT_CONTROL),
    // [§D1.2.99 p.1632], [§D1.2.102]
    row(SYSTEM[17], Need::Fp, &[field("ADDRESS", 31, 3, Kind::Held)]),
    row(
        SYSTEM[18],
        Need::Fp,
        &[
            field("AHP", 26, 26, Kind::Held),
            field("DN", 25, 25, Kind::Held),
            field("FZ", 24, 24, Kind::Held),
            field("RMode", 23, 22, Kind::Held),
        ],
    ),
    // [§D1.2.178 to §D1.2.180], with the Cortex-M33's values [100230 r1p0-08 §3.2 p.36].
    constant(
        "MVFR0",
        0xE000_EF40,
        0x1011_0021,
        &[
            field("FPRound", 31, 28, Kind::ReadOnly),
            field("FPSqrt", 23, 20, Kind::ReadOnly),
            field("FPDivide", 19, 16, Kind::ReadOnly),
            field("FPDP", 11, 8, Kind::ReadOnly),
            field("FPSP", 7, 4, Kind::ReadOnly),
            field("SIMDReg", 3, 0, Kind::ReadOnly),
        ],
    ),
    constant(
        "MVFR1",
        0xE000_EF44,
        0x1100_0011,
        &[
            field("FMAC", 31, 28, Kind::ReadOnly),
            field("FPHP", 27, 24, Kind::ReadOnly),
            field("FPDNaN", 7, 4, Kind::ReadOnly),
            field("FPFtZ", 3, 0, Kind::ReadOnly),
        ],
    ),
    constant(
        "MVFR2",
        0xE000_EF48,
        0x0000_0040,
        &[field("FPMisc", 7, 4, Kind::ReadOnly)],
    ),
];

/// The register `name` of the FPU at `addr` with the read-only `fields`, which reads `value`.
const fn constant(name: &'static str, addr: u32, value: u32, fields: &'static [Field]) -> Register {
    let bank = Bank {
        start: value,
        ..Bank::new(name, addr, 1)
    };
    row(bank, Need::Fp, fields)
}

/// The register `name`, or the array, of `count` from `addr` in `block`, without its fields.
pub(super) const fn built(name: &'static str, addr: u32, count: u32, block: Need) -> Register {
    row(Bank::new(name, addr, count), block, &[])
}

/// The registers of `bank` in `block` with `fields`, which the manual calls word accessible only.
const fn row(bank: Bank, block: Need, fields: &'static [Field]) -> Register {
    Register {
        bank,
        block,
        narrow: false,
        fields,
        implemented: u32::MAX,
        interrupts: 0,
    }
}

/// The array `bank` with a bit per interrupt.
const fn bits(bank: Bank, fields: &'static [Field]) -> Register {
    Register {
        interrupts: 32,
        ..row(bank, Need::Nvic, fields)
    }
}

/// The registers of `bank` of priorities, which an access of each width reaches.
const fn priorities(bank: Bank, block: Need, fields: &'static [Field]) -> Register {
    Register {
        narrow: true,
        implemented: 0xF0F0_F0F0,
        ..row(bank, block, fields)
    }
}

/// The block of the built register `name`, an array's with its number.
pub(crate) fn block(name: &str) -> Option<Need> {
    let named = |r: &&Register| match name.strip_prefix(r.bank.name) {
        Some("") => r.bank.count == 1,
        // #[gamma::skip(literal.int_increment, reason = "no array of the table has two registers")]
        Some(n) => r.bank.count > 1 && numbered(n, r.bank.count),
        None => false,
    };
    REGISTERS.iter().find(named).map(|r| r.block)
}

/// Whether `text` is a number below `count`, as a name has it.
pub(super) fn numbered(text: &str, count: u32) -> bool {
    let n = text.parse().ok().filter(|n: &u32| *n < count);
    n.is_some_and(|n| n.to_string() == text)
}

#[cfg(test)]
mod tests;
