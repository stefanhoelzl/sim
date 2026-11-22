//! Condition codes and the IT state (DDI0553 rB.z §C1.3, `ITAdvance` §E2.1.268 p.2034).

/// A condition code (DDI0553 rB.z §C1.3 p.461); `AL` is `None` where a condition is optional.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Cond {
    Eq,
    Ne,
    Cs,
    Cc,
    Mi,
    Pl,
    Vs,
    Vc,
    Hi,
    Ls,
    Ge,
    Lt,
    Gt,
    Le,
}

impl Cond {
    /// The condition with code `c` (4 bits); `None` for `AL` (1110) and 1111.
    pub(crate) const fn new(c: u32) -> Option<Self> {
        Some(match c & 15 {
            0 => Self::Eq,
            1 => Self::Ne,
            2 => Self::Cs,
            3 => Self::Cc,
            4 => Self::Mi,
            5 => Self::Pl,
            6 => Self::Vs,
            7 => Self::Vc,
            8 => Self::Hi,
            9 => Self::Ls,
            10 => Self::Ge,
            11 => Self::Lt,
            12 => Self::Gt,
            13 => Self::Le,
            _ => return None,
        })
    }
}

/// ITSTATE (EPSR.IT): bits 7:5 base condition, bits 4:0 the condition LSB of the next slots plus a stop bit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ItState(u8);

impl ItState {
    /// Outside an IT block.
    pub const NONE: Self = Self(0);

    /// The state with the raw EPSR.IT bits.
    #[must_use]
    pub const fn new(bits: u8) -> Self {
        Self(bits)
    }

    /// The raw EPSR.IT bits.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether the next instruction is inside an IT block (`InITBlock()`).
    #[must_use]
    pub const fn in_block(self) -> bool {
        self.0 & 0xF != 0
    }

    /// Whether the next instruction is the last of its IT block (`LastInITBlock()`).
    pub(crate) const fn last(self) -> bool {
        self.0 & 0xF == 0x8
    }

    /// The condition of the next instruction (`CurrentCond()`); `None` for `AL` and outside IT blocks.
    pub(crate) const fn cond(self) -> Option<Cond> {
        if self.in_block() {
            Cond::new((self.0 >> 4) as u32)
        } else {
            None
        }
    }

    /// The state after one instruction (`ITAdvance()`).
    #[must_use]
    pub const fn advance(self) -> Self {
        if self.0.trailing_zeros() >= 3 {
            Self(0)
        } else {
            Self((self.0 & 0xE0) | ((self.0 << 1) & 0x1F))
        }
    }

    /// Number of instructions left in the block (0..=4).
    pub(crate) const fn remaining(self) -> u32 {
        4u32.saturating_sub((self.0 & 0xF).trailing_zeros())
    }
}
