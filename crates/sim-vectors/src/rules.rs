//! The generator's own rules, one per encoding of the decode tables, written from DDI0553 rB.z for an Armv8-M
//! Mainline PE with the DSP extension and without the Security Extension and the FPU: the encoding's fields and the
//! value classes of each, when an instance is UNPREDICTABLE (anywhere, or anywhere in an IT block), when it writes the
//! pc (in an IT block only as its last instruction), when it is an instruction of another extension the oracles
//! implement, the roles of its registers, which the plan's case gives them, the chosen values of its first operand, and
//! the outcome DDI0553 gives every case of the encoding or those of a condition (BKPT's, a store with the pc as its
//! base, an unaligned access). They don't come from the translator's `effects()` and `case()`: a test compares the two.
//! One case depends on the data, which the generator finds in the access trace instead: a load of the pc from an
//! address that isn't a multiple of 4.
//!
//! A pattern lists the encoding's bits, first halfword first; spaces are ignored. `0` and `1` are fixed bits, the
//! should-be bits `(0)` and `(1)` included at their value; a letter is a field's bit, and the bits of one letter
//! concatenate in order, so `i` in `11110 i 0 1000 S nnnn 0 iii dddd iiiiiiii` is `i:imm3:imm8`.
//!
//! Where an instance is UNPREDICTABLE anywhere is a [`Function`] per field: the fields in pattern order, by first bit,
//! each function given the fields before it, a value of its own field forbidden (UNPREDICTABLE), chosen (allowed, and
//! an edge of the rule's own condition that a test must show), or not chosen (allowed; the generator decides). A
//! condition that joins fields belongs to the last of them. A word is UNPREDICTABLE where one field's function forbids
//! its value ([`Rule::forbids`]). Where a kind keeps values out of the levels (MSR's mask '00', IT's firstcond
//! '1111'), the function forbids them too; a `SEE` line is the decode tables'.
//!
//! The values to test are the rules' too ([`Rule::choices`]): each field, given the exact values of the fields before
//! it, chooses values that its function allows, each naming its class ([`Class`]), through shared helpers by the
//! field's kind.

mod choose;
mod table;

pub(crate) use choose::{Choice, Chooser, Class, Group};
pub(crate) use table::RULES;

use crate::format::{Exception, Final, Outcome, State};
use crate::plan::values::{GENERAL, Listed};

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

/// What a field holds, which gives the levels of its column in an encoding's plan ([`crate::plan::values::levels`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A register: each of its values, a level of its own.
    Reg,
    /// A branch's condition: each of 0 to 13, 14 and 15 being other encodings (IT's `firstcond` takes 0 to 14, as
    /// values of its own).
    Cond,
    /// A shift type with its amount in the field named: each type with four amounts, 0 among them (LSL #0, LSR #32, ASR #32,
    /// RRX).
    Shift(char),
    /// The amount of a [`Kind::Shift`], whose level has it.
    Amount,
    /// A modified immediate `i:imm3:imm8`: a byte, the three replicated forms, a rotated byte.
    ModImm,
    /// An immediate: 0, all ones, its lowest and highest bit, and patterns that tell its bits apart; one bit: 0, 1.
    Imm,
    /// A register list: all registers, the lowest, the highest, and patterns and their complements.
    List,
    /// Each of these values.
    Values(&'static [u32]),
    /// An IT mask: each, of a block of 1, 2, 3, or 4 instructions.
    Mask,
    /// A number of its own, every value but these, which are other instructions': one class, whose value rotates over the
    /// rows (the reserved hints' `h`).
    Number(&'static [u32]),
}

impl Kind {
    /// The kind of the field `letter` of `width` bits, given the rule's own `kinds`: a register letter (`k` CLZ's copy of Rm), the
    /// condition `c`, the amount of a shift, else an immediate.
    pub(crate) fn of(letter: char, kinds: &[(char, Kind)]) -> Self {
        if let Some(&(_, kind)) = kinds.iter().find(|(c, _)| *c == letter) {
            return kind;
        }
        if kinds.iter().any(|(_, k)| *k == Self::Shift(letter)) {
            return Self::Amount;
        }
        match letter {
            'd' | 'n' | 'm' | 'k' | 't' | 'T' | 'a' | 'l' | 'h' | 's' => Self::Reg,
            'c' => Self::Cond,
            _ => Self::Imm,
        }
    }

    /// The number of patterns of a field of this kind `width` bits wide ([`crate::plan::values::levels`]).
    #[cfg(test)]
    pub(crate) fn classes(self, width: usize) -> usize {
        crate::plan::values::levels(self, width).len()
    }
}

/// A modified immediate's fields.
pub(crate) const MOD: &[(char, Kind)] = &[('i', Kind::ModImm)];
/// A shifted register's type `y` and amount `i`.
pub(crate) const SHIFT: &[(char, Kind)] = &[('y', Kind::Shift('i'))];
/// A register list `r`.
pub(crate) const LIST: &[(char, Kind)] = &[('r', Kind::List)];

/// The exclusive monitor of an encoding's cases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Monitor {
    /// Open Access.
    Open,
    /// Set for the store-exclusive's own address and size, or open: the oracles tag the monitor with both,
    /// the M33 with neither (`FAILED_APPROACHES.md:199`).
    Store {
        /// The size in bytes.
        size: u8,
        /// The field of the offset in words, if any.
        imm: Option<char>,
    },
    /// Open, or set at one of two addresses of the data window with each size: CLREX and the load-exclusives.
    Anywhere,
}

/// The roles of an encoding's register fields.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Roles {
    /// A base address: into the data window (SP stays in the stack window, the pc in the code window).
    pub(crate) base: Option<char>,
    /// A small index or offset.
    pub(crate) index: Option<char>,
    /// A branch target: into the code window, with each value of its low two bits.
    pub(crate) target: Option<char>,
    /// A value written to SP: a multiple of 4 (Unicorn keeps SP\[1:0\], which the M33 and QEMU 11 ignore).
    pub(crate) aligned: Option<char>,
    /// The monitor.
    pub(crate) monitor: Monitor,
    /// UNPREDICTABLE unless the instruction's address is a multiple of 4 (LDRD (literal)): the pc is one.
    pub(crate) pc_aligned: fn(Fields) -> bool,
    /// Changes the registers after the other roles: a value whose bits the oracles keep and this ISA hasn't.
    pub(crate) fix: Option<fn(Fields, &mut [u32; 16])>,
}

/// No role: every register an operand.
pub(crate) const PLAIN: Roles = Roles {
    base: None,
    index: None,
    target: None,
    aligned: None,
    monitor: Monitor::Open,
    pc_aligned: never,
    fix: None,
};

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

/// A chosen value: of a field, given the fields before it in pattern order; of a value column ([`Rule::chosen`]),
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

/// A corner: three operands with a value each, which only together show a fault; a row of its own has it.
pub(crate) type Corner = [(char, u32); 3];

/// State an encoding reads besides its registers, the memory, and the flags: a column of its plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reads {
    /// CONTROL.SPSEL, which chooses the SP a register field or an implicit base names [DDI0553 rB.z §B3.4].
    Spsel,
    /// GE [§C2.4.178: SEL].
    Ge,
    /// BASEPRI [§C2.4.126: `BASEPRI_MAX`].
    Basepri,
    /// The pc: a branch's, a literal's, or an operand's.
    Pc,
    /// PRIMASK and FAULTMASK [§C2.4.43, §C2.4.125, §C2.4.126].
    Masks,
    /// N, Z, C, V, Q, and GE [§C2.4.125].
    Apsr,
}

/// What a ruling sets.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Sets {
    /// The exception, as raised, before escalation.
    Raises(&'static Exception),
    /// The instruction completes with Q as this says.
    Q(fn(Fields, &State) -> bool),
    /// The instruction completes: the pc moves on, ITSTATE advances, and nothing else changes.
    Completes,
}

/// The outcome DDI0553 gives the cases of an encoding that `when` names: where the oracles disagree on one and one of
/// them gives it, the generator stores it and records the others' outcomes as the disagreement. A case the oracles
/// agree on another outcome isn't stored but listed, as an undefined word whose agreed outcome isn't its own
/// (`cases::undefined_outcome`), which has no rule.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ruling {
    /// The outcome.
    pub(crate) sets: Sets,
    /// Why, with DDI0553's section.
    pub(crate) reason: &'static str,
    /// The cases: a word the rules let stand, and its state. An instruction its condition skips raises nothing
    /// [DDI0553 rB.z §C1.3.3 p.463 RPCJZ], so it's none of them, but BKPT, which no condition skips [§C2.4.25 p.579].
    pub(crate) when: fn(Fields, &State) -> bool,
}

impl Ruling {
    /// The exception it sets, if it sets one.
    pub(crate) const fn exception(&self) -> Option<&'static Exception> {
        match self.sets {
            Sets::Raises(exception) => Some(exception),
            Sets::Q(_) | Sets::Completes => None,
        }
    }

    /// Whether `outcome` is the one it sets the case of `f` from `state`.
    pub(crate) fn gives(&self, f: Fields, state: &State, outcome: &Outcome) -> bool {
        match (self.sets, outcome) {
            (Sets::Raises(exception), Outcome::Exception(raised)) => raised == exception,
            (Sets::Q(q), Outcome::Final(end)) => q(f, state) == (end.xpsr >> 27 & 1 == 1),
            (Sets::Completes, Outcome::Final(end)) => **end == moved_on(f, state),
            _ => false,
        }
    }
}

/// The end of an instruction of the word of `f` that from `state` only moves the pc on, and ITSTATE in a block [DDI0553 rB.z
/// §E2.1.268 p.2034, `ITAdvance()`].
fn moved_on(f: Fields, state: &State) -> Final {
    let mut regs = state.regs;
    // A first halfword of 32 bits is 0b11101 and above in its top five bits, and no halfword is that.
    regs[15] += if f.word >> 16 == 0 { 2 } else { 4 };
    let it = state.xpsr >> 25 & 3 | (state.xpsr >> 10 & 0x3F) << 2;
    let next = if it.trailing_zeros() >= 3 {
        0
    } else {
        it & 0xE0 | it << 1 & 0x1F
    };
    Final {
        regs,
        xpsr: state.xpsr & !0x0600_FC00 | (next & 3) << 25 | (next >> 2) << 10,
        msp: state.msp,
        psp: state.psp,
        primask: state.primask,
        faultmask: state.faultmask,
        basepri: state.basepri,
        control: state.control,
        writes: Vec::new(),
    }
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
    /// The functions of its fields, each of the fields whose letters it names, which say where it is UNPREDICTABLE
    /// wherever it stands ([`Rule::forbids`]); a field without one allows every value and chooses none.
    functions: &'static [(&'static str, Function)],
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
    /// The irregular values of those registers, of a list.
    pub(crate) values: &'static [Listed],
    /// The chosen values of the value column of a register field, given every field: its first operand's at the bounds
    /// of its operation with the immediate.
    pub(crate) chosen: Option<(char, &'static [Pick])>,
    /// The corners of its operands.
    pub(crate) corners: &'static [Corner],
    /// The state it reads but SPSEL and the pc of a register field, which the words name.
    pub(crate) state: &'static [Reads],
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
        functions: &[],
        in_it: never,
        writes_pc: never,
        foreign: never,
        roles: PLAIN,
        reads: "",
        values: GENERAL,
        chosen: None,
        corners: &[],
        state: &[],
        rulings: &[],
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

    /// The rule, the value column of the register field `letter` with the chosen values `picks`.
    pub(crate) const fn chosen(self, letter: char, picks: &'static [Pick]) -> Self {
        Self {
            chosen: Some((letter, picks)),
            ..self
        }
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

    /// Its fields in pattern order, by first bit: each letter with its bits and the bits of the fields before it.
    fn in_order(&self) -> impl Iterator<Item = (char, Bits, u32)> + '_ {
        self.letters.in_order()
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

    /// The rule, its operands' irregular values those of `values`.
    pub(crate) const fn values(self, values: &'static [Listed]) -> Self {
        Self { values, ..self }
    }

    /// The rule, with a row for each of `corners`.
    pub(crate) const fn corners(self, corners: &'static [Corner]) -> Self {
        Self { corners, ..self }
    }

    /// The rule, reading `state`.
    pub(crate) const fn state(self, state: &'static [Reads]) -> Self {
        Self { state, ..self }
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
        self.rulings
            .iter()
            .any(|r| r.exception() == Some(exception))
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
mod functions;
#[cfg(test)]
mod reads;
#[cfg(test)]
mod rulings;
#[cfg(test)]
mod tests;
