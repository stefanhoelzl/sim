//! An encoding's plan: its columns, the rows of their levels, and the case of a row, each part of it by a rule.
//!
//! The columns are the encoding's fields (a register each of its values, the others their levels, [`values::levels`]), a
//! value for each register it reads ([`Rule::operands`]), the memory's words for a load, a base's offset and whether the
//! access crosses a page, an index, a branch target's low bits, the carry (the whole NZCV for a condition), the monitor of
//! an exclusive, and the state the instruction reads ([`Reads`]). A value column has the 5 edges (0, 1, the largest, the
//! smallest, -1; a shift amount's 0, 1, 31, 32, 33) and its list's values ([`Rule::values`]), each with the fault it shows.
//!
//! ```text
//!  fields' levels ──► standing words (once, by the rules and the tables)
//!                                 │
//!  level counts ──► design ──► rows that stand ──► replacements of the pairs no row shows ──► triples
//!                                                                                  ──► other rows (IT, offsets)
//!  a row ──► its case: the levels, the markers, and the state its instruction preserves, of the row's number
//! ```
//!
//! A row stands where its fields' levels have a word that the tables find for this encoding and the rules let stand.
//! Which words stand depends on the fields' levels alone, so the plan knows before any oracle run which pairs can be shown
//! and which can't, and why. A value counts only where its register really holds it: not SP or the pc, not a base, an
//! index, or a target, the first column of its register, and not one that a write of SP would change.

mod case;
mod others;
mod standing;
mod triples;
pub(crate) mod values;

use std::collections::BTreeSet;

use crate::cases::{Case, Class, Position, allowed, found};
use crate::design::{design, pairs_of};
use crate::format::{Exception, Insn};
use crate::items::Pair;
use crate::rules::{Bits, Field, Fields, Kind, Monitor, Reads, Rule, fixed};
pub(crate) use case::{masks, preserved_state};
use standing::{Levels, Reach, Standing};
pub(crate) use triples::{Triple, Triples};
use values::{
    AMOUNT, AMOUNTS, APSRS, EDGES, FUNCTIONS, INDEXES, LOADED_TARGETS, Listed, Memory, PCS,
    PRIORITIES, TARGET_BITS, TARGETS, levels,
};

/// A column of an encoding's plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Column {
    /// The field of this letter.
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

/// A row: its name in the file, a level of each column, where it stands, and its case's own parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    /// The name: the design row's number, a replacement's, a triple's, or another row's.
    pub(crate) name: String,
    /// Its number in the encoding, of which the state its instruction preserves is a function.
    pub(crate) number: usize,
    /// A level of each column.
    pub(crate) levels: Vec<usize>,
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
    /// The design's rows that stand, then the replacements.
    pub(crate) rows: Vec<Row>,
    /// The pairs no word or no register can show.
    pub(crate) left: Vec<(Pair, &'static str)>,
}

/// A case of a row with its memory.
#[derive(Debug)]
pub(crate) struct Prepared {
    /// The case.
    pub(crate) case: Case,
    /// What every word of memory holds but the instruction.
    pub(crate) memory: Memory,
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
    columns: Vec<Column>,
    counts: Vec<usize>,
    /// The word of each fields' levels that stands, the levels of the field columns in their order.
    standing: Standing,
    /// The levels of two columns some standing word shows together.
    reach: Reach,
    /// The design's rows, whether they stand or not.
    base: Vec<Vec<usize>>,
    /// The width, the fixed bits, and their values of the rule's pattern.
    fixed: (u8, u32, u32),
}

impl<'r> Plan<'r> {
    /// The plan of `rule`, the encoding `encoding` of `class`.
    pub(crate) fn new(class: Class, encoding: usize, rule: &'r Rule) -> Self {
        let mut plan = Self::columns(class, encoding, rule);
        let [sp, pc];
        (plan.standing, [sp, pc]) = plan.enumerate();
        plan.add_named(sp, Column::Spsel, STACKS);
        plan.add_named(pc, Column::Pc, PCS.len());
        plan.reach = plan.reach();
        plan.base = rows(&plan.counts);
        plan
    }

    /// Its columns, before any word is enumerated.
    fn columns(class: Class, encoding: usize, rule: &'r Rule) -> Self {
        let fields = rule.fields();
        let (columns, counts) = columns(rule, &fields);
        Self {
            class,
            encoding,
            rule,
            fields,
            columns,
            counts,
            standing: Standing::default(),
            reach: Reach::default(),
            base: Vec::new(),
            fixed: fixed(rule.pattern),
        }
    }

    /// Adds the column `column` of `levels`, if it has none, where a standing word names its register (`named`).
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

    /// The design's rows that stand, a replacement for each pair no row shows that can be shown, and the pairs that
    /// can't.
    pub(crate) fn design(&self) -> Design {
        let mut shown: BTreeSet<Pair> = BTreeSet::new();
        let mut rows = Vec::new();
        for (i, levels) in self.base.iter().enumerate() {
            let row = outside(format!("{i:03x}"), i, levels.clone());
            if let Some(pairs) = self.shows(&row) {
                shown.extend(pairs);
                rows.push(row);
            }
        }
        let mut design = Design {
            rows,
            left: Vec::new(),
        };
        for (i, levels) in self.base.iter().enumerate() {
            for pair in row_pairs(levels) {
                self.cover(i, levels, pair, (&mut shown, &mut design));
            }
        }
        design
    }

    /// Gives `pair` of the design row `i` of `levels`, if no row shows it yet, a replacement, or names it.
    fn cover(
        &self,
        i: usize,
        levels: &[usize],
        pair: Pair,
        (shown, design): (&mut BTreeSet<Pair>, &mut Design),
    ) {
        if shown.contains(&pair) {
            return;
        }
        let Some(other) = self.replace(i, levels, pair) else {
            design.left.push((pair, self.why(pair)));
            shown.insert(pair);
            return;
        };
        let name = format!("{i:03x}+{}", self.pair_name(pair));
        // Numbered on from the design's rows.
        let row = outside(name, self.base.len() + design.rows.len(), other);
        shown.extend(self.shows(&row).unwrap_or_default());
        design.rows.push(row);
    }

    /// The replacement `n` of the rows of `pair`, whose cases gave no vector: the `n`-th of the design's rows that shows the
    /// pair once its two levels are set, named `again<n>+` and the pair.
    pub(crate) fn again(&self, pair: Pair, n: usize) -> Option<Row> {
        let name = format!("again{n}+{}", self.pair_name(pair));
        let (first, at_first, second, at_second) = pair;
        let mut rows = self.base.iter().enumerate().filter_map(|(i, levels)| {
            let mut levels = levels.clone();
            (levels[first], levels[second]) = (at_first, at_second);
            let row = outside(name.clone(), i, levels);
            self.shows_pair(&row, pair).then_some(row)
        });
        rows.nth(n)
    }

    /// The pairs `row` shows, `None` if it doesn't stand.
    pub(crate) fn shows(&self, row: &Row) -> Option<Vec<Pair>> {
        let shown = self.showing(row)?;
        Some(row_pairs(&row.levels).into_iter().filter(shown).collect())
    }

    /// Whether `row` shows `pair`.
    fn shows_pair(&self, row: &Row, pair: Pair) -> bool {
        row_pairs(&row.levels).contains(&pair)
            && self.showing(row).is_some_and(|shown| shown(&pair))
    }

    /// Which of the pairs `row` holds it shows, `None` if it doesn't stand.
    fn showing(&self, row: &Row) -> Option<impl Fn(&Pair) -> bool> {
        let insn = self.word(row)?;
        let held = self.held(&row.levels, insn);
        let f = self.rule.fields_of(insn.word());
        let why = self.without_effect(&row.levels, f);
        Some(move |&(a, _, b, _): &Pair| held[a] && held[b] && why.is_none_or(|c| a == c || b == c))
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
        let insn = self.standing.get(&self.field_levels(&row.levels))?;
        let f = self.rule.fields_of(insn.word());
        allowed(self.rule, f, row.position).then_some(insn)
    }

    /// Whether some row can show `pair`.
    pub(crate) fn can_show(&self, (a, x, b, y): Pair) -> bool {
        self.reach.pair(a, x, b, y)
    }

    /// Why no row shows `pair`: no word stands with its fields' levels, or no register holds its value.
    fn why(&self, (a, x, b, y): Pair) -> &'static str {
        let field = |c: usize, l: usize| match self.columns[c] {
            Column::Field(_) => self.can_show((c, l, c, l)),
            _ => !self.standing.is_empty(),
        };
        if field(a, x) && field(b, y) {
            "no register holds the value"
        } else {
            "no word the rules let stand"
        }
    }

    /// The levels of the field columns of `levels`.
    fn field_levels(&self, levels: &[usize]) -> Vec<usize> {
        self.columns
            .iter()
            .zip(levels)
            .filter(|(c, _)| matches!(c, Column::Field(_)))
            .map(|(_, &l)| l)
            .collect()
    }

    /// Levels like `levels`, the design row `i`'s, that show `pair`: one other column changed, by the row's number, else the
    /// first standing word with the pair.
    fn replace(&self, i: usize, levels: &[usize], pair: Pair) -> Option<Vec<usize>> {
        let (first, at_first, second, at_second) = pair;
        let start = self.reach.first(first, at_first, second, at_second)?;
        let mut base = levels.to_vec();
        // With its effect, where the pair isn't about what takes it away.
        for (c, column) in self.columns.iter().enumerate() {
            match column {
                Column::Monitor if self.counts[c] == 2 => base[c] = 1,
                Column::Unprivileged => base[c] = 0,
                _ => {}
            }
        }
        (base[first], base[second]) = (at_first, at_second);
        let free = (0..levels.len()).filter(|&column| column != first && column != second);
        let one = free.flat_map(|column| {
            let n = self.counts[column];
            let base = &base;
            (0..n).map(move |step| {
                let mut other = base.clone();
                other[column] = (i + step) % n;
                other
            })
        });
        let shows = |other: &Vec<usize>| {
            let row = outside(String::new(), 0, other.clone());
            self.shows_pair(&row, pair)
        };
        // Where some row can show the pair, a standing word does: the reach is that of the standing words. None before
        // the first word that shows the pair does: a row of an earlier word doesn't hold both its levels.
        std::iter::once(base.clone())
            .chain(one)
            .find(|other| shows(other))
            .or_else(|| self.standing_with(&base, &[first, second], start, shows))
    }

    /// The first of `levels` with the field columns of a standing word that keeps the levels of the columns `kept`, in
    /// the standing words' order from the number `start` on, that `shows` takes.
    fn standing_with(
        &self,
        levels: &[usize],
        kept: &[usize],
        start: usize,
        shows: impl Fn(&Vec<usize>) -> bool,
    ) -> Option<Vec<usize>> {
        let fields: Vec<usize> = (0..self.columns.len())
            .filter(|&c| matches!(self.columns[c], Column::Field(_)))
            .collect();
        self.standing.find_map(start, |tuple, _| {
            let keeps = |(c, v): (&usize, &usize)| !kept.contains(c) || levels[*c] == *v;
            if !fields.iter().zip(tuple).all(keeps) {
                return None;
            }
            let mut out = levels.to_vec();
            fields.iter().zip(tuple).for_each(|(&c, &v)| out[c] = v);
            shows(&out).then_some(out)
        })
    }

    /// Which columns of a row of `levels` with the word `insn` show their level.
    fn held(&self, levels: &[usize], insn: Insn) -> Vec<bool> {
        let mut masks = Vec::new();
        self.masks(levels, self.rule.fields_of(insn.word()), &mut masks);
        masks
            .iter()
            .zip(levels)
            .map(|(shown, &l)| shown.iter().any(|x| x == l))
            .collect()
    }

    /// The levels of each column that the word of `f`, of the field levels in `levels`, shows, in `out`, whose buffer a caller
    /// of many words keeps.
    fn masks(&self, levels: &[usize], f: Fields, out: &mut Vec<Levels>) {
        let roles = self.role_registers(f);
        let register = |role: usize| roles[role].is_some_and(|r| r != 13 && r != 15);
        out.clear();
        out.extend(self.columns.iter().enumerate().map(|(c, column)| {
            let held = match *column {
                Column::Field(_) => return Levels::One(levels[c]),
                Column::Value(letter) => return Levels::Set(self.value_mask(f, c, letter, roles)),
                Column::Memory => return Levels::Set(self.memory_mask(f, c)),
                Column::Offset | Column::Crossing => register(0) && roles[0] != roles[1],
                Column::Index => register(1) && roles[0] != roles[1],
                Column::Target => register(2),
                Column::Pc if (self.rule.roles.pc_aligned)(f) => {
                    let aligned = PCS
                        .iter()
                        .enumerate()
                        .filter(|(_, pc)| pc.is_multiple_of(4));
                    return Levels::Set(aligned.fold(0, |mask, (l, _)| mask | 1 << l));
                }
                _ => true,
            };
            Levels::Set(if held { self.all(c) } else { 0 })
        }));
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
            Column::Field(letter) => format!("{letter}={l}"),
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

    /// Every fields' levels with a word that stands outside an IT block: one the tables find for this encoding and the
    /// rules let stand; and whether one of them names each register of [`NAMED`] ([`Plan::naming`]).
    fn enumerate(&self) -> (Standing, [bool; 2]) {
        let slots = self.slots();
        let counts: Vec<usize> = (0..self.columns.len())
            .filter(|&c| matches!(self.columns[c], Column::Field(_)))
            .map(|c| self.counts[c])
            .collect();
        let naming = NAMED.map(|n| (n, self.naming(n)));
        let mut named = [false; 2];
        let mut out = Standing::new(counts.clone());
        let mut levels = vec![0; counts.len()];
        loop {
            if let Some(insn) = self.word_of(&slots, &levels) {
                out.set(&levels, insn);
                named = names(named, &naming, self.rule.fields_of(insn.word()));
            }
            if !next(&mut levels, &counts) {
                return (out, named);
            }
        }
    }

    /// Its fields as the enumeration builds their words.
    fn slots(&self) -> Vec<Slot> {
        self.fields
            .iter()
            .map(|&(c, kind, bits)| {
                let amount = match kind {
                    Kind::Shift(a) => self.fields.iter().find(|f| f.0 == a).map(|f| f.2),
                    _ => None,
                };
                let copy = c == 'k' && self.rule.pattern.contains('m');
                let word =
                    |(v, a): (u32, u32)| bits.deposit(v) | amount.map_or(0, |b| b.deposit(a));
                Slot {
                    words: if copy {
                        Vec::new()
                    } else {
                        levels(kind, bits.len()).into_iter().map(word).collect()
                    },
                    bits,
                    rm: c == 'm',
                }
            })
            .collect()
    }

    /// The word of the fields' levels `levels`, if it stands.
    fn word_of(&self, slots: &[Slot], levels: &[usize]) -> Option<Insn> {
        let (width, _, fixed_bits) = self.fixed;
        let (mut word, mut rm) = (fixed_bits, 0);
        let mut column = levels.iter();
        for slot in slots {
            word |= match slot.words[..] {
                // CLZ's copy of Rm.
                [] => slot.bits.deposit(rm),
                // A field of one level is no column.
                [only] => only,
                // `levels` has a level for each other.
                _ => slot.words[column.next().copied().unwrap_or(0)],
            };
            if slot.rm {
                rm = slot.bits.extract(word);
            }
        }
        let insn = Insn::from_word(word, width == 32);
        let this = || {
            let place = (self.class, self.encoding);
            found(insn).is_some_and(|(i, e)| (Class::Described(i), e) == place)
        };
        (allowed(self.rule, self.rule.fields_of(word), Position::Outside) && this()).then_some(insn)
    }

    /// What the standing words can show: the levels of each two columns, and of each alone.
    fn reach(&self) -> Reach {
        let fields: Vec<usize> = (0..self.columns.len())
            .filter(|&c| matches!(self.columns[c], Column::Field(_)))
            .collect();
        let mut reach = Reach::new(&self.counts, fields.len());
        let mut levels = vec![0; self.columns.len()];
        let mut masks = Vec::new();
        self.standing.for_each(|number, t, insn| {
            for (&c, &l) in fields.iter().zip(t) {
                levels[c] = l;
            }
            self.masks(&levels, self.rule.fields_of(insn.word()), &mut masks);
            reach.add(number, t, &masks[fields.len()..]);
        });
        reach
    }
}

/// A field as the enumeration builds its words.
#[derive(Clone, Debug)]
struct Slot {
    /// The word's bits of each level, a shift type's with its amount's; none of a copy of Rm (CLZ's `kkkk`).
    words: Vec<u32>,
    bits: Bits,
    /// Rm itself.
    rm: bool,
}

/// The columns of `rule` with the fields `fields`, and their levels; a column of one level is none.
fn columns(rule: &Rule, fields: &[Field]) -> (Vec<Column>, Vec<usize>) {
    let mut out: Vec<(Column, usize)> = fields
        .iter()
        .map(|&(c, kind, bits)| (Column::Field(c), field_count(rule, c, kind, bits.len())))
        .collect();
    out.extend(rule.operands().into_iter().map(|c| {
        let chosen = rule.chosen.filter(|(v, _)| *v == c);
        let count = chosen.map_or(0, |(_, picks)| picks.len());
        (Column::Value(c), listed(rule, c).len() + count)
    }));
    // A load's, and a table branch's table.
    if ["LD", "TB"].iter().any(|i| rule.instruction.starts_with(i)) {
        out.push((Column::Memory, EDGES.len() + FUNCTIONS.len()));
    }
    out.extend(address_columns(rule));
    if fields.iter().any(|f| f.1 == Kind::Cond) {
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

/// The rows of columns of `counts`: every combination where there are few, else the design's; where they are fewer than
/// the preserved state's columns need, again from the first.
fn rows(counts: &[usize]) -> Vec<Vec<usize>> {
    let product: usize = counts.iter().product();
    let mut out = if (1..=EVERY).contains(&product) {
        let mut levels = vec![0; counts.len()];
        let mut all = vec![levels.clone()];
        while next(&mut levels, counts) {
            all.push(levels.clone());
        }
        all
    } else {
        design(counts)
    };
    let n = out.len();
    out.extend(
        (n..PRESERVED)
            .map(|i| out[i % n].clone())
            .collect::<Vec<_>>(),
    );
    out
}

/// The levels of [`Column::Spsel`].
const STACKS: usize = 3;

/// The registers that add a column where a standing word names them: SP ([`Column::Spsel`]) and the pc
/// ([`Column::Pc`]).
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

/// The levels of the field `c` of `kind` and `width` bits: a copy of Rm (`k` beside `m`) has none of its own.
fn field_count(rule: &Rule, c: char, kind: Kind, width: usize) -> usize {
    if c == 'k' && rule.pattern.contains('m') {
        1
    } else {
        kind.classes(width)
    }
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

/// The row `number` outside an IT block of `levels`, named `name`.
const fn outside(name: String, number: usize, levels: Vec<usize>) -> Row {
    Row {
        name,
        number,
        levels,
        position: Position::Outside,
        executes: true,
        offset: 0,
        xpsr: None,
    }
}

/// The pairs of a row of `levels`: of every two columns, or each level of the one column there is.
fn row_pairs(levels: &[usize]) -> Vec<Pair> {
    match levels {
        [l] => vec![(0, *l, 0, *l)],
        _ => pairs_of(levels).collect(),
    }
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
