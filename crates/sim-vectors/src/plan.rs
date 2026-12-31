//! An encoding's plan: its columns, the combinations of its fields' classes, the rows that show their pairs, and the
//! case of a row, each part of it by a rule.
//!
//! The columns are the encoding's fields of more than one class ([`Plan::choices`]: each field chooses the values to
//! test from its type's test values and the UNPREDICTABLE edges between them, each naming its class), a value for each
//! register it reads (the decoder's source fields, [`typed::Field::is_read`]), the memory's words for a load, a base's offset and whether the access
//! crosses a page, an index, a branch target's low bits (the decoder's base, index, and target fields), the carry (the
//! whole NZCV for a condition), the monitor of an exclusive, the privilege, and the state the instruction reads, from
//! the translator's facts of its words ([`facts`]) and the hints ([`hints`]). A value column has the 5 edges (0, 1, the
//! largest, the smallest, -1; a shift amount's 0, 1, 31, 32, 33) and its list's values ([`hints::Hint::values`]), each
//! with the fault it shows.
//!
//! ```text
//!  choices ──► combinations (once: the tables find the word, the verdict lets it stand) ──► the pairs they show
//!                          │
//!                          └──► facts of their words, hints ──► the other columns
//!  large columns ──► design ──► array rows, each the combination of most missing pairs ──► seeded rows ──► triples
//!                                                                                                   ──► other rows
//!  a row ──► its case: its word, the masked levels, the markers, and the state its instruction preserves
//! ```
//!
//! One pass over each field's choices, given the exact values of the fields before it, builds every combination of
//! classes whose word the tables find for this encoding and that stands ([`crate::cases::stands_by`]); the plan knows
//! before any oracle run which pairs can be shown and which can't, and why. A value counts only where its register really holds it: not SP or
//! the pc, not a base, an index, or a target, the first column of its register, and not one that a write of SP would
//! change. A group's register and a number field's value vary over the rows, so that each allowed number appears in each
//! field.

mod case;
mod choose;
mod cover;
mod facts;
pub(crate) mod fp;
mod fp_hints;
pub(crate) mod hints;
mod limits;
mod memo;
mod others;
mod tree;
mod triples;
pub(crate) mod typed;
mod unpredictable;
pub(crate) mod values;
mod words;

use sim::desc::__private::Encoding;
use sim_arch_armv8m::Armv8m;
use sim_arch_armv8m::facts::{Facts, State};
use sim_arch_armv8m::fields::FieldKind;

use crate::cases::{Case, Position};
use crate::format::Insn;
use crate::items::{Pair, pairs};
use crate::tables::{Set, entry};
pub(crate) use case::{masks, preserved_state};
use cover::Cover;
pub(crate) use facts::Monitor;
use facts::Summary;
pub(crate) use fp::undefined_state;
use hints::Hint;
pub(crate) use limits::Limits;
use tree::{Combo, FieldColumn, Slot};
pub(crate) use triples::{Triple, Triples};
use typed::{Field, Fields};
use values::{
    AMOUNT, AMOUNTS, EDGES, FUNCTIONS, INDEXES, LOADED_TARGETS, Listed, PCS, PRIORITIES,
    TARGET_BITS, TARGETS,
};
use words::{Standing, Words};

/// A column of an encoding's plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Column {
    /// The field of this name: its classes.
    Field(&'static str),
    /// The value of the register of the field of this name.
    Value(&'static str),
    /// The value of the S register of the field of this name.
    Single(&'static str),
    /// The words of memory a load reads.
    Memory,
    /// The carry flag.
    Carry,
    /// N, Z, C, and V, of an encoding with a condition.
    Flags,
    /// The low two bits of a base that needn't be aligned.
    Offset,
    /// Whether the access lies at a page's end, crossing it where it can.
    Crossing,
    /// The value of the index register.
    Index,
    /// A branch target in a register: near, the window's ends, far, each with each value of its low two bits.
    Target,
    /// The monitor: whether a store-exclusive's is set, else open or set at one of two addresses with each size.
    Monitor,
    /// CONTROL.nPRIV.
    Unprivileged,
    /// CONTROL.SPSEL: MSP, PSP, and PSP with MSP the same, where a write of the one must leave the other.
    Spsel,
    /// GE.
    Ge,
    /// BASEPRI.
    Basepri,
    /// The pc ([`values::PCS`]).
    Pc,
    /// PRIMASK and FAULTMASK.
    Masks,
    /// NZCVQ and GE, of MRS.
    Apsr,
    /// FPSCR's `RMode`, FZ, DN, and AHP.
    FpMode,
    /// FPSCR whole, of VMRS.
    Fpscr,
    /// Whether an FP context is active, CONTROL.FPCA.
    Fpca,
    /// CP10's access.
    Cp10,
}

/// A row: its name in the file, its word, a level of each column, where it stands, and its case's own parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    /// The name: the design row's number, a triple's, or another row's.
    pub(crate) name: String,
    /// Its number in the encoding, of which the state its instruction preserves is a function.
    pub(crate) number: usize,
    /// Its word.
    pub(crate) word: Insn,
    /// A level of each column: of a field its first class.
    pub(crate) levels: Vec<usize>,
    /// The classes of each field column its word has, a bit each.
    pub(crate) classes: Vec<u32>,
    /// Where it stands.
    pub(crate) position: Position,
    /// Whether its condition passes in an IT block.
    pub(crate) executes: bool,
    /// The offset of an unaligned base, 0 for none.
    pub(crate) offset: u32,
    /// The xPSR of a condition's row, its flags and ITSTATE.
    pub(crate) xpsr: Option<u32>,
}

/// The rows outside an IT block that show every pair that can be shown, and the pairs that can't, with the reason.
#[derive(Debug)]
pub(crate) struct Design {
    /// The array's rows, then the seeded ones.
    pub(crate) rows: Vec<Row>,
    /// The pairs of chosen classes no combination shows.
    pub(crate) left: Vec<(Pair, &'static str)>,
}

/// A case of a row with its memory.
#[derive(Debug)]
pub(crate) struct Prepared {
    /// The case.
    pub(crate) case: Case,
    /// What every word of memory holds but the instruction.
    pub(crate) memory: values::Memory,
    /// Whether the instruction loads a word to SP.
    pub(crate) loads_sp: bool,
    /// PRIMASK and FAULTMASK of the rerun of a case that completed with both 0.
    pub(crate) masks: (u32, u32),
}

/// Whether a plan keeps the pairs its combinations show, which only its design reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pairs {
    /// It keeps them: a plan whose rows are a design's.
    Kept,
    /// It keeps none: a plan of UNPREDICTABLE words, whose rows are past the design.
    Dropped,
}

/// The plan of an encoding's UNPREDICTABLE words ([`Forbidden::of`]): its rows are past the design, so it keeps no pairs
/// and has no design; it gives only its rows and their cases.
#[derive(Debug)]
pub(crate) struct Forbidden(Plan);

impl Forbidden {
    /// The plan of the UNPREDICTABLE words of the encoding of `plan`, its words those
    /// [`crate::cases::unpredictable_by`] calls UNPREDICTABLE at their place, its types of values of their own with
    /// every value the decoder rejects as UNPREDICTABLE too (specs/architecture/isa-vectors.md, "The rows of
    /// UNPREDICTABLE words"). It asks the tables and the translator only of the words `plan` hasn't asked of ([`words`]).
    pub(crate) fn of(plan: &Plan) -> Self {
        let words = (Standing::Unpredictable, std::rc::Rc::clone(&plan.words));
        Self(Plan::with_words(plan.at, words, Pairs::Dropped))
    }

    /// Its rows, numbered from `from` ([`Plan::forbidden_rows`]).
    pub(crate) fn forbidden_rows(&self, from: usize) -> Vec<Row> {
        self.0.forbidden_rows(from)
    }

    /// The case of `row`, `None` if the row doesn't stand at its place ([`Plan::case`]).
    pub(crate) fn case(&self, row: &Row) -> Option<Prepared> {
        self.0.case(row)
    }

    /// The case of `row` whatever its word ([`Plan::prepare`]).
    #[cfg(test)]
    pub(crate) fn prepare(&self, row: &Row) -> Prepared {
        self.0.prepare(row)
    }

    /// The classes of each field of `word` ([`Plan::field_classes`]).
    #[cfg(test)]
    pub(crate) fn field_classes(&self, word: u32) -> Vec<Vec<choose::Class>> {
        self.0.field_classes(word)
    }
}

/// An encoding's plan.
#[derive(Debug)]
pub(crate) struct Plan {
    /// The indices of the instruction in the tables and of the encoding in its entry.
    at: (usize, usize),
    /// The tables it is of.
    set: Set,
    /// The instruction's name.
    instruction: &'static str,
    /// The decoder's encoding.
    described: &'static Encoding<Armv8m>,
    /// Whether a word is the plan's at a place: [`crate::cases::stands_by`], or in a plan of UNPREDICTABLE words
    /// [`crate::cases::unpredictable_by`].
    standing: Standing,
    /// What the tables and the translator say of each word it asks of, shared with its plan of UNPREDICTABLE words.
    words: Words,
    /// Whether it keeps the pairs its combinations show: a plan without them has no design.
    pairs: Pairs,
    /// Its hint.
    hint: &'static Hint,
    /// The decoder's fields but the should-be ones.
    fields: Vec<Field>,
    /// The facts of its standing words.
    summary: Summary,
    /// The facts of each combination's word, none of one the decoder doesn't decode.
    known: memo::Map<u32, Option<Facts>>,
    /// The field columns, then the others.
    columns: Vec<Column>,
    counts: Vec<usize>,
    /// The width of the encoding's pattern and the values of its fixed bits.
    fixed: (u8, u32),
    /// The fields but the amounts, which their shifts set, with the classes the pass met.
    slots: Vec<Slot>,
    /// The fields of more than one class, the first columns.
    field_columns: Vec<FieldColumn>,
    /// The combinations, in the order of the pass.
    combos: Vec<Combo>,
    /// The first index of the pairs of each two columns.
    offsets: Vec<usize>,
    /// The pairs some combination shows.
    reach: Vec<bool>,
    /// The edges of a probed field, by its bits and the fields before it, found once: the choices of a field are asked
    /// again for each row and rotation.
    edges: std::cell::RefCell<memo::Map<u64, Vec<u32>>>,
    /// The choices of a field of values of its own, by its bits and the fields before it, found once.
    owned: std::cell::RefCell<memo::Map<u64, Vec<choose::Choice>>>,
    /// Whether a word with a field at another of its choices executes, by the field and the word without it, found once.
    fixing: std::cell::RefCell<memo::Map<u64, bool>>,
    /// The choices the pass takes of a field of values of its own, by its bits and the fields before it, found once.
    passed: std::cell::RefCell<memo::Map<u64, Vec<choose::Choice>>>,
    /// Whether the word of each combination stands at each place, by combination and then place (outside an IT block,
    /// then 1 to 4 instructions left), found once ([`Plan::combo_stands`]).
    standings: std::cell::RefCell<Vec<[Option<bool>; 5]>>,
    /// Per column and level, the combinations that hold it, a bit each in words of 64, the columns' levels one after
    /// another ([`Plan::holders_of`]).
    holding: Vec<Vec<u64>>,
    /// The first of each column's levels in `holding`.
    starts: Vec<usize>,
    /// The scratch of the choices of [`Plan::fixes`], kept across its calls.
    scratch: std::cell::RefCell<Vec<choose::Choice>>,
}

impl Plan {
    /// The plan of the encoding `e` of the instruction `i` of the tables, its words standing where
    /// [`crate::cases::stands_by`] says.
    pub(crate) fn new(at: (usize, usize)) -> Self {
        Self::with_words(at, (Standing::Stands, Words::default()), Pairs::Kept)
    }

    /// The plan of the encoding `e` of the instruction `i` of the tables, its words standing where `standing` says, with
    /// the pairs its combinations show where `pairs` says.
    #[cfg(test)]
    fn with_standing(
        at: (usize, usize),
        standing: fn(Insn, Position) -> bool,
        pairs: Pairs,
    ) -> Self {
        Self::with_words(at, (Standing::Other(standing), Words::default()), pairs)
    }

    /// The plan of the encoding `e` of the instruction `i` of the tables, its words standing where `standing` says, what
    /// the tables and the translator say of them kept in `words`, with the pairs its combinations show where `pairs`
    /// says.
    fn with_words(
        (i, e): (usize, usize),
        (standing, words): (Standing, Words),
        pairs: Pairs,
    ) -> Self {
        let entry = entry(i);
        let described = &entry.encodings()[e];
        let hint = hints::of(entry.name(), described.name());
        let mut fields = typed::fields((i, e));
        for field in &mut fields {
            field.levels.extend(hint.more_of(field.name));
        }
        let pattern = described.pattern();
        let mut plan = Self {
            at: (i, e),
            set: Set::of(i),
            instruction: entry.name(),
            described,
            standing,
            words,
            pairs,
            hint,
            slots: tree::slots(&fields),
            fields,
            summary: Summary::default(),
            known: memo::Map::default(),
            columns: Vec::new(),
            counts: Vec::new(),
            fixed: (pattern.bits(), typed::fixed(described)),
            field_columns: Vec::new(),
            combos: Vec::new(),
            offsets: Vec::new(),
            reach: Vec::new(),
            edges: std::cell::RefCell::default(),
            owned: std::cell::RefCell::default(),
            fixing: std::cell::RefCell::default(),
            passed: std::cell::RefCell::default(),
            standings: std::cell::RefCell::default(),
            holding: Vec::new(),
            starts: Vec::new(),
            scratch: std::cell::RefCell::default(),
        };
        plan.combinations();
        // The combinations are final.
        *plan.standings.get_mut() = vec![[None; 5]; plan.combos.len()];
        (plan.holding, plan.starts) = plan.level_bits();
        plan
    }

    /// The value of the register field of a kind of `kinds` in the word of `f`, if the encoding has one.
    fn register_of(&self, kinds: &[FieldKind], f: Fields) -> Option<u32> {
        let field = self.fields.iter().find(|field| field.of(kinds));
        field.map(|field| field.bits.extract(f.word()))
    }

    /// The value of the condition field in the word of `f`, 0 (EQ) of none.
    fn condition(&self, f: Fields) -> u32 {
        let field = self.fields.iter().find(|field| field.is_condition());
        field.map_or(0, |field| field.bits.extract(f.word()))
    }

    /// Adds the column `column` of `levels`, if it has none, where a combination names its register (`named`).
    fn add_named(&mut self, named: bool, column: Column, levels: usize) {
        if named && !self.columns.contains(&column) {
            self.columns.push(column);
            self.counts.push(levels);
        }
    }

    /// The fields of `word`.
    pub(crate) fn fields_of(&self, word: u32) -> Fields<'_> {
        Fields::new(word, &self.fields)
    }

    /// The register fields of 4 bits that name the register `n` of [`NAMED`] where a word names it: SP, which SPSEL
    /// chooses, in any; the pc in any but an Rd a data-processing instruction reads and writes as the pc
    /// (`SrcDstPc`).
    fn naming(&self, n: u32) -> Vec<&'static str> {
        let operand = |field: &&Field| {
            field.is_register()
                && field.bits.len() == 4
                && (n == 13 || field.kind != FieldKind::SrcDstPc)
        };
        self.fields.iter().filter(operand).map(|f| f.name).collect()
    }

    /// The names of its instruction and encoding.
    pub(crate) const fn names(&self) -> (&'static str, &'static str) {
        (self.instruction, self.described.name())
    }

    /// The levels of each column.
    pub(crate) fn counts(&self) -> &[usize] {
        &self.counts
    }

    /// The number of field columns, the first.
    fn field_count(&self) -> usize {
        self.field_columns.len()
    }

    /// The rows that show every pair a combination shows, and the pairs none does.
    pub(crate) fn design(&self) -> Design {
        let rows = Cover::rows(self);
        let left = self.all_pairs().filter(|&p| !self.can_show(p));
        Design {
            rows,
            left: left.map(|p| (p, self.why(p))).collect(),
        }
    }

    /// Every pair of levels of two columns, or each level of the one column there is.
    fn all_pairs(&self) -> Box<dyn Iterator<Item = Pair> + '_> {
        match self.counts[..] {
            [n] => Box::new((0..n).map(|l| (0, l, 0, l))),
            _ => Box::new(pairs(&self.counts)),
        }
    }

    /// The pairs `row` shows, `None` if it doesn't stand.
    pub(crate) fn shows(&self, row: &Row) -> Option<Vec<Pair>> {
        let sets = self.shown_sets(row)?;
        let f = self.fields_of(row.word.word());
        let effect = self.without_effect(&row.levels, f);
        let mut pairs = Vec::new();
        each_pair_of(&sets, effect, |p| pairs.push(p));
        Some(pairs)
    }

    /// The levels each column of `row` shows, a bit each: a field's classes, another column's level where its word
    /// holds it; `None` if it doesn't stand.
    fn shown_sets(&self, row: &Row) -> Option<Vec<u32>> {
        let insn = self.word(row)?;
        let held = self.masks(self.fields_of(insn.word()));
        let fields = self.field_count();
        let masked = (fields..self.columns.len()).map(|c| held[c] & 1 << row.levels[c]);
        Some(row.classes.iter().copied().chain(masked).collect())
    }

    /// The column whose level keeps the word of `f` in a row of `levels` from doing anything, so that the row shows no pair
    /// of other columns: a condition that fails, a store-exclusive without its monitor [DDI0553 rB.z §C1.3.3 RPCJZ,
    /// §C2.4.230], and the unprivileged level of a word whose privilege changes what it does (the facts' `privileged`:
    /// MSR of another register than the APSR or its views, MRS of MSP to CONTROL, CPS).
    /// Of the FPU's, the level of CP10's access that refuses the word.
    fn without_effect(&self, levels: &[usize], f: Fields) -> Option<usize> {
        let store = matches!(self.summary.monitor, Monitor::Store { .. });
        let masks = |&(c, l): &(usize, &usize)| match self.columns[c] {
            Column::Flags if self.is_fp() => false,
            Column::Flags => !holds(self.condition(f), *l),
            Column::Cp10 => self.refuses(levels, *l),
            Column::Monitor => *l == 0 && store,
            Column::Unprivileged if *l == 1 => self.privileged(f),
            _ => false,
        };
        levels.iter().enumerate().find(masks).map(|(c, _)| c)
    }

    /// The word of `row`, if it stands at its place.
    pub(crate) fn word(&self, row: &Row) -> Option<Insn> {
        self.stands_at(row.word, row.position).then_some(row.word)
    }

    /// Whether some combination shows `pair`.
    pub(crate) fn can_show(&self, pair: Pair) -> bool {
        self.reach[self.index(pair)]
    }

    /// Why no row shows `pair`: no word that stands has both classes, or no register holds the value.
    fn why(&self, (a, x, b, y): Pair) -> &'static str {
        let fields = self.field_count();
        let alone = |c: usize, l: usize| {
            self.combos
                .iter()
                .any(|combo| combo.set(c, fields) >> l & 1 == 1)
        };
        if (a >= fields || b >= fields) && alone(a, x) && alone(b, y) {
            "no register holds the value"
        } else {
            "no word that stands"
        }
    }

    /// Which columns of a row of `levels` with the word `insn` show their level.
    fn held(&self, levels: &[usize], insn: Insn) -> Vec<bool> {
        let masks = self.masks(self.fields_of(insn.word()));
        masks
            .iter()
            .zip(levels)
            .map(|(shown, &l)| shown >> l & 1 == 1)
            .collect()
    }

    /// The levels of each column that the word of `f` shows, a bit each; of a field column, every level.
    fn masks(&self, f: Fields) -> Vec<u32> {
        let roles = self.role_registers(f);
        // Decoded once, where a column reads them: the memory, a value where a word writes SP from a register.
        let sp = self.summary.words.sp_register;
        // #[gamma::skip(logical.and_remove_left, reason = "a shortcut: facts decoded that no column reads")]
        // #[gamma::skip(logical.and_remove_right, reason = "a shortcut: facts decoded that no column reads")]
        // #[gamma::skip(logical.and_to_or, reason = "a shortcut: facts decoded that no column reads")]
        let reads = |c: &Column| {
            matches!(c, Column::Memory | Column::Single(_) | Column::FpMode)
                || sp && matches!(c, Column::Value(_))
        };
        let facts = self
            .columns
            .iter()
            .any(reads)
            .then(|| self.facts(f))
            .flatten();
        let register = |role: usize| roles[role].is_some_and(|r| r != 13 && r != 15);
        let mask = |(c, column): (usize, &Column)| {
            let held = match *column {
                Column::Value(name) => {
                    return self.value_mask((f, facts.as_ref()), c, name, roles);
                }
                Column::Memory => return self.memory_mask(facts.as_ref(), c),
                Column::Offset | Column::Crossing => register(0) && roles[0] != roles[1],
                Column::Index => register(1) && roles[0] != roles[1],
                Column::Target => register(2),
                Column::Single(name) => self.holds_single(c, name, f, facts.as_ref()),
                Column::FpMode => facts.is_some_and(|facts| fp::reads_a_mode(facts.reads)),
                Column::Pc if self.needs_aligned_pc(f.word()) => {
                    let aligned = PCS
                        .iter()
                        .enumerate()
                        .filter(|(_, pc)| pc.is_multiple_of(4));
                    return aligned.fold(0, |mask, (l, _)| mask | 1 << l);
                }
                _ => true,
            };
            if held { self.all(c) } else { 0 }
        };
        self.columns.iter().enumerate().map(mask).collect()
    }

    /// Every level of the column `c`, a bit each.
    fn all(&self, c: usize) -> u32 {
        u32::MAX >> (32 - self.counts[c])
    }

    /// The levels the value column `c` of the register of `name` shows in the word of `f` of `facts`, whose registers of
    /// roles are `roles`.
    fn value_mask(
        &self,
        (f, facts): (Fields, Option<&Facts>),
        c: usize,
        name: &'static str,
        roles: [Option<u32>; 3],
    ) -> u32 {
        let r = f.get(name);
        let taken = |earlier: &Column| matches!(*earlier, Column::Value(e) if f.get(e) == r);
        if r == 13 || r == 15 || roles.contains(&Some(r)) || self.columns[..c].iter().any(taken) {
            return 0;
        }
        let register = (r as usize, facts::masked(facts) == Some(r));
        if !register.1 && self.hint.fix.is_none() {
            return self.all(c);
        }
        (0..self.counts[c])
            .filter(|&l| self.keeps(f, register, self.value_at(f, name, l)))
            .fold(0, |mask, l| mask | 1 << l)
    }

    /// The levels the memory column `c` shows in a word of `facts`: none of a word without an access (one the decoder doesn't
    /// decode); of a load of the pc the first, a target each; and of a load of SP those that keep their value.
    fn memory_mask(&self, facts: Option<&Facts>, c: usize) -> u32 {
        if facts.and_then(|facts| facts.access).is_none() {
            return 0;
        }
        if facts::loads_pc(facts) {
            return (1 << LOADED_TARGETS) - 1;
        }
        if !facts::loads_sp(facts) {
            return self.all(c);
        }
        let functions = self.all(c) >> EDGES.len() << EDGES.len();
        let kept = |e: &Listed| e.value & 0x0303_0303 == 0;
        let edges = EDGES.iter().enumerate().filter(|(_, e)| kept(e));
        edges.fold(functions, |mask, (l, _)| mask | 1 << l)
    }

    /// The value of the level `l` of the register of `name` in the word of `f`: an edge, one of its list, one relative to
    /// the word's immediate, chosen by the hint ([`Hint::chosen`]).
    fn value_at(&self, f: Fields, name: &str, l: usize) -> u32 {
        let listed = self.listed(name);
        match listed.get(l) {
            Some(v) => v.value,
            None => self
                .hint
                .chosen
                .map_or(0, |(_, picks)| picks[l - listed.len()](f)),
        }
    }

    /// Whether the register `r` in the word of `f` keeps the value `v`: a write of SP (`masked`) keeps only a multiple of
    /// 4, and the hint's fix of the registers (MSR's of the bits the board keeps and the cases don't hold) only what it
    /// doesn't change.
    fn keeps(&self, f: Fields, (r, masked): (usize, bool), v: u32) -> bool {
        let mut regs = [0; 16];
        regs[r] = v;
        if let Some(fix) = self.hint.fix {
            fix(f, &mut regs);
        }
        regs[r] == v && (!masked || v.is_multiple_of(4))
    }

    /// The registers of the word of `f` that hold an address: a base, an index, a target.
    fn role_registers(&self, f: Fields) -> [Option<u32>; 3] {
        ROLES.map(|kinds| self.register_of(kinds, f))
    }

    /// The name of the level `l` of the column `c`.
    pub(crate) fn level_name(&self, c: usize, l: usize) -> String {
        match self.columns[c] {
            Column::Field(name) => format!("{name}={}", self.class_name(c, l)),
            Column::Value(name) | Column::Single(name) => {
                let listed = self.listed(name);
                listed.get(l).map_or_else(
                    || format!("{name}:rel{}", l - listed.len()),
                    |v| format!("{name}:{:x}", v.value),
                )
            }
            Column::Memory => match EDGES.get(l) {
                Some(edge) => format!("mem:{:x}", edge.value),
                None => format!("mem:{}", FUNCTIONS[l - EDGES.len()].0),
            },
            Column::Carry => format!("C{l}"),
            Column::Flags => format!("F{l:x}"),
            Column::Offset => format!("O{l}"),
            Column::Crossing => format!("page{l}"),
            Column::Index => format!("idx:{:x}", INDEXES[l].value),
            Column::Target => format!("to{l}"),
            Column::Monitor => format!("X{l}"),
            Column::Unprivileged => format!("P{l}"),
            Column::Spsel => format!("SP{l}"),
            Column::Ge => format!("GE{l:x}"),
            Column::Basepri => format!("B{:x}", PRIORITIES[l]),
            Column::Pc => format!("pc{l}"),
            Column::Masks => format!("M{l}"),
            Column::Apsr => format!("A{l}"),
            Column::FpMode => format!("mode{l:x}"),
            Column::Fpscr => format!("fpscr{l}"),
            Column::Fpca => format!("context{l}"),
            Column::Cp10 => format!("cp{l}"),
        }
    }
}

impl Plan {
    /// Its columns but the fields', and their levels, from its fields, the facts of its words, and its hint; a column
    /// of one level is none.
    fn other_columns(&self) -> (Vec<Column>, Vec<usize>) {
        let s = &self.summary;
        let mut out: Vec<(Column, usize)> = self
            .operands()
            .into_iter()
            .map(|c| {
                let chosen = self.hint.chosen.filter(|(v, _)| *v == c);
                let count = chosen.map_or(0, |(_, picks)| picks.len());
                (Column::Value(c), self.listed(c).len() + count)
            })
            .collect();
        out.extend(self.single_columns());
        // A load's, and a table branch's table.
        if s.access.load {
            out.push((Column::Memory, EDGES.len() + FUNCTIONS.len()));
        }
        out.extend(self.address_columns());
        if self.fields.iter().any(Field::is_condition) {
            out.push((Column::Flags, 16));
        } else if s.fp.contains(State::Z) {
            // VSEL's condition, which either way chooses an operand.
            out.push((Column::Flags, 16));
        } else if !s.state.iter().any(|(c, _)| *c == Column::Apsr) {
            out.push((Column::Carry, 2));
        }
        match s.monitor {
            Monitor::Open => {}
            Monitor::Store { .. } => out.push((Column::Monitor, 2)),
            Monitor::Anywhere => out.push((Column::Monitor, 7)),
        }
        if s.words.privileged || self.is_fp() {
            out.push((Column::Unprivileged, 2));
        }
        out.extend(s.state.iter().copied());
        out.extend(self.fp_columns());
        out.retain(|&(_, n)| n > 1);
        out.into_iter().unzip()
    }

    /// The register fields whose values it reads, in their order, of 3 or 4 bits, but a base, an index, or a target,
    /// which hold addresses, and a copy of another: a field that holds an earlier register field's register in every
    /// combination (`Rm2`, which the decoder makes Rm's).
    fn operands(&self) -> Vec<&'static str> {
        let read = self
            .fields
            .iter()
            .filter(|f| f.is_read() && !self.copies(f));
        read.map(|f| f.name).collect()
    }

    /// Whether the register field `field` holds an earlier register field's register in every combination.
    fn copies(&self, field: &Field) -> bool {
        let earlier = self.fields.iter().take_while(|f| f.name != field.name);
        let mut registers = earlier.filter(|f| f.is_register());
        let same = |f: &Field| {
            let mut combos = self.combos.iter();
            combos.all(|c| f.bits.extract(c.word) == field.bits.extract(c.word))
        };
        !self.combos.is_empty() && registers.any(same)
    }

    /// The edges and the list of the register of `name`: a shift's amount's, or its operands'; an S register's list.
    fn listed(&self, name: &str) -> Vec<&'static Listed> {
        if let Some(singles) = self.singles_of(name) {
            return singles.iter().collect();
        }
        let (edges, list): (&[Listed], _) = if self.hint.amounts == Some(name) {
            (&AMOUNTS, AMOUNT)
        } else {
            (&EDGES, self.hint.values)
        };
        edges.iter().chain(list).collect()
    }

    /// Whether it has a field of a kind of `kinds`.
    fn has(&self, kinds: &[FieldKind]) -> bool {
        self.fields.iter().any(|f| f.of(kinds))
    }

    /// The columns of its addresses: a base's offset where it needn't be aligned, the crossing where the access can cross
    /// a page (one that needn't be aligned, or of several words), an index, a target.
    fn address_columns(&self) -> Vec<(Column, usize)> {
        let base = self.has(ROLES[0]);
        let mut out = Vec::new();
        if base && !self.must_align() {
            out.push((Column::Offset, 4));
        }
        if base && (self.summary.access.several || !self.must_align()) {
            out.push((Column::Crossing, 2));
        }
        if self.has(ROLES[1]) {
            out.push((Column::Index, INDEXES.len()));
        }
        if self.has(ROLES[2]) {
            out.push((Column::Target, TARGETS.len() * TARGET_BITS.len()));
        }
        out
    }

    /// Whether an access from its base faults where its address isn't aligned: one of a size it must align, or an
    /// exclusive's.
    pub(crate) fn must_align(&self) -> bool {
        self.has(ROLES[0]) && self.summary.align
    }
}

/// The kinds of the register fields of the roles: a base, an index, a target.
const ROLES: [&[FieldKind]; 3] = [
    &[FieldKind::Base, FieldKind::WbBase],
    &[FieldKind::Index],
    &[FieldKind::Target],
];

/// Calls `f` with each pair of the levels `sets` (a bit each) of the columns, the columns a before b, then their levels,
/// or with each level of the one column there is; of the pairs of the column `effect` alone where it is some.
fn each_pair_of(sets: &[u32], effect: Option<usize>, mut f: impl FnMut(Pair)) {
    let shown = |a: usize, b: usize| effect.is_none_or(|e| e == a || e == b);
    // The one column there is is the effect's, if there is one.
    if let [one] = sets {
        tree::bits(*one).for_each(|l| f((0, l, 0, l)));
        return;
    }
    let n = sets.len();
    let columns = (0..n).flat_map(|a| (a + 1..n).map(move |b| (a, b)));
    for (a, b) in columns.filter(|&(a, b)| shown(a, b)) {
        for x in tree::bits(sets[a]) {
            tree::bits(sets[b]).for_each(|y| f((a, x, b, y)));
        }
    }
}

/// The levels of [`Column::Spsel`].
const STACKS: usize = 3;

/// The registers that add a column where a combination names them: SP ([`Column::Spsel`]) and the pc ([`Column::Pc`]).
const NAMED: [u32; 2] = [13, 15];

/// Whether a word named each register of [`NAMED`] (`named`) once the word of `f` is seen too, by the fields that name
/// each (`naming`).
fn names(named: [bool; 2], naming: &[(u32, Vec<&'static str>); 2], f: Fields) -> [bool; 2] {
    std::array::from_fn(|i| {
        let (n, fields) = &naming[i];
        named[i] || fields.iter().any(|&c| f.get(c) == *n)
    })
}

/// The combinations of levels of an encoding that all get a row: CPS's have an effect only together.
const EVERY: usize = 256;

/// The rows in which every two bits of the preserved state take all four pairs ([`values::preserved`]).
const PRESERVED: usize = 32;

/// The next levels after `levels` of columns of `counts`, the last fastest; false after the last.
fn next(levels: &mut [usize], counts: &[usize]) -> bool {
    for (l, &n) in levels.iter_mut().zip(counts).rev() {
        *l += 1;
        if *l < n {
            return true;
        }
        *l = 0;
    }
    false
}

/// Whether the condition `cond` holds with the flags `nzcv`.
fn holds(cond: u32, nzcv: usize) -> bool {
    let flags = u32::try_from(nzcv).unwrap_or(0) << 28;
    // As the last instruction of an IT block of the condition.
    crate::cases::condition_passed(flags | others::xpsr_it(cond << 4 | 8))
}

#[cfg(test)]
pub(crate) mod tests;
// The tests of the register kinds' values, the roles' columns, the kept flags, and the facts known.
#[cfg(test)]
mod roles;
