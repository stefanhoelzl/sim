//! The combinations of an encoding's chosen classes: one pass over each field's choices ([`Plan::choices`]), given the
//! exact values of the fields before it, builds every combination whose word the tables find for the encoding and that
//! stands (the plan's standing, [`crate::cases::stands_by`]). A value of several classes has each. A field's
//! levels are the classes its combinations have; the pairs the combinations show are those a row can show, which a plan
//! of UNPREDICTABLE words, having no design, doesn't keep.

use super::choose::{Choice, Chooser, Class, Probe, choosers};
use super::typed::{Bits, Field, Fields};
use super::values::PCS;
use super::{Column, Monitor, NAMED, Pairs, Plan, Row, STACKS, each_pair_of, holds, names};
use crate::cases::Position;
use crate::format::Insn;
use crate::items::Pair;

/// A field of the pass: an amount is its shift's.
#[derive(Clone, Debug)]
pub(super) struct Slot {
    /// Its name.
    pub(super) name: &'static str,
    pub(super) bits: Bits,
    /// The bits of a shift's amount.
    pub(super) amount: Bits,
    /// Whether it names a register.
    pub(super) register: bool,
    /// Whether it names an FP register.
    pub(super) fp: bool,
    /// Whether it is a number of its own kind, whose value rotates over the rows.
    pub(super) number: bool,
    /// Its chooser.
    pub(super) chooser: Chooser,
    /// The classes its choices named, in the order the pass met them.
    pub(super) classes: Vec<Class>,
}

/// The word being built and each field's classes so far.
#[derive(Clone, Debug, Default)]
struct State {
    word: u32,
    levels: Vec<u32>,
}

#[cfg(test)]
impl<'l> Memo<'l> {
    /// The word after the field `k` of the classes `set` at `rotation`, after `word`, of the key `(k, word, set,
    /// rotation)`, set once.
    fn field(&mut self, plan: &Plan, key: (usize, u32, u32, usize)) -> Option<u32> {
        let (k, word, set, rotation) = key;
        let choices = &mut self.choices;
        let number = (
            (k as u64) << 32 | rotation as u64,
            u64::from(set) << 32 | u64::from(word),
        );
        *self
            .fields
            .entry(number)
            .or_insert_with(|| plan.field_word(word, (k, set), rotation, choices))
    }

    /// The number of the later fields' classes `later`, in the order they are met.
    fn later(&mut self, later: &'l [u32]) -> usize {
        let next = self.laters.len();
        *self.laters.entry(later).or_insert(next)
    }

    /// The word after the fields of `levels` past `k`, after `word`, set once per word and later classes, which
    /// [`Memo::later`] numbered `later`.
    fn rest(
        &mut self,
        plan: &Plan,
        levels: &[u32],
        (k, word): (usize, u32),
        later: usize,
    ) -> Option<u32> {
        let choices = &mut self.choices;
        let number = ((k as u64) << 32 | later as u64, u64::from(word));
        *self
            .rests
            .entry(number)
            .or_insert_with(|| plan.rest(&mut State::at(word), levels, k + 1, choices))
    }
}

#[cfg(test)]
impl State {
    /// The state of the word `word`: no field's classes kept, which setting a field doesn't read.
    fn at(word: u32) -> Self {
        Self {
            word,
            levels: Vec::new(),
        }
    }
}

/// What [`Plan::allowed_words`] keeps across the combinations, in maps of the plan's hash ([`super::memo`]), each key
/// two numbers: the word after a rotated field, by the field and its rotation, and its classes and the word before it;
/// the word after the rest, by the field and the number of the later fields' classes, and the word so far; the later
/// fields' classes met, each numbered once; and the choices' scratch.
#[cfg(test)]
#[derive(Default)]
struct Memo<'l> {
    fields: super::memo::Map<(u64, u64), Option<u32>>,
    rests: super::memo::Map<(u64, u64), Option<u32>>,
    laters: std::collections::BTreeMap<&'l [u32], usize>,
    choices: Vec<Choice>,
}

/// A combination of the fields' classes that a standing word shows.
#[derive(Clone, Debug)]
pub(super) struct Combo {
    /// The classes of each field, a bit each.
    pub(super) levels: Vec<u32>,
    /// The word.
    pub(super) word: u32,
    /// The levels of each field column, a bit each.
    pub(super) columns: Vec<u32>,
    /// The levels each other column holds, a bit each.
    pub(super) held: Vec<u32>,
    /// The indexes of its pairs of two field columns.
    pub(super) pairs: Vec<usize>,
}

impl Combo {
    /// The levels of the column `c` it has (a bit each), the first `fields` columns being fields.
    pub(super) fn set(&self, c: usize, fields: usize) -> u32 {
        if c < fields {
            self.columns[c]
        } else {
            self.held[c - fields]
        }
    }
}

/// A field column: the field, and its classes of the combinations.
#[derive(Clone, Debug)]
pub(super) struct FieldColumn {
    pub(super) slot: usize,
    /// The field's class of each of the column's levels.
    pub(super) levels: Vec<usize>,
}

/// The fields `fields` but the amounts, which their shifts set.
pub(super) fn slots(fields: &[Field]) -> Vec<Slot> {
    let amount = fields.iter().find(|f| f.is_amount()).map(|f| f.bits);
    let slots = fields.iter().filter(|f| !f.is_amount());
    let slots = slots.zip(choosers(fields));
    slots
        .map(|(field, chooser)| Slot {
            name: field.name,
            bits: field.bits,
            amount: amount.filter(|_| field.is_shift()).unwrap_or(Bits::NONE),
            register: field.is_register(),
            fp: field.is_fp(),
            number: field.is_number(),
            chooser,
            classes: Vec::new(),
        })
        .collect()
}

impl Plan {
    /// The combinations, then the columns: the facts of their words' and the hint's, SPSEL's and the pc's where a
    /// combination names SP or the pc, and the fields of more than one class first; the pairs the combinations show.
    pub(super) fn combinations(&mut self) {
        let mut buffers = vec![Vec::new(); self.slots.len()];
        self.grow(0, &mut State::default(), &mut buffers);
        self.known = self.know();
        self.summary = self.summarize();
        (self.columns, self.counts) = self.other_columns();
        let naming = NAMED.map(|n| (n, self.naming(n)));
        let named = self.combos.iter().fold([false; 2], |named, c| {
            names(named, &naming, self.fields_of(c.word))
        });
        self.add_named(named[0], Column::Spsel, STACKS);
        self.add_named(named[1], Column::Pc, PCS.len());
        for k in 0..self.slots.len() {
            let all = self.combos.iter().fold(0, |all, c| all | c.levels[k]);
            let used: Vec<usize> = bits(all).collect();
            if used.len() > 1 {
                let field = FieldColumn {
                    slot: k,
                    levels: used,
                };
                let at = self.field_columns.len();
                self.columns.insert(at, Column::Field(self.slots[k].name));
                self.counts.insert(at, field.levels.len());
                self.field_columns.push(field);
            }
        }
        self.index_space();
        self.reach();
    }

    /// The combinations from the field `k` on, the earlier ones in `s`: each distinct value the field chooses, with its
    /// classes.
    fn grow(&mut self, k: usize, s: &mut State, buffers: &mut [Vec<Choice>]) {
        if k == self.slots.len() {
            let word = self.fixed.1 | s.word;
            if self.stands(word) {
                self.combos.push(Combo {
                    levels: s.levels.clone(),
                    word,
                    columns: Vec::new(),
                    held: Vec::new(),
                    pairs: Vec::new(),
                });
            }
            return;
        }
        let mut choices = std::mem::take(&mut buffers[k]);
        self.choices(&self.slots[k].chooser, s.word, 0, &mut choices);
        for (i, choice) in choices.iter().enumerate() {
            let value = (choice.value, choice.amount);
            if choices[..i].iter().any(|c| (c.value, c.amount) == value) {
                continue;
            }
            let same = choices.iter().filter(|c| (c.value, c.amount) == value);
            let set = same.fold(0, |set, c| set | 1 << self.class_index(k, c.class));
            self.push(s, k, set, choice);
            self.grow(k + 1, s, buffers);
            self.pop(s, k);
        }
        buffers[k] = choices;
    }

    /// The number of `class` among the field `k`'s, added where it is new.
    fn class_index(&mut self, k: usize, class: Class) -> usize {
        let classes = &mut self.slots[k].classes;
        classes.iter().position(|c| *c == class).unwrap_or_else(|| {
            classes.push(class);
            classes.len() - 1
        })
    }

    /// The classes, a bit each, of the value of `choice` among `choices`; a class the field `k` has none of, bit 31,
    /// above any of its classes'.
    fn set_of(&self, k: usize, choice: &Choice, choices: &[Choice]) -> u32 {
        let classes = &self.slots[k].classes;
        let value = (choice.value, choice.amount);
        let same = choices.iter().filter(|c| (c.value, c.amount) == value);
        let at = same.map(|c| classes.iter().position(|x| *x == c.class));
        at.fold(0, |set, l| set | l.map_or(1 << 31, |l| 1 << l))
    }

    /// The word of the fields' classes `levels`, each group's register and each number the one of `rotations` (per
    /// field), if each field chooses a value of exactly its classes.
    pub(super) fn instantiate(&self, levels: &[u32], rotations: &[usize]) -> Option<u32> {
        let mut s = State {
            word: 0,
            levels: Vec::with_capacity(levels.len()),
        };
        let mut choices = Vec::new();
        for (k, &set) in levels.iter().enumerate() {
            self.set_field(&mut s, (k, set), rotations[k], &mut choices)?;
        }
        Some(self.fixed.1 | s.word)
    }

    /// Sets the field `k` of `s` to the value of the classes `set` that `rotation` names, with `choices` as scratch; none
    /// if the field chooses no value of exactly those classes.
    fn set_field(
        &self,
        s: &mut State,
        (k, set): (usize, u32),
        rotation: usize,
        choices: &mut Vec<Choice>,
    ) -> Option<()> {
        let slot = &self.slots[k];
        self.choices(&slot.chooser, s.word, rotation, choices);
        let first = slot.classes[set.trailing_zeros() as usize];
        let choice = choices.iter().find(|c| c.class == first)?;
        if self.set_of(k, choice, choices) != set {
            return None;
        }
        self.push(s, k, set, choice);
        Some(())
    }

    /// Whether `word` stands: the tables find this encoding, and it stands outside an IT block.
    pub(super) fn stands(&self, word: u32) -> bool {
        self.probe(word) == Probe::Stands
    }

    /// Whether the decoder accepts `word` as this encoding's: the tables find it, it decodes, and outside an IT block
    /// it is in no UNPREDICTABLE case of its instance's (a reserved `SYSm`, which decodes for the Cortex-M33's table).
    pub(super) fn accepts(&self, word: u32) -> bool {
        self.found_here(word)
            && self.described.decode(word).is_ok()
            && self.case_of(word, Position::Outside).is_none()
    }

    /// The instruction of `word`.
    pub(super) fn insn(&self, word: u32) -> Insn {
        Insn::from_word(word, self.fixed.0 == 32)
    }

    /// Sets the field `k` to `choice`, of the classes `set` (a bit each).
    fn push(&self, s: &mut State, k: usize, set: u32, choice: &Choice) {
        let slot = &self.slots[k];
        s.word |= slot.bits.deposit(choice.value) | slot.amount.deposit(choice.amount);
        s.levels.push(set);
    }

    /// Clears the field `k`, the last set.
    fn pop(&self, s: &mut State, k: usize) {
        let slot = &self.slots[k];
        s.word &= !(slot.bits.deposit(u32::MAX) | slot.amount.deposit(u32::MAX));
        s.levels.pop();
    }

    /// The classes of `word`'s fields, a bit each, `None` where one is forbidden or no class the pass met.
    pub(crate) fn classify(&self, word: u32) -> Option<Vec<u32>> {
        let mut classes = Vec::new();
        let sets = self.slots.iter().map(|slot| {
            self.classes_of(&slot.chooser, word, &mut classes);
            let at = classes
                .iter()
                .map(|class| slot.classes.iter().position(|c| c == class));
            let known = at.clone().all(|l| l.is_some());
            let set = at.flatten().fold(0, |set, l| set | 1 << l);
            (known && set != 0).then_some(set)
        });
        sets.collect()
    }

    /// The levels of each field column (a bit each) of the fields' classes `levels`.
    pub(super) fn column_sets(&self, levels: &[u32]) -> Vec<u32> {
        let column = |f: &FieldColumn| {
            let held = f.levels.iter().enumerate();
            let held = held.filter(|(_, l)| levels[f.slot] >> **l & 1 == 1);
            held.fold(0, |set, (i, _)| set | 1 << i)
        };
        self.field_columns.iter().map(column).collect()
    }

    /// The index of each pair of levels of two columns, the first column before the second; of the one column there is,
    /// each level with itself.
    fn index_space(&mut self) {
        let n = self.counts.len();
        self.offsets = vec![0; n * n];
        let mut at = if n == 1 {
            self.counts[0] * self.counts[0]
        } else {
            0
        };
        for a in 0..n {
            for b in a + 1..n {
                self.offsets[a * n + b] = at;
                at += self.counts[a] * self.counts[b];
            }
        }
        self.reach = vec![false; at];
    }

    /// Each combination's levels of the field columns, the levels its word holds of the others, and the indexes of its
    /// pairs of two fields; the pairs they show. The pairs of the other columns are marked once per tuple of their
    /// levels, those of a field's level with them once per tuple. A plan that keeps no pairs ([`Pairs::Dropped`]) has only
    /// the levels.
    fn reach(&mut self) {
        let fields = self.field_count();
        let mut tuples: Vec<Vec<u32>> = Vec::new();
        let mut seen: Vec<bool> = Vec::new();
        let levels: usize = self.counts[..fields].iter().sum();
        let starts: Vec<usize> = self.counts[..fields]
            .iter()
            .scan(0, |at, &n| Some(std::mem::replace(at, *at + n)))
            .collect();
        let mut combos = std::mem::take(&mut self.combos);
        for combo in &mut combos {
            combo.columns = self.column_sets(&combo.levels);
            let mut held = self.masks(self.fields_of(combo.word));
            held.drain(..fields);
            combo.held = held;
            if self.pairs == Pairs::Dropped {
                continue;
            }
            combo.pairs = self.field_pairs(&combo.columns);
            for &i in &combo.pairs {
                self.reach[i] = true;
            }
            let tuple = tuples
                .iter()
                .position(|t| *t == combo.held)
                .unwrap_or_else(|| {
                    let sets: Vec<u32> = vec![0; fields]
                        .into_iter()
                        .chain(combo.held.iter().copied())
                        .collect();
                    self.mark(&sets);
                    tuples.push(combo.held.clone());
                    seen.resize(tuples.len() * levels, false);
                    tuples.len() - 1
                });
            let levels_of = combo.columns.iter().enumerate();
            let each = levels_of.flat_map(|(a, &set)| bits(set).map(move |x| (a, x)));
            let new = each.filter(|&(a, x)| {
                !std::mem::replace(&mut seen[tuple * levels + starts[a] + x], true)
            });
            for (a, x) in new.collect::<Vec<_>>() {
                let mut sets = vec![0; fields];
                sets[a] = 1 << x;
                sets.extend(&combo.held);
                self.mark(&sets);
            }
        }
        self.combos = combos;
    }

    /// Marks every pair of the levels of `sets` (a bit each) as reached.
    fn mark(&mut self, sets: &[u32]) {
        let mut reach = std::mem::take(&mut self.reach);
        each_pair_of(sets, None, |p| reach[self.index(p)] = true);
        self.reach = reach;
    }

    /// The indexes of the pairs of two field columns of the field columns' levels `sets` (a bit each).
    fn field_pairs(&self, sets: &[u32]) -> Vec<usize> {
        let fields = &sets[..self.field_count()];
        if fields.len() == 1 && self.counts.len() > 1 {
            return Vec::new();
        }
        let mut pairs = Vec::new();
        each_pair_of(fields, None, |p| pairs.push(self.index(p)));
        pairs
    }

    /// The index of `pair`, its first column before its second.
    pub(super) fn index(&self, (a, x, b, y): Pair) -> usize {
        self.offsets[a * self.counts.len() + b] + x * self.counts[b] + y
    }

    /// The name of the class `l` of the field column `c`.
    pub(super) fn class_name(&self, c: usize, l: usize) -> String {
        let column = &self.field_columns[c];
        self.slots[column.slot].classes[column.levels[l]].name()
    }

    /// The classes of the field column `c`'s levels.
    pub(super) fn column_classes(&self, c: usize) -> Vec<Class> {
        let column = &self.field_columns[c];
        let classes = &self.slots[column.slot].classes;
        column.levels.iter().map(|&l| classes[l]).collect()
    }

    /// The register and number fields' names and bits.
    #[cfg(test)]
    pub(crate) fn registers(&self) -> Vec<(&'static str, Bits)> {
        let registers = self.slots.iter().filter(|s| s.register || s.number);
        registers.map(|s| (s.name, s.bits)).collect()
    }

    /// The words of every combination, each register or number field rotated over its values alone, each once: whether
    /// a word stands is asked once, and of a combination's word not at all, since it stands.
    #[cfg(test)]
    pub(crate) fn allowed_words(&self) -> Vec<u32> {
        let rotating =
            (0..self.slots.len()).filter(|&k| self.slots[k].register || self.slots[k].number);
        let each =
            rotating.flat_map(|k| (0..1usize << self.slots[k].bits.len()).map(move |r| (k, r)));
        let each: Vec<(usize, usize)> = each.collect();
        let mut out = Vec::new();
        // Each word met, with whether it stands.
        let mut seen: super::memo::Map<u32, bool> = super::memo::Map::default();
        let mut memo = Memo::default();
        for combo in &self.combos {
            out.extend(
                seen.insert(combo.word, true)
                    .is_none()
                    .then_some(combo.word),
            );
            let words = self.rotated(&combo.levels, &each, &mut memo);
            let new = words.into_iter().flatten();
            let new = new.filter(|&w| {
                !seen.contains_key(&w) && *seen.entry(w).or_insert_with(|| self.stands(w))
            });
            out.extend(new);
        }
        out
    }

    /// [`Self::instantiate`] of `levels` at each rotation of `each`, a field's alone, in that order. The fields before
    /// the rotated one are the unrotated word's. A field's value depends only on the word so far, its classes, and its
    /// rotation, so `memo` keeps the rotated field's word by those, and the rest's by the word so far and the later
    /// fields' classes, numbered once per field, across the combinations.
    #[cfg(test)]
    fn rotated<'l>(
        &self,
        levels: &'l [u32],
        each: &[(usize, usize)],
        memo: &mut Memo<'l>,
    ) -> Vec<Option<u32>> {
        let prefixes = self.prefixes(levels, &mut memo.choices);
        let mut words = Vec::with_capacity(each.len());
        let mut later = None;
        for &(k, rotation) in each {
            let numbered = match later {
                Some((field, n)) if field == k => n,
                _ => memo.later(&levels[k + 1..]),
            };
            later = Some((k, numbered));
            let at = prefixes
                .get(k)
                .map(|prefix| (k, prefix.word, levels[k], rotation));
            let field = at.and_then(|key| memo.field(self, key));
            words.push(field.and_then(|word| memo.rest(self, levels, (k, word), numbered)));
        }
        words
    }

    /// The word after the field `k` of the classes `set` at `rotation`, after the word `word`; none where the field
    /// chooses no value of exactly those classes.
    #[cfg(test)]
    fn field_word(
        &self,
        word: u32,
        field: (usize, u32),
        rotation: usize,
        choices: &mut Vec<Choice>,
    ) -> Option<u32> {
        let mut s = State::at(word);
        self.set_field(&mut s, field, rotation, choices)
            .map(|()| s.word)
    }

    /// The states of [`Self::instantiate`] at no rotation before each field of `levels`, as far as it sets them.
    #[cfg(test)]
    fn prefixes(&self, levels: &[u32], choices: &mut Vec<Choice>) -> Vec<State> {
        let mut s = State {
            word: 0,
            levels: Vec::with_capacity(levels.len()),
        };
        let first = s.clone();
        let rest = levels.iter().enumerate().map_while(|(k, &set)| {
            self.set_field(&mut s, (k, set), 0, choices)
                .map(|()| s.clone())
        });
        std::iter::once(first).chain(rest).collect()
    }

    /// The word of [`Self::instantiate`] at no rotation from the field `from` of `levels` on, after `s`.
    #[cfg(test)]
    fn rest(
        &self,
        s: &mut State,
        levels: &[u32],
        from: usize,
        choices: &mut Vec<Choice>,
    ) -> Option<u32> {
        let mut rest = levels.iter().enumerate().skip(from);
        rest.try_for_each(|(j, &set)| self.set_field(s, (j, set), 0, choices))?;
        Some(self.fixed.1 | s.word)
    }

    /// The plan's levels of the word of `f` that leave its effect: a condition's that pass, a store-exclusive's monitor
    /// set, privileged.
    pub(super) fn keeping(&self, f: Fields) -> Vec<usize> {
        let monitor = matches!(self.summary.monitor, Monitor::Store { .. });
        self.columns
            .iter()
            .map(|column| match column {
                Column::Flags => (0..16).find(|&l| holds(self.condition(f), l)).unwrap_or(0),
                Column::Monitor => usize::from(monitor),
                _ => 0,
            })
            .collect()
    }

    /// Whether the level of the column `c` can take an instruction's effect away.
    pub(super) fn effects(&self, c: usize) -> bool {
        matches!(
            self.columns[c],
            Column::Flags | Column::Monitor | Column::Unprivileged | Column::Cp10
        )
    }

    /// The row `name`, number `number`, at `position`, of the first combination from the `start`-th on that holds `pins`
    /// and that `accept` takes: the field columns its classes, another column its pin, else, of the levels its word holds,
    /// the first from the row's number on, one that leaves the word its effect.
    pub(super) fn chosen_row(
        &self,
        row: (&str, usize),
        pins: &[Option<usize>],
        position: Position,
        mut accept: impl FnMut(&Row) -> bool,
    ) -> Option<Row> {
        let mut candidates = self.candidates(row, pins, position, |_| true);
        candidates.find(|row| accept(row))
    }

    /// The row of [`Plan::chosen_row`] where `accept` reads only the row's word: a combination's word is tested before
    /// its row is built.
    pub(super) fn chosen_word_row(
        &self,
        row: (&str, usize),
        pins: &[Option<usize>],
        position: Position,
        accept: impl FnMut(Insn) -> bool,
    ) -> Option<Row> {
        self.candidates(row, pins, position, accept).next()
    }

    /// The rows of [`Plan::chosen_word_row`], one of each combination that holds `pins` and whose word `accept` takes, in
    /// the order of the row's choices.
    pub(super) fn chosen_word_rows(
        &self,
        row: (&str, usize),
        pins: &[Option<usize>],
        position: Position,
        accept: impl FnMut(Insn) -> bool,
    ) -> Vec<Row> {
        self.candidates(row, pins, position, accept).collect()
    }

    /// The rows `name`, number `number`, at `position`, of the combinations from the `start`-th on that hold `pins` and
    /// whose word `accept` takes. A row whose word doesn't stand at its place shows nothing and has no case, and one whose
    /// word `accept` doesn't take is none of these: neither is built.
    fn candidates<'p>(
        &'p self,
        (name, number): (&'p str, usize),
        pins: &'p [Option<usize>],
        position: Position,
        mut accept: impl FnMut(Insn) -> bool + 'p,
    ) -> impl Iterator<Item = Row> + 'p {
        let n = self.combos.len();
        let start = self.start_of(number);
        let pinned: Vec<(usize, usize)> = (pins.iter().enumerate())
            .filter_map(|(c, pin)| pin.map(|l| (c, l)))
            .collect();
        let holders = self.holders_of(&pinned);
        let mut holds = move |k: usize| {
            has(&holders, k)
                && self.combo_stands(k, position)
                && accept(self.insn(self.combos[k].word))
        };
        let held = (start..n).chain(0..start).filter(move |&k| holds(k));
        held.map(move |k| self.build((name, number), &self.combos[k], pins, position))
    }

    /// The combinations that hold each level `(c, l)` of `pinned`, a bit each in words of 64.
    pub(super) fn holders_of(&self, pinned: &[(usize, usize)]) -> Vec<u64> {
        let n = self.combos.len();
        let mut out = vec![u64::MAX; n.div_ceil(64)];
        if let Some(last) = out.last_mut().filter(|_| !n.is_multiple_of(64)) {
            *last = (1 << (n % 64)) - 1;
        }
        for &(c, l) in pinned {
            for (word, &held) in out.iter_mut().zip(&self.holding[self.starts[c] + l]) {
                *word &= held;
            }
        }
        out
    }

    /// Per column and level, the combinations that hold it, a bit each in words of 64, the columns' levels one after
    /// another; and the first of each column's.
    pub(super) fn level_bits(&self) -> (Vec<Vec<u64>>, Vec<usize>) {
        let fields = self.field_count();
        let starts: Vec<usize> = self
            .counts
            .iter()
            .scan(0, |at, &n| Some(std::mem::replace(at, *at + n)))
            .collect();
        let words = self.combos.len().div_ceil(64);
        let mut out = vec![vec![0; words]; self.counts.iter().sum()];
        for (k, combo) in self.combos.iter().enumerate() {
            let levels = starts.iter().enumerate();
            let levels =
                levels.flat_map(|(c, &start)| bits(combo.set(c, fields)).map(move |l| start + l));
            for at in levels {
                out[at][k / 64] |= 1 << (k % 64);
            }
        }
        (out, starts)
    }

    /// Whether the word of the combination `k` stands at `position`, decided once per combination and place.
    fn combo_stands(&self, k: usize, position: Position) -> bool {
        let place = match position {
            Position::Outside => 0,
            Position::Left(left) => usize::from(left.count()),
        };
        let known = self.standings.borrow()[k][place];
        known.unwrap_or_else(|| {
            let stands = self.stands_at(self.insn(self.combos[k].word), position);
            self.standings.borrow_mut()[k][place] = Some(stands);
            stands
        })
    }

    /// The first combination of the row `number`'s choices: the combinations spread over the numbers.
    fn start_of(&self, number: usize) -> usize {
        number.wrapping_mul(7) % self.combos.len().max(1)
    }

    /// The row of `combo`, which holds `pins`, with them.
    fn build(
        &self,
        (name, number): (&str, usize),
        combo: &Combo,
        pins: &[Option<usize>],
        position: Position,
    ) -> Row {
        let fields = self.field_count();
        let f = self.fields_of(combo.word);
        let keeping = self.keeping(f);
        let mut levels = Vec::with_capacity(self.counts.len());
        for (c, pin) in pins.iter().enumerate() {
            let set = combo.set(c, fields);
            // The combination holds the pins.
            let level = match pin {
                Some(l) => *l,
                None if c < fields => set.trailing_zeros() as usize,
                None if self.effects(c) => keeping[c],
                None => first_from(set, number + c, self.counts[c]),
            };
            levels.push(level);
        }
        Row {
            name: name.into(),
            number,
            word: self.insn(combo.word),
            levels,
            classes: combo.columns.clone(),
            position,
            executes: true,
            offset: 0,
            xpsr: None,
        }
    }
}

/// Of the levels of `set` (a bit each) of a column of `count`, the first from `from` on, cyclically; 0 of none.
fn first_from(set: u32, from: usize, count: usize) -> usize {
    (0..count)
        .map(|i| (from + i) % count)
        .find(|&l| set >> l & 1 == 1)
        .unwrap_or(0)
}

/// Whether the combination `k` is among `combinations`, a bit each in words of 64 ([`Plan::holders_of`]).
pub(super) fn has(combinations: &[u64], k: usize) -> bool {
    combinations[k / 64] >> (k % 64) & 1 == 1
}

/// The bits set in `set`, the lowest first: a column's levels, or 64 of the combinations ([`Plan::holders_of`]).
pub(super) fn bits(set: impl Into<u64>) -> impl Iterator<Item = usize> {
    let mut left: u64 = set.into();
    std::iter::from_fn(move || {
        (left != 0).then(|| {
            let b = left.trailing_zeros() as usize;
            left &= left - 1;
            b
        })
    })
}

#[cfg(test)]
mod tests;
