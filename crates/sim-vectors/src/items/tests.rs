//! The classes of a word's fields, the inverse of the rules' choices, and the test that every committed word has them.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::cases::Class;
use crate::format::Insn;
use crate::plan::values::levels;
use crate::rules::{self, Chooser, Kind, RULES, Rule, rule};

/// The classes of each field of `rule` but the amounts (which their shifts' classes have) in `word`, by the rule's
/// `choosers`: none for a value the rules forbid or don't choose, which the plan never makes.
pub(crate) fn classify_fields(
    rule: &Rule,
    choosers: &[Chooser],
    word: u32,
) -> Vec<Vec<rules::Class>> {
    let fields = rule.fields().into_iter().zip(choosers);
    fields
        .filter(|(f, _)| f.1 != Kind::Amount)
        .map(|(_, chooser)| {
            let mut classes = Vec::new();
            rule.classes_of(chooser, word, &mut classes);
            classes
        })
        .collect()
}

/// The class of the value `v` of a field of `kind` and `width` bits, a shift's with its `amount`: its place among the
/// levels ([`levels`]).
fn class_of(kind: Kind, width: usize, v: u32, amount: u32) -> Option<usize> {
    let amount = match kind {
        // Its shift type's level has it.
        Kind::Amount => return Some(0),
        Kind::Shift(_) => amount,
        _ => 0,
    };
    levels(kind, width)
        .iter()
        .position(|&level| level == (v, amount))
}

/// The kinds and widths of the rules' fields.
fn kinds() -> Vec<(Kind, usize)> {
    let mut all: Vec<(Kind, usize)> = Vec::new();
    for (_, kind, bits) in RULES.iter().flat_map(Rule::fields) {
        if !all.contains(&(kind, bits.len())) {
            all.push((kind, bits.len()));
        }
    }
    all
}

#[test]
fn a_value_classifies_to_the_level_it_is_of() {
    let kinds = kinds();
    assert!(kinds.len() > 20, "{kinds:?}");
    for (kind, width) in kinds {
        assert_eq!(kind.classes(width), levels(kind, width).len());
        for (level, (v, amount)) in levels(kind, width).into_iter().enumerate() {
            let found = class_of(kind, width, v, amount);
            assert_eq!(found, Some(level), "{kind:?} {width}: {v:#x}");
        }
    }
}

#[test]
fn a_value_has_its_class() {
    let shift = Kind::Shift('i');
    let sysm = Kind::Values(&[0, 3, 5]);
    let classes: [(Kind, usize, u32, u32, Option<usize>); 36] = [
        (Kind::Reg, 4, 0, 0, Some(0)),
        (Kind::Reg, 4, 7, 0, Some(7)),
        (Kind::Reg, 4, 8, 0, Some(8)),
        (Kind::Reg, 4, 12, 0, Some(12)),
        (Kind::Reg, 4, 13, 0, Some(13)),
        (Kind::Reg, 4, 14, 0, Some(14)),
        (Kind::Reg, 4, 15, 0, Some(15)),
        (Kind::Reg, 3, 7, 0, Some(7)),
        (Kind::Amount, 5, 31, 0, Some(0)),
        (Kind::Cond, 4, 13, 0, Some(13)),
        (Kind::Cond, 4, 14, 0, None),
        (shift, 2, 0, 0, Some(0)),
        (shift, 2, 0, 1, Some(1)),
        (shift, 2, 0, 2, None),
        (shift, 2, 3, 0, Some(12)),
        (shift, 2, 3, 31, Some(14)),
        (Kind::ModImm, 12, 0x0FF, 0, Some(1)),
        (Kind::ModImm, 12, 0x380, 0, Some(8)),
        (Kind::ModImm, 12, 0x300, 0, None),
        (Kind::ModImm, 12, 0x355, 0, Some(9)),
        (Kind::ModImm, 12, 0x400, 0, Some(10)),
        (Kind::Imm, 1, 0, 0, Some(0)),
        (Kind::Imm, 1, 1, 0, Some(1)),
        (Kind::Imm, 8, 0, 0, Some(0)),
        (Kind::Imm, 8, 0xFF, 0, Some(1)),
        (Kind::Imm, 8, 1, 0, Some(2)),
        (Kind::Imm, 8, 2, 0, None),
        (Kind::List, 8, 0x01, 0, Some(1)),
        (Kind::List, 8, 0xFF, 0, Some(0)),
        (Kind::List, 8, 0x41, 0, None),
        (Kind::List, 8, 0xAA, 0, Some(6)),
        (sysm, 8, 5, 0, Some(2)),
        (sysm, 8, 4, 0, None),
        (Kind::Mask, 4, 0b1000, 0, Some(7)),
        (Kind::Mask, 4, 0b0111, 0, Some(6)),
        (Kind::Mask, 4, 0, 0, None),
    ];
    for (kind, width, v, amount, class) in classes {
        let found = class_of(kind, width, v, amount);
        assert_eq!(found, class, "{kind:?} {v:#x} {amount}");
    }
}

#[test]
fn every_committed_word_of_the_inputs_classifies() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/inputs");
    let mut words = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let mut lines = text.lines();
        let class = lines.next().unwrap().split('|').nth(1).unwrap();
        if class == Class::Undefined.name() {
            continue;
        }
        let mut rules = BTreeMap::new();
        for line in lines {
            let mut fields = line.split('|');
            let id = fields.next().unwrap();
            let insn: Insn = fields.next().unwrap().parse().unwrap();
            let encoding = id.split_once(' ').unwrap().0;
            let (rule, choosers) = rules.entry(encoding).or_insert_with(|| {
                let rule = rule(class, encoding).unwrap();
                (rule, rule.choosers())
            });
            let classes = classify_fields(rule, choosers, insn.word());
            assert!(classes.iter().all(|c| !c.is_empty()), "{id}");
            words += 1;
        }
    }
    assert!(words > 10_000, "{words}");
}
