//! The register numbers a decode function gives: [`Reg`], which may name the pc, and [`RegNotPc`], which can't.

/// A register number, 0 to 15: 15 may name the pc.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Reg(u8);

impl Reg {
    /// The register numbered by the low four bits of `n`.
    #[must_use]
    pub const fn new(n: u32) -> Self {
        Self((n & 0xF) as u8)
    }

    /// The number.
    #[must_use]
    pub const fn number(self) -> u32 {
        self.0 as u32
    }
}

impl From<RegNotPc> for Reg {
    fn from(register: RegNotPc) -> Self {
        Self(register.0)
    }
}

/// A register number, 0 to 14: the only register type a register write takes. A decode function makes one after
/// excluding 15.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RegNotPc(u8);

impl RegNotPc {
    /// The register numbered by the low four bits of `n`, if they aren't 15.
    #[must_use]
    pub const fn new(n: u32) -> Option<Self> {
        let register = Reg::new(n);
        if register.0 == 15 {
            None
        } else {
            Some(Self(register.0))
        }
    }

    /// The number.
    #[must_use]
    pub const fn number(self) -> u32 {
        self.0 as u32
    }
}
