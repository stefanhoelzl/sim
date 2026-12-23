//! Decoding: patterns, encodings, the instruction entries an ISA lists, records, and the decode tables computed at
//! compile time from the entries.
//!
//! A 16-bit pattern is in the low half of its mask and value; a 32-bit one has its first halfword in the high half.
//! The tables, type-erased: the 16-bit table has one entry per halfword; the 32-bit tables have a group per first
//! halfword, the set of encodings whose first halfword matches, and per group a small table indexed by the bits of
//! the second halfword its encodings fix. In every entry the most specific pattern wins: the one with the most fixed
//! bits.

use core::marker::PhantomData;

use super::field::EncodingField;
use super::isa::Isa;

/// Why an encoding doesn't decode to an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Decode {
    /// UNDEFINED.
    Undefined,
    /// UNPREDICTABLE.
    Unpredictable,
}

/// What a decode function gives: the instruction, or why there is none.
pub type Decoded<I> = Result<I, Decode>;

/// A pattern: the fixed bits and their values, the width, 16 or 32, and a SEE: a field value whose words are another
/// encoding's, which the decode tables give the next pattern that matches them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pattern {
    mask: u32,
    value: u32,
    bits: u8,
    see_mask: u32,
    see_value: u32,
}

impl Pattern {
    /// The pattern of `bits` bits whose `mask` bits are `value`.
    #[must_use]
    pub const fn new(mask: u32, value: u32, bits: u8) -> Self {
        Self {
            mask,
            value,
            bits,
            see_mask: 0,
            see_value: 0,
        }
    }

    /// The pattern whose words with the first halfword's bits `mask` at `value` are another encoding's, a SEE: a field's
    /// value (the `encoding` attribute's `name: Type[width] != 0b...`). Of a 32-bit pattern it names the first halfword,
    /// where the decode tables look for it, and of a 16-bit one the halfword.
    #[must_use]
    pub const fn see(self, mask: u16, value: u16) -> Self {
        let shift = if self.bits == 32 { 16 } else { 0 };
        Self {
            see_mask: (mask as u32) << shift,
            see_value: (value as u32) << shift,
            ..self
        }
    }

    /// Whether `insn` is a word of its SEE, another encoding's.
    #[must_use]
    pub const fn sees(self, insn: u32) -> bool {
        self.see_mask != 0 && insn & self.see_mask == self.see_value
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

    /// Whether `insn` (a halfword, or `hw1:hw2`) matches: its fixed bits, and not its SEE.
    #[must_use]
    pub const fn matches(self, insn: u32) -> bool {
        insn & self.mask == self.value && !self.sees(insn)
    }
}

/// One encoding of an instruction: its name, its pattern, its fields, its decode wrapper, and its facts.
#[derive(Debug)]
pub struct Encoding<I: Isa> {
    name: &'static str,
    pattern: Pattern,
    fields: &'static [EncodingField<I>],
    decode: fn(u32) -> Decoded<Record<I>>,
    facts: fn(u32) -> Decoded<I::Facts>,
}

impl<I: Isa> Encoding<I> {
    /// The encoding `name` of `pattern` and `fields`, decoded by `decode`, its words' facts given by `facts`.
    #[must_use]
    pub const fn new(
        name: &'static str,
        pattern: Pattern,
        fields: &'static [EncodingField<I>],
        decode: fn(u32) -> Decoded<Record<I>>,
        facts: fn(u32) -> Decoded<I::Facts>,
    ) -> Self {
        Self {
            name,
            pattern,
            fields,
            decode,
            facts,
        }
    }

    /// The fields, in pattern order.
    #[must_use]
    pub const fn fields(&self) -> &'static [EncodingField<I>] {
        self.fields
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

    /// The facts of `insn`, which matches the pattern: its instruction's [`facts`](super::__private::Translation::facts)
    /// of the instance it decodes to.
    ///
    /// # Errors
    /// The [`Decode`] of an UNDEFINED or UNPREDICTABLE instance.
    pub fn facts(&self, insn: u32) -> Decoded<I::Facts> {
        (self.facts)(insn)
    }
}

/// An instruction of the ISA `I`, type-erased: its name and its encodings.
#[derive(Debug)]
pub struct InstructionEntry<I: Isa> {
    name: &'static str,
    encodings: &'static [Encoding<I>],
    isa: PhantomData<fn() -> I>,
}

impl<I: Isa> InstructionEntry<I> {
    /// The instruction `name` with its `encodings`.
    #[must_use]
    pub const fn new(name: &'static str, encodings: &'static [Encoding<I>]) -> Self {
        Self {
            name,
            encodings,
            isa: PhantomData,
        }
    }

    /// The name, as the vendor's manual names the instruction.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The encodings.
    #[must_use]
    pub const fn encodings(&self) -> &'static [Encoding<I>] {
        self.encodings
    }
}

/// One instance: its instruction and its length in bytes.
#[derive(Debug)]
pub struct Record<I: Isa> {
    entry: &'static InstructionEntry<I>,
    length: u32,
}

impl<I: Isa> Clone for Record<I> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<I: Isa> Copy for Record<I> {}

impl<I: Isa> Record<I> {
    /// The instance of `entry`, `length` bytes long.
    #[must_use]
    pub const fn new(entry: &'static InstructionEntry<I>, length: u32) -> Self {
        Self { entry, length }
    }

    /// The instruction.
    #[must_use]
    pub const fn entry(&self) -> &'static InstructionEntry<I> {
        self.entry
    }

    /// The length in bytes, 2 or 4.
    #[must_use]
    pub const fn length(&self) -> u32 {
        self.length
    }
}
