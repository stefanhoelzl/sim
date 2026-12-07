//! The generator's own rules, one per encoding of the decode tables, written from DDI0553 rB.z for an Armv8-M
//! Mainline PE with the DSP extension and without the Security Extension and the FPU: which words of an encoding
//! stand. A word stands where no field's function makes it UNPREDICTABLE (anywhere, or anywhere in an IT block), where
//! it writes the pc only as the last instruction of an IT block, at a pc that is a multiple of 4 where it needs one, and
//! where it is no instruction of another extension the board implements ([`foreign`]). The fields' types, roles, and
//! test values are the decoder's and the plan's (specs/planned/hw-oracle/plan-columns.md).
//!
//! A pattern lists the encoding's bits, first halfword first; spaces are ignored. `0` and `1` are fixed bits, the
//! should-be bits `(0)` and `(1)` included at their value; a letter is a field's bit, and the bits of one letter
//! concatenate in order, so `i` in `11110 i 0 1000 S nnnn 0 iii dddd iiiiiiii` is `i:imm3:imm8`. A letter names the
//! decoder's field of the same bits, the plan's column.
//!
//! Where an instance is UNPREDICTABLE anywhere is a [`Function`] per field: the fields in pattern order, by first bit,
//! each function given the fields before it, a value of its own field forbidden (UNPREDICTABLE), chosen (allowed, and
//! an edge of the rule's own condition that a test must show), or not chosen (allowed; the generator decides). A
//! condition that joins fields belongs to the last of them. A word is UNPREDICTABLE where one field's function forbids
//! its value ([`Rule::forbids`]); a `SEE` line is the decode tables'.
//!
//! The values to test are the rules' too ([`Rule::choices`]): each field, given the exact values of the fields before
//! it, chooses values that its function allows, each naming its class ([`Class`]), from its type's test values.

mod choose;
mod table;

pub(crate) use choose::{Choice, Chooser, Class, Group};
pub(crate) use table::RULES;

use crate::format::Insn;

/// The field values of one instruction word of a pattern.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fields<'p> {
    word: u32,
    letters: &'p Letters,
}

impl<'p> Fields<'p> {
    /// The fields of `word` (a halfword, or `hw1:hw2`) in the pattern of `letters`.
    pub(crate) const fn new(word: u32, letters: &'p Letters) -> Self {
        Self { word, letters }
    }

    /// The value of the field `name`, 0 if the pattern has none.
    pub(crate) fn get(self, name: char) -> u32 {
        let bits = self.letters.bits.get(name as usize);
        bits.map_or(0, |bits| bits.extract(self.word))
    }

    /// The word.
    pub(crate) const fn word(self) -> u32 {
        self.word
    }
}

/// The bits of each letter of a pattern, by its ASCII code (none of a character it hasn't), and its letters in pattern
/// order, by first bit, derived once.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Letters {
    bits: [Bits; 128],
    /// The letters by first bit: the first `count` of them. A pattern has at most the 52 letters.
    order: [u8; 52],
    count: usize,
}

impl Letters {
    /// The fields: each letter, in the order of its first bit, with its bits.
    pub(crate) fn fields(&self) -> Vec<(char, Bits)> {
        self.in_order().map(|(c, bits, _)| (c, bits)).collect()
    }

    /// The fields in the order of their first bits: each letter with its bits and the bits of the fields before it.
    fn in_order(&self) -> impl Iterator<Item = (char, Bits, u32)> + '_ {
        let letters = self.order[..self.count].iter();
        letters.scan(0, |before, &c| {
            let (bits, earlier) = (self.bits[usize::from(c)], *before);
            *before |= bits.0;
            Some((char::from(c), bits, earlier))
        })
    }
}

/// The letters of `pattern` with their bits.
pub(crate) const fn letters(pattern: &str) -> Letters {
    let p = pattern.as_bytes();
    let mut bits = [Bits(0); 128];
    // From the least significant bit.
    let (mut i, mut bit) = (p.len(), 1u32);
    while i > 0 {
        i -= 1;
        if p[i].is_ascii_alphabetic() {
            bits[p[i] as usize].0 |= bit;
        }
        if p[i] != b' ' {
            bit <<= 1;
        }
    }
    // From the most significant bit, each letter where it first stands.
    let (mut order, mut count) = ([0; 52], 0);
    while i < p.len() {
        if p[i].is_ascii_alphabetic() && !listed(&order, count, p[i]) {
            order[count] = p[i];
            count += 1;
        }
        i += 1;
    }
    Letters { bits, order, count }
}

/// Whether `c` is one of the first `count` of `order`.
const fn listed(order: &[u8; 52], count: usize, c: u8) -> bool {
    let mut k = 0;
    while k < count {
        if order[k] == c {
            return true;
        }
        k += 1;
    }
    false
}

/// The characters of `pattern`'s bits, from the most significant.
fn bytes(pattern: &str) -> impl Iterator<Item = u8> + '_ {
    pattern.bytes().filter(|&c| c != b' ')
}

/// The bits of `pattern`: its width (16 or 32), the fixed bits, and their values.
pub(crate) fn fixed(pattern: &str) -> (u8, u32, u32) {
    let (mut width, mut mask, mut value) = (0, 0, 0);
    for c in bytes(pattern) {
        width += 1;
        mask = mask << 1 | u32::from(c == b'0' || c == b'1');
        value = value << 1 | u32::from(c == b'1');
    }
    (width, mask, value)
}

/// The bits of a field in the word, as a mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bits(u32);

impl Bits {
    /// No bit: a field the pattern hasn't.
    pub(crate) const NONE: Self = Self(0);

    /// The bits of `mask`.
    pub(crate) const fn new(mask: u32) -> Self {
        Self(mask)
    }

    /// The number of them.
    pub(crate) const fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    /// The word of the field's value `v`: its bits at these.
    pub(crate) const fn deposit(self, v: u32) -> u32 {
        let (mut mask, mut v, mut word) = (self.0, v, 0);
        while mask != 0 {
            word |= (v & 1) << mask.trailing_zeros();
            mask &= mask - 1;
            v >>= 1;
        }
        word
    }

    /// The field's value in `word`: its bits there, the inverse of [`Bits::deposit`].
    pub(crate) const fn extract(self, word: u32) -> u32 {
        if self.0 == 0 {
            return 0;
        }
        let low = self.0 >> self.0.trailing_zeros();
        if low & low.wrapping_add(1) == 0 {
            return word >> self.0.trailing_zeros() & low;
        }
        let (mut mask, mut v, mut weight) = (self.0, 0, 0);
        while mask != 0 {
            v |= (word >> mask.trailing_zeros() & 1) << weight;
            mask &= mask - 1;
            weight += 1;
        }
        v
    }
}

/// A field's verdict on one of its values, given the fields before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// UNPREDICTABLE.
    Forbidden,
    /// Allowed, and an edge of the rule's own condition that a test must show.
    Chosen,
    /// Allowed; the generator decides.
    NotChosen,
}

/// A chosen value: of a field, given the fields before it in pattern order; of a value column (the plan's hints),
/// given every field.
pub(crate) type Pick = fn(Fields) -> u32;

/// A field's function: given a [`Fields`] that holds only the fields before it in pattern order, its verdict on each of
/// its values, as a function of the value plus a list of its chosen values. A pick of a value the function forbids
/// chooses nothing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Function {
    /// Whether a value is UNPREDICTABLE.
    forbidden: fn(Fields, u32) -> bool,
    /// The chosen values.
    chosen: &'static [Pick],
}

impl Function {
    /// The function that forbids where `forbidden` says and chooses nothing.
    pub(crate) const fn forbid(forbidden: fn(Fields, u32) -> bool) -> Self {
        Self {
            forbidden,
            chosen: &[],
        }
    }

    /// The function, choosing the values of `chosen`.
    pub(crate) const fn choose(self, chosen: &'static [Pick]) -> Self {
        Self { chosen, ..self }
    }

    /// The chosen values.
    pub(crate) const fn picks(&self) -> &'static [Pick] {
        self.chosen
    }

    /// The verdict on `v`, given the fields `before` it.
    pub(crate) fn verdict(&self, before: Fields, v: u32) -> Verdict {
        if (self.forbidden)(before, v) {
            Verdict::Forbidden
        } else if self.chosen.iter().any(|pick| pick(before) == v) {
            Verdict::Chosen
        } else {
            Verdict::NotChosen
        }
    }
}

/// A register field that is neither SP nor the pc.
pub(crate) const NO_SP_PC: Function = Function::forbid(|_, r| matches!(r, 13 | 15));

/// A register field that isn't SP.
pub(crate) const NO_SP: Function = Function::forbid(|_, r| r == 13);

/// A field that forbids every value: a rule of it has no word.
#[cfg(test)]
pub(crate) const NEVER: Function = Function::forbid(|_, _| true);

/// A register field that isn't the pc.
pub(crate) const NO_PC: Function = Function::forbid(|_, r| r == 15);

/// The rule of one encoding.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rule {
    /// The instruction's name in the decode tables.
    pub(crate) instruction: &'static str,
    /// The encoding's name there.
    pub(crate) encoding: &'static str,
    /// Its bits and fields.
    pub(crate) pattern: &'static str,
    /// The bits of each letter of the pattern, derived from it once.
    letters: Letters,
    /// The functions of its fields, each of the fields whose letters it names, which say where it is UNPREDICTABLE
    /// wherever it stands ([`Rule::forbids`]); a field without one allows every value and chooses none.
    functions: &'static [(&'static str, Function)],
    /// UNPREDICTABLE anywhere in an IT block.
    pub(crate) in_it: fn(Fields) -> bool,
    /// It writes the pc: UNPREDICTABLE in an IT block but as its last instruction.
    pub(crate) writes_pc: fn(Fields) -> bool,
    /// UNPREDICTABLE unless the instruction's address is a multiple of 4 (LDRD (literal)): the pc is one.
    pub(crate) pc_aligned: fn(Fields) -> bool,
}

/// The rule of the encoding `encoding` of `instruction` of `pattern`: every word stands anywhere.
pub(crate) const fn r(
    instruction: &'static str,
    encoding: &'static str,
    pattern: &'static str,
) -> Rule {
    Rule {
        instruction,
        encoding,
        pattern,
        letters: letters(pattern),
        functions: &[],
        in_it: never,
        writes_pc: never,
        pc_aligned: never,
    }
}

impl Rule {
    /// The rule with the functions of its fields `functions`, each of the fields whose letters it names.
    pub(crate) const fn functions(self, functions: &'static [(&'static str, Function)]) -> Self {
        Self { functions, ..self }
    }

    /// The function of the field `letter`, if it has one.
    pub(crate) fn function(&self, letter: char) -> Option<&Function> {
        let named = self.functions.iter().find(|(l, _)| l.contains(letter));
        named.map(|(_, function)| function)
    }

    /// Whether the word of `f` is UNPREDICTABLE: a field's function, given the fields before it in pattern order,
    /// forbids its value.
    pub(crate) fn forbids(&self, f: Fields) -> bool {
        !self.functions.is_empty()
            && self.in_order().any(|(c, bits, before)| {
                self.function(c).is_some_and(|function| {
                    let earlier = Fields::new(f.word & before, &self.letters);
                    (function.forbidden)(earlier, bits.extract(f.word))
                })
            })
    }

    /// Whether the word of `f` is an instruction of another extension the board implements ([`foreign`]).
    pub(crate) fn foreign(&self, f: Fields) -> bool {
        foreign(Insn::from_word(f.word, fixed(self.pattern).0 == 32))
    }

    /// Its fields in pattern order, by first bit: each letter with its bits and the bits of the fields before it.
    fn in_order(&self) -> impl Iterator<Item = (char, Bits, u32)> + '_ {
        self.letters.in_order()
    }

    /// The letter of the field of the bits `bits`, if the pattern has one.
    pub(crate) fn letter(&self, bits: Bits) -> Option<char> {
        let fields = self.letters.fields();
        fields.into_iter().find(|f| f.1 == bits).map(|f| f.0)
    }

    /// The rule, UNPREDICTABLE in an IT block where `f` says.
    pub(crate) const fn it(self, f: fn(Fields) -> bool) -> Self {
        Self { in_it: f, ..self }
    }

    /// The rule, writing the pc where `f` says.
    pub(crate) const fn pc(self, f: fn(Fields) -> bool) -> Self {
        Self {
            writes_pc: f,
            ..self
        }
    }

    /// The rule, UNPREDICTABLE at a pc that isn't a multiple of 4 where `f` says.
    pub(crate) const fn aligned_pc(self, f: fn(Fields) -> bool) -> Self {
        Self {
            pc_aligned: f,
            ..self
        }
    }

    /// The field values of `word`, an instance of it.
    pub(crate) const fn fields_of(&self, word: u32) -> Fields<'_> {
        Fields::new(word, &self.letters)
    }
}

/// An instruction the board implements and the decode tables leave out: no case of an encoding and no undefined word
/// has it.
#[derive(Clone, Copy, Debug)]
struct Foreign {
    /// Whether it is of 32 bits.
    wide: bool,
    /// The bits that tell it.
    mask: u32,
    /// Their values.
    value: u32,
}

/// The instructions of other extensions [DDI0553 rB.z]: SG, the Security Extension's (§C2.4.180); BXNS and BLXNS, its
/// too (bit 2 of BX and BLX, §C2.4.30, §C2.4.28); TT and its forms, which need no Security Extension (STREX's Rt 15,
/// §C2.4.254); VLLDM and VLSTM, the Security Extension's (in the coprocessor space, §C2.4.299, §C2.4.300); AUTG and
/// BXAUT, PACBTI's (SMMLA's Rd 15).
const FOREIGN: [Foreign; 5] = [
    Foreign {
        wide: true,
        mask: 0xFFFF_FFFF,
        value: 0xE97F_E97F,
    },
    Foreign {
        wide: false,
        mask: 0xFF07,
        value: 0x4704,
    },
    Foreign {
        wide: true,
        mask: 0xFFF0_F000,
        value: 0xE840_F000,
    },
    Foreign {
        wide: true,
        mask: 0xFFE0_FF00,
        value: 0xEC20_0A00,
    },
    Foreign {
        wide: true,
        mask: 0xFFF0_0FE0,
        value: 0xFB50_0F00,
    },
];

/// Whether `insn` is an instruction of another extension the board implements ([`FOREIGN`]).
pub(crate) fn foreign(insn: Insn) -> bool {
    let (wide, word) = (matches!(insn, Insn::Wide(..)), insn.word());
    FOREIGN
        .iter()
        .any(|f| f.wide == wide && word & f.mask == f.value)
}

/// Never.
pub(crate) const fn never(_: Fields) -> bool {
    false
}

/// Always.
pub(crate) const fn always(_: Fields) -> bool {
    true
}

/// Whether the field `c` is `v`.
pub(crate) fn is(f: Fields, c: char, v: u32) -> bool {
    f.get(c) == v
}

/// Whether one of the register fields `names` is the pc.
pub(crate) fn pc(f: Fields, names: &str) -> bool {
    names.chars().any(|c| f.get(c) == 15)
}

/// The rule of the encoding `encoding` of the instruction `instruction`.
pub(crate) fn rule(instruction: &str, encoding: &str) -> Option<&'static Rule> {
    RULES
        .iter()
        .find(|r| r.instruction == instruction && r.encoding == encoding)
}

#[cfg(test)]
mod dual;
#[cfg(test)]
mod facts;
#[cfg(test)]
mod functions;
#[cfg(test)]
mod reads;
#[cfg(test)]
mod rulings;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod typed;
