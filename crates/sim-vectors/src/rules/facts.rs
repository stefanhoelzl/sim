//! The translator's facts against the rules (specs/planned/hw-oracle/facts.md), one test per encoding: on each word the
//! plan makes, each fact `Encoding::facts` gives equals what the rule's roles, rulings, and state and the plan's name
//! keys give it today, and the access's base and index equal 3a's typed fields. The known differences, each a
//! [`Difference`] where it stands:
//! - the words of P 0 and W 0, which the decoder calls UNDEFINED before their Rt check (sim-isa-armv8m's memory.rs,
//!   `indexed` and `dual_indexed`), and NOCP's of an op1 `00000x`, which the board raises UNDEFINED and the rules leave
//!   to it (system.rs, `Nocp`);
//! - the SPSEL and the pc a register field names, which the rules keep out of their state (`Rule::state`): the plan adds
//!   their columns where a word names SP or the pc;
//! - what stays the plan's test design: MSR's state of each special register (triples.rs `state_triples`) and CPS's
//!   masks, which it writes and reads not, each within the rule's state; and LDMDB's and STMDB's first word, which the
//!   facts give below the list's bytes and the plan at -8 (case.rs `added`);
//! - the privilege of MRS of CONTROL, whose value holds nPRIV, and of MSR of a view of the xPSR without the APSR, which
//!   writes nothing at any privilege: the plan's `without_effect` keys only the words an unprivileged run leaves alone.
//!
//! The SP of an access's base or of a write is SPSEL's in the facts, as the SP of an encoding that names none.

use std::collections::BTreeMap;

use sim::desc::__private::{Encoding, EncodingField};
use sim::desc::Isa as _;
use sim_isa_armv8m::Armv8m;
use sim_isa_armv8m::facts::{
    Access, Base, Facts, Monitor as Does, Offset, PcRelative, Size, SpSource, State, Transfer,
};
use sim_isa_armv8m::fields::FieldKind;

use super::{Fields, Kind, Monitor, Reads, Rule, fixed, rule};
use crate::cases::Class;
use crate::format::{Exception, State as Case};
use crate::inputs::Rows;
use crate::plan::{Plan, must_align, planned_offset};

/// A known difference between the facts and the rules, named where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Difference {
    /// A word of P 0 and W 0, UNDEFINED in the decoder before its Rt check.
    UndefinedByPW,
    /// A word of NOCP the board raises UNDEFINED, which the rules leave to it.
    UndefinedByBoard,
    /// A register field names SP or the pc, which the rules keep out of their state.
    NamedRegister,
    /// The privilege the plan's `without_effect` doesn't key.
    Privilege,
}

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
    plan: &'p Plan<'p>,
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

    /// The value of the rule's register field `letter`, if its role names one.
    fn role(&self, letter: Option<char>) -> Option<u32> {
        letter.map(|c| self.f.get(c))
    }

    /// Whether a register field of the decoder names `n`.
    fn names(&self, n: u32) -> bool {
        self.encoding.fields().iter().any(|field| {
            let register = matches!(
                field.kind(),
                FieldKind::Src
                    | FieldKind::Dst
                    | FieldKind::SrcDst
                    | FieldKind::Base
                    | FieldKind::WbBase
                    | FieldKind::Index
                    | FieldKind::DstPc
                    | FieldKind::SrcDstPc
                    | FieldKind::Target
            );
            let width: u32 = field.parts().iter().map(|&(_, w)| w).sum();
            register && width == 4 && value(field, self.bits) == n
        })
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

/// What a check found: a fact that differs, or a known difference.
type Found = Result<(), Result<Difference, &'static str>>;

/// A fact that differs where `same` is false.
fn same(same: bool, what: &'static str) -> Found {
    if same { Ok(()) } else { Err(Err(what)) }
}

/// A known difference where `known` holds, else `found`.
fn unless(known: bool, difference: Difference, found: Found) -> Found {
    match found {
        Err(_) if known => Err(Ok(difference)),
        other => other,
    }
}

/// The transfer the rule's name keys give the word: a load (LD, and TB's table), a store (ST), a preload (PL, and the
/// reserved hints of an address); none of the others.
fn transfer(w: &Word) -> Option<fn(&Transfer) -> bool> {
    let addressed = w.rule.roles.base.is_some() || w.rule.state.contains(&Reads::Pc);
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

/// The access's transfer, size, and exclusivity against the name keys and the monitor.
fn shape(w: &Word, access: Option<&Access>) -> Vec<Found> {
    let Some(a) = access else {
        return vec![same(transfer(w).is_none(), "an access")];
    };
    let size_of = match a.transfer {
        Transfer::Load(size) | Transfer::Store(size) => Some(size),
        Transfer::Preload => None,
    };
    let exclusive = w.rule.roles.monitor != Monitor::Open;
    let monitor_size = match w.rule.roles.monitor {
        Monitor::Store { size, .. } => size_of == Some(Size::Bytes(u32::from(size))),
        Monitor::Open | Monitor::Anywhere => true,
    };
    vec![
        same(transfer(w).is_some_and(|t| t(&a.transfer)), "the transfer"),
        same(size_of.is_none_or(|s| s == size(w)), "the size"),
        same(a.exclusive == exclusive, "exclusive"),
        same(monitor_size, "the monitor's size"),
    ]
}

/// Whether the rule's ruling raises UNALIGNED for the word with its base `base`.
fn unaligned(w: &Word, base: u32) -> bool {
    let mut regs = [0; 16];
    regs[w.f.get('n') as usize] = base;
    let ruling = w.rule.ruling(w.bits, &case(regs));
    ruling.is_some_and(|r| r.exception() == &Exception::Unaligned)
}

/// The alignment an access of the rule's base role needs against `must_align` and the size of the rule's UNALIGNED
/// ruling, probed with a base of an odd address and one of a halfword's. SP, the base of the encodings that name none,
/// stays aligned in the stack window: the plan keys no alignment of it.
fn alignment(w: &Word, a: &Access) -> Vec<Found> {
    let role = w.rule.roles.base.is_some();
    if !role || !matches!(a.base, Base::Register(_)) || a.transfer == Transfer::Preload {
        return Vec::new();
    }
    let needs = a.alignment();
    let ruled = if !unaligned(w, 0x2000_0001) {
        1
    } else if unaligned(w, 0x2000_0002) {
        4
    } else {
        2
    };
    let ruling = w.rule.rules(&Exception::Unaligned);
    vec![
        same(
            must_align(w.rule) == (needs > 1 || a.exclusive),
            "must_align",
        ),
        same(!ruling || ruled == needs, "the alignment"),
    ]
}

/// The base against the rule's base role and the decoder's base field: a register the role and the field name, SP
/// where neither does, the pc where both name it or a literal encoding, which names none.
fn base(w: &Word, a: &Access) -> Found {
    let field = w.typed(&[FieldKind::Base, FieldKind::WbBase]);
    let role = w.role(w.rule.roles.base);
    let literal = w.rule.state.contains(&Reads::Pc);
    let same_base = match a.base {
        Base::Register(r) => match field {
            Some(n) => n == r && role == Some(r),
            None => r == 13 && role.is_none(),
        },
        Base::Pc => match field {
            Some(n) => n == 15 && role == Some(15),
            None => role.is_none() && literal,
        },
    };
    same(same_base, "the base")
}

/// The offset against the rule's index role, the plan's shift, and the decoder's index field; an immediate of a base
/// field that names the pc is the literal form's, whose immediate holds the index field.
fn offset(w: &Word, a: &Access) -> Found {
    let field = w.typed(&[FieldKind::Index]);
    let role = w.role(w.rule.roles.index);
    match a.offset {
        Offset::Index { register, shift } => same(
            field == Some(register) && role == Some(register) && shift == w.plan.shift(w.f),
            "the index",
        ),
        Offset::Immediate(_) => unless(
            a.base == Base::Pc && field.is_some(),
            Difference::NamedRegister,
            same(field.is_none() && role.is_none(), "an immediate offset"),
        ),
    }
}

/// The plan's immediate offset of the word with its P set, if it has one: the immediate a post-indexed form adds after
/// the access, U its sign.
fn immediate(w: &Word) -> i32 {
    let p = w.rule.fields().into_iter().find(|f| f.0 == 'P');
    let indexed = p.map_or(0, |(_, _, bits)| bits.deposit(1));
    planned_offset(w.rule, w.rule.fields_of(w.bits | indexed)).cast_signed()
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

/// The offset against the plan's: of a base the rule's role gives, the plan's immediate offset as the offset (U its
/// sign, whatever P) and as the first word's; of LDM and STM, the list's bytes, below the base for LDMDB and STMDB (the
/// plan's -8 of their first word is its case design); of a literal, its immediate.
fn offsets(w: &Word, a: &Access) -> Vec<Found> {
    let literal_base =
        a.base == Base::Pc && w.typed(&[FieldKind::Base, FieldKind::WbBase]).is_none();
    if literal_base {
        return vec![same(
            a.offset == Offset::Immediate(literal(w)),
            "a literal's offset",
        )];
    }
    if w.rule.roles.base.is_none() || a.base == Base::Pc || w.named(&["TB"]) || a.first().is_none()
    {
        return Vec::new();
    }
    if w.named(&["LDM", "STM"]) {
        let count = listed(w);
        let bytes = (4 * count).cast_signed();
        let below = w.name().contains("DB");
        let offset = if below { bytes.wrapping_neg() } else { bytes };
        return vec![same(
            a.offset == Offset::Immediate(offset),
            "a list's bytes",
        )];
    }
    vec![
        same(a.offset == Offset::Immediate(immediate(w)), "the immediate"),
        same(
            a.first() == Some(planned_offset(w.rule, w.f).cast_signed()),
            "the first word's offset",
        ),
    ]
}

/// Writeback and post-indexing against the fields P and W of the forms that have both with U, and the direction of
/// LDM and STM.
fn indexing(w: &Word, a: &Access) -> Vec<Found> {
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

/// The monitor against the rule's: a store-exclusive's at the access's address and size, its offset the field `imm`
/// in words; set by a load-exclusive, cleared by CLREX.
fn monitor(w: &Word, facts: &Facts) -> Found {
    let first = facts.access.and_then(|a| a.first());
    let expected = match w.rule.roles.monitor {
        Monitor::Open => facts.monitor.is_none(),
        Monitor::Store { imm, .. } => {
            let offset = imm.map_or(0, |c| w.f.get(c) * 4).cast_signed();
            facts.monitor == Some(Does::Check) && first == Some(offset)
        }
        Monitor::Anywhere if w.name() == "CLREX" => facts.monitor == Some(Does::Clear),
        Monitor::Anywhere => facts.monitor == Some(Does::Set),
    };
    same(expected, "the monitor")
}

/// Whether the word writes SP of SP and an immediate, as the rule's letters say: its `d` SP, or no `d` in an encoding of
/// SP (ADD SP, #imm; SUB SP, #imm); no `m`, and no `d` it reads as its second operand (ADD SP, SP, SP).
fn sp_immediate(w: &Word) -> bool {
    let letter = |c: char| w.rule.pattern.contains(c);
    let to_sp = if letter('d') {
        w.f.get('d') == 13
    } else {
        w.named(&["ADD (SP", "SUB (SP"])
    };
    to_sp && !letter('m') && !w.rule.reads.contains('d')
}

/// A load of the pc and a write of SP against the plan's `loads_pc`, `loads_sp`, and `masked`: SP plus SP has no value
/// column to keep aligned.
fn stack_and_pc(w: &Word, facts: &Facts) -> Vec<Found> {
    let masked = w.plan.masked(w.f).map(|c| w.f.get(c));
    let register = match facts.sp_write {
        Some(SpSource::Register(r)) => Some(r),
        _ => None,
    };
    vec![
        same(
            facts.pc_load == w.plan.loads_pc(w.f).then_some(4),
            "a load of the pc",
        ),
        same(
            (facts.sp_write == Some(SpSource::Memory)) == w.plan.loads_sp(w.f),
            "a load of SP",
        ),
        same(
            register == masked || register == Some(13) && masked.is_none(),
            "a write of SP from a register",
        ),
        same(
            (facts.sp_write == Some(SpSource::Immediate)) == sp_immediate(w),
            "a write of SP of an immediate",
        ),
    ]
}

/// The operand of the word's address against the rule's pc state and the name keys: ADR's address, BLX's link, the
/// branches' target; a literal's base. A base field that names the pc is the rules' register field.
fn pc(w: &Word, facts: &Facts) -> Vec<Found> {
    let kind = match w.name() {
        "ADR" => Some(PcRelative::Address),
        "BLX, BLXNS" => Some(PcRelative::Link),
        "B" | "BL" | "CBNZ, CBZ" | "TBB, TBH" => Some(PcRelative::Branch),
        _ => None,
    };
    let base_pc = facts.access.is_some_and(|a| a.base == Base::Pc);
    let reads = facts.pc_relative.is_some() || base_pc;
    let named = base_pc && w.typed(&[FieldKind::Base, FieldKind::WbBase]) == Some(15);
    vec![
        same(facts.pc_relative == kind, "the pc-relative operand"),
        unless(
            named,
            Difference::NamedRegister,
            same(reads == w.rule.state.contains(&Reads::Pc), "the pc"),
        ),
    ]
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
    w.rule.fields().iter().any(|&(c, kind, _)| match kind {
        Kind::Shift(amount) => w.f.get(c) == 3 && w.f.get(amount) == 0,
        _ => false,
    })
}

/// The flags, Q, and GE the word reads, as the rule gives them: a condition's, MRS's of a view of the APSR (its Apsr
/// state, a word's `SYSm`), ADC's and SBC's carry and RRX's (the name keys), SEL's GE (its Ge state).
fn flags(w: &Word) -> State {
    let nzcv = State::N | State::Z | State::C | State::V;
    let cond = w
        .rule
        .fields()
        .iter()
        .find(|f| f.1 == Kind::Cond)
        .map(|f| f.0);
    let ge = w.rule.state.contains(&Reads::Ge).then_some(State::GE);
    if let Some(c) = cond {
        condition(w.f.get(c))
    } else if w.rule.state.contains(&Reads::Apsr) {
        let view = w.f.get('x') < 4;
        if view {
            nzcv | State::Q | State::GE
        } else {
            State::NONE
        }
    } else if w.named(&["ADC", "SBC"]) || rrx(w) {
        State::C
    } else {
        ge.unwrap_or(State::NONE)
    }
}

/// The privilege against the plan's per-word key: CPS, MRS of MSP to FAULTMASK, MSR of another register than the APSR.
fn privilege(w: &Word, facts: &Facts) -> Found {
    let keyed = matches!(w.name(), "CPS" | "MRS" | "MSR (register)");
    let without = keyed && w.plan.unprivileged_without_effect(w.f);
    let x = w.f.get('x');
    let known = match w.name() {
        "MRS" => x == 20,
        "MSR (register)" => (5..8).contains(&x),
        _ => false,
    };
    unless(
        known,
        Difference::Privilege,
        same(facts.privileged == without, "the privilege"),
    )
}

/// The checks of the facts of one word.
fn word_checks(w: &Word, facts: &Facts) -> Vec<Found> {
    let flag_state = State::N | State::Z | State::C | State::V | State::Q | State::GE;
    let read = State::EACH
        .into_iter()
        .filter(|&s| flag_state.contains(s) && facts.reads.contains(s))
        .fold(State::NONE, State::or);
    let mut found = shape(w, facts.access.as_ref());
    if let Some(a) = &facts.access {
        found.extend(alignment(w, a));
        found.extend([base(w, a), offset(w, a)]);
        found.extend(offsets(w, a));
        found.extend(indexing(w, a));
    }
    found.extend(stack_and_pc(w, facts));
    found.extend(pc(w, facts));
    found.extend([
        monitor(w, facts),
        same(read == flags(w), "the flags, Q, and GE"),
        privilege(w, facts),
    ]);
    found
}

/// A word the decoder doesn't decode: UNDEFINED by a ruling of the rule; by its P and W, both 0; or NOCP's of an op1
/// `00000x`, which the board raises UNDEFINED before any coprocessor check (sim-isa-armv8m's system.rs, `Nocp`), and
/// whose outcome the rules leave to the board.
fn undecoded(w: &Word) -> Found {
    let ruled = w.rule.ruling(w.bits, &case([0; 16]));
    let undefined = ruled.is_some_and(|r| r.exception() == &Exception::UndefInstr);
    let f = w.f;
    let by_pw =
        "PW".chars().all(|c| w.rule.pattern.contains(c)) && f.get('P') == 0 && f.get('W') == 0;
    let by_board = w.name() == "NOCP" && f.get('b') == 0 && f.get('p') & 0xE0 == 0;
    let found = same(undefined, "the decoder's UNDEFINED");
    let found = unless(by_board, Difference::UndefinedByBoard, found);
    unless(by_pw, Difference::UndefinedByPW, found)
}

/// A case of the registers `regs` whose condition passes, outside an IT block.
fn case(regs: [u32; 16]) -> Case {
    Case {
        regs,
        xpsr: 0,
        msp: 0,
        psp: 0,
        primask: 0,
        faultmask: 0,
        basepri: 0,
        control: 0,
        mem: Vec::new(),
        exclusive: None,
    }
}

/// The state the rule gives the encoding of BASEPRI, the masks, and SPSEL, its other kinds the words'.
fn rule_state(rule: &Rule) -> State {
    rule.state
        .iter()
        .map(|r| match r {
            Reads::Spsel => State::SPSEL,
            Reads::Basepri => State::BASEPRI,
            Reads::Masks => State::MASKS,
            Reads::Ge | Reads::Pc | Reads::Apsr => State::NONE,
        })
        .fold(State::NONE, State::or)
}

/// The facts of the encoding named `name` on each word of its plan equal the rule's, but the known differences.
pub(super) fn the_facts_are_the_rules(name: &str) {
    let ((i, e), encoding, rule) = encoding(name);
    let plan = Plan::new(Class::Described(i), e, rule);
    let rows = Rows::of(&plan);
    let mut differ: Vec<(&'static str, String)> = Vec::new();
    let mut known: Vec<Difference> = Vec::new();
    let mut state = State::NONE;
    let kinds = State::BASEPRI | State::MASKS | State::SPSEL;
    for row in rows.all() {
        let word = row.word.word();
        let w = Word {
            plan: &plan,
            rule,
            encoding,
            bits: word,
            f: rule.fields_of(word),
        };
        let found = match encoding.facts(word) {
            Ok(facts) => {
                let named = w.names(13) || w.names(15);
                let read = State::EACH
                    .into_iter()
                    .filter(|&s| kinds.contains(s) && facts.reads.contains(s));
                let read = read.filter(|&s| !(named && s == State::SPSEL));
                state = read.fold(state, State::or);
                word_checks(&w, &facts)
            }
            Err(_) => vec![undecoded(&w)],
        };
        let example = format!("{word:08x} ({})", row.name);
        for failure in found.into_iter().filter_map(Result::err) {
            known.extend(failure.ok());
            differ.extend(failure.err().zip(Some(example.clone())));
        }
    }
    let test_design = matches!(rule.instruction, "MSR (register)" | "CPS");
    let expected = rule_state(rule);
    let within = expected.or(state) == expected;
    let state_differs = state != expected && !(test_design && within);
    differ.extend(state_differs.then_some(("BASEPRI, the masks, SPSEL", format!("{state:?}"))));
    known.sort_unstable();
    known.dedup();
    // The first divergence of each kind: collected in reverse, a later one gives way to an earlier.
    let differ: BTreeMap<&str, String> = differ.into_iter().rev().collect();
    assert!(differ.is_empty(), "{name}: {differ:#?}, known {known:?}");
}
