//! The hints: each names one encoding of the tables, and each part of a hint is read where the plan uses it.

use sim_arch_armv8m::descriptions::TABLES;

use super::*;
use crate::plan::Plan;
use crate::plan::typed::at;

/// The plan of `instruction`'s `encoding`.
fn plan(instruction: &str, encoding: &str) -> Plan {
    Plan::new(at(instruction, encoding))
}

/// Whether the tables have `instruction`'s `encoding`.
fn described(instruction: &str, encoding: &str) -> bool {
    let mut all = TABLES.instructions().iter();
    all.any(|i| i.name() == instruction && i.encodings().iter().any(|e| e.name() == encoding))
}

#[test]
fn each_hint_names_one_encoding_of_the_tables() {
    let names: Vec<(&str, &str)> = HINTS.iter().map(|h| (h.instruction, h.encoding)).collect();
    for &(instruction, encoding) in &names {
        assert!(described(instruction, encoding), "{instruction} {encoding}");
        let count = names
            .iter()
            .filter(|n| **n == (instruction, encoding))
            .count();
        assert_eq!(count, 1, "{instruction} {encoding}");
    }
    let plain = of("NOP", "T1");
    assert_eq!(plain.values, GENERAL);
    assert!(plain.chosen.is_none() && plain.fix.is_none() && plain.state.is_empty());
    assert_eq!(of("UDIV", "T1").values, DIVISION);
}

/// A hint's list and chosen values are its value column's levels, after the five edges.
#[test]
fn the_values_and_the_chosen_ones_are_the_value_columns() {
    for hint in HINTS.iter().filter(|h| h.chosen.is_some()) {
        let p = plan(hint.instruction, hint.encoding);
        let (field, picks) = hint.chosen.expect("the hint chose a field");
        let at = p.columns.iter().position(|c| *c == Column::Value(field));
        let name = format!("{} {}", hint.instruction, hint.encoding);
        let at = at.unwrap_or_else(|| panic!("{name}: no value column {field}"));
        assert_eq!(p.counts[at], 5 + hint.values.len() + picks.len(), "{name}");
        assert_eq!(
            p.level_name(at, 5 + hint.values.len()),
            format!("{field}:rel0")
        );
    }
}

/// Rs of a register-shifted register holds the amounts' edges and list; a copy of Rm has no value column.
#[test]
fn an_amount_has_its_edges_and_a_copy_no_column() {
    let p = plan("MOV, MOVS (register-shifted register)", "T2");
    let s = p
        .columns
        .iter()
        .position(|c| *c == Column::Value("Rs"))
        .expect("the column is in the plan");
    assert_eq!(p.counts[s], 5 + super::super::values::AMOUNT.len());
    assert_eq!(p.level_name(s, 3), "Rs:20");
    let clz = plan("CLZ", "T1");
    assert!(clz.columns.contains(&Column::Value("Rm")));
    assert!(!clz.columns.contains(&Column::Value("Rm2")));
}

/// SMLAD's corner is a triple it claims; MSR's writes are triples of `SYSm`, the value, and the state.
#[test]
fn a_corner_and_the_writes_are_triples() {
    let p = plan("SMLAD, SMLADX", "T1");
    let corners = p.corners();
    assert_eq!(corners.len(), 1);
    assert!(p.wanted().contains(&corners[0]));
    let msr = plan("MSR (register)", "T1");
    let triples = msr.state_triples();
    let states: Vec<Column> = triples.iter().map(|t| msr.columns[t.3]).collect();
    for c in [Column::Spsel, Column::Basepri, Column::Masks] {
        assert!(states.contains(&c), "{c:?}");
    }
    assert!(
        states
            .iter()
            .all(|c| [Column::Spsel, Column::Basepri, Column::Masks].contains(c))
    );
    assert_eq!(plan("MRS", "T1").state_triples(), []);
}

/// MSR's and CPS's state columns are the hint's besides the facts'; MSR's fix keeps a written value's levels to those
/// the cases hold.
#[test]
fn the_state_columns_and_the_fix_are_the_hints() {
    let msr = plan("MSR (register)", "T1");
    for c in [Column::Spsel, Column::Basepri, Column::Masks] {
        assert!(msr.columns.contains(&c), "{c:?}");
    }
    assert!(plan("CPS", "T1").columns.contains(&Column::Masks));
    let mut regs = [0xFFFF_FFFF; 16];
    let word = 0xF380_8814; // MSR CONTROL, R0.
    msr_value(msr.fields_of(word), &mut regs);
    assert_eq!(regs[0], !0b1100);
    assert_eq!(regs[1], 0xFFFF_FFFF);
}

/// MOV (immediate) T1's rows hold every condition; another encoding's none.
#[test]
fn only_the_conditions_encoding_has_their_rows() {
    let rows = |p: &Plan| p.others().iter().filter(|r| r.xpsr.is_some()).count();
    assert!(rows(&plan("MOV (immediate)", "T1")) > 200);
    assert_eq!(rows(&plan("ADD (immediate)", "T1")), 0);
}

/// A hint takes each of its parts, built at run time as [`HINTS`] at compile time.
#[test]
fn a_hint_takes_each_of_its_parts() {
    const PICKS: &[Pick] = &[|f| f.get("Rd")];
    let hint = h("X", "T9")
        .values(LANES)
        .chosen("Rd", PICKS)
        .corners(&[CANCELLED])
        .fix(msr_value)
        .amounts("Rs")
        .state(&[Column::Masks])
        .writes(&MSR_WRITES)
        .conditions();
    assert_eq!(
        (hint.instruction, hint.encoding, hint.values),
        ("X", "T9", LANES)
    );
    assert_eq!(hint.chosen.map(|(c, p)| (c, p.len())), Some(("Rd", 1)));
    assert_eq!(hint.corners, [CANCELLED]);
    assert!(hint.fix.is_some() && hint.conditions);
    assert_eq!(hint.amounts, Some("Rs"));
    assert_eq!(hint.state, [Column::Masks]);
    assert_eq!(hint.writes.map(|w| w.register), Some("SYSm"));
}

/// Writes take effect by a state only where the plan has both their columns and the special register's class is a
/// value: of MRS (no value written) and of a register field (its classes groups) none.
#[test]
fn writes_take_effect_only_of_a_value_and_its_register() {
    static OF_A_REGISTER: Writes = Writes {
        register: "Rd",
        value: "Rn",
        states: &[(&[0, 1], Column::Carry)],
    };
    static MSR_OF_MRS: Hint = h("MRS", "T1").writes(&MSR_WRITES);
    static OF_ADD: Hint = h("ADD (register)", "T3").writes(&OF_A_REGISTER);
    let mut mrs = plan("MRS", "T1");
    mrs.hint = &MSR_OF_MRS;
    assert_eq!(mrs.state_triples(), []);
    let mut add = plan("ADD (register)", "T3");
    add.hint = &OF_ADD;
    assert_eq!(add.state_triples(), []);
}

/// A hint takes its UNPREDICTABLE cases, built at run time as [`HINTS`] at compile time; PLD, PLDW (register) T1 names
/// Preload, another encoding none.
#[test]
fn a_hint_takes_its_unpredictable_cases() {
    let hint = h("X", "T9").cases(&[(Unpredictable::Preload, "preload")]);
    assert_eq!(hint.cases, [(Unpredictable::Preload, "preload")]);
    assert_eq!(of("PLD, PLDW (register)", "T1").cases, hint.cases);
    assert_eq!(of("PLD, PLDW (immediate)", "T1").cases, []);
}
