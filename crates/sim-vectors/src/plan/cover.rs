//! The design's rows, chosen from the combinations: the large columns (the most levels, 8 or more, held by at least two)
//! take their levels from the orthogonal array, each array row the combination that holds them and shows the most missing
//! pairs, then the other columns greedily; an array row no combination holds is dropped; then a seeded row for each pair
//! still missing. Every combination where the columns have at most [`EVERY`] together, and at least [`PRESERVED`] rows.
//! A group's register and a number field's value vary over the rows: the k-th row of a field's class takes its k-th
//! value, where the word stands, else the combination's; a number field of more numbers than rows has a row each; a
//! register number no row has goes to a row whose number another row has too.

use super::choose::Group;
use super::tree::{Combo, bits};
use super::typed::Fields;
use super::{EVERY, PRESERVED, Plan, Row, next};
use crate::design::design;
use crate::items::Pair;
use std::collections::{BTreeMap, BTreeSet};

/// A row being chosen: a level of each column, the levels each shows (a bit each: a field's classes, another column's
/// level where the word holds it), the word, and the column whose level takes the instruction's effect away.
#[derive(Clone, Debug)]
struct TreeRow {
    /// A level of each column: a field's first class.
    levels: Vec<usize>,
    /// The levels each column shows, a bit each.
    sets: Vec<u32>,
    /// The word.
    word: u32,
    /// The levels each masked column holds, a bit each.
    held: Vec<u32>,
    effect: Option<usize>,
    /// The classes of each field, a bit each.
    classes: Vec<u32>,
    /// Whether its registers are its own: the next of each group's in its fields.
    own: bool,
    /// The rotation of each field's group that gave its registers.
    rotations: Vec<usize>,
}

/// The rows of a plan, and the pairs still missing.
#[derive(Debug)]
pub(super) struct Cover<'t> {
    plan: &'t Plan,
    missing: Vec<bool>,
    rows: Vec<TreeRow>,
    /// The combinations of each field column's level.
    by_level: Vec<Vec<Vec<usize>>>,
    /// The missing pairs of two field columns each combination shows.
    scores: Vec<usize>,
    /// The combinations that show each pair of two field columns, by its index.
    holders: Vec<Vec<usize>>,
    /// Per field column, the most of its levels a combination has.
    widest: Vec<usize>,
    /// The levels of each column of each combination (a bit each), the combinations one after another: what the pick
    /// checks the pins against.
    sets: Vec<u32>,
    /// Each combination's levels of the field columns, as indexes into the field columns' levels one after another: what
    /// the pick sums the pins' missing pairs over.
    levels: Vec<Vec<usize>>,
    /// Per field and first class, the rows of their own registers so far: the next register of a group's.
    uses: Vec<Vec<usize>>,
    /// The pairs of register numbers of two register fields the rows have, each with its fields.
    met: BTreeSet<(usize, usize, (u32, u32))>,
}

impl<'t> Cover<'t> {
    /// The rows of `plan`, numbered in order (`000`, `001`, ...).
    pub(super) fn rows(plan: &'t Plan) -> Vec<Row> {
        let mut cover = Self::new(plan);
        let product: usize = plan.counts.iter().product();
        if (1..=EVERY).contains(&product) {
            cover.every();
        } else {
            cover.array();
        }
        cover.seeded();
        cover.preserved();
        if !cover.rows.is_empty() {
            cover.numbers();
        }
        cover.meet_more();
        cover.spread();
        let fields = plan.field_count();
        let rows = cover.rows.into_iter().enumerate();
        rows.map(|(i, r)| Row {
            name: format!("{i:03x}"),
            number: i,
            word: plan.insn(r.word),
            classes: r.held[..fields].to_vec(),
            levels: r.levels,
            position: crate::cases::Position::Outside,
            executes: true,
            offset: 0,
            xpsr: None,
        })
        .collect()
    }

    /// No row yet; every pair the combinations show missing.
    fn new(plan: &'t Plan) -> Self {
        let holding = |c: usize, l: usize| {
            let combos = plan.combos.iter().enumerate();
            combos
                .filter(|(_, x)| x.columns[c] >> l & 1 == 1)
                .map(|(i, _)| i)
                .collect()
        };
        let by_level = (0..plan.field_count())
            .map(|c| (0..plan.counts[c]).map(|l| holding(c, l)).collect())
            .collect();
        let mut holders = vec![Vec::new(); plan.reach.len()];
        for (k, combo) in plan.combos.iter().enumerate() {
            for &at in &combo.pairs {
                holders[at].push(k);
            }
        }
        Self {
            plan,
            missing: plan.reach.clone(),
            rows: Vec::new(),

            uses: plan
                .slots
                .iter()
                .map(|s| vec![0; s.classes.len()])
                .collect(),
            by_level,
            scores: plan.combos.iter().map(|c| c.pairs.len()).collect(),
            holders,
            widest: (0..plan.field_count())
                .map(|a| {
                    let widths = plan.combos.iter().map(|x| x.columns[a].count_ones());
                    widths.max().unwrap_or(0) as usize
                })
                .collect(),
            sets: flat_sets(plan),
            levels: flat_levels(plan),
            met: BTreeSet::new(),
        }
    }

    /// A row of every combination of levels a combination holds.
    fn every(&mut self) {
        let counts = self.plan.counts.clone();
        let mut levels = vec![0; counts.len()];
        loop {
            let pins: Vec<Option<usize>> = levels.iter().copied().map(Some).collect();
            let row = self.row(&pins);
            self.add(row);
            if !next(&mut levels, &counts) {
                return;
            }
        }
    }

    /// A row of each row of the orthogonal array of the large columns, where a combination holds it and it shows a missing
    /// pair.
    fn array(&mut self) {
        let large = self.large();
        if large.is_empty() {
            return;
        }
        let counts: Vec<usize> = large.iter().map(|&c| self.plan.counts[c]).collect();
        for levels in design(&counts) {
            let mut pins = vec![None; self.plan.counts.len()];
            for (&c, &l) in large.iter().zip(&levels) {
                pins[c] = Some(l);
            }
            let row = self.row(&pins);
            self.add(row.filter(|row| self.new_pairs(row) > 0));
        }
    }

    /// The large columns: those of the most levels, where at least two have them and they have 8 or more.
    fn large(&self) -> Vec<usize> {
        let counts = &self.plan.counts;
        let most = counts.iter().copied().max().unwrap_or(0);
        let large: Vec<usize> = (0..counts.len()).filter(|&c| counts[c] == most).collect();
        if most >= 8 && large.len() >= 2 {
            large
        } else {
            Vec::new()
        }
    }

    /// A seeded row for each pair still missing, in order; a pair whose row doesn't show it is taken.
    fn seeded(&mut self) {
        let counts = self.plan.counts.clone();
        let seeds: Vec<Pair> = self.plan.all_pairs().collect();
        for seed in seeds {
            let at = self.plan.index(seed);
            if !self.missing[at] {
                continue;
            }
            let (a, x, b, y) = seed;
            let mut pins = vec![None; counts.len()];
            (pins[a], pins[b]) = (Some(x), Some(y));
            // The seed is taken where its row shows it and where none does.
            let row = self
                .row(&pins)
                .filter(|row| Self::shows(row).any(|p| p == seed));
            self.add(row);
            self.take(at);
        }
    }

    /// At least [`PRESERVED`] rows: the first again, in order.
    fn preserved(&mut self) {
        let n = self.rows.len();
        if n == 0 {
            return;
        }
        for i in n..PRESERVED.max(n) {
            let row = self.rows[i % n].clone();
            self.rows.push(row);
        }
    }

    /// Adds `row`, if there is one, taking the pairs it shows from the missing ones.
    fn add(&mut self, row: Option<TreeRow>) {
        let Some(row) = row else {
            return;
        };
        let shown: Vec<Pair> = Self::shows(&row).collect();
        for pair in shown {
            self.take(self.plan.index(pair));
        }
        if row.own {
            for (k, &set) in row.classes.iter().enumerate() {
                self.uses[k][set.trailing_zeros() as usize] += 1;
            }
        }

        let registers = (0..self.plan.slots.len()).filter(|&k| self.plan.slots[k].register);
        let registers: Vec<usize> = registers.collect();
        for (i, &a) in registers.iter().enumerate() {
            for &b in &registers[i + 1..] {
                self.met.insert((a, b, self.pair_of((a, b), row.word)));
            }
        }
        self.rows.push(row);
    }

    /// The pairs `row` shows: of the levels two columns show, where the effect allows.
    fn shows(row: &TreeRow) -> impl Iterator<Item = Pair> + '_ {
        let shown = move |&(a, _, b, _): &Pair| row.effect.is_none_or(|e| e == a || e == b);
        super::pairs_of_sets(&row.sets).filter(shown)
    }

    /// The missing pairs `row` shows.
    fn new_pairs(&self, row: &TreeRow) -> usize {
        let shows = Self::shows(row);
        shows.filter(|p| self.missing[self.plan.index(*p)]).count()
    }

    /// The row of `pins` (a level of some columns), numbered next: of the combination that holds them and shows the most
    /// missing pairs, its registers the next of their groups' where they stand, the masked columns greedily.
    fn row(&mut self, pins: &[Option<usize>]) -> Option<TreeRow> {
        let number = self.rows.len();
        let combo = &self.plan.combos[self.pick(pins, number)?];
        let plan = self.plan;
        let rotations: Vec<usize> = (combo.levels.iter().enumerate())
            // The k-th use of a class, its k-th register; each eighth round, each field one further than the field before, so
            // that two fields' registers meet in every pair (as a Latin square's rows).
            .map(|(k, &set)| {
                let uses = self.uses[k][set.trailing_zeros() as usize];
                uses + uses / 8 * k
            })
            .collect();

        let own = plan.instantiate(&combo.levels, &rotations);
        let own = own.filter(|&w| plan.stands(w) && self.holds_pins(w, pins));
        let own = own.map(|w| self.meeting(w, &combo.levels, pins));
        let mine = own.is_some();
        let (word, rotations) = own.map_or_else(
            || (combo.word, vec![0; combo.levels.len()]),
            |w| (w, rotations),
        );
        let row = self.finish(&combo.columns, word, pins, number);
        Some(TreeRow {
            own: mine,
            rotations,
            classes: combo.levels.clone(),
            ..row
        })
    }

    /// Whether `word` holds the levels of the other columns `pins` names.
    fn holds_pins(&self, word: u32, pins: &[Option<usize>]) -> bool {
        let masks = self.plan.masks(self.plan.fields_of(word));
        let mut pinned = pins.iter().enumerate().skip(self.plan.field_count());
        pinned.all(|(c, pin)| pin.is_none_or(|l| masks[c] >> l & 1 == 1))
    }
    /// `word`, of the fields' classes `levels`, each register field in turn the register of its group that meets the most
    /// pairs of register numbers with the other fields no row has yet, where the word keeps its classes, stands, and holds
    /// `pins`.
    fn meeting(&self, mut word: u32, levels: &[u32], pins: &[Option<usize>]) -> u32 {
        let plan = self.plan;
        let registers: Vec<usize> = (0..plan.slots.len())
            .filter(|&k| plan.slots[k].register)
            .collect();
        for &k in &registers {
            let bits = plan.slots[k].bits;
            let new = |w: u32| {
                let others = registers.iter().filter(|&&j| j != k);
                let pairs = others.map(|&j| (k.min(j), k.max(j), w));
                pairs
                    .filter(|&(a, b, w)| !self.met.contains(&(a, b, self.pair_of((a, b), w))))
                    .count()
            };
            let group = Group::of(bits.extract(word));
            let mut candidates: Vec<(usize, u32)> = group
                .registers()
                .map(|v| word & !bits.deposit(u32::MAX) | bits.deposit(v))
                .map(|w| (new(w), w))
                .collect();
            candidates.sort_by_key(|&(n, _)| std::cmp::Reverse(n));
            let now = new(word);
            let better = candidates.into_iter().filter(|&(n, _)| n > now);
            let keeps = |&(_, w): &(usize, u32)| {
                plan.classify(w).as_deref() == Some(levels)
                    && plan.stands(w)
                    && self.holds_pins(w, pins)
            };
            word = better.into_iter().find(keeps).map_or(word, |(_, w)| w);
        }
        word
    }

    /// Meets the pairs of register numbers of two register fields without a row more, where the rows suffice: for each
    /// two fields and each two registers of their rows' groups that no row has together, a row of those groups whose two
    /// registers another row has too takes them, where its word keeps its classes, stands, and holds its levels.
    fn meet_more(&mut self) {
        let plan = self.plan;
        let registers: Vec<usize> = (0..plan.slots.len())
            .filter(|&k| plan.slots[k].register)
            .collect();
        let two = (0..registers.len()).flat_map(|i| (i + 1..registers.len()).map(move |j| (i, j)));
        let two: Vec<(usize, usize)> = two.map(|(i, j)| (registers[i], registers[j])).collect();
        for (a, b) in two {
            let mut counts = BTreeMap::new();
            for row in &self.rows {
                *counts
                    .entry(self.pair_of((a, b), row.word))
                    .or_insert(0usize) += 1;
            }
            for (x, y) in Self::wanted(&counts) {
                self.meet((a, b), (x, y), &mut counts);
            }
        }
    }

    /// The registers of the fields `a` and `b` in `word`.
    fn pair_of(&self, (a, b): (usize, usize), word: u32) -> (u32, u32) {
        let slots = &self.plan.slots;
        (slots[a].bits.extract(word), slots[b].bits.extract(word))
    }

    /// The pairs of registers of the groups of the pairs `counts` has that it hasn't: other registers of the same groups,
    /// different where the groups are.
    fn wanted(counts: &BTreeMap<(u32, u32), usize>) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        for &(x, y) in counts.keys() {
            let (gx, gy) = (Group::of(x), Group::of(y));
            let each = gx
                .registers()
                .flat_map(|x| gy.registers().map(move |y| (x, y)));
            let new = each.filter(|&(x, y)| x != y && !counts.contains_key(&(x, y)));
            out.extend(new.filter(|p| !out.contains(p)).collect::<Vec<_>>());
        }
        out
    }

    /// Gives the registers `(x, y)` to the fields `a` and `b` of the first row whose two registers another row has too and
    /// whose word with them keeps its classes, stands, and holds its levels.
    fn meet(
        &mut self,
        (a, b): (usize, usize),
        (x, y): (u32, u32),
        counts: &mut BTreeMap<(u32, u32), usize>,
    ) {
        let plan = self.plan;
        let (bits_a, bits_b) = (plan.slots[a].bits, plan.slots[b].bits);
        for r in 0..self.rows.len() {
            let row = &self.rows[r];
            let own = self.pair_of((a, b), row.word);
            let groups = |(p, q): (u32, u32)| (Group::of(p), Group::of(q));
            if groups(own) != groups((x, y)) || counts.get(&own).copied().unwrap_or(0) < 2 {
                continue;
            }
            let clear = !(bits_a.deposit(u32::MAX) | bits_b.deposit(u32::MAX));
            let word = row.word & clear | bits_a.deposit(x) | bits_b.deposit(y);
            if self.keeps_row(row, word) {
                *counts.entry(own).or_insert(1) -= 1;
                counts.insert((x, y), 1);
                self.rows[r].word = word;
                return;
            }
        }
    }

    /// A row per number of a number field whose numbers are more than the rows: the rows again, in order, each with the
    /// next number.
    fn numbers(&mut self) {
        let plan = self.plan;
        let numbers = (0..plan.slots.len()).filter(|&k| plan.slots[k].number);
        for k in numbers.collect::<Vec<_>>() {
            let (n, bits) = (self.rows.len(), plan.slots[k].bits);
            let row = &self.rows[0];
            let rotated = (0..1usize << bits.len()).filter_map(|i| {
                let mut rotations = row.rotations.clone();
                rotations[k] = i;
                plan.instantiate(&row.classes, &rotations)
            });
            let mut allowed: Vec<u32> = rotated.map(|w| bits.extract(w)).collect();
            allowed.sort_unstable();
            allowed.dedup();
            if allowed.len() > n {
                self.number_rows(k, n);
            }
        }
    }

    /// The rows again, in order from the first of `n`, each with the next number of the number field `k`, until a row
    /// would repeat a number or not stand.
    fn number_rows(&mut self, k: usize, n: usize) {
        let plan = self.plan;
        let bits = plan.slots[k].bits;
        let mut seen: Vec<u32> = self.rows.iter().map(|r| bits.extract(r.word)).collect();
        for i in n.. {
            let row = &self.rows[i % n];
            let mut rotations = row.rotations.clone();
            rotations[k] = i;
            let word = plan.instantiate(&row.classes, &rotations);
            let new = word.filter(|&w| !seen.contains(&bits.extract(w)));
            let Some(word) = new.filter(|&w| plan.stands(w) && self.holds_row(row, w)) else {
                break;
            };
            seen.push(bits.extract(word));
            let row = TreeRow {
                word,
                rotations,
                ..row.clone()
            };
            self.rows.push(row);
        }
    }

    /// Gives each register number a register field's rows lack a row of its group, without a row more: a row whose
    /// number another row has too takes it, where its word with it stands and holds the row's levels.
    fn spread(&mut self) {
        let plan = self.plan;
        let registers =
            (0..plan.slots.len()).filter(|&k| plan.slots[k].register || plan.slots[k].number);
        for k in registers.collect::<Vec<_>>() {
            let bits = plan.slots[k].bits;
            let mut counts = vec![0usize; 1 << bits.len()];
            for row in &self.rows {
                counts[bits.extract(row.word) as usize] += 1;
            }
            // A number no row has keeps none until it is given: the missing ones are known before.
            let missing: Vec<u32> = (0..1u32 << bits.len())
                .filter(|&v| counts[v as usize] == 0)
                .collect();
            for v in missing {
                self.give(k, v, &mut counts);
            }
        }
    }

    /// Gives the register `v` to the field `k` of a row whose number another row has too, if one can take it.
    fn give(&mut self, k: usize, v: u32, counts: &mut [usize]) {
        let plan = self.plan;
        let bits = plan.slots[k].bits;
        for r in 0..self.rows.len() {
            let row = &self.rows[r];
            let own = bits.extract(row.word);
            let word = row.word & !bits.deposit(u32::MAX) | bits.deposit(v);
            if counts[own as usize] >= 2 && self.keeps_row(row, word) {
                counts[own as usize] -= 1;
                counts[v as usize] += 1;
                self.rows[r].word = word;
                return;
            }
        }
    }

    /// Whether `word` keeps the classes of `row`, stands, and holds its levels.
    fn keeps_row(&self, row: &TreeRow, word: u32) -> bool {
        let plan = self.plan;
        let classes = plan.classify(word);
        classes.as_deref() == Some(&row.classes[..])
            && plan.stands(word)
            && self.holds_row(row, word)
    }

    /// Whether `word` holds the levels `row` shows of its masked columns.
    fn holds_row(&self, row: &TreeRow, word: u32) -> bool {
        let t = self.plan;
        let masks = t.masks(t.fields_of(word));
        (t.field_count()..masks.len()).all(|c| row.sets[c] & !masks[c] == 0)
    }

    /// The combination that holds `pins` and shows the most missing pairs with them, the first from `number` on; the first
    /// that shows every pair it can ends the search. A combination whose missing pairs plus the most the pins can add to
    /// them don't beat the best so far is passed over.
    fn pick(&self, pins: &[Option<usize>], number: usize) -> Option<usize> {
        let t = self.plan;
        let fields = t.field_count();
        let pinned: Vec<(usize, usize)> = (0..pins.len())
            .filter_map(|c| pins[c].map(|l| (c, l)))
            .collect();
        let table = self.table(&pinned);
        let tops: Vec<usize> = table
            .iter()
            .map(|levels| levels.iter().copied().max().unwrap_or(0))
            .collect();
        let most = fields * fields.saturating_sub(1) / 2 + tops.iter().sum::<usize>();
        // The most the pins add to a combination's missing pairs: one whose own can't beat the best so far with it is
        // passed over before its levels are checked and summed.
        let bound: usize = tops.iter().zip(&self.widest).map(|(t, w)| t * w).sum();
        let shortest = pinned
            .iter()
            .filter(|(c, _)| *c < fields)
            .map(|&(c, l)| &self.by_level[c][l])
            .min_by_key(|list| list.len());
        let n = shortest.map_or(t.combos.len(), Vec::len);
        // The field columns' levels one after another, as `levels` indexes them.
        let table = table.concat();
        let columns = t.counts.len();
        let mut best: Option<(usize, usize)> = None;
        for i in 0..n {
            let k = shortest.map_or((number + i) % n, |list| list[(number + i) % n]);
            if best.is_some_and(|(s, _)| self.scores[k] + bound <= s) {
                continue;
            }
            let sets = &self.sets[k * columns..(k + 1) * columns];
            if !pinned.iter().all(|&(c, l)| sets[c] >> l & 1 == 1) {
                continue;
            }
            let with: usize = self.levels[k].iter().map(|&x| table[x]).sum();
            let score = self.scores[k] + with;
            if best.is_some_and(|(s, _)| score <= s) {
                continue;
            }
            best = Some((score, k));
            if score >= most {
                break;
            }
        }
        best.map(|(_, k)| k)
    }

    /// Per field column and level, the missing pairs it shows with the masked columns of `pinned`.
    fn table(&self, pinned: &[(usize, usize)]) -> Vec<Vec<usize>> {
        let t = self.plan;
        let fields = t.field_count();
        let masked: Vec<(usize, usize)> = pinned
            .iter()
            .copied()
            .filter(|(c, _)| *c >= fields)
            .collect();
        let count = |a: usize, x: usize| {
            let missing = masked
                .iter()
                .filter(|&&(c, l)| self.missing[t.index((a, x, c, l))]);
            missing.count()
        };
        (0..fields)
            .map(|a| (0..t.counts[a]).map(|x| count(a, x)).collect())
            .collect()
    }

    /// Takes the pair of index `at` from the missing ones, and from the scores of the combinations that hold it.
    fn take(&mut self, at: usize) {
        if std::mem::replace(&mut self.missing[at], false) {
            for &k in &self.holders[at] {
                self.scores[k] -= 1;
            }
        }
    }

    /// The row of the field columns' levels `sets` (a bit each) and `word`, `pins` held, the other masked columns
    /// greedily.
    fn finish(&self, sets: &[u32], word: u32, pins: &[Option<usize>], number: usize) -> TreeRow {
        let t = self.plan;
        let fields = t.field_count();
        let f = t.fields_of(word);
        let masks = t.masks(f);
        let mut row = TreeRow {
            levels: sets.iter().map(|s| s.trailing_zeros() as usize).collect(),
            sets: sets.to_vec(),
            word,
            held: sets.to_vec(),
            effect: None,
            classes: Vec::new(),
            own: false,
            rotations: Vec::new(),
        };
        row.held.extend(&masks[fields..]);
        row.levels.resize(t.counts.len(), 0);
        row.sets.resize(t.counts.len(), 0);
        let mut plan_levels = t.keeping(f);
        // The word holds the pins ([`Cover::holds_pins`]).
        for (c, pin) in pins.iter().enumerate().skip(fields) {
            if let Some(l) = *pin {
                (row.levels[c], row.sets[c]) = (l, 1 << l);
                plan_levels[c] = l;
            }
        }
        row.effect = self.effect(&plan_levels, f);
        for c in fields..t.counts.len() {
            if row.sets[c] != 0 || row.held[c] == 0 {
                continue;
            }
            let l = self.choose(&mut row, (c, pins), &mut plan_levels, (f, number));
            (row.levels[c], row.sets[c]) = (l, 1 << l);
            plan_levels[c] = l;
            row.effect = self.effect(&plan_levels, f);
        }
        row
    }

    /// The level of the masked column `c` of `row`: of those it holds, one that leaves the pairs of `pins` their effect,
    /// then of the most missing pairs the row then shows, ties by the row's `number`.
    fn choose(
        &self,
        row: &mut TreeRow,
        (c, pins): (usize, &[Option<usize>]),
        plan_levels: &mut [usize],
        (f, number): (Fields, usize),
    ) -> usize {
        let t = self.plan;
        let effects = t.effects(c);
        let n = t.counts[c];
        let mut best = (false, 0, 0, 0);
        let hidden = |e: usize| {
            (0..pins.len())
                .filter(|&j| j != e && pins[j].is_some())
                .count()
        };
        for l in bits(row.held[c]) {
            row.sets[c] = 1 << l;
            let (keeps, gain) = if effects {
                plan_levels[c] = l;
                let effect = self.effect(plan_levels, f);
                let keeps = effect.is_none_or(|e| hidden(e) < 2);
                let saved = std::mem::replace(&mut row.effect, effect);
                let gain = self.new_pairs(row);
                row.effect = saved;
                (keeps, gain)
            } else {
                (true, self.gain(row, c))
            };
            let rank = (keeps, gain, n - (l + n - number % n) % n, l);
            if (rank.0, rank.1, rank.2) > (best.0, best.1, best.2) {
                best = rank;
            }
        }
        row.sets[c] = 0;
        best.3
    }

    /// The missing pairs of the column `c`'s level in `row` with the levels the other columns show so far.
    fn gain(&self, row: &TreeRow, c: usize) -> usize {
        let shown = |j: usize| j != c && row.effect.is_none_or(|e| e == j || e == c);
        let l = row.sets[c].trailing_zeros() as usize;
        let pair = |j: usize, x: usize| if j < c { (j, x, c, l) } else { (c, l, j, x) };
        let others = (0..row.sets.len()).filter(|&j| shown(j));
        let pairs = others.flat_map(|j| bits(row.sets[j]).map(move |x| pair(j, x)));
        pairs.filter(|p| self.missing[self.plan.index(*p)]).count()
    }

    /// The column whose level of `levels` takes the word of `f`'s effect away.
    fn effect(&self, levels: &[usize], f: Fields) -> Option<usize> {
        self.plan.without_effect(levels, f)
    }
}

/// The levels of each column of each combination of `plan` (a bit each), the combinations one after another.
fn flat_sets(plan: &Plan) -> Vec<u32> {
    let (fields, columns) = (plan.field_count(), plan.counts.len());
    let each = plan.combos.iter();
    each.flat_map(|x| (0..columns).map(move |c| x.set(c, fields)))
        .collect()
}

/// Each combination's levels of the field columns of `plan`, as indexes into the field columns' levels one after
/// another: the levels of a column start after those of the columns before it, the field columns being the first.
fn flat_levels(plan: &Plan) -> Vec<Vec<usize>> {
    let counts = &plan.counts[..plan.field_count()];
    let starts: Vec<usize> = counts
        .iter()
        .scan(0, |at, &n| Some(std::mem::replace(at, *at + n)))
        .collect();
    let levels = |x: &Combo| {
        let each = x.columns.iter().zip(&starts);
        each.flat_map(|(&set, &start)| bits(set).map(move |l| start + l))
            .collect()
    };
    plan.combos.iter().map(levels).collect()
}

#[cfg(test)]
mod tests;
