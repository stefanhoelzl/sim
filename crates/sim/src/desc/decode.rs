//! Decoding: patterns, encodings, the instruction entries an ISA lists, records, and the decode tables computed at
//! compile time from the entries.
//!
//! A 16-bit pattern is in the low half of its mask and value; a 32-bit one has its first halfword in the high half.
//! The tables, type-erased: the 16-bit table has one entry per halfword; the 32-bit tables have a group per first
//! halfword, the set of encodings whose first halfword matches, and per group a small table indexed by the bits of
//! the second halfword its encodings fix. In every entry the most specific pattern wins: the one with the most fixed
//! bits.

use super::ir::{Builder, Ir, Node};
use super::isa::Isa;
use super::ops;
use super::value::IrType;

/// Why an encoding doesn't decode to an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Decode {
    /// UNDEFINED.
    Undefined,
    /// UNPREDICTABLE.
    Unpredictable,
}

impl Decode {
    /// The built-in operation that runs through the ISA's `step` in place of an instruction this result rejects:
    /// for `Undefined` a raise of [`Isa::UNDEFINED`], for `Unpredictable` an unpredictable report.
    #[must_use]
    pub fn operation<I: Isa>(self) -> Vec<Node> {
        let mut b = Builder::new();
        match self {
            Self::Undefined => {
                let kind = ops::lit::<I::Exception>(&mut b, I::UNDEFINED.to_word());
                ops::raise(&mut b, kind);
            }
            Self::Unpredictable => ops::unpredictable(&mut b),
        }
        b.nodes().to_vec()
    }
}

/// What a decode function gives: the instruction, or why there is none.
pub type Decoded<I> = Result<I, Decode>;

/// A pattern: the fixed bits and their values, and the width, 16 or 32.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pattern {
    mask: u32,
    value: u32,
    bits: u8,
}

impl Pattern {
    /// The pattern of `bits` bits whose `mask` bits are `value`.
    #[must_use]
    pub const fn new(mask: u32, value: u32, bits: u8) -> Self {
        Self { mask, value, bits }
    }

    /// The fixed bits.
    #[must_use]
    pub const fn mask(self) -> u32 {
        self.mask
    }

    /// The values of the fixed bits.
    #[must_use]
    pub const fn value(self) -> u32 {
        self.value
    }

    /// The width, 16 or 32.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.bits
    }

    /// Whether `insn` (a halfword, or `hw1:hw2`) matches.
    #[must_use]
    pub const fn matches(self, insn: u32) -> bool {
        insn & self.mask == self.value
    }
}

/// The most argument words of a record.
pub const MAX_ARGS: usize = 8;

/// One encoding of an instruction: its name, its pattern, and its decode wrapper.
#[derive(Debug)]
pub struct Encoding<I: 'static> {
    name: &'static str,
    pattern: Pattern,
    decode: fn(u32) -> Decoded<Record<I>>,
}

impl<I> Encoding<I> {
    /// The encoding `name` of `pattern`, decoded by `decode`.
    #[must_use]
    pub const fn new(
        name: &'static str,
        pattern: Pattern,
        decode: fn(u32) -> Decoded<Record<I>>,
    ) -> Self {
        Self {
            name,
            pattern,
            decode,
        }
    }

    /// The name, `T1` and so on.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The pattern.
    #[must_use]
    pub const fn pattern(&self) -> Pattern {
        self.pattern
    }

    /// The record of `insn`, which matches the pattern.
    ///
    /// # Errors
    /// The [`Decode`] of an UNDEFINED or UNPREDICTABLE instance.
    pub fn decode(&self, insn: u32) -> Decoded<Record<I>> {
        (self.decode)(insn)
    }
}

/// An instruction of an ISA, type-erased: its name, its operation, and its encodings.
#[derive(Debug)]
pub struct InstructionEntry<I: 'static> {
    name: &'static str,
    operation: Ir<I, (), ()>,
    encodings: &'static [Encoding<I>],
}

impl<I> InstructionEntry<I> {
    /// The instruction `name` with its `operation` and its `encodings`.
    #[must_use]
    pub const fn new(
        name: &'static str,
        operation: Ir<I, (), ()>,
        encodings: &'static [Encoding<I>],
    ) -> Self {
        Self {
            name,
            operation,
            encodings,
        }
    }

    /// The name, as the architecture names the instruction.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The operation, as the IR argument of the ISA's `step`.
    #[must_use]
    pub const fn operation(&self) -> Ir<I, (), ()> {
        self.operation
    }

    /// The encodings.
    #[must_use]
    pub const fn encodings(&self) -> &'static [Encoding<I>] {
        self.encodings
    }
}

/// One instance: its instruction, its argument words (the fields its operation reads), and its length in bytes.
#[derive(Debug)]
pub struct Record<I: 'static> {
    entry: &'static InstructionEntry<I>,
    args: [u32; MAX_ARGS],
    length: u32,
}

impl<I> Clone for Record<I> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<I> Copy for Record<I> {}

impl<I> Record<I> {
    /// The instance of `entry` with `args`, `length` bytes long.
    #[must_use]
    pub const fn new(
        entry: &'static InstructionEntry<I>,
        args: [u32; MAX_ARGS],
        length: u32,
    ) -> Self {
        Self {
            entry,
            args,
            length,
        }
    }

    /// The instruction.
    #[must_use]
    pub const fn entry(&self) -> &'static InstructionEntry<I> {
        self.entry
    }

    /// The argument words.
    #[must_use]
    pub const fn args(&self) -> &[u32; MAX_ARGS] {
        &self.args
    }

    /// The length in bytes, 2 or 4.
    #[must_use]
    pub const fn length(&self) -> u32 {
        self.length
    }
}
