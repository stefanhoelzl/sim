//! What a word does that its fields don't say: Armv8-M's `Isa::Facts` (specs/planned/hw-oracle/facts.md).
//!
//! A word's facts are its memory access and the access's shape, a pc-relative operand, a load of the pc, a write of SP,
//! what it does to the exclusive monitor, the implicit state it reads, and whether its privilege matters. An
//! instruction states them from its decoded arguments, with the constants its `emit` reads too; the translator reads
//! none, a test of the vector generator reads them, and another test runs the translator to check the state each word
//! reads.

use core::ops::BitOr;

use sim::memory::{Align, Width};

use crate::translate::Flags;

/// The facts of a word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Facts {
    /// Its access of memory, if it has one.
    pub access: Option<Access>,
    /// The operand it computes from its own address, besides an access's base.
    pub pc_relative: Option<PcRelative>,
    /// The alignment in bytes of the address it loads the pc from, if it loads the pc.
    pub pc_load: Option<u32>,
    /// Where the value it writes to SP comes from, if it writes SP as a destination.
    pub sp_write: Option<SpSource>,
    /// What it does to the local exclusive monitor.
    pub monitor: Option<Monitor>,
    /// The state it reads besides its registers' fields and memory.
    pub reads: State,
    /// Whether CONTROL.nPRIV changes what it does.
    pub privileged: bool,
}

impl Facts {
    /// The facts of a word that reads `reads` and does nothing else its fields don't say.
    #[must_use]
    pub(crate) const fn reading(reads: State) -> Self {
        Self {
            access: None,
            pc_relative: None,
            pc_load: None,
            sp_write: None,
            monitor: None,
            reads,
            privileged: false,
        }
    }

    /// The facts of a word that reads the flags `reads` (the effects' `reads`), N, Z, C, and V, and does nothing else
    /// its fields don't say: a condition's, the carry of ADC, SBC, and RRX.
    pub(crate) fn reading_flags(reads: Flags) -> Self {
        Self::reading(State::flags(reads))
    }

    /// The facts of a word whose only fact is `access`.
    #[must_use]
    pub(crate) const fn accessing(access: Access) -> Self {
        Self {
            access: Some(access),
            ..Self::reading(State::NONE)
        }
    }

    /// The facts, reading SPSEL where the access's base is SP or the word writes SP: the stack pointer SPSEL selects.
    #[must_use]
    pub(crate) const fn with_stack(self) -> Self {
        let base = matches!(
            self.access,
            Some(Access {
                base: Base::Register(13),
                ..
            })
        );
        if base || self.sp_write.is_some() {
            Self {
                reads: self.reads.or(State::SPSEL),
                ..self
            }
        } else {
            self
        }
    }
}

/// An access of memory: what it moves, its shape, and its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Access {
    /// A load, a store, or a preload.
    pub transfer: Transfer,
    /// Whether it is an exclusive access, of a load-exclusive or a store-exclusive.
    pub exclusive: bool,
    /// The alignment it needs: none, or that of its size, a word's for several words.
    pub align: Align,
    /// The register or the pc its address starts from.
    pub base: Base,
    /// What the base adds.
    pub offset: Offset,
    /// Whether the base takes the address the offset gives.
    pub writeback: bool,
    /// Whether the access is at the base, the offset added after it (post-indexed); else at the base plus the offset.
    pub post: bool,
}

impl Access {
    /// The alignment in bytes the access needs: 1 where it needs none.
    #[must_use]
    pub const fn alignment(&self) -> u32 {
        match (self.align, self.transfer) {
            (Align::Natural, Transfer::Load(Size::Bytes(n)) | Transfer::Store(Size::Bytes(n))) => n,
            (Align::Natural, Transfer::Load(Size::Words(_)) | Transfer::Store(Size::Words(_))) => 4,
            _ => 1,
        }
    }

    /// The offset of its first byte from the base, where the offset is an immediate: 0 post-indexed, else the
    /// immediate.
    #[must_use]
    pub const fn first(&self) -> Option<i32> {
        match self.offset {
            Offset::Immediate(_) if self.post => Some(0),
            Offset::Immediate(imm) => Some(imm),
            Offset::Index { .. } => None,
        }
    }
}

/// What an access moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Transfer {
    /// Loads a value of this size.
    Load(Size),
    /// Stores a value of this size.
    Store(Size),
    /// Preloads a cache line, a hint that accesses nothing.
    Preload,
}

impl Transfer {
    /// A load of `width`.
    pub(crate) const fn load(width: Width) -> Self {
        Self::Load(Size::Bytes(width.bytes()))
    }

    /// A store of `width`.
    pub(crate) const fn store(width: Width) -> Self {
        Self::Store(Size::Bytes(width.bytes()))
    }
}

/// The size of what an access moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    /// One value of 1, 2, or 4 bytes.
    Bytes(u32),
    /// This many words, consecutive (LDRD, STRD, LDM, STM, and their aliases).
    Words(u32),
}

/// Where an access's address starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Base {
    /// A register, 0 to 14: SP where the encoding names none (PUSH, POP, `[SP, #imm]`).
    Register(u32),
    /// The pc, the word's address plus 4: aligned to a word for a literal (`Align(PC, 4)`), as it is for TBB's table.
    Pc,
}

/// What an access's base adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Offset {
    /// An immediate, signed; of a load or store of several words, the words' bytes, negative where they lie below
    /// the base.
    Immediate(i32),
    /// An index register shifted left.
    Index {
        /// The register, 0 to 14.
        register: u32,
        /// The shift, 0 to 3.
        shift: u32,
    },
}

/// An operand a word computes from its own address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PcRelative {
    /// ADR's address.
    Address,
    /// A branch's target, its offset in the word or in a table (TBB, TBH).
    Branch,
    /// The return address BLX writes to LR.
    Link,
}

/// Where a value written to SP comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpSource {
    /// Memory: a load into SP.
    Memory,
    /// This register, with SP or alone: its low two bits reach SP, which drops them.
    Register(u32),
    /// SP and an immediate.
    Immediate,
}

/// What a word does to the local exclusive monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Monitor {
    /// Sets it (a load-exclusive).
    Set,
    /// Checks it at the access's address and size, then clears it (a store-exclusive).
    Check,
    /// Clears it (CLREX).
    Clear,
}

/// A set of the state a word reads besides its registers' fields and memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct State(u32);

impl State {
    /// Nothing.
    pub const NONE: Self = Self(0);
    /// The flag N.
    pub const N: Self = Self(1);
    /// The flag Z.
    pub const Z: Self = Self(1 << 1);
    /// The flag C, the carry.
    pub const C: Self = Self(1 << 2);
    /// The flag V.
    pub const V: Self = Self(1 << 3);
    /// The flag Q.
    pub const Q: Self = Self(1 << 4);
    /// GE.
    pub const GE: Self = Self(1 << 5);
    /// BASEPRI.
    pub const BASEPRI: Self = Self(1 << 6);
    /// PRIMASK and FAULTMASK.
    pub const MASKS: Self = Self(1 << 7);
    /// CONTROL.SPSEL, which chooses the stack pointer.
    pub const SPSEL: Self = Self(1 << 8);
    /// Each, in the order N, Z, C, V, Q, GE, BASEPRI, the masks, SPSEL.
    pub const EACH: [Self; 9] = [
        Self::N,
        Self::Z,
        Self::C,
        Self::V,
        Self::Q,
        Self::GE,
        Self::BASEPRI,
        Self::MASKS,
        Self::SPSEL,
    ];

    /// The flags of `flags`.
    pub(crate) fn flags(flags: Flags) -> Self {
        let flag = |flag: Flags, state: Self| {
            if flags.contains(flag) {
                state
            } else {
                Self::NONE
            }
        };
        flag(Flags::N, Self::N)
            .or(flag(Flags::Z, Self::Z))
            .or(flag(Flags::C, Self::C))
            .or(flag(Flags::V, Self::V))
    }

    /// Both sets.
    #[must_use]
    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether the set holds all of `other`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for State {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        self.or(other)
    }
}
