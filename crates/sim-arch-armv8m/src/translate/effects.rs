//! What an instance does besides its registers, from its decoded arguments: the flags it reads and writes, and whether
//! it accesses memory, writes the pc, or sets ITSTATE. The block code's liveness pass reads them before any code is
//! written.

use core::ops::{BitAnd, BitOr, Not};

use crate::Unpredictable;

/// A set of the flags N, Z, C, and V.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Flags(u8);

impl Flags {
    /// No flag.
    pub(crate) const NONE: Self = Self(0);
    /// N.
    pub(crate) const N: Self = Self(1);
    /// Z.
    pub(crate) const Z: Self = Self(2);
    /// C.
    pub(crate) const C: Self = Self(4);
    /// V.
    pub(crate) const V: Self = Self(8);
    /// N, Z, C, and V.
    pub(crate) const ALL: Self = Self(15);

    /// Each flag, in the order N, Z, C, V.
    pub(crate) const EACH: [Self; 4] = [Self::N, Self::Z, Self::C, Self::V];

    /// The flags of both sets.
    pub(crate) const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether the set holds every flag of `other`.
    pub(crate) const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for Flags {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitAnd for Flags {
    type Output = Self;

    fn bitand(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

impl Not for Flags {
    type Output = Self;

    fn not(self) -> Self {
        Self(!self.0 & Self::ALL.0)
    }
}

/// When an instance writes the flags it names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Writes {
    /// Never.
    #[default]
    Never,
    /// Always, a write that kills the flags' earlier values.
    Always,
    /// Only outside an IT block.
    OutsideItBlock,
}

/// What an instance does besides its registers.
#[expect(
    clippy::struct_excessive_bools,
    reason = "a table of an instance's independent effects, one row each, which the liveness pass reads"
)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Effects {
    /// The flags it reads.
    pub(crate) reads: Flags,
    /// The flags it writes, and when.
    pub(crate) writes: (Flags, Writes),
    /// Whether it accesses memory.
    pub(crate) memory: bool,
    /// Whether it writes memory: after it, the block tests whether a store changed translated code.
    pub(crate) writes_memory: bool,
    /// Whether it writes the pc.
    pub(crate) writes_pc: bool,
    /// Whether it writes SP with the stack limit's check, which may raise STKOF in place of completing, the state as
    /// before it: an exit of the block (`RSPCheck` [DDI0553 rB.z §E2.1.356 p.2067]).
    pub(crate) stack_limit: bool,
    /// Whether it makes the FP check before anything else, which may raise NOCP in place of completing, the state as
    /// before it: an exit of the block (`CheckDecodeFaults` [DDI0553 rB.z §E2.1.46 p.1941], and, where the instruction
    /// executes, `ExecuteFPCheck` [§E2.1.127 p.1977]).
    pub(crate) fp_check: bool,
    /// The ITSTATE it sets, if it sets one.
    pub(crate) sets_itstate: Option<u8>,
    /// The UNPREDICTABLE case it is wherever it stands.
    pub(crate) case: Option<Unpredictable>,
    /// The UNPREDICTABLE case it is anywhere in an IT block. A write of the pc in one but as its last instruction is
    /// [`Unpredictable::PcWriteInItBlock`], which the block code finds from `writes_pc`.
    pub(crate) in_it_block: Option<Unpredictable>,
    /// What the block code does for it beyond the rest, if anything.
    pub(crate) mark: Option<Mark>,
    /// The UNPREDICTABLE case it is at an address that isn't a multiple of 4.
    pub(crate) unaligned: Option<Unpredictable>,
}

/// What the block code does for an instruction beyond its other effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Mark {
    /// An instruction of the DSP extension, UNDEFINED without it: its decode begins `if !HaveDSPExt() then
    /// UNDEFINED;` [DDI0553 rB.z §C2.4.138 p.785 to §C2.4.293 p.1010].
    Dsp,
    /// It runs whatever its condition (BKPT [DDI0553 rB.z §C2.4.25 p.579]), no condition test, and ends its block.
    Unconditional,
    /// It ends its block though it writes no pc (UDF): nothing after it is compiled.
    EndsBlock,
    /// A word of CP10 or CP11 that doesn't execute: it ends its block too, and its FP check is CP10's alone
    /// (`Emitter::cp10_check`).
    RefusedFp,
    /// It writes GE (MSR of the APSR with `mask` bit 0), which without the DSP extension is the case
    /// [`Unpredictable::GeWithoutDsp`] [DDI0553 rB.z §C2.4.126 p.762].
    Ge,
}

impl Effects {
    /// Whether it has no UNPREDICTABLE case, none in an IT block or at an unaligned address, and no mark: outside an IT
    /// block it is an instruction that executes, wherever it stands.
    pub(crate) fn quiet(&self) -> bool {
        let Self {
            reads: _,
            writes: _,
            memory: _,
            writes_memory: _,
            writes_pc: _,
            stack_limit: _,
            fp_check: _,
            sets_itstate: _,
            case,
            in_it_block,
            mark,
            unaligned,
        } = self;
        case.is_none() && in_it_block.is_none() && mark.is_none() && unaligned.is_none()
    }

    /// Whether it is an instruction of the DSP extension.
    pub(crate) fn dsp(self) -> bool {
        self.mark == Some(Mark::Dsp)
    }

    /// Whether it runs whatever its condition.
    pub(crate) fn unconditional(self) -> bool {
        self.mark == Some(Mark::Unconditional)
    }

    /// Whether it ends its block though it writes no pc.
    pub(crate) fn ends_block(self) -> bool {
        matches!(
            self.mark,
            Some(Mark::Unconditional | Mark::EndsBlock | Mark::RefusedFp)
        )
    }

    /// The flags it writes whatever their earlier values, outside an IT block: the liveness pass's kills.
    pub(crate) fn kills(self) -> Flags {
        match self.writes.1 {
            Writes::Never => Flags::NONE,
            Writes::Always | Writes::OutsideItBlock => self.writes.0,
        }
    }
}
