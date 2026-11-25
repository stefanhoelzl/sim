//! Condition codes and ITSTATE [DDI0553 rB.z §C1.3 p.461-465].

/// The test of the flags a condition makes: its bits 3:1 [DDI0553 rB.z §C1.3 p.461]; 111 is AL, no test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Test {
    /// EQ: Z.
    Eq,
    /// CS: C.
    Cs,
    /// MI: N.
    Mi,
    /// VS: V.
    Vs,
    /// HI: C and not Z.
    Hi,
    /// GE: N equals V.
    Ge,
    /// GT: not Z and N equals V.
    Gt,
}

/// A condition code: bits 3:1 select the test, bit 0 inverts it, except for 1111, which is AL as 1110 is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cond(u8);

impl Cond {
    /// AL, always.
    pub(crate) const AL: Self = Self(0b1110);

    /// The condition with the code in the low 4 bits of `code`.
    pub(crate) const fn new(code: u32) -> Self {
        Self((code & 0xF) as u8)
    }

    /// The test, `None` for AL.
    pub(crate) const fn test(self) -> Option<Test> {
        Some(match self.0 >> 1 {
            0 => Test::Eq,
            1 => Test::Cs,
            2 => Test::Mi,
            3 => Test::Vs,
            4 => Test::Hi,
            5 => Test::Ge,
            6 => Test::Gt,
            _ => return None,
        })
    }

    /// Whether the test's result is inverted (`ConditionHolds` [DDI0553 rB.z §E2.1.56 p.1945]).
    pub(crate) const fn inverted(self) -> bool {
        self.0 & 1 == 1
    }
}

/// ITSTATE, EPSR.IT: bits 7:5 the base condition, bits 4:0 the block's length and its conditions' low bits
/// [DDI0553 rB.z §C1.3.5 p.463].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ItState(u8);

impl ItState {
    pub(crate) const fn new(bits: u8) -> Self {
        Self(bits)
    }

    pub(crate) const fn bits(self) -> u8 {
        self.0
    }

    /// `InITBlock()` [DDI0553 rB.z §E2.1.224 p.2017].
    pub(crate) const fn in_block(self) -> bool {
        self.0 & 0xF != 0
    }

    /// `LastInITBlock()` [DDI0553 rB.z §E2.1.271 p.2034].
    pub(crate) const fn last(self) -> bool {
        self.0 & 0xF == 0b1000
    }

    /// The condition of the instruction: IT\[7:4\] in a block, else AL.
    pub(crate) const fn cond(self) -> Cond {
        if self.in_block() {
            Cond::new((self.0 >> 4) as u32)
        } else {
            Cond::AL
        }
    }

    /// `ITAdvance()` [DDI0553 rB.z §E2.1.268 p.2034] inside a block: 0 after the last instruction, else IT\[4:0\]
    /// shifted left.
    pub(crate) const fn advance(self) -> Self {
        if self.last() {
            Self(0)
        } else {
            Self((self.0 & 0xE0) | ((self.0 << 1) & 0x1F))
        }
    }
}
