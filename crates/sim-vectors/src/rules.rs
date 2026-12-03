//! The generator's own rules, one per encoding of the decode tables, written from DDI0553 rB.z for an Armv8-M
//! Mainline PE with the DSP extension and without the Security Extension and the FPU: the encoding's fields and the
//! value classes of each, when an instance is UNPREDICTABLE (anywhere, or anywhere in an IT block), when it writes the
//! pc (in an IT block only as its last instruction), when it is an instruction of another extension the oracles
//! implement, the roles of its registers, which the drawn state gives them, and the outcome DDI0553 gives every case of
//! the encoding or those of a condition (BKPT's, a store with the pc as its base, an unaligned access). They don't come from the translator's
//! `effects()` and `case()`: a test compares the two. One case depends on the data, which the generator finds in the
//! access trace instead: a load of the pc from an address that isn't a multiple of 4.
//!
//! A pattern lists the encoding's bits, first halfword first; spaces are ignored. `0` and `1` are fixed bits, the
//! should-be bits `(0)` and `(1)` included at their value; a letter is a field's bit, and the bits of one letter
//! concatenate in order, so `i` in `11110 i 0 1000 S nnnn 0 iii dddd iiiiiiii` is `i:imm3:imm8`.

mod table;

pub(crate) use table::RULES;

use crate::format::{Exception, State};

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
        let bits = self.letters.0.get(name as usize);
        bits.map_or(0, |bits| bits.extract(self.word))
    }
}

/// The bits of each letter of a pattern, by its ASCII code: none of a character it hasn't.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Letters([Bits; 128]);

impl Letters {
    /// The fields: each letter, in the order of its first bit, with its bits.
    pub(crate) fn fields(&self) -> Vec<(char, Bits)> {
        let mut out: Vec<(char, Bits)> = ('A'..='z')
            .zip(&self.0[usize::from(b'A')..])
            .filter(|(c, bits)| c.is_ascii_alphabetic() && bits.0 != 0)
            .map(|(c, bits)| (c, *bits))
            .collect();
        // No two letters share a bit, so the larger mask has the earlier first bit.
        out.sort_by_key(|(_, bits)| std::cmp::Reverse(bits.0));
        out
    }
}

/// The letters of `pattern` with their bits.
pub(crate) const fn letters(pattern: &str) -> Letters {
    let p = pattern.as_bytes();
    let mut out = [Bits(0); 128];
    // From the least significant bit.
    let (mut i, mut bit) = (p.len(), 1u32);
    while i > 0 {
        i -= 1;
        if p[i].is_ascii_alphabetic() {
            out[p[i] as usize].0 |= bit;
        }
        if p[i] != b' ' {
            bit <<= 1;
        }
    }
    Letters(out)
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

/// What a field holds, which gives its value classes: the levels of its column in an encoding's plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A register: each of its values, a level of its own.
    Reg,
    /// A branch's condition: each of 0 to 13, 14 and 15 being other encodings (IT's `firstcond` takes 0 to 14, as
    /// values of its own).
    Cond,
    /// A shift type with its amount in the field named: LSL #0, LSL, LSR #32, LSR, ASR #32, ASR, RRX, ROR.
    Shift(char),
    /// The amount of a [`Kind::Shift`], drawn with it.
    Amount,
    /// A modified immediate `i:imm3:imm8`: a byte, the three replicated forms, a rotated byte.
    ModImm,
    /// An immediate: 0, all ones, another; one bit: 0, 1.
    Imm,
    /// A register list: one register, all of them, another set.
    List,
    /// Each of these values.
    Values(&'static [u32]),
    /// An IT mask: a block of 1, 2, 3, or 4 instructions.
    Mask,
}

impl Kind {
    /// The kind of the field `letter` of `width` bits, given the rule's own `kinds`: a register letter, the
    /// condition `c`, the amount of a shift, else an immediate.
    pub(crate) fn of(letter: char, kinds: &[(char, Kind)]) -> Self {
        if let Some(&(_, kind)) = kinds.iter().find(|(c, _)| *c == letter) {
            return kind;
        }
        if kinds.iter().any(|(_, k)| *k == Self::Shift(letter)) {
            return Self::Amount;
        }
        match letter {
            'd' | 'n' | 'm' | 't' | 'T' | 'a' | 'l' | 'h' | 's' => Self::Reg,
            'c' => Self::Cond,
            _ => Self::Imm,
        }
    }

    /// The number of classes of a field of this kind `width` bits wide.
    pub(crate) fn classes(self, width: usize) -> usize {
        match self {
            Self::Reg => 1 << width,
            Self::Amount => 1,
            Self::Cond => 14,
            Self::Shift(_) => 8,
            Self::ModImm => 5,
            Self::Imm if width == 1 => 2,
            Self::Imm | Self::List => 3,
            Self::Values(values) => values.len(),
            Self::Mask => 4,
        }
    }
}

/// A modified immediate's fields.
pub(crate) const MOD: &[(char, Kind)] = &[('i', Kind::ModImm)];
/// A shifted register's type `y` and amount `i`.
pub(crate) const SHIFT: &[(char, Kind)] = &[('y', Kind::Shift('i'))];
/// A register list `r`.
pub(crate) const LIST: &[(char, Kind)] = &[('r', Kind::List)];

/// How the drawn state treats the exclusive monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Monitor {
    /// Open Access.
    Open,
    /// Set for the store-exclusive's own address and size (usually), or open: the oracles tag the monitor with both,
    /// the M33 with neither (`FAILED_APPROACHES.md:199`).
    Store {
        /// The size in bytes.
        size: u8,
        /// The field of the offset in words, if any.
        imm: Option<char>,
    },
    /// Set anywhere in the data window, or open: CLREX and the load-exclusives.
    Anywhere,
}

/// The roles of an encoding's register fields in the drawn state.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Roles {
    /// A base address: into the data window (SP stays in the stack window, the pc in the code window).
    pub(crate) base: Option<char>,
    /// A small index or offset.
    pub(crate) index: Option<char>,
    /// A branch target: into the code window, usually with the Thumb bit.
    pub(crate) target: Option<char>,
    /// A value written to SP: a multiple of 4 (Unicorn keeps SP\[1:0\], which the M33 and QEMU 11 ignore).
    pub(crate) aligned: Option<char>,
    /// The monitor.
    pub(crate) monitor: Monitor,
    /// UNPREDICTABLE unless the instruction's address is a multiple of 4 (LDRD (literal)): the pc is drawn so.
    pub(crate) pc_aligned: fn(Fields) -> bool,
    /// Changes the drawn registers after the other roles: a value whose bits the oracles keep and this ISA hasn't.
    pub(crate) fix: fn(Fields, &mut [u32; 16]),
}

/// No change of the drawn registers.
pub(crate) const fn unchanged(_: Fields, _: &mut [u32; 16]) {}

/// No role: every register an operand.
pub(crate) const PLAIN: Roles = Roles {
    base: None,
    index: None,
    target: None,
    aligned: None,
    monitor: Monitor::Open,
    pc_aligned: never,
    fix: unchanged,
};

/// The outcome DDI0553 gives the cases of an encoding that `when` names: where the oracles disagree on one and one of
/// them gives it, the generator stores it and records the others' outcomes as the disagreement. A case the oracles
/// agree on another outcome isn't stored but listed, as an undefined word whose agreed outcome isn't its own
/// (`cases::undefined_outcome`), which has no rule.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ruling {
    /// The exception, as raised, before escalation.
    pub(crate) exception: &'static Exception,
    /// Why, with DDI0553's section.
    pub(crate) reason: &'static str,
    /// The cases: a word the rules let stand, and its state. An instruction its condition skips raises nothing
    /// [DDI0553 rB.z §C1.3.3 p.463 RPCJZ], so it's none of them, but BKPT, which no condition skips [§C2.4.25 p.579].
    pub(crate) when: fn(Fields, &State) -> bool,
}

/// A field of an encoding: its letter, its kind, and its bits.
pub(crate) type Field = (char, Kind, Bits);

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
    /// The kinds of the fields the letters don't give.
    pub(crate) kinds: &'static [(char, Kind)],
    /// UNPREDICTABLE wherever it stands.
    pub(crate) unpredictable: fn(Fields) -> bool,
    /// UNPREDICTABLE anywhere in an IT block.
    pub(crate) in_it: fn(Fields) -> bool,
    /// It writes the pc: UNPREDICTABLE in an IT block but as its last instruction.
    pub(crate) writes_pc: fn(Fields) -> bool,
    /// An instruction the oracles implement and the tables leave out: no case. TT and TTT, which need no Security
    /// Extension [DDI0553 rB.z §C2.4.254]; BXNS, BLXNS, VLLDM, and VLSTM, the Security Extension's; AUTG and BXAUT,
    /// PACBTI's.
    pub(crate) foreign: fn(Fields) -> bool,
    /// The roles of its registers.
    pub(crate) roles: Roles,
    /// The register fields it reads as values besides n, m, a, and s ([`Rule::operands`]).
    pub(crate) reads: &'static str,
    /// The outcomes DDI0553 gives its cases, or those of a condition: the first whose case it is.
    pub(crate) rulings: &'static [Ruling],
}

/// The rule of the encoding `encoding` of `instruction` of `pattern`: no case, no pc write, no role.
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
        kinds: &[],
        unpredictable: never,
        in_it: never,
        writes_pc: never,
        foreign: never,
        roles: PLAIN,
        reads: "",
        rulings: &[],
    }
}

impl Rule {
    /// The rule, UNPREDICTABLE where `f` says.
    pub(crate) const fn u(self, f: fn(Fields) -> bool) -> Self {
        Self {
            unpredictable: f,
            ..self
        }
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

    /// The rule, another extension's where `f` says.
    pub(crate) const fn foreign(self, f: fn(Fields) -> bool) -> Self {
        Self { foreign: f, ..self }
    }

    /// The rule with these roles.
    pub(crate) const fn roles(self, roles: Roles) -> Self {
        Self { roles, ..self }
    }

    /// The rule with these kinds.
    pub(crate) const fn kinds(self, kinds: &'static [(char, Kind)]) -> Self {
        Self { kinds, ..self }
    }

    /// The rule, its outcomes set by `rulings`, the first whose case it is.
    pub(crate) const fn rulings(self, rulings: &'static [Ruling]) -> Self {
        Self { rulings, ..self }
    }

    /// The rule, reading the register fields `letters` as values too.
    pub(crate) const fn reads(self, letters: &'static str) -> Self {
        Self {
            reads: letters,
            ..self
        }
    }

    /// The outcome DDI0553 gives the case of `word` from `state`, if a ruling sets it: the first whose case it is.
    pub(crate) fn ruling(&self, word: u32, state: &State) -> Option<Ruling> {
        let f = self.fields_of(word);
        self.rulings.iter().copied().find(|r| (r.when)(f, state))
    }

    /// Whether a ruling of it sets `exception`.
    pub(crate) fn rules(&self, exception: &Exception) -> bool {
        self.rulings.iter().any(|r| r.exception == exception)
    }

    /// The register fields whose values it reads, in their order: n, m, a, s, and those of [`Rule::reads`], of 3 or 4
    /// bits, but a base, an index, or a target, which hold addresses.
    pub(crate) fn operands(&self) -> Vec<char> {
        let r = &self.roles;
        let roles = [r.base, r.index, r.target];
        self.fields()
            .iter()
            .filter(|(_, kind, bits)| *kind == Kind::Reg && bits.len() >= 3)
            .map(|f| f.0)
            .filter(|c| "nmas".contains(*c) || self.reads.contains(*c))
            .filter(|c| !roles.contains(&Some(*c)))
            .collect()
    }

    /// The field values of `word`, an instance of it.
    pub(crate) const fn fields_of(&self, word: u32) -> Fields<'_> {
        Fields::new(word, &self.letters)
    }

    /// Its fields, each with its kind and bits.
    pub(crate) fn fields(&self) -> Vec<Field> {
        self.letters
            .fields()
            .into_iter()
            .map(|(c, bits)| (c, Kind::of(c, self.kinds), bits))
            .collect()
    }
}

/// Never.
pub(crate) const fn never(_: Fields) -> bool {
    false
}

/// Always.
pub(crate) const fn always(_: Fields) -> bool {
    true
}

/// Every case.
pub(crate) const fn every_case(_: Fields, _: &State) -> bool {
    true
}

/// Whether the field `c` is `v`.
pub(crate) fn is(f: Fields, c: char, v: u32) -> bool {
    f.get(c) == v
}

/// Whether one of the register fields `names` is SP or the pc.
pub(crate) fn bad(f: Fields, names: &str) -> bool {
    names.chars().any(|c| matches!(f.get(c), 13 | 15))
}

/// Whether one of the register fields `names` is the pc.
pub(crate) fn pc(f: Fields, names: &str) -> bool {
    names.chars().any(|c| f.get(c) == 15)
}

/// Whether one of the register fields `names` is SP.
pub(crate) fn sp(f: Fields, names: &str) -> bool {
    names.chars().any(|c| f.get(c) == 13)
}

/// The registers of a list: the bits of `r`, and `P` (the pc) and `M` (LR) where the encoding has them.
pub(crate) fn count(f: Fields) -> u32 {
    f.get('r').count_ones() + f.get('P') + f.get('M')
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
mod reads;
#[cfg(test)]
mod rulings;
#[cfg(test)]
mod tests;
