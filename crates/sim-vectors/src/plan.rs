//! An encoding's plan: its columns, the combinations of its fields' classes, the rows that show their pairs, and the
//! case of a row, each part of it by a rule.
//!
//! The columns are the encoding's fields of more than one class ([`Rule::choices`]: the rules choose the values to test,
//! each naming its class), a value for each register it reads ([`Rule::operands`]), the memory's words for a load, a
//! base's offset and whether the access crosses a page, an index, a branch target's low bits, the carry (the whole NZCV
//! for a condition), the monitor of an exclusive, and the state the instruction reads ([`Reads`]). A value column has the
//! 5 edges (0, 1, the largest, the smallest, -1; a shift amount's 0, 1, 31, 32, 33) and its list's values
//! ([`Rule::values`]), each with the fault it shows.
//!
//! ```text
//!  rules' choices ──► combinations (once: the tables find the word, the rules let it stand) ──► the pairs they show
//!                                         │
//!  large columns ──► design ──► array rows, each the combination of most missing pairs ──► seeded rows ──► triples
//!                                                                                                   ──► other rows
//!  a row ──► its case: its word, the masked levels, the markers, and the state its instruction preserves
//! ```
//!
//! One pass over each field's choices, given the exact values of the fields before it, builds every combination of
//! classes whose word the tables find for this encoding and the rules let stand; the plan knows before any oracle run
//! which pairs can be shown and which can't, and why. A value counts only where its register really holds it: not SP or
//! the pc, not a base, an index, or a target, the first column of its register, and not one that a write of SP would
//! change. A group's register and a number field's value vary over the rows, so that each allowed number appears in each
//! field.

mod case;
mod cover;
mod others;
mod tree;
mod triples;
pub(crate) mod values;

use crate::cases::{Case, Class, Position, allowed};
use crate::format::{Exception, Insn};
use crate::items::{Pair, pairs};
use crate::rules::{Field, Fields, Kind, Monitor, Reads, Rule, fixed};
pub(crate) use case::{masks, preserved_state};
use cover::Cover;
use tree::{Combo, FieldColumn, Slot};
pub(crate) use triples::{Triple, Triples};
use values::{
    AMOUNT, AMOUNTS, APSRS, EDGES, FUNCTIONS, INDEXES, LOADED_TARGETS, Listed, PCS, PRIORITIES,
    TARGET_BITS, TARGETS,
};

/// A column of an encoding's plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Column {
    /// The field of this letter: its classes.
    Field(char),
    /// The value of the register of the field of this letter.
    Value(char),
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

/// An encoding's plan.
#[derive(Debug)]
pub(crate) struct Plan<'r> {
    class: Class,
    encoding: usize,
    rule: &'r Rule,
    fields: Vec<Field>,
    /// The field columns, then the others.
    columns: Vec<Column>,
    counts: Vec<usize>,
    /// The width, the fixed bits, and their values of the rule's pattern.
    fixed: (u8, u32, u32),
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
}

impl<'r> Plan<'r> {
    /// The plan of `rule`, the encoding `encoding` of `class`.
    pub(crate) fn new(class: Class, encoding: usize, rule: &'r Rule) -> Self {
        let mut plan = Self::columns(class, encoding, rule);
        plan.combinations();
        plan
    }

    /// Its columns but the fields', before any combination.
    fn columns(class: Class, encoding: usize, rule: &'r Rule) -> Self {
        let fields = rule.fields();
        let (columns, counts) = columns(rule);
        Self {
            class,
            encoding,
            rule,
            slots: tree::slots(rule, &fields),
            fields,
            columns,
            counts,
            fixed: fixed(rule.pattern),
            field_columns: Vec::new(),
            combos: Vec::new(),
            offsets: Vec::new(),
            reach: Vec::new(),
        }
    }

    /// Adds the column `column` of `levels`, if it has none, where a combination names its register (`named`).
    fn add_named(&mut self, named: bool, column: Column, levels: usize) {
        if named && !self.columns.contains(&column) {
            self.columns.push(column);
            self.counts.push(levels);
        }
    }

    /// The fields of 4 bits that name the register `n` of [`NAMED`] where a word names it: SP, which SPSEL chooses, in any
    /// register field, the pc as an operand (its Rd is written).
    fn naming(&self, n: u32) -> Vec<char> {
        let operand = |&&(c, kind, bits): &&Field| {
            kind == Kind::Reg && bits.len() == 4 && (n == 13 || "nmtT".contains(c))
        };
        self.fields.iter().filter(operand).map(|f| f.0).collect()
    }

    /// Its rule.
    pub(crate) const fn rule(&self) -> &Rule {
        self.rule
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

    /// The row `n` of `pair`, whose rows gave no vector, named `again<n>+` and the pair: the `n`-th of the rows of the
    /// combinations that show it, else the first, its other columns' levels from `n` on, so that its rows differ.
    pub(crate) fn again(&self, pair: Pair, n: usize) -> Option<Row> {
        let name = format!("again{n}+{}", self.pair_name(pair));
        let (first, at_first, second, at_second) = pair;
        let mut pins = vec![None; self.counts.len()];
        (pins[first], pins[second]) = (Some(at_first), Some(at_second));
        let nth = |n: usize| {
            let mut found = 0;
            self.chosen_row((&name, n), &pins, Position::Outside, |row| {
                let shows = self.shows_pair(row, pair);
                found += usize::from(shows);
                shows && found > n
            })
        };
        nth(n).or_else(|| {
            let shows = |row: &Row| self.shows_pair(row, pair);
            self.chosen_row((&name, n), &pins, Position::Outside, shows)
        })
    }

    /// The pairs `row` shows, `None` if it doesn't stand.
    pub(crate) fn shows(&self, row: &Row) -> Option<Vec<Pair>> {
        let sets = self.shown_sets(row)?;
        let f = self.rule.fields_of(row.word.word());
        let effect = self.without_effect(&row.levels, f);
        let pairs = pairs_of_sets(&sets);
        Some(
            pairs
                .filter(|&(a, _, b, _)| effect.is_none_or(|e| a == e || b == e))
                .collect(),
        )
    }

    /// Whether `row` shows `pair`.
    fn shows_pair(&self, row: &Row, (a, x, b, y): Pair) -> bool {
        self.shown_sets(row).is_some_and(|sets| {
            let fields = self.rule.fields_of(row.word.word());
            let effect = self.without_effect(&row.levels, fields);
            let shown = effect.is_none_or(|column| a == column || b == column);
            shown && sets[a] >> x & 1 == 1 && sets[b] >> y & 1 == 1
        })
    }

    /// The levels each column of `row` shows, a bit each: a field's classes, another column's level where its word
    /// holds it; `None` if it doesn't stand.
    fn shown_sets(&self, row: &Row) -> Option<Vec<u32>> {
        let insn = self.word(row)?;
        let held = self.masks(&row.levels, self.rule.fields_of(insn.word()));
        let fields = self.field_count();
        let masked = (fields..self.columns.len()).map(|c| held[c] & 1 << row.levels[c]);
        Some(row.classes.iter().copied().chain(masked).collect())
    }

    /// The column whose level keeps the word of `f` in a row of `levels` from doing anything, so that the row shows no pair
    /// of other columns: a condition that fails, a store-exclusive without its monitor, an unprivileged MSR of another
    /// register than the APSR, an unprivileged MRS of MSP to FAULTMASK (0), an unprivileged CPS [DDI0553 rB.z §C1.3.3 RPCJZ,
    /// §C2.4.230, §C2.4.126, §C2.4.125, §C2.4.43].
    fn without_effect(&self, levels: &[usize], f: Fields) -> Option<usize> {
        let masks = |&(c, l): &(usize, &usize)| match self.columns[c] {
            Column::Flags => !holds(f.get('c'), *l),
            Column::Monitor => *l == 0 && matches!(self.rule.roles.monitor, Monitor::Store { .. }),
            Column::Unprivileged if *l == 1 => match self.rule.instruction {
                "MSR (register)" => f.get('x') > 3,
                "MRS" => (8..20).contains(&f.get('x')),
                _ => true,
            },
            _ => false,
        };
        levels.iter().enumerate().find(masks).map(|(c, _)| c)
    }

    /// The word of `row`, if it stands at its place.
    pub(crate) fn word(&self, row: &Row) -> Option<Insn> {
        let f = self.rule.fields_of(row.word.word());
        allowed(self.rule, f, row.position).then_some(row.word)
    }

    /// Whether some combination shows `pair`.
    pub(crate) fn can_show(&self, pair: Pair) -> bool {
        self.reach[self.index(pair)]
    }

    /// Why no row shows `pair`: no word the rules let stand has both classes, or no register holds the value.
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
            "no word the rules let stand"
        }
    }

    /// Which columns of a row of `levels` with the word `insn` show their level.
    fn held(&self, levels: &[usize], insn: Insn) -> Vec<bool> {
        let masks = self.masks(levels, self.rule.fields_of(insn.word()));
        masks
            .iter()
            .zip(levels)
            .map(|(shown, &l)| shown >> l & 1 == 1)
            .collect()
    }

    /// The levels of each column that the word of `f`, of the field levels in `levels`, shows, a bit each.
    fn masks(&self, levels: &[usize], f: Fields) -> Vec<u32> {
        let roles = self.role_registers(f);
        let register = |role: usize| roles[role].is_some_and(|r| r != 13 && r != 15);
        let mask = |(c, column): (usize, &Column)| {
            let held = match *column {
                Column::Field(_) => return levels.get(c).map_or(0, |l| 1 << l),
                Column::Value(letter) => return self.value_mask(f, c, letter, roles),
                Column::Memory => return self.memory_mask(f, c),
                Column::Offset | Column::Crossing => register(0) && roles[0] != roles[1],
                Column::Index => register(1) && roles[0] != roles[1],
                Column::Target => register(2),
                Column::Pc if (self.rule.roles.pc_aligned)(f) => {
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

    /// The levels the value column `c` of the register of `letter` shows in the word of `f`, whose registers of roles are
    /// `roles`.
    fn value_mask(&self, f: Fields, c: usize, letter: char, roles: [Option<u32>; 3]) -> u32 {
        let r = f.get(letter);
        let taken = |earlier: &Column| matches!(*earlier, Column::Value(e) if f.get(e) == r);
        if r == 13 || r == 15 || roles.contains(&Some(r)) || self.columns[..c].iter().any(taken) {
            return 0;
        }
        let register = (r as usize, self.masked(f) == Some(letter));
        if !register.1 && self.rule.roles.fix.is_none() {
            return self.all(c);
        }
        (0..self.counts[c])
            .filter(|&l| self.keeps(f, register, self.value_at(f, letter, l)))
            .fold(0, |mask, l| mask | 1 << l)
    }

    /// The levels the memory column `c` shows in the word of `f`: of a load of the pc the first, a target each, and of a load of
    /// SP those that keep their value.
    fn memory_mask(&self, f: Fields, c: usize) -> u32 {
        if self.loads_pc(f) {
            return (1 << LOADED_TARGETS) - 1;
        }
        if !self.loads_sp(f) {
            return self.all(c);
        }
        let functions = self.all(c) >> EDGES.len() << EDGES.len();
        let kept = |e: &Listed| e.value & 0x0303_0303 == 0;
        let edges = EDGES.iter().enumerate().filter(|(_, e)| kept(e));
        edges.fold(functions, |mask, (l, _)| mask | 1 << l)
    }

    /// Whether the word of `f` loads the pc, as a word.
    fn loads_pc(&self, f: Fields) -> bool {
        self.rule.instruction.starts_with("LD") && (self.rule.writes_pc)(f)
    }

    /// Whether the word of `f` loads a word to SP.
    fn loads_sp(&self, f: Fields) -> bool {
        self.rule.instruction.starts_with("LD") && f.get('t') == 13
    }

    /// The value of the level `l` of the register of `letter` in the word of `f`: an edge, one of its list, one relative to
    /// the word's immediate, chosen by the rule ([`Rule::chosen`]).
    fn value_at(&self, f: Fields, letter: char, l: usize) -> u32 {
        let listed = listed(self.rule, letter);
        match listed.get(l) {
            Some(v) => v.value,
            None => self
                .rule
                .chosen
                .map_or(0, |(_, picks)| picks[l - listed.len()](f)),
        }
    }

    /// Whether the register `r` in the word of `f` keeps the value `v`: a write of SP (`masked`) keeps only a multiple of
    /// 4, and the rule's fix of the registers (MSR's of the bits the oracles keep and this ISA hasn't) only what it
    /// doesn't change.
    fn keeps(&self, f: Fields, (r, masked): (usize, bool), v: u32) -> bool {
        let mut regs = [0; 16];
        regs[r] = v;
        if let Some(fix) = self.rule.roles.fix {
            fix(f, &mut regs);
        }
        regs[r] == v && (!masked || v.is_multiple_of(4))
    }

    /// The registers of the word of `f` that hold an address: a base, an index, a target.
    fn role_registers(&self, f: Fields) -> [Option<u32>; 3] {
        let r = &self.rule.roles;
        [r.base, r.index, r.target].map(|c| c.map(|c| f.get(c)))
    }

    /// The register whose value is a multiple of 4: one the word writes to SP.
    fn masked(&self, f: Fields) -> Option<char> {
        let c = self.rule.roles.aligned?;
        (!self.rule.pattern.contains('d') || f.get('d') == 13).then_some(c)
    }

    /// The name of the level `l` of the column `c`.
    pub(crate) fn level_name(&self, c: usize, l: usize) -> String {
        match self.columns[c] {
            Column::Field(letter) => format!("{letter}={}", self.class_name(c, l)),
            Column::Value(letter) => {
                let listed = listed(self.rule, letter);
                listed.get(l).map_or_else(
                    || format!("{letter}:rel{}", l - listed.len()),
                    |v| format!("{letter}:{:x}", v.value),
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
        }
    }

    /// The names of the levels of `pair`.
    pub(crate) fn pair_name(&self, (a, x, b, y): Pair) -> String {
        format!("{},{}", self.level_name(a, x), self.level_name(b, y))
    }
}

/// The columns of `rule` but its fields', and their levels; a column of one level is none.
fn columns(rule: &Rule) -> (Vec<Column>, Vec<usize>) {
    let mut out: Vec<(Column, usize)> = rule
        .operands()
        .into_iter()
        .map(|c| {
            let chosen = rule.chosen.filter(|(v, _)| *v == c);
            let count = chosen.map_or(0, |(_, picks)| picks.len());
            (Column::Value(c), listed(rule, c).len() + count)
        })
        .collect();
    // A load's, and a table branch's table.
    if ["LD", "TB"].iter().any(|i| rule.instruction.starts_with(i)) {
        out.push((Column::Memory, EDGES.len() + FUNCTIONS.len()));
    }
    out.extend(address_columns(rule));
    if rule.fields().iter().any(|f| f.1 == Kind::Cond) {
        out.push((Column::Flags, 16));
    } else if !rule.state.contains(&Reads::Apsr) {
        out.push((Column::Carry, 2));
    }
    match rule.roles.monitor {
        Monitor::Open => {}
        Monitor::Store { .. } => out.push((Column::Monitor, 2)),
        Monitor::Anywhere => out.push((Column::Monitor, 7)),
    }
    if matches!(rule.instruction, "CPS" | "MRS" | "MSR (register)") {
        out.push((Column::Unprivileged, 2));
    }
    out.extend(rule.state.iter().map(|r| match r {
        Reads::Spsel => (Column::Spsel, STACKS),
        Reads::Ge => (Column::Ge, 16),
        Reads::Basepri => (Column::Basepri, PRIORITIES.len()),
        Reads::Pc => (Column::Pc, PCS.len()),
        Reads::Masks => (Column::Masks, 4),
        Reads::Apsr => (Column::Apsr, APSRS.len()),
    }));
    out.retain(|&(_, n)| n > 1);
    out.into_iter().unzip()
}

/// The edges and the list of the register of `letter` of `rule`.
fn listed(rule: &Rule, letter: char) -> Vec<&'static Listed> {
    let (edges, list): (&[Listed], _) = if letter == 's' {
        (&AMOUNTS, AMOUNT)
    } else {
        (&EDGES, rule.values)
    };
    edges.iter().chain(list).collect()
}

/// The pairs of the levels `sets` (a bit each) of the columns, or each level of the one column there is.
fn pairs_of_sets(sets: &[u32]) -> Box<dyn Iterator<Item = Pair> + '_> {
    match sets {
        [one] => Box::new(tree::bits(*one).map(|l| (0, l, 0, l))),
        _ => Box::new(tree::each_pair(sets).map(|(a, b, x, y)| (a, x, b, y))),
    }
}

/// The levels of [`Column::Spsel`].
const STACKS: usize = 3;

/// The registers that add a column where a combination names them: SP ([`Column::Spsel`]) and the pc ([`Column::Pc`]).
const NAMED: [u32; 2] = [13, 15];

/// Whether a word named each register of [`NAMED`] (`named`) once the word of `f` is seen too, by the fields that name
/// each (`naming`).
fn names(named: [bool; 2], naming: &[(u32, Vec<char>); 2], f: Fields) -> [bool; 2] {
    std::array::from_fn(|i| {
        let (n, letters) = &naming[i];
        named[i] || letters.iter().any(|&c| f.get(c) == *n)
    })
}

/// The combinations of levels of an encoding that all get a row: CPS's have an effect only together.
const EVERY: usize = 256;

/// The rows in which every two bits of the preserved state take all four pairs ([`values::preserved`]).
const PRESERVED: usize = 32;

/// The columns of the addresses of `rule`: a base's offset where it needn't be aligned, the crossing where the access can
/// cross a page (one that needn't be aligned, or of several words), an index, a target.
fn address_columns(rule: &Rule) -> Vec<(Column, usize)> {
    let roles = &rule.roles;
    let several = ["LDM", "STM", "LDRD", "STRD"]
        .iter()
        .any(|i| rule.instruction.starts_with(i));
    let mut out = Vec::new();
    if roles.base.is_some() && !must_align(rule) {
        out.push((Column::Offset, 4));
    }
    if roles.base.is_some() && (several || !must_align(rule)) {
        out.push((Column::Crossing, 2));
    }
    if roles.index.is_some() {
        out.push((Column::Index, INDEXES.len()));
    }
    if roles.target.is_some() {
        out.push((Column::Target, TARGETS.len() * TARGET_BITS.len()));
    }
    out
}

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

/// Whether an access of `rule` faults where its address isn't aligned: a ruling says so, or a monitor's access.
fn must_align(rule: &Rule) -> bool {
    rule.rules(&Exception::Unaligned) || rule.roles.monitor != Monitor::Open
}

#[cfg(test)]
pub(crate) mod tests;
