//! The core state of a described ISA: typed slots of one word each, as `#[derive(CoreState)]` declares them.

use core::marker::PhantomData;

use super::value::{IrType, Reg, RegNotPc};

/// A core state declaration: a struct of value types, never built; `#[derive(CoreState)]` implements it and gives
/// each field its [`Slot`] and each array field its [`RegisterFile`].
pub trait CoreState {
    /// The number of state words: one per scalar field, 16 per register file.
    const SLOTS: usize;
}

/// The state word of a field of type `T`: its index in the state.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct Slot<T> {
    index: u16,
    ty: PhantomData<fn() -> T>,
}

impl<T> Clone for Slot<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Slot<T> {}

impl<T: IrType> Slot<T> {
    /// The slot at word `index`: `#[derive(CoreState)]` places the slots.
    #[doc(hidden)]
    #[must_use]
    pub const fn new(index: u16) -> Self {
        Self {
            index,
            ty: PhantomData,
        }
    }

    /// The word index.
    #[must_use]
    pub const fn index(self) -> usize {
        self.index as usize
    }
}

/// The 16 state words of an array field, indexed by a register number.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct RegisterFile<T> {
    base: u16,
    ty: PhantomData<fn() -> T>,
}

impl<T> Clone for RegisterFile<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for RegisterFile<T> {}

impl<T: IrType> RegisterFile<T> {
    /// The register file whose first word is at `base`: `#[derive(CoreState)]` places the register files.
    #[doc(hidden)]
    #[must_use]
    pub const fn new(base: u16) -> Self {
        Self {
            base,
            ty: PhantomData,
        }
    }

    /// The word index of its register 0.
    #[must_use]
    pub const fn base(self) -> u16 {
        self.base
    }

    /// The slot of register `n`.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a register number is below 16"
    )]
    pub const fn slot(self, n: Reg) -> Slot<T> {
        Slot::new(self.base + n.number() as u16)
    }
}

/// The register numbers that read a register file: [`Reg`] and [`RegNotPc`]. A write takes only a [`RegNotPc`].
pub trait RegisterIndex: IrType {}

impl RegisterIndex for Reg {}
impl RegisterIndex for RegNotPc {}
