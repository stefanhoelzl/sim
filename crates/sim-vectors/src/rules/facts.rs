//! The translator's facts against the encodings' names and fields (specs/planned/hw-oracle/facts.md), one test per
//! encoding: on each word the plan makes, the access's transfer and size are the names', its base and index 3a's typed
//! fields, a literal's offset and a list's bytes its fields', its writeback and indexing the fields P and W, the
//! pc-relative operand the names', and the flags, Q, and GE it reads those of its condition, its shift, and its name;
//! a word without facts is UNDEFINED. The plan takes its columns from these facts (plan/facts.rs).
//!
//! The SP of an access's base or of a write is SPSEL's in the facts, as the SP of an encoding that names none.

use std::collections::BTreeMap;

use sim::desc::__private::{Encoding, EncodingField};
use sim::desc::Isa as _;
use sim_isa_armv8m::Armv8m;
use sim_isa_armv8m::facts::{Access, Base, Facts, Offset, PcRelative, Size, State, Transfer};
use sim_isa_armv8m::fields::FieldKind;

use super::{Fields, Rule, fixed, rule};
use crate::cases::Class;
use crate::inputs::Rows;
use crate::plan::Plan;

/// The encoding named `name`, `instruction encoding`: its indices in the tables, the encoding, and its rule.
fn encoding(name: &str) -> ((usize, usize), &'static Encoding<Armv8m>, &'static Rule) {
    let mut all = Armv8m::INSTRUCTIONS
        .iter()
        .enumerate()
        .flat_map(|(i, entry)| {
            let encodings = entry.encodings().iter().enumerate();
            encodings.map(move |(e, encoding)| ((i, e), entry.name(), encoding))
        });
    let (at, instruction, encoding) = all
        .find(|(_, instruction, e)| format!("{instruction} {}", e.name()) == name)
        .unwrap();
    (at, encoding, rule(instruction, encoding.name()).unwrap())
}

/// The value of `field` in `word`: its parts' bits joined, the first highest.
fn value(field: &EncodingField<Armv8m>, word: u32) -> u32 {
    field.parts().iter().fold(0, |v, &(lowest, width)| {
        v << width | word >> lowest & (u32::MAX >> (32 - width))
    })
}

/// One word of the plan of an encoding.
struct Word<'p> {
    rule: &'p Rule,
    encoding: &'static Encoding<Armv8m>,
    bits: u32,
    f: Fields<'p>,
}

impl Word<'_> {
    /// The value of the decoder's field of a kind of `kinds`, if the encoding has one.
    fn typed(&self, kinds: &[FieldKind]) -> Option<u32> {
        let fields = self.encoding.fields().iter();
        let mut of_kind = fields.filter(|field| kinds.contains(&field.kind()));
        of_kind.next().map(|field| value(field, self.bits))
    }

    /// The instruction's name.
    fn name(&self) -> &'static str {
        self.rule.instruction
    }

    /// Whether the instruction's name starts with one of `prefixes`.
    fn named(&self, prefixes: &[&str]) -> bool {
        prefixes.iter().any(|p| self.name().starts_with(p))
    }
}

/// A fact that differs, `what`, where `same` is false.
fn same(same: bool, what: &'static str) -> Option<&'static str> {
    (!same).then_some(what)
}

/// The transfer the names give the word: a load (LD, and TB's table), a store (ST), a preload (PL, and the reserved
/// hints of an address, all but T1 and T2); none of the others.
fn transfer(w: &Word) -> Option<fn(&Transfer) -> bool> {
    let addressed = !matches!(w.rule.encoding, "T1" | "T2");
    if w.named(&["LD", "TB"]) {
        Some(|t| matches!(t, Transfer::Load(_)))
    } else if w.named(&["ST"]) {
        Some(|t| matches!(t, Transfer::Store(_)))
    } else if w.named(&["PL"]) || w.name() == "Reserved hint" && addressed {
        Some(|t| matches!(t, Transfer::Preload))
    } else {
        None
    }
}

/// The registers of a list: its field `r`, and the pc (P) and LR (M) of the encodings that give them bits of their own.
fn listed(w: &Word) -> u32 {
    w.f.get('r').count_ones() + w.f.get('P') + w.f.get('M')
}

/// The size the name gives an access: the words of the list (LDM, STM, their aliases), two words (LDRD, STRD), TB's
/// entry by H, else a byte (B) or a halfword (H) after the mnemonic's first three letters, a word otherwise.
fn size(w: &Word) -> Size {
    let f = w.f;
    if w.named(&["LDM", "STM"]) {
        return Size::Words(listed(w));
    }
    if w.named(&["LDRD", "STRD"]) {
        return Size::Words(2);
    }
    if w.named(&["TB"]) {
        return Size::Bytes(1 << f.get('H'));
    }
    let mnemonic = w.name().split([' ', ',']).next().unwrap_or_default();
    let suffix = mnemonic.get(3..).unwrap_or_default();
    Size::Bytes(if suffix.contains('B') {
        1
    } else if suffix.contains('H') {
        2
    } else {
        4
    })
}

/// The access's transfer and size against the names.
fn shape(w: &Word, access: Option<&Access>) -> Vec<Option<&'static str>> {
    let Some(a) = access else {
        return vec![same(transfer(w).is_none(), "an access")];
    };
    let size_of = match a.transfer {
        Transfer::Load(size) | Transfer::Store(size) => Some(size),
        Transfer::Preload => None,
    };
    vec![
        same(transfer(w).is_some_and(|t| t(&a.transfer)), "the transfer"),
        same(size_of.is_none_or(|s| s == size(w)), "the size"),
    ]
}

/// The base against the decoder's base field: the register it names, SP where it names none; the pc where it names
/// the pc or none (a literal).
fn base(w: &Word, a: &Access) -> Option<&'static str> {
    let field = w.typed(&[FieldKind::Base, FieldKind::WbBase]);
    let same_base = match a.base {
        Base::Register(r) => field.map_or(r == 13, |n| n == r),
        Base::Pc => field.is_none_or(|n| n == 15),
    };
    same(same_base, "the base")
}

/// The offset against the decoder's index field: an index of its register, an immediate where it has none or names the
/// pc (the literal form, whose immediate holds the index field).
fn offset(w: &Word, a: &Access) -> Option<&'static str> {
    let field = w.typed(&[FieldKind::Index]);
    match a.offset {
        Offset::Index { register, .. } => same(field == Some(register), "the index"),
        Offset::Immediate(_) => same(field.is_none() || a.base == Base::Pc, "an immediate offset"),
    }
}

/// A literal's offset: its `imm12`, or its `imm8` in words of the 16-bit form and LDRD's, subtracted where U is 0.
fn literal(w: &Word) -> i32 {
    let words = w.named(&["LDRD"]) || fixed(w.rule.pattern).0 == 16;
    let imm = (w.f.get('i') << if words { 2 } else { 0 }).cast_signed();
    if !w.rule.pattern.contains('U') || w.f.get('U') == 1 {
        imm
    } else {
        imm.wrapping_neg()
    }
}

/// The offset of a literal, which names no base, and of LDM and STM, the list's bytes, below the base for LDMDB and
/// STMDB.
fn offsets(w: &Word, a: &Access) -> Vec<Option<&'static str>> {
    let base_field = w.typed(&[FieldKind::Base, FieldKind::WbBase]);
    if a.base == Base::Pc && base_field.is_none() {
        return vec![same(
            a.offset == Offset::Immediate(literal(w)),
            "a literal's offset",
        )];
    }
    if base_field.is_none() || a.base == Base::Pc || !w.named(&["LDM", "STM"]) {
        return Vec::new();
    }
    let bytes = (4 * listed(w)).cast_signed();
    let offset = if w.name().contains("DB") {
        bytes.wrapping_neg()
    } else {
        bytes
    };
    vec![same(
        a.offset == Offset::Immediate(offset),
        "a list's bytes",
    )]
}

/// Writeback and post-indexing against the fields P and W of the forms that have both with U, and the direction of
/// LDM and STM.
fn indexing(w: &Word, a: &Access) -> Vec<Option<&'static str>> {
    let letters = |s: &str| s.chars().all(|c| w.rule.pattern.contains(c));
    let mut found = Vec::new();
    if letters("PUW") {
        found.push(same(a.post == (w.f.get('P') == 0), "post-indexed"));
        found.push(same(a.writeback == (w.f.get('W') == 1), "writeback"));
    } else if w.named(&["LDM", "STM"]) {
        found.push(same(a.post != w.name().contains("DB"), "post-indexed"));
        if letters("W") {
            found.push(same(a.writeback == (w.f.get('W') == 1), "writeback"));
        }
    } else {
        found.push(same(!a.post, "post-indexed"));
    }
    found
}

/// The operand of the word's address against the names: ADR's address, BLX's link, the branches' target.
fn pc(w: &Word, facts: &Facts) -> Option<&'static str> {
    let kind = match w.name() {
        "ADR" => Some(PcRelative::Address),
        "BLX, BLXNS" => Some(PcRelative::Link),
        "B" | "BL" | "CBNZ, CBZ" | "TBB, TBH" => Some(PcRelative::Branch),
        _ => None,
    };
    same(facts.pc_relative == kind, "the pc-relative operand")
}

/// The flags a condition reads [DDI0553 rB.z §E2.1.60 `ConditionHolds`], by the condition's base, its bits 3:1: AL's none.
fn condition(cond: u32) -> State {
    let by_base = [
        State::Z,
        State::C,
        State::N,
        State::V,
        State::C | State::Z,
        State::N | State::V,
        State::Z | State::N | State::V,
        State::NONE,
    ];
    by_base[(cond >> 1 & 7) as usize]
}

/// Whether the word shifts a register by RRX: a shift type 3 of amount 0.
fn rrx(w: &Word) -> bool {
    let shift = w.typed(&[FieldKind::ShiftType]);
    shift == Some(3) && w.typed(&[FieldKind::ShiftAmount]) == Some(0)
}

/// The flags, Q, and GE the word reads: a condition's, MRS's of a view of the APSR (a `SYSm` of 0 to 3), the carry of
/// ADC and SBC and of RRX, SEL's GE.
fn flags(w: &Word) -> State {
    let nzcv = State::N | State::Z | State::C | State::V;
    if let Some(cond) = w.typed(&[FieldKind::Cond]) {
        condition(cond)
    } else if w.name() == "MRS" {
        if w.f.get('x') < 4 {
            nzcv | State::Q | State::GE
        } else {
            State::NONE
        }
    } else if w.named(&["ADC", "SBC"]) || rrx(w) {
        State::C
    } else if w.name() == "SEL" {
        State::GE
    } else {
        State::NONE
    }
}

/// The checks of the facts of one word.
fn word_checks(w: &Word, facts: &Facts) -> Vec<Option<&'static str>> {
    let flag_state = State::N | State::Z | State::C | State::V | State::Q | State::GE;
    let read = State::EACH
        .into_iter()
        .filter(|&s| flag_state.contains(s) && facts.reads.contains(s))
        .fold(State::NONE, State::or);
    let mut found = shape(w, facts.access.as_ref());
    if let Some(a) = &facts.access {
        found.extend([base(w, a), offset(w, a)]);
        found.extend(offsets(w, a));
        found.extend(indexing(w, a));
    }
    found.extend([pc(w, facts), same(read == flags(w), "the flags, Q, and GE")]);
    found
}

/// The facts of the encoding named `name` on each word of its plan are its names' and fields', and a word without
/// facts is UNDEFINED.
pub(super) fn the_facts_are_the_rules(name: &str) {
    let ((i, e), encoding, rule) = encoding(name);
    let plan = Plan::new(Class::Described(i), e, rule);
    let rows = Rows::of(&plan);
    let mut differ: Vec<(&'static str, String)> = Vec::new();
    for row in rows.all() {
        let word = row.word.word();
        let w = Word {
            rule,
            encoding,
            bits: word,
            f: rule.fields_of(word),
        };
        let found = match encoding.facts(word) {
            Ok(facts) => word_checks(&w, &facts),
            Err(_) => vec![same(plan.undefined(w.f), "the decoder's UNDEFINED")],
        };
        let example = format!("{word:08x} ({})", row.name);
        differ.extend(found.into_iter().flatten().zip(std::iter::repeat(example)));
    }
    // The first divergence of each kind: collected in reverse, a later one gives way to an earlier.
    let differ: BTreeMap<&str, String> = differ.into_iter().rev().collect();
    assert!(differ.is_empty(), "{name}: {differ:#?}");
}
