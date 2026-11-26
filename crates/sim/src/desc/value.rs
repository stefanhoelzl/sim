//! The value types of the description IR. Each is a plain value in a decode function and a type of the IR in an
//! operation: one 32-bit word at run time, zero-extended, its type saying which values it holds and which ops apply.

/// A type of the IR: its width, and its value as an argument word of a record.
pub trait IrType: Copy + 'static {
    /// The width of its values in bits, 1 to 32.
    const BITS: u32;

    /// The value as a word, zero-extended.
    fn to_word(self) -> u32;
}

/// The types with `+`, `-`, `*`, the shifts, and the unsigned order: [`Word`] and [`Bits`].
pub trait Arithmetic: IrType {}

/// The types with `&`, `|`, `^`, and `!`: [`Word`], [`Bool`], and [`Bits`].
pub trait Logic: IrType {}

/// A 32-bit word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Word(u32);

impl Word {
    /// The word `value`.
    #[must_use]
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    /// The value.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<u32> for Word {
    fn from(value: u32) -> Self {
        Self::new(value)
    }
}

impl From<Word> for u32 {
    fn from(word: Word) -> Self {
        word.get()
    }
}

impl IrType for Word {
    const BITS: u32 = 32;

    fn to_word(self) -> u32 {
        self.0
    }
}

impl Arithmetic for Word {}
impl Logic for Word {}

/// A truth value: 0 or 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Bool(bool);

impl Bool {
    /// The truth value `value`.
    #[must_use]
    pub const fn new(value: bool) -> Self {
        Self(value)
    }

    /// The value.
    #[must_use]
    pub const fn get(self) -> bool {
        self.0
    }
}

impl From<bool> for Bool {
    fn from(value: bool) -> Self {
        Self::new(value)
    }
}

impl From<Bool> for bool {
    fn from(value: Bool) -> Self {
        value.get()
    }
}

impl IrType for Bool {
    const BITS: u32 = 1;

    fn to_word(self) -> u32 {
        u32::from(self.0)
    }
}

impl Logic for Bool {}

/// An `N`-bit value, 1 to 32 bits: a field, a condition, a mask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Bits<const N: u32>(u32);

impl<const N: u32> Bits<N> {
    /// The low `N` bits of `value`.
    #[must_use]
    pub const fn new(value: u32) -> Self {
        Self(value & mask(N))
    }

    /// The value.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl<const N: u32> From<Bits<N>> for u32 {
    fn from(bits: Bits<N>) -> Self {
        bits.get()
    }
}

impl<const N: u32> IrType for Bits<N> {
    const BITS: u32 = N;

    fn to_word(self) -> u32 {
        self.0
    }
}

impl<const N: u32> Arithmetic for Bits<N> {}
impl<const N: u32> Logic for Bits<N> {}

/// A register number, 0 to 15, read through the ISA's `R[]`: 15 may name the pc.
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

impl IrType for Reg {
    const BITS: u32 = 4;

    fn to_word(self) -> u32 {
        self.number()
    }
}

/// A register number, 0 to 14: the only register type a state write takes. A decode function makes one after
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

impl IrType for RegNotPc {
    const BITS: u32 = 4;

    fn to_word(self) -> u32 {
        self.number()
    }
}

/// The mask of the low `bits` bits, 1 to 32.
pub(crate) const fn mask(bits: u32) -> u32 {
    u32::MAX >> (32 - bits)
}
