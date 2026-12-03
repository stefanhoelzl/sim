//! An encoding's plan: its columns, the rows of their levels, and the case of a row, without a random sequence.
//!
//! The columns are the encoding's fields (a register each of its values, the others their classes), a value for
//! each register it reads ([`Rule::operands`]), the memory's words for a load, the carry (the whole NZCV for a
//! condition), the monitor of a store-exclusive, and nPRIV for CPS, MRS, and MSR. A value column has 8 levels: 5
//! edges (0, 1, the largest, the smallest, -1; a shift amount's 0, 1, 31, 32, 33) and 3 irregular ones.
//!
//! ```text
//!  fields' levels ──► standing words (once, by the rules and the tables)
//!                                 │
//!  level counts ──► design ──► rows that stand ──► replacements of the pairs no row shows ──► triples
//!                                                                                  ──► other rows (IT, offsets)
//!  a row ──► its case: everything else a hash of its identity and the attempt
//! ```
//!
//! A row stands where its fields' levels have a word that the tables find for this encoding and the rules let
//! stand, with fields that classify back to the levels. Which words stand depends on the fields' levels alone, so the
//! plan knows before any oracle run which pairs can be shown and which can't, and why. A value counts only where its
//! register really holds it: not SP or the pc, not a base, an index, or a target, the first column of its register,
//! and not an edge that a write of SP would change.

mod case;
mod others;
mod standing;
mod triples;

use std::collections::BTreeSet;

use crate::cases::{Case, Class, Position, allowed, found};
use crate::design::{design, pairs_of};
use crate::format::{Exception, Insn};
use crate::items::{Pair, classify_fields};
use crate::rng::{Rng, hash};
use crate::rules::{Bits, Field, Fields, Kind, Monitor, Rule, fixed};
use standing::{Reach, Standing};
pub(crate) use triples::{Triple, Triples};

/// The levels of a value column.
const VALUES: usize = 8;

/// The edges of a value: 0, 1, the largest, the smallest, -1.
const EDGES: [u32; 5] = [0, 1, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF];

/// The edges of a shift amount in a register.
const AMOUNTS: [u32; 5] = [0, 1, 31, 32, 33];

/// The sets of a value's edges a word keeps, one bit an edge: [`Shown::Kept`].
const KEPT: usize = 1 << EDGES.len();

/// The choices of a word's irregular parts before its fields' levels have none.
const CHOICES: u32 = 16;

/// The tries of a row of the other rows, or a triple's, from levels of its identity's hash.
const TRIES: u32 = 400;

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
    /// Whether a store-exclusive's monitor is set.
    Monitor,
    /// CONTROL.nPRIV.
    Unprivileged,
}

/// What a value level means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meaning {
    /// This value.
    Edge(u32),
    /// An irregular value, numbered from the last level, so that an edge more leaves the others' names.
    Irregular(usize),
}

/// A row: its name in the file, a level of each column, where it stands, and its case's own parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    /// The name: the design row's number, a replacement's, a triple's, or another row's.
    pub(crate) name: String,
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

/// A case of a row with the words of memory a load reads, if they are an edge.
#[derive(Debug)]
pub(crate) struct Prepared {
    /// The case.
    pub(crate) case: Case,
    /// The value of every word of the windows, else random words.
    pub(crate) fill: Option<u32>,
    /// The seed of the case's other random parts: the windows, PRIMASK, and FAULTMASK.
    pub(crate) seed: u64,
}

/// How a column's level shows in a standing word, for what can be shown: a field's level, whether the memory is held,
/// or which of a value's edges its register keeps, held at all; a write of SP keeps only the multiples of 4, and the
/// rule's fix of the registers (MSR's) those it doesn't change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Shown {
    /// A field at this level.
    Level(usize),
    /// The memory.
    Any,
    /// A value whose edges kept are these, one bit an edge, and whose irregular levels are.
    Kept(usize),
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
    /// The [`Shown`] of the columns some standing word has.
    reach: Reach,
    /// The hash of the instruction and the encoding, which seeds the enumeration.
    key_hash: u64,
    /// The width, the fixed bits, and their values of the rule's pattern.
    fixed: (u8, u32, u32),
}

impl<'r> Plan<'r> {
    /// The plan of `rule`, the encoding `encoding` of `class`.
    pub(crate) fn new(class: Class, encoding: usize, rule: &'r Rule) -> Self {
        let mut plan = Self::columns(class, encoding, rule);
        plan.standing = plan.enumerate();
        plan.reach = plan.reach();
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
            key_hash: hash(&key(rule)),
            fixed: fixed(rule.pattern),
        }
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
        let base = design(&self.counts);
        let mut shown: BTreeSet<Pair> = BTreeSet::new();
        let mut rows = Vec::new();
        for (i, levels) in base.iter().enumerate() {
            let row = outside(format!("{i:03x}"), levels.clone());
            if let Some(pairs) = self.shows(&row) {
                shown.extend(pairs);
                rows.push(row);
            }
        }
        let mut design = Design {
            rows,
            left: Vec::new(),
        };
        for (i, levels) in base.iter().enumerate() {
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
        let Some(row) = self.replace(levels, pair) else {
            design.left.push((pair, self.why(pair)));
            shown.insert(pair);
            return;
        };
        shown.extend(self.shows(&row).unwrap_or_default());
        design.rows.push(Row {
            name: format!("{i:03x}+{}", self.pair_name(pair)),
            ..row
        });
    }

    /// The replacement `n` of the rows of `pair`, whose cases gave no vector: other levels of its name's hash that show
    /// the pair, named `again<n>+` and the pair.
    pub(crate) fn again(&self, pair: Pair, n: usize) -> Option<Row> {
        let name = format!("again{n}+{}", self.pair_name(pair));
        let mut rng = Rng::new(hash(&format!("{} {name}", self.key())));
        let (first, at_first, second, at_second) = pair;
        (0..TRIES).find_map(|_| {
            let mut levels: Vec<usize> = self
                .counts
                .iter()
                .map(|&levels| rng.below(count(levels)) as usize)
                .collect();
            (levels[first], levels[second]) = (at_first, at_second);
            let row = outside(name.clone(), levels);
            self.shows(&row)?.contains(&pair).then_some(row)
        })
    }

    /// The pairs `row` shows, `None` if it doesn't stand.
    pub(crate) fn shows(&self, row: &Row) -> Option<Vec<Pair>> {
        let insn = self.word(row)?;
        let held = self.held(&row.levels, insn);
        let pairs = row_pairs(&row.levels);
        let both = |&&(a, _, b, _): &&Pair| held[a] && held[b];
        Some(pairs.iter().filter(both).copied().collect())
    }

    /// The word of `row`, if it stands at its place.
    pub(crate) fn word(&self, row: &Row) -> Option<Insn> {
        let insn = self.standing.get(&self.field_levels(&row.levels))?;
        let f = self.rule.fields_of(insn.word());
        allowed(self.rule, f, row.position).then_some(insn)
    }

    /// Whether some row can show `pair`. The columns every word shows come last, so where the first column of a pair
    /// is one, the second is one too.
    pub(crate) fn can_show(&self, (a, x, b, y): Pair) -> bool {
        let (sa, sb) = (self.shown(a, x), self.shown(b, y));
        if a == b || sb.is_empty() {
            return self.can_hold(a, &sa);
        }
        sa.iter()
            .any(|&s| sb.iter().any(|&t| self.reach.pair(a, s, b, t)))
    }

    /// Whether a standing word shows the column `c` as one of `shown`; any word, where it is empty.
    fn can_hold(&self, c: usize, shown: &[Shown]) -> bool {
        if shown.is_empty() {
            return !self.standing.is_empty();
        }
        shown.iter().any(|&s| self.reach.single(c, s))
    }

    /// Why no row shows `pair`: no word stands with its fields' levels, or no register holds its value.
    fn why(&self, (a, x, b, y): Pair) -> &'static str {
        let field = |c: usize, l: usize| match self.columns[c] {
            Column::Field(_) => self.reach.single(c, Shown::Level(l)),
            _ => !self.standing.is_empty(),
        };
        if field(a, x) && field(b, y) {
            "no register holds the value"
        } else {
            "no word the rules let stand"
        }
    }

    /// The [`Shown`] that can show the level `l` of the column `c`; none for a column that every standing word
    /// shows.
    fn shown(&self, c: usize, l: usize) -> Vec<Shown> {
        match self.columns[c] {
            Column::Field(_) => vec![Shown::Level(l)],
            // A word that keeps the edge, or any word for an irregular level.
            Column::Value(_) => (0..KEPT)
                .filter(|&kept| l >= EDGES.len() || kept >> l & 1 == 1)
                .map(Shown::Kept)
                .collect(),
            Column::Memory => vec![Shown::Any],
            _ => Vec::new(),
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

    /// A row like `levels` that shows `pair`: one other column changed, else the first standing word with the pair.
    fn replace(&self, levels: &[usize], pair: Pair) -> Option<Row> {
        if !self.can_show(pair) {
            return None;
        }
        let (first, at_first, second, at_second) = pair;
        let mut base = levels.to_vec();
        (base[first], base[second]) = (at_first, at_second);
        let key = format!("{} {}", self.key(), self.pair_name(pair));
        let free = (0..levels.len()).filter(|&column| column != first && column != second);
        let one = free.flat_map(|column| {
            let n = self.counts[column];
            let start = Rng::new(hash(&format!("{key}/{column}"))).below(count(n)) as usize;
            let base = &base;
            (0..n).map(move |step| {
                let mut other = base.clone();
                other[column] = (start + step) % n;
                other
            })
        });
        let shows = |other: &Vec<usize>| {
            let row = outside(String::new(), other.clone());
            self.shows(&row).is_some_and(|shown| shown.contains(&pair))
        };
        // Where some row can show the pair, a standing word does: the reach is that of the standing words.
        let kept = [first, second];
        std::iter::once(base.clone())
            .chain(one)
            .find(|other| shows(other))
            .or_else(|| self.standing_with(&base, &kept, shows))
            .map(|found| outside(String::new(), found))
    }

    /// The first of `levels` with the field columns of a standing word that keeps the levels of the columns `kept`, in
    /// the standing words' order, that `shows` takes.
    fn standing_with(
        &self,
        levels: &[usize],
        kept: &[usize],
        shows: impl Fn(&Vec<usize>) -> bool,
    ) -> Option<Vec<usize>> {
        let fields: Vec<usize> = (0..self.columns.len())
            .filter(|&c| matches!(self.columns[c], Column::Field(_)))
            .collect();
        self.standing.find_map(|tuple, _| {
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
        let mut out = Vec::new();
        self.hold(levels, self.rule.fields_of(insn.word()), &mut out);
        out
    }

    /// [`Plan::held`] of the word of `f`, in `out`, whose buffer a caller of many words keeps.
    fn hold(&self, levels: &[usize], f: Fields, out: &mut Vec<bool>) {
        let roles = self.role_registers(f);
        out.clear();
        let columns = self.columns.iter().zip(levels).enumerate();
        out.extend(columns.map(|(c, (column, &l))| match *column {
            Column::Value(letter) => {
                let r = f.get(letter);
                let taken =
                    |earlier: &Column| matches!(*earlier, Column::Value(e) if f.get(e) == r);
                let kept = match meaning(letter, l) {
                    Meaning::Edge(v) => self.keeps(f, self.value_register(f, letter), v),
                    Meaning::Irregular(_) => true,
                };
                r != 13
                    && r != 15
                    && kept
                    && !roles.contains(&Some(r))
                    && !self.columns[..c].iter().any(taken)
            }
            Column::Memory => !(self.rule.writes_pc)(f),
            _ => true,
        }));
    }

    /// The register of the field `c` in the word of `f`, and whether a write of it to SP keeps only a multiple of 4.
    fn value_register(&self, f: Fields, c: char) -> (usize, bool) {
        (f.get(c) as usize, self.masked(f) == Some(c))
    }

    /// Whether the register `r` in the word of `f` keeps the value `v`: a write of SP (`masked`) keeps only a multiple of
    /// 4, and the rule's fix of the registers (MSR's of the bits the oracles keep and this ISA hasn't) only what it
    /// doesn't change.
    fn keeps(&self, f: Fields, (r, masked): (usize, bool), v: u32) -> bool {
        let mut regs = [0; 16];
        regs[r] = v;
        (self.rule.roles.fix)(f, &mut regs);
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
            Column::Value(letter) => value_name(&letter.to_string(), letter, l),
            Column::Memory => value_name("mem", 'm', l),
            Column::Carry => format!("C{l}"),
            Column::Flags => format!("F{l:x}"),
            Column::Monitor => format!("X{l}"),
            Column::Unprivileged => format!("P{l}"),
        }
    }

    /// The names of the levels of `pair`.
    pub(crate) fn pair_name(&self, (a, x, b, y): Pair) -> String {
        format!("{},{}", self.level_name(a, x), self.level_name(b, y))
    }

    /// The instruction and the encoding.
    fn key(&self) -> String {
        key(self.rule)
    }

    /// The identity of `row`: the instruction, the encoding, the row's name, and every level by its meaning.
    fn identity(&self, row: &Row) -> String {
        let levels: Vec<String> = (0..row.levels.len())
            .map(|c| self.level_name(c, row.levels[c]))
            .collect();
        format!("{} {} {}", self.key(), row.name, levels.join(" "))
    }

    /// Every fields' levels with a word that stands outside an IT block: the first of [`CHOICES`] choices of its
    /// irregular parts (one where it has none) whose word the tables find for this encoding, the rules let stand, and
    /// classifies back.
    fn enumerate(&self) -> Standing {
        let slots = self.slots();
        let counts: Vec<usize> = (0..self.columns.len())
            .filter(|&c| matches!(self.columns[c], Column::Field(_)))
            .map(|c| self.counts[c])
            .collect();
        let mut out = Standing::new(counts.clone());
        let mut levels = vec![0; counts.len()];
        let counted: Vec<&Slot> = slots.iter().filter(|s| s.counted).collect();
        loop {
            let any = counted
                .iter()
                .zip(&levels)
                .any(|(s, &l)| irregular(s.kind, l));
            let choices = if any { CHOICES } else { 1 };
            let choice = |k| self.choice(&slots, &levels, self.seed(&levels, k));
            if let Some(insn) = (0..choices).find_map(choice) {
                out.set(&levels, insn);
            }
            if !next(&mut levels, &counts) {
                return out;
            }
        }
    }

    /// The seed of the irregular parts of the fields' levels `levels`, choice `k`: the levels mixed into the hash of
    /// the instruction and the encoding as FNV-1a mixes a byte, the choice above.
    fn seed(&self, levels: &[usize], k: u32) -> u64 {
        let seed = levels.iter().fold(self.key_hash, |h, &l| {
            (h ^ l as u64).wrapping_mul(0x0100_0000_01B3)
        });
        seed ^ u64::from(k) << 40
    }

    /// Its fields as the enumeration builds their words.
    fn slots(&self) -> Vec<Slot> {
        self.fields
            .iter()
            .map(|&(c, kind, bits)| Slot {
                kind,
                bits,
                counted: field_count(self.rule, c, kind, bits.len()) > 1,
                copy: c == 'k' && self.rule.pattern.contains('m'),
                rm: c == 'm',
                amount: match kind {
                    Kind::Shift(a) => self.fields.iter().find(|f| f.0 == a).map(|f| f.2),
                    _ => None,
                },
            })
            .collect()
    }

    /// The word of the fields' levels `levels` with the irregular parts the hash `seed` gives, if it stands.
    fn choice(&self, slots: &[Slot], levels: &[usize], seed: u64) -> Option<Insn> {
        let (width, _, fixed_bits) = self.fixed;
        let (mut word, mut m, mut shift) = (fixed_bits, 0, 0);
        let mut column = levels.iter();
        for (i, slot) in (0u64..).zip(slots) {
            // `levels` has a level for each counted slot.
            let level = if slot.counted {
                column.next().copied().unwrap_or(0)
            } else {
                0
            };
            let (v, amount) = if slot.copy {
                (m, 0)
            } else {
                slot.value(&mut Rng::new(seed ^ i << 32), level)
            };
            shift |= amount;
            m = if slot.rm { v } else { m };
            word |= slot.bits.deposit(v);
        }
        let insn = Insn::from_word(word | shift, width == 32);
        let this =
            found(insn).map(|(i, e)| (Class::Described(i), e)) == Some((self.class, self.encoding));
        let f = self.rule.fields_of(insn.word());
        let back = || {
            let classes = slots.iter().zip(classify_fields(&self.fields, f));
            let counted = classes.filter(|(s, _)| s.counted).map(|(_, l)| l);
            counted.eq(levels.iter().map(|&l| Some(l)))
        };
        (this && allowed(self.rule, f, Position::Outside) && back()).then_some(insn)
    }

    /// What the standing words can show: each column's [`Shown`], alone and with each other column's; the columns every
    /// word shows aren't in it.
    fn reach(&self) -> Reach {
        let sizes = self
            .columns
            .iter()
            .zip(&self.counts)
            .map(|(column, &n)| match column {
                Column::Field(_) => n,
                Column::Value(_) => KEPT,
                Column::Memory => 1,
                _ => 0,
            })
            .collect();
        let mut reach = Reach::new(sizes);
        let fields: Vec<usize> = (0..self.columns.len())
            .filter(|&c| matches!(self.columns[c], Column::Field(_)))
            .collect();
        let mut levels = vec![0; self.columns.len()];
        let (mut held, mut shown) = (Vec::new(), Vec::new());
        self.standing.for_each(|t, insn| {
            for (&c, &l) in fields.iter().zip(t) {
                levels[c] = l;
            }
            shown.clear();
            let f = self.rule.fields_of(insn.word());
            self.hold(&levels, f, &mut held);
            self.shown_by(&levels, f, &held, &mut shown);
            reach.add(&shown);
        });
        reach
    }

    /// Adds to `out` the [`Shown`] of each column the word of `f` of the field levels in `levels` shows; a value
    /// column's level is 0 there, the edge 0, which a write of SP keeps, so `held` says whether the register holds any
    /// value.
    fn shown_by(&self, levels: &[usize], f: Fields, held: &[bool], out: &mut Vec<(usize, Shown)>) {
        for (c, column) in self.columns.iter().enumerate() {
            match *column {
                Column::Field(_) => out.push((c, Shown::Level(levels[c]))),
                Column::Value(letter) if held[c] => {
                    let register = self.value_register(f, letter);
                    let keeps = |&l: &usize| matches!(meaning(letter, l), Meaning::Edge(v) if self.keeps(f, register, v));
                    let kept = (0..EDGES.len())
                        .filter(keeps)
                        .fold(0, |kept, l| kept | 1 << l);
                    out.push((c, Shown::Kept(kept)));
                }
                Column::Memory if held[c] => out.push((c, Shown::Any)),
                _ => {}
            }
        }
    }
}

/// A field as the enumeration builds its words.
#[derive(Clone, Copy, Debug)]
struct Slot {
    kind: Kind,
    bits: Bits,
    /// Whether it is a column: a field of more than one level.
    counted: bool,
    /// A copy of Rm (CLZ's `kkkk`): Rm's value.
    copy: bool,
    /// Rm itself.
    rm: bool,
    /// A shift's amount field.
    amount: Option<Bits>,
}

impl Slot {
    /// Its value at `level` with the irregular parts of `rng`, and a shift's amount in its field's bits (else 0).
    fn value(&self, rng: &mut Rng, level: usize) -> (u32, u32) {
        let (v, amount) = value(rng, self.kind, self.bits.len(), level);
        let shift = self
            .amount
            .zip(amount)
            .map_or(0, |(bits, a)| bits.deposit(a));
        (if self.kind == Kind::Amount { 0 } else { v }, shift)
    }
}

/// The columns of `rule` with the fields `fields`, and their levels; a column of one level is none.
fn columns(rule: &Rule, fields: &[Field]) -> (Vec<Column>, Vec<usize>) {
    let mut out: Vec<(Column, usize)> = fields
        .iter()
        .map(|&(c, kind, bits)| (Column::Field(c), field_count(rule, c, kind, bits.len())))
        .collect();
    out.extend(
        rule.operands()
            .into_iter()
            .map(|c| (Column::Value(c), VALUES)),
    );
    if rule.instruction.starts_with("LD") {
        out.push((Column::Memory, VALUES));
    }
    if fields.iter().any(|f| f.1 == Kind::Cond) {
        out.push((Column::Flags, 16));
    } else {
        out.push((Column::Carry, 2));
    }
    if matches!(rule.roles.monitor, Monitor::Store { .. }) {
        out.push((Column::Monitor, 2));
    }
    if matches!(rule.instruction, "CPS" | "MRS" | "MSR (register)") {
        out.push((Column::Unprivileged, 2));
    }
    out.retain(|&(_, n)| n > 1);
    out.into_iter().unzip()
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

/// The instruction and the encoding of `rule`.
fn key(rule: &Rule) -> String {
    format!("{} {}", rule.instruction, rule.encoding)
}

/// A row outside an IT block of `levels`, named `name`.
const fn outside(name: String, levels: Vec<usize>) -> Row {
    Row {
        name,
        levels,
        position: Position::Outside,
        executes: true,
        offset: 0,
        xpsr: None,
    }
}

/// What the level `level` of the value of the register `letter` means.
fn meaning(letter: char, level: usize) -> Meaning {
    let edges = if letter == 's' { AMOUNTS } else { EDGES };
    edges
        .get(level)
        .map_or(Meaning::Irregular(VALUES - level), |&v| Meaning::Edge(v))
}

/// The name of the level `level` of a value column of the register `letter`, `name` in it: an edge's value, or an
/// irregular level's number from the last.
fn value_name(name: &str, letter: char, level: usize) -> String {
    match meaning(letter, level) {
        Meaning::Edge(v) => format!("{name}:{v:x}"),
        Meaning::Irregular(k) => format!("{name}:~{k}"),
    }
}

/// The pairs of a row of `levels`: of every two columns, or each level of the one column there is.
fn row_pairs(levels: &[usize]) -> Vec<Pair> {
    match levels {
        [l] => vec![(0, *l, 0, *l)],
        _ => pairs_of(levels).collect(),
    }
}

/// `n` as the bound of [`Rng::below`].
fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A value of `kind`'s class `class` for a field of `width` bits; with a shift, its amount too.
pub(crate) fn value(rng: &mut Rng, kind: Kind, width: usize, class: usize) -> (u32, Option<u32>) {
    let ones = (1u32 << width) - 1;
    let level = u32::try_from(class).unwrap_or(0);
    let v = match kind {
        Kind::Reg | Kind::Cond => level,
        Kind::Amount => 0,
        Kind::Shift(_) => {
            let any = 1 + rng.below(30);
            let amount = rng.pick(&[1, 31, any]);
            return (
                level / 2,
                Some(if class.is_multiple_of(2) { 0 } else { amount }),
            );
        }
        Kind::ModImm => {
            let any = 1 + rng.below(254);
            let byte = rng.pick(&[1, 0x80, 0xFF, any]);
            match class {
                0..=3 => level << 8 | byte,
                _ => (8 + rng.below(24)) << 7 | rng.below(128),
            }
        }
        Kind::Imm => match class {
            0 => 0,
            1 => ones,
            _ => 1 + rng.below(ones - 1),
        },
        Kind::List => match class {
            0 => 1 << rng.below(u32::try_from(width).unwrap_or(1)),
            1 => ones,
            _ => rng.below(ones + 1),
        },
        Kind::Values(values) => values[class],
        Kind::Mask => {
            let mark = 1 << (3 - level);
            rng.below(16) & !(2 * mark - 1) | mark
        }
    };
    (v, None)
}

/// Whether [`value`] draws a part of the class `class` of `kind`: another immediate (a bit has none), a list's one
/// register or other set, a shift's amount, a modified immediate's byte or rotation, an IT mask's other bits.
const fn irregular(kind: Kind, class: usize) -> bool {
    match kind {
        Kind::Imm => class == 2,
        Kind::List => class != 1,
        Kind::Shift(_) => class % 2 == 1,
        Kind::ModImm | Kind::Mask => true,
        Kind::Reg | Kind::Cond | Kind::Amount | Kind::Values(_) => false,
    }
}

/// Whether an access of `rule` faults where its address isn't aligned: a ruling says so, or a monitor's access.
fn must_align(rule: &Rule) -> bool {
    rule.rules(&Exception::Unaligned) || rule.roles.monitor != Monitor::Open
}

#[cfg(test)]
mod tests;
