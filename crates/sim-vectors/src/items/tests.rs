use std::collections::BTreeMap;
use std::path::PathBuf;

use super::*;
use crate::cases::Class;
use crate::format::text::instruction;
use crate::plan::value;
use crate::rng::Rng;
use crate::rules::{RULES, Rule, rule};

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

/// A list drawn as another set has any registers, so it may be one register or all.
#[test]
fn a_value_classifies_to_the_class_it_was_drawn_in() {
    let mut rng = Rng::new(31);
    let kinds = kinds();
    assert!(kinds.len() > 20, "{kinds:?}");
    for (kind, width) in kinds {
        for class in 0..kind.classes(width) {
            for _ in 0..200 {
                let (v, amount) = value(&mut rng, kind, width, class);
                let expected = match (kind, class) {
                    (Kind::List, 2) if v.is_power_of_two() => 0,
                    (Kind::List, 2) if v == (1 << width) - 1 => 1,
                    _ => class,
                };
                let found = class_of(kind, width, v, amount.unwrap_or(0));
                assert_eq!(found, Some(expected), "{kind:?} {width} {class}: {v:#x}");
            }
        }
    }
}

#[test]
fn a_value_has_its_class() {
    let shift = Kind::Shift('i');
    let sysm = Kind::Values(&[0, 3, 5]);
    let classes: [(Kind, usize, u32, u32, Option<usize>); 33] = [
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
        (shift, 2, 3, 0, Some(6)),
        (shift, 2, 3, 31, Some(7)),
        (Kind::ModImm, 12, 0x0FF, 0, Some(0)),
        (Kind::ModImm, 12, 0x301, 0, Some(3)),
        (Kind::ModImm, 12, 0x300, 0, None),
        (Kind::ModImm, 12, 0x3FF, 0, Some(3)),
        (Kind::ModImm, 12, 0x400, 0, Some(4)),
        (Kind::Imm, 1, 0, 0, Some(0)),
        (Kind::Imm, 1, 1, 0, Some(1)),
        (Kind::Imm, 8, 0, 0, Some(0)),
        (Kind::Imm, 8, 0xFF, 0, Some(1)),
        (Kind::Imm, 8, 1, 0, Some(2)),
        (Kind::List, 8, 0x40, 0, Some(0)),
        (Kind::List, 8, 0xFF, 0, Some(1)),
        (Kind::List, 8, 0x41, 0, Some(2)),
        (sysm, 8, 5, 0, Some(2)),
        (sysm, 8, 4, 0, None),
        (Kind::Mask, 4, 0b1000, 0, Some(0)),
        (Kind::Mask, 4, 0b0111, 0, Some(3)),
        (Kind::Mask, 4, 0, 0, None),
    ];
    for (kind, width, v, amount, class) in classes {
        let found = class_of(kind, width, v, amount);
        assert_eq!(found, class, "{kind:?} {v:#x} {amount}");
    }
}

#[test]
fn every_committed_word_of_format_a_classifies() {
    let thumb = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/thumb");
    let mut words = 0;
    for entry in std::fs::read_dir(thumb).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|x| x != "txt") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let mut lines = text.lines();
        let class = lines.next().unwrap().split('|').nth(1).unwrap();
        if class == Class::Undefined.name() {
            continue;
        }
        let mut rules = BTreeMap::new();
        for line in lines {
            let (encoding, name, insn) = instruction(line).unwrap();
            let (rule, fields) = rules.entry(encoding).or_insert_with(|| {
                let rule = rule(class, encoding).unwrap();
                (rule, rule.fields())
            });
            let f = rule.fields_of(insn.word());
            assert!(classify_fields(fields, f).all(|c| c.is_some()), "{name}");
            words += 1;
        }
    }
    assert!(words > 10_000, "{words}");
}
