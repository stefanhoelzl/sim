//! The rows past an encoding's plan: of a plan of UNPREDICTABLE words, a row per
//! field and per class of it that makes a word UNPREDICTABLE, the same last in an IT block whose condition fails, and the
//! cases that only an IT block shows; of the plan, each should-be field at its other value and each of its bits flipped
//! alone, and a store-exclusive at an address its size doesn't divide with the monitor set there (capture-queue item 10).
//!
//! ```text
//!  plan of UNPREDICTABLE words ──► per field and class: the first combination whose word stands with that field at
//!                                  another of its choices ──► the row; last in an IT block, skipped
//!                              ──► per case only an IT block makes: a word that stands outside one, run and skipped
//!  plan ──► per should-be field: a word that stands, the field flipped ──► the row, whatever its word's verdict
//!       ──► per offset the store-exclusive's size doesn't divide: the unaligned row, the monitor set at a byte
//! ```

use std::fmt::Write as _;

use sim_arch_armv8m::Unpredictable;
use sim_arch_armv8m::facts::Facts;
use sim_arch_armv8m::fields::FieldKind;

use super::choose::{Choice, Class};
use super::others::Word;
use super::typed;
use super::{Column, Monitor, Plan, Row, memo};
use crate::cases::{Left, Position, foreign};
use crate::format::Insn;

impl Plan {
    /// The rows of a plan of UNPREDICTABLE words ([`super::Forbidden::of`]), numbered from `from`: per field and per class
    /// of it, a row whose word is UNPREDICTABLE outside an IT block and stands with that field at another of its choices,
    /// so that the class is the field's own (a reserved class a row per value), each followed by the same last in an IT
    /// block whose condition fails, and where the privilege changes what it or its field's neighbour does, by the same
    /// unprivileged, its registers all ones so that a write shows; then the cases only an IT block makes UNPREDICTABLE;
    /// then, of the cases the hint names ([`super::hints::Hint::cases`]), a row per class whose first row hasn't the case.
    pub(super) fn forbidden_rows(&self, from: usize) -> Vec<Row> {
        let mut out = Vec::new();
        let mut firsts = Vec::new();
        let classes = (0..self.slots.len())
            .flat_map(|k| (0..self.slots[k].classes.len()).map(move |l| (k, l)));
        for (k, l) in classes {
            let rows = self.field_rows(from + out.len(), (k, l));
            for (row, matters) in rows {
                firsts.push(((k, l), self.case_of(row.word.word(), Position::Outside)));
                out.extend(self.with_copies(row, matters));
            }
        }
        let places = self.place_rows(from + out.len());
        out.extend(places);
        for &((k, l), first) in &firsts {
            for &(case, name) in self.hint.cases.iter().filter(|(c, _)| first != Some(*c)) {
                let row = self.case_row(from + out.len(), (k, l), (case, name));
                out.extend(
                    row.into_iter()
                        .flat_map(|(row, matters)| self.with_copies(row, matters)),
                );
            }
        }
        out
    }

    /// The row of the class `l` of the field `k` whose word has the UNPREDICTABLE case `case`, named
    /// `unpredictable-<field>-<class>-<name>`, the row `number`, with whether the privilege matters to it; none where no
    /// combination's word has it.
    fn case_row(
        &self,
        number: usize,
        (k, l): (usize, usize),
        (case, name): (Unpredictable, &str),
    ) -> Option<(Row, bool)> {
        let slot = &self.slots[k];
        let name = format!(
            "unpredictable-{}-{}-{name}",
            slot.name,
            slot.classes[l].name()
        );
        let accept = |insn: Insn| {
            self.own(insn.word(), k) && self.case_of(insn.word(), Position::Outside) == Some(case)
        };
        let row = self.pins_of((k, l)).and_then(|pins| {
            self.chosen_word_row((name.as_str(), number), &pins, Position::Outside, accept)
        });
        row.map(|row| {
            let matters = self.privilege_matters(row.word.word(), k);
            (row, matters)
        })
    }

    /// `row` and its copies: where the privilege `matters`, privileged with its registers all ones; last in an IT block
    /// whose condition fails; and where the privilege matters, unprivileged.
    fn with_copies(&self, row: Row, matters: bool) -> Vec<Row> {
        let row = if matters { self.all_ones(row) } else { row };
        let skipped = self.skipped(&row);
        let unprivileged = self.unprivileged(&row).filter(|_| matters);
        std::iter::once(row)
            .chain(skipped)
            .chain(unprivileged)
            .collect()
    }

    /// The rows of the class `l` of the field `k`, the row `number`, each with whether the privilege matters to it: of
    /// the first combination with it whose word stands with the field at another of its choices; of the reserved class,
    /// of each such combination, each reserved value of the field there whose word does, once, and where the privilege
    /// matters to the value's first row, once per place ([`Plan::place_of`]: MSR of `mask` 00 to MSP and to the APSR,
    /// of `SYSm` 8 with `mask` 01 and 11), all of them as the first.
    fn field_rows(&self, number: usize, (k, l): (usize, usize)) -> Vec<(Row, bool)> {
        let slot = &self.slots[k];
        let class = slot.classes[l];
        let name = format!("unpredictable-{}-{}", slot.name, class.name());
        let accept = |insn: Insn| self.own(insn.word(), k);
        let Some(pins) = self.pins_of((k, l)) else {
            return Vec::new();
        };
        let at = (name.as_str(), number);
        if class != Class::Reserved {
            let row = self.chosen_word_row(at, &pins, Position::Outside, accept);
            return row
                .map(|row| {
                    let matters = self.privilege_matters(row.word.word(), k);
                    (row, matters)
                })
                .into_iter()
                .collect();
        }
        // The rows whose privilege matters first, so that a value of several places has first the one that shows it.
        let mut rows = self.chosen_word_rows(at, &pins, Position::Outside, accept);
        rows.sort_by_key(|row| !self.privilege_matters(row.word.word(), k));
        let mut out: Vec<Reserved> = Vec::new();
        for value in rows.iter().flat_map(|row| self.reserved_rows(row, k)) {
            self.add_reserved(&mut out, value, k);
        }
        out.into_iter().map(|r| (r.row, r.matters)).collect()
    }

    /// Adds the row `value` of a reserved value of the field `k` to `out`: the value's first, or where the privilege
    /// matters to that first, a row of another place, named by the other fields of values of their own.
    fn add_reserved(&self, out: &mut Vec<Reserved>, value: Row, k: usize) {
        let word = value.word.word();
        let place = self.place_of(word, k);
        let first = out.iter().find(|r| r.value == value.name);
        let Some(first) = first else {
            let matters = self.privilege_matters(word, k);
            out.push(Reserved {
                value: value.name.clone(),
                row: value,
                place,
                matters,
            });
            return;
        };
        let matters = first.matters;
        let name = format!("{}{}", value.name, self.other_own_values(word, k));
        // A place the value has, or a name a row has: none of another.
        let taken =
            |r: &Reserved| (r.value == value.name && r.place == place) || r.row.name == name;
        if !matters || out.iter().any(taken) {
            return;
        }
        out.push(Reserved {
            value: value.name.clone(),
            row: Row { name, ..value },
            place,
            matters,
        });
    }

    /// The place of `word` for its field `k`: the facts of its neighbour, the word with the field at the first other of
    /// its choices that executes, and the classes of its other fields of values of their own.
    fn place_of(&self, word: u32, k: usize) -> Place {
        let neighbour = self.neighbour(word, k);
        let facts = neighbour.and_then(|w| self.facts(self.fields_of(w)));
        let mut classes = Vec::new();
        for (j, slot) in self.slots.iter().enumerate() {
            if j == k || !self.is_own_slot(j) {
                continue;
            }
            let mut found = Vec::new();
            self.classes_of(&slot.chooser, word, &mut found);
            classes.push(found);
        }
        (facts, classes)
    }

    /// The other fields of values of their own than `k` of `word` with their values, `-<name>-<value>` each.
    fn other_own_values(&self, word: u32, k: usize) -> String {
        let others = (0..self.slots.len()).filter(|&j| j != k && self.is_own_slot(j));
        let slot = |j: usize| &self.slots[j];
        others.fold(String::new(), |mut out, j| {
            let _ = write!(out, "-{}-{:x}", slot(j).name, slot(j).bits.extract(word));
            out
        })
    }

    /// Whether the field of the slot `j` is of values of its own.
    fn is_own_slot(&self, j: usize) -> bool {
        let name = self.slots[j].name;
        self.fields.iter().any(|f| f.name == name && f.is_own())
    }

    /// `row` with each register it reads all ones, the level of a value column whose value is, and BASEPRI 0, so that a
    /// write shows (PRIMASK and CONTROL from 0, `BASEPRI_MAX`, which writes only a priority above the current one).
    fn all_ones(&self, mut row: Row) -> Row {
        let f = self.fields_of(row.word.word());
        for (c, column) in self.columns.iter().enumerate() {
            match *column {
                Column::Value(name) => {
                    let ones = (0..self.counts[c]).find(|&l| self.value_at(f, name, l) == u32::MAX);
                    row.levels[c] = ones.unwrap_or(row.levels[c]);
                }
                Column::Basepri => row.levels[c] = 0,
                _ => {}
            }
        }
        row
    }

    /// The rows of each reserved value of the field `k` in the word of `row` whose word stands with the field at another
    /// of its choices, named by the value. The field's choices are those of the fields before it alone, the same for
    /// each of its values: the row's word with the field at another of them executes, and each reserved value needs only
    /// the later fields' check.
    fn reserved_rows<'r>(&'r self, row: &'r Row, k: usize) -> impl Iterator<Item = Row> + 'r {
        let slot = &self.slots[k];
        let choices = self.own_choices(&slot.chooser, row.word.word());
        let reserved = choices.into_iter().filter(|c| c.class == Class::Reserved);
        reserved.filter_map(move |c| {
            let word = self.with_choice(row.word.word(), k, &c);
            let named = Row {
                name: format!("unpredictable-{}-{:x}", slot.name, c.value),
                word: self.insn(word),
                ..row.clone()
            };
            let later = !(k + 1..self.slots.len()).any(|j| self.fixes(word, j));
            (self.word(&named).is_some() && later).then_some(named)
        })
    }

    /// The pins of a row of the class `l` of the field `k`: its level where the field is a column; none where no
    /// combination has the class.
    fn pins_of(&self, (k, l): (usize, usize)) -> Option<Vec<Option<usize>>> {
        let mut pins = vec![None; self.counts.len()];
        let column = self.field_columns.iter().position(|f| f.slot == k);
        if let Some(c) = column {
            pins[c] = Some(self.field_columns[c].levels.iter().position(|&x| x == l)?);
        } else {
            let all = self.combos.iter().fold(0, |all, c| all | c.levels[k]);
            (all >> l & 1 == 1).then_some(())?;
        }
        Some(pins)
    }

    /// Whether the field `k` makes `word` UNPREDICTABLE: the word with the field at another of its choices executes,
    /// and with no later field at another of its choices does, so that a condition that joins fields (Rt = Rn with
    /// writeback, `RdHi` = `RdLo`, msb below lsb) is the later field's.
    fn own(&self, word: u32, k: usize) -> bool {
        self.fixes(word, k) && !(k + 1..self.slots.len()).any(|j| self.fixes(word, j))
    }

    /// Whether `word` with the field `j` at another of its choices executes.
    fn fixes(&self, word: u32, j: usize) -> bool {
        let slot = &self.slots[j];
        let field = slot.bits.deposit(u32::MAX) | slot.amount.deposit(u32::MAX);
        // The field's own value doesn't matter: its choices are those of the fields before it.
        let key = memo::key(field, word & !field);
        if let Some(&fixes) = self.fixing.borrow().get(&key) {
            return fixes;
        }
        // The choices' scratch, kept across the calls: nothing it calls asks it again.
        let mut choices = self.scratch.take();
        self.choices(&slot.chooser, word, 0, &mut choices);
        let fixes = choices
            .iter()
            .any(|c| self.executes(self.with_choice(word, j, c)));
        self.scratch.replace(choices);
        self.fixing.borrow_mut().insert(key, fixes);
        fixes
    }

    /// `word` with the field `k` at `choice`.
    fn with_choice(&self, word: u32, k: usize, choice: &Choice) -> u32 {
        let slot = &self.slots[k];
        let field = slot.bits.deposit(u32::MAX) | slot.amount.deposit(u32::MAX);
        word & !field | slot.bits.deposit(choice.value) | slot.amount.deposit(choice.amount)
    }

    /// Whether the privilege changes what `word` does (its facts' `privileged`), or what it does with the field `k` at
    /// the first other of its choices that executes: a row of such a word, privileged, shows whether the word does what
    /// that neighbour does or nothing.
    fn privilege_matters(&self, word: u32, k: usize) -> bool {
        let neighbour = self.neighbour(word, k);
        self.privileged(self.fields_of(word))
            || neighbour.is_some_and(|w| self.privileged(self.fields_of(w)))
    }

    /// The neighbour of `word` for its field `k`: the word with the field at the first other of its choices that
    /// executes.
    fn neighbour(&self, word: u32, k: usize) -> Option<u32> {
        let mut choices = Vec::new();
        self.choices(&self.slots[k].chooser, word, 0, &mut choices);
        let neighbours = choices.iter().map(|c| self.with_choice(word, k, c));
        neighbours.into_iter().find(|&w| self.executes(w))
    }

    /// `row` unprivileged, CONTROL.nPRIV 1, where the plan has the column.
    fn unprivileged(&self, row: &Row) -> Option<Row> {
        let c = self
            .columns
            .iter()
            .position(|&x| x == Column::Unprivileged)?;
        let mut levels = row.levels.clone();
        levels[c] = 1;
        Some(Row {
            name: format!("{}-unprivileged", row.name),
            levels,
            ..row.clone()
        })
    }

    /// `row` last in an IT block whose condition fails, where its word is UNPREDICTABLE there too.
    fn skipped(&self, row: &Row) -> Option<Row> {
        let it = Row {
            name: format!("{}-it", row.name),
            position: Position::Left(Left::One),
            executes: false,
            ..row.clone()
        };
        self.word(&it).map(|_| it)
    }

    /// The rows of the cases only an IT block makes UNPREDICTABLE, numbered from `from`: per case, at the first place
    /// from the last of a block on that shows it, a word that stands outside a block, executed and skipped.
    fn place_rows(&self, from: usize) -> Vec<Row> {
        let mut seen: Vec<((Unpredictable, &str), Left)> = Vec::new();
        let places = [Left::One, Left::Two].into_iter().flat_map(|left| {
            let combos = self.combos.iter();
            combos.filter_map(move |c| self.only_in_it(c.word, left).map(|case| (case, left)))
        });
        for (case, left) in places {
            if !seen.iter().any(|(c, _)| c.0 == case.0) {
                seen.push((case, left));
            }
        }
        let mut out = Vec::new();
        let each = seen.into_iter().flat_map(|at| [(at, true), (at, false)]);
        for (((case, named), left), executes) in each {
            let run = if executes { "run" } else { "skip" };
            let name = format!("it-{named}-{run}-{}", left.count());
            let pins = vec![None; self.counts.len()];
            let accept = |insn: Insn| {
                let only = self.only_in_it(insn.word(), left);
                only.is_some_and(|(c, _)| c == case)
            };
            let position = Position::Left(left);
            let row = self.chosen_word_row((&name, from + out.len()), &pins, position, accept);
            out.extend(row.map(|row| Row { executes, ..row }));
        }
        out
    }

    /// The rows of the should-be fields, numbered from `from`: per field, the field at its other value, and where it has
    /// more than one bit, each bit flipped alone, in a word of the first combination from the row's number on whose word
    /// so flipped the tables find for this encoding and isn't of another extension.
    pub(crate) fn should_be_rows(&self, from: usize) -> Vec<Row> {
        let should_be = self.described.fields().iter();
        let should_be = should_be.filter(|f| matches!(f.kind(), FieldKind::ShouldBe(_)));
        let flips = should_be.flat_map(|field| {
            let bits = typed::bits(field);
            let all = (
                format!("should-be-{}", field.name()),
                bits.deposit(u32::MAX),
            );
            let alone = (0..bits.len()).filter(move |_| bits.len() > 1);
            let alone = alone.map(move |b| {
                (
                    format!("should-be-{}-{b}", field.name()),
                    bits.deposit(1 << b),
                )
            });
            std::iter::once(all).chain(alone)
        });
        let mut out = Vec::new();
        for (name, mask) in flips {
            let row = self.flipped_row((&name, from + out.len()), mask);
            out.extend(row);
        }
        out
    }

    /// The row `name`, number `number`, of the first combination from its number on whose word with the bits `mask`
    /// flipped the tables find for this encoding and isn't of another extension, its word so flipped.
    fn flipped_row(&self, (name, number): (&str, usize), mask: u32) -> Option<Row> {
        let flipped = |insn: Insn| self.insn(insn.word() ^ mask);
        let found_here = |insn: Insn| {
            let insn = flipped(insn);
            // #[gamma::skip(logical.and_remove_left, reason = "a flipped should-be bit makes no word another encoding's or another extension's")]
            // #[gamma::skip(logical.and_remove_right, reason = "a flipped should-be bit makes no word another encoding's or another extension's")]
            // #[gamma::skip(logical.and_to_or, reason = "a flipped should-be bit makes no word another encoding's or another extension's")]
            self.set.found(insn) == Some(self.at) && !foreign(insn)
        };
        let pins = vec![None; self.counts.len()];
        let row = self.chosen_word_row((name, number), &pins, Position::Outside, found_here);
        row.map(|row| Row {
            word: flipped(row.word),
            ..row
        })
    }

    /// The rows of a store-exclusive at an address its size doesn't divide, numbered from `from`, whose case sets the
    /// monitor there ([`Plan::exclusive_case`]): each offset of 1 to 3 its size doesn't divide.
    pub(crate) fn exclusive_rows(&self, from: usize) -> Vec<Row> {
        let Monitor::Store { size } = self.summary.monitor else {
            return Vec::new();
        };
        let offsets = (1..4u32).filter(|o| o % u32::from(size) != 0);
        let mut out = Vec::new();
        for offset in offsets {
            let name = format!("unaligned{offset}-monitor");
            let number = from + out.len();
            out.extend(self.other(&name, number, Position::Outside, Word::Offset(offset)));
        }
        out
    }

    /// The UNPREDICTABLE case of `word` with `left` instructions of an IT block left where it stands outside a block
    /// ([`Plan::stands_outside`]), one only an IT block makes, with its name ([`case_name`]).
    fn only_in_it(&self, word: u32, left: Left) -> Option<(Unpredictable, &'static str)> {
        let stands = self.stands_outside(word);
        let case = stands
            .then(|| self.case_of(word, Position::Left(left)))
            .flatten()?;
        case_name(case).map(|name| (case, name))
    }
}

/// The name of the case `case` in a row's id, each its own, of the cases only an IT block makes UNPREDICTABLE; none of
/// another. An id is a protected input's (tests/vectors/README.md), which a rename of a case mustn't change, and a new
/// case must take a side here.
pub(super) const fn case_name(case: Unpredictable) -> Option<&'static str> {
    match case {
        Unpredictable::PcWriteInItBlock => Some("pc-write"),
        Unpredictable::ConditionalBranchInItBlock => Some("conditional-branch"),
        Unpredictable::NestedIt => Some("nested-it"),
        Unpredictable::CompareBranchInItBlock => Some("compare-branch"),
        Unpredictable::CpsInItBlock => Some("cps"),
        Unpredictable::BarrierInItBlock => Some("barrier"),
        Unpredictable::UnshiftedMovInItBlock => Some("unshifted-mov"),
        Unpredictable::UnconditionalFpInItBlock => Some("unconditional-fp"),
        Unpredictable::Encoding
        | Unpredictable::EmptyList
        | Unpredictable::OneRegister
        | Unpredictable::BaseInList
        | Unpredictable::BaseIsTransfer
        | Unpredictable::SameRdLoRdHi
        | Unpredictable::UnalignedPcLoad
        | Unpredictable::UnalignedLdrdLiteral
        | Unpredictable::GeWithoutDsp
        | Unpredictable::ReservedSpecialRegister
        | Unpredictable::MsrMask
        | Unpredictable::ReservedItCondition
        | Unpredictable::CpsNoMask
        | Unpredictable::ReversedBitfield
        | Unpredictable::WideBitfield
        | Unpredictable::SecondRm
        | Unpredictable::LowCompare
        | Unpredictable::BranchSpPc
        | Unpredictable::LoadPcAndLr
        | Unpredictable::StatusOverlap
        | Unpredictable::Preload
        | Unpredictable::NegativeFractionBits => None,
    }
}

/// A row of a reserved value: the row, the value's name, its place ([`Plan::place_of`]), and whether the privilege
/// matters to the value's first row.
struct Reserved {
    row: Row,
    value: String,
    place: Place,
    matters: bool,
}

/// A place of a word for a field: the facts of its neighbour, and the classes of its other fields of values of their
/// own.
type Place = (Option<Facts>, Vec<Vec<Class>>);

#[cfg(test)]
mod tests;
