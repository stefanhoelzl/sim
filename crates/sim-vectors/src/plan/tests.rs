//! The tests of an encoding's plan: its columns, the rows that show every pair, the rows of the triples, the other
//! rows, and the cases calculated from a row.

use super::*;
use crate::cases::condition_passed;
use crate::format::{SPSEL, State, Vector, VectorFile};
use crate::items::pairs;
use crate::oracle::layout;
use crate::rules::rule;
use std::collections::BTreeMap;

/// The plan of `instruction`'s `encoding`.
fn plan(instruction: &str, encoding: &str) -> Plan<'static> {
    let (class, e) = place(instruction, encoding);
    Plan::new(class, e, rule(instruction, encoding).unwrap())
}

/// The columns of the plan of `instruction`'s `encoding`, without its words.
fn columns_of(instruction: &str, encoding: &str) -> Plan<'static> {
    let (class, e) = place(instruction, encoding);
    Plan::columns(class, e, rule(instruction, encoding).unwrap())
}

/// The class of `instruction`, and the number of its `encoding`.
fn place(instruction: &str, encoding: &str) -> (Class, usize) {
    let class = Class::all()
        .into_iter()
        .find(|c| c.name() == instruction)
        .unwrap();
    let e = class
        .encodings()
        .iter()
        .position(|n| *n == encoding)
        .unwrap();
    (class, e)
}

// Encodings of every kind of column: three and four registers, a shift without and with a destination and S, a
// modified immediate, a register read through the rule's mark, a load, a store with writeback, a dual load, a
// store-exclusive, a condition, IT, MSR, CPS, and one without a field.
sim_test_support::test_each!(check; [
    cmp_register_t3 = ("CMP (register)", "T3"),
    mvn_register_t2 = ("MVN (register)", "T2"),
    add_immediate_t3 = ("ADD (immediate)", "T3"),
    udiv_t1 = ("UDIV", "T1"),
    mla_t1 = ("MLA", "T1"),
    smlal_t1 = ("SMLAL", "T1"),
    mov_register_shifted_register_t2 = ("MOV, MOVS (register-shifted register)", "T2"),
    ldr_register_t2 = ("LDR (register)", "T2"),
    str_immediate_t4 = ("STR (immediate)", "T4"),
    ldrd_literal_t1 = ("LDRD (literal)", "T1"),
    strex_t1 = ("STREX", "T1"),
    b_t1 = ("B", "T1"),
    it_t1 = ("IT", "T1"),
    msr_register_t1 = ("MSR (register)", "T1"),
    cps_t1 = ("CPS", "T1"),
    nop_t1 = ("NOP", "T1"),
    add_register_t2 = ("ADD (register)", "T2"),
]; [
    every_pair_is_shown_by_a_row_that_stands_or_named =
        crate::plan::tests::every_pair_is_shown_by_a_row_that_stands_or_named,
    a_rows_word_classifies_to_its_levels = crate::plan::tests::a_rows_word_classifies_to_its_levels,
    each_rows_word_is_its_encodings_and_stands_where_the_row_is =
        crate::plan::tests::each_rows_word_is_its_encodings_and_stands_where_the_row_is,
]);

/// The rule `rule` of the plan of `instruction`'s `encoding`.
fn check((instruction, encoding): (&str, &str), rule: fn(&str, &str)) {
    rule(instruction, encoding);
}

#[test]
fn registers_are_single_values_and_each_operand_has_a_value_column() {
    let p = columns_of("ADD (register)", "T3");
    let columns: Vec<(Column, usize)> = p
        .columns
        .iter()
        .copied()
        .zip(p.counts().iter().copied())
        .collect();
    assert_eq!(
        columns,
        [
            (Column::Field('S'), 2),
            (Column::Field('n'), 16),
            (Column::Field('d'), 16),
            (Column::Field('y'), 8),
            (Column::Field('m'), 16),
            (Column::Value('n'), 8),
            (Column::Value('m'), 8),
            (Column::Carry, 2),
        ]
    );
    let load = columns_of("LDR (register)", "T2");
    assert!(load.columns.contains(&Column::Memory));
    // A base and an index hold addresses, no values.
    assert!(!load.columns.iter().any(|c| matches!(c, Column::Value(_))));
    assert!(columns_of("B", "T1").columns.contains(&Column::Flags));
    assert!(columns_of("STREX", "T1").columns.contains(&Column::Monitor));
    assert!(
        columns_of("CPS", "T1")
            .columns
            .contains(&Column::Unprivileged)
    );
    assert_eq!(columns_of("NOP", "T1").counts(), [2]);
}

/// An Rdn field is read: its value has a column.
#[test]
fn a_read_destination_has_a_value_column() {
    let p = columns_of("ADD (register)", "T2");
    assert!(p.columns.contains(&Column::Value('d')), "{:?}", p.columns);
    let mla = columns_of("MLA", "T1");
    for c in ['n', 'm', 'a'] {
        assert!(mla.columns.contains(&Column::Value(c)), "{c}");
    }
    assert!(!mla.columns.contains(&Column::Value('d')));
}

/// Every pair of every two columns is shown by a row that stands, or named with its reason, and no named pair has a
/// word that shows it.
fn every_pair_is_shown_by_a_row_that_stands_or_named(instruction: &str, encoding: &str) {
    let p = plan(instruction, encoding);
    let design = p.design();
    let mut shown = BTreeSet::new();
    for row in &design.rows {
        let pairs = p
            .shows(row)
            .unwrap_or_else(|| panic!("{instruction} {}", row.name));
        shown.extend(pairs);
    }
    let named: BTreeSet<Pair> = design.left.iter().map(|(pair, _)| *pair).collect();
    assert!(shown.is_disjoint(&named), "{instruction} {encoding}");
    let all: BTreeSet<Pair> = if p.counts().len() < 2 {
        (0..p.counts()[0]).map(|l| (0, l, 0, l)).collect()
    } else {
        pairs(p.counts()).collect()
    };
    let both: BTreeSet<Pair> = shown.union(&named).copied().collect();
    assert_eq!(both, all, "{instruction} {encoding}");
    for (pair, reason) in &design.left {
        assert_ne!(*reason, "");
        assert!(
            !p.can_show(*pair),
            "{instruction} {encoding} {pair:?} named but shown"
        );
    }
}

/// A pair with a column every word shows (the carry, the monitor) can be shown where the other level can; two such
/// columns where any word stands; a named pair has its reason: no word, or no register for the value.
#[test]
fn what_can_be_shown_and_why_not() {
    let col = |p: &Plan<'_>, c: Column| p.columns.iter().position(|x| *x == c).unwrap();
    let udiv = plan("UDIV", "T1");
    let (d, n, carry) = (
        col(&udiv, Column::Field('d')),
        col(&udiv, Column::Field('n')),
        col(&udiv, Column::Carry),
    );
    assert!(udiv.can_show((d, 3, carry, 1)));
    assert!(!udiv.can_show((d, 15, carry, 1)));
    assert_eq!(udiv.why((d, 15, n, 3)), "no word the rules let stand");
    let strex = plan("STREX", "T1");
    assert!(strex.can_show((
        col(&strex, Column::Carry),
        1,
        col(&strex, Column::Monitor),
        1
    )));
    assert!(plan("NOP", "T1").can_show((0, 1, 0, 1)));
}

/// SP's value holds no level, a write of SP only its levels that are multiples of 4: named with the reason "no
/// register".
#[test]
fn a_value_in_sp_or_written_to_it_can_be_shown_only_where_held() {
    let col = |p: &Plan<'_>, c: Column| p.columns.iter().position(|x| *x == c).unwrap();
    let mov = plan("MOV (register)", "T1");
    let (m, value) = (col(&mov, Column::Field('m')), col(&mov, Column::Value('m')));
    assert!(!mov.can_show((m, 13, value, 0)));
    // A write of SP keeps the edge 0 and changes the edge 1.
    let d = col(&mov, Column::Field('d'));
    assert!(mov.can_show((d, 13, value, 0)));
    assert!(!mov.can_show((d, 13, value, 1)));
    assert_eq!(mov.why((m, 13, value, 0)), "no register holds the value");
    let named = mov.design().left;
    assert!(
        named.contains(&((m, 13, value, 0), "no register holds the value")),
        "{named:?}"
    );
}

/// Every shift type stands with an amount of 0 and with another, whatever the other fields: no pair of the shift's
/// column is named (its words classify back, an amount included).
#[test]
fn every_shift_stands_with_and_without_an_amount() {
    let p = plan("CMP (register)", "T3");
    let y = p
        .columns
        .iter()
        .position(|c| *c == Column::Field('y'))
        .unwrap();
    let design = p.design();
    let named: Vec<_> = design
        .left
        .iter()
        .filter(|((a, _, b, _), _)| *a == y || *b == y)
        .collect();
    let levels: BTreeSet<usize> = design.rows.iter().map(|r| r.levels[y]).collect();
    assert_eq!(levels, (0..8).collect());
    assert!(named.iter().all(|((a, la, b, lb), _)| {
        let other = if *a == y { (*b, *lb) } else { (*a, *la) };
        matches!(p.columns[other.0], Column::Field('d' | 'n' | 'm' | 'S'))
    }));
}

/// UDIV with a register SP or PC is UNPREDICTABLE: its pairs with Rd 15 are named, and a pair with Rd 3 only where
/// the other register is SP or PC.
#[test]
fn a_pair_the_rules_forbid_is_named() {
    let p = plan("UDIV", "T1");
    let d = p
        .columns
        .iter()
        .position(|c| *c == Column::Field('d'))
        .unwrap();
    let left = p.design().left;
    assert!(
        left.iter()
            .any(|((a, x, b, y), _)| (*a == d && *x == 15) || (*b == d && *y == 15))
    );
    for &((a, x, b, y), _) in &left {
        let other = match (a == d && x == 3, b == d && y == 3) {
            (true, _) => (b, y),
            (_, true) => (a, x),
            _ => continue,
        };
        let field = matches!(p.columns[other.0], Column::Field(_));
        assert!(field && matches!(other.1, 13 | 15), "{other:?}");
    }
}

/// A row's word has the row's levels: the classifier gives them back.
fn a_rows_word_classifies_to_its_levels(instruction: &str, encoding: &str) {
    let p = plan(instruction, encoding);
    let rule = rule(instruction, encoding).unwrap();
    // Each field column's place among the rule's fields.
    let fields: Vec<(usize, usize)> = p
        .columns
        .iter()
        .enumerate()
        .filter_map(|(i, column)| match column {
            Column::Field(letter) => Some((i, rule.fields().iter().position(|f| f.0 == *letter)?)),
            _ => None,
        })
        .collect();
    for row in p.design().rows {
        let word = rule.fields_of(p.word(&row).unwrap().word());
        let classes: Vec<Option<usize>> = classify_fields(&rule.fields(), word).collect();
        for &(i, f) in &fields {
            assert_eq!(
                classes[f],
                Some(row.levels[i]),
                "{instruction} {}",
                row.name
            );
        }
    }
}

#[test]
fn the_rows_and_their_cases_are_the_same_every_time() {
    let (a, b) = (plan("UDIV", "T1"), plan("UDIV", "T1"));
    let names = |p: &Plan<'_>| {
        p.design()
            .rows
            .iter()
            .map(|r| r.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&a), names(&b));
    for row in a.design().rows.iter().take(20) {
        assert_eq!(
            a.case(row, 0).map(|p| p.case),
            b.case(row, 0).map(|p| p.case)
        );
        assert_ne!(
            a.case(row, 0).map(|p| p.case.state),
            a.case(row, 1).map(|p| p.case.state)
        );
    }
}

/// An edge level is the value its register holds; the irregular levels differ.
#[test]
fn a_value_columns_edge_is_held_by_its_register() {
    let p = plan("UDIV", "T1");
    // The names of the levels: an edge's value, an irregular level's number from the last, so that an edge more
    // leaves the irregular names.
    let value_n = p
        .columns
        .iter()
        .position(|c| *c == Column::Value('n'))
        .unwrap();
    let names: Vec<String> = (0..8).map(|l| p.level_name(value_n, l)).collect();
    assert_eq!(
        names,
        [
            "n:0",
            "n:1",
            "n:7fffffff",
            "n:80000000",
            "n:ffffffff",
            "n:~3",
            "n:~2",
            "n:~1"
        ]
    );
    let m = p
        .columns
        .iter()
        .position(|c| *c == Column::Value('m'))
        .unwrap();
    let mut held = BTreeSet::new();
    for row in p.design().rows {
        let prepared = p.case(&row, 0).unwrap();
        let f = p.rule().fields_of(prepared.case.insn.word());
        let r = f.get('m') as usize;
        if r < 13 && f.get('n') as usize != r {
            held.insert((row.levels[m], prepared.case.state.regs[r]));
        }
    }
    // 0, 1, the largest, the smallest, -1.
    for (level, edge) in [
        (0, 0),
        (1, 1),
        (2, 0x7FFF_FFFF),
        (3, 0x8000_0000),
        (4, 0xFFFF_FFFF),
    ] {
        assert!(
            held.contains(&(level, edge)),
            "{level} {edge:#x}: {held:x?}"
        );
    }
}

/// The amount of a shift by a register has edges of its own.
#[test]
fn a_shift_amounts_edges_are_its_own() {
    let p = plan("MOV, MOVS (register-shifted register)", "T2");
    let s = p
        .columns
        .iter()
        .position(|c| *c == Column::Value('s'))
        .unwrap();
    let (mut amounts, mut irregular_values, mut high_amounts) = (BTreeSet::new(), 0, 0);
    for row in p.design().rows {
        let prepared = p.case(&row, 0).unwrap();
        let f = p.rule().fields_of(prepared.case.insn.word());
        let regs = prepared.case.state.regs;
        let (amount, value) = (regs[f.get('s') as usize], regs[f.get('m') as usize]);
        if f.get('s') == f.get('m') {
            continue;
        }
        // A value's irregular level keeps its register's hash: any byte.
        let m = p
            .columns
            .iter()
            .position(|c| *c == Column::Value('m'))
            .unwrap();
        if row.levels[m] >= 5 {
            irregular_values += usize::from(value & 0xFF >= 40);
        }
        if row.levels[s] < 5 {
            amounts.insert(amount);
            continue;
        }
        // An irregular amount: a byte below 40 under random bits, which shifts of 32 and more and of less both have.
        assert!(amount & 0xFF < 40, "{} {amount:#x}", row.name);
        high_amounts += usize::from(amount > 0xFF);
    }
    let expected: BTreeSet<u32> = [0, 1, 31, 32, 33].into();
    assert!(expected.is_subset(&amounts), "{amounts:?}");
    // A value's irregular level keeps its register's hash: any byte.
    assert!(irregular_values > 0 && high_amounts > 0);
}

/// Every operation level with every two operands' edges: wanted, then shown by a row or named.
#[test]
fn the_triples_of_an_operation_are_shown_or_named() {
    for (instruction, encoding) in [
        ("MOV, MOVS (register-shifted register)", "T2"),
        ("CMP (register)", "T3"),
    ] {
        let p = plan(instruction, encoding);
        let rows = p.design().rows;
        let wanted = p.wanted();
        assert!(!wanted.is_empty(), "{instruction}");
        let triples = p.triples(&rows);
        let mut shown: BTreeSet<Triple> = BTreeSet::new();
        for row in rows.iter().chain(&triples.rows) {
            shown.extend(p.triples_of(row));
        }
        let named: BTreeSet<Triple> = triples.left.iter().map(|t| t.0).collect();
        let both: BTreeSet<Triple> = shown.intersection(&wanted).copied().chain(named).collect();
        assert_eq!(both, wanted, "{instruction}");
        assert!(triples.rows.iter().all(|r| r.name.starts_with('e')));
    }
}

/// A shift by a register of 32 with bit 31 set: the triple of LSR, the value's edge, and the amount 32 has a row.
#[test]
fn lsr_by_32_of_the_smallest_has_a_row() {
    let p = plan("MOV, MOVS (register-shifted register)", "T2");
    let rows = p.design().rows;
    let triples = p.triples(&rows);
    let found = rows.iter().chain(&triples.rows).any(|row| {
        let Some(prepared) = p.case(row, 0) else {
            return false;
        };
        let f = p.rule().fields_of(prepared.case.insn.word());
        let regs = prepared.case.state.regs;
        f.get('y') == 1
            && regs[f.get('m') as usize] == 0x8000_0000
            && regs[f.get('s') as usize] == 32
    });
    assert!(found);
}

/// An access that must be aligned has an aligned base, and three rows of offsets 1 to 3.
#[test]
fn an_aligned_access_has_three_rows_of_offsets() {
    // A ruling's UNALIGNED, and a monitor's access, which faults unaligned on both oracles.
    for (instruction, encoding) in [("LDA", "T1"), ("LDREX", "T1")] {
        let p = plan(instruction, encoding);
        for row in p.design().rows.iter().take(50) {
            let prepared = p.case(row, 0).unwrap();
            let f = p.rule().fields_of(prepared.case.insn.word());
            let n = f.get('n') as usize;
            if n < 13 {
                assert_eq!(prepared.case.state.regs[n] % 4, 0, "{}", row.name);
            }
        }
        let others = p.others();
        for offset in 1..4 {
            let row = others
                .iter()
                .find(|r| r.name == format!("unaligned{offset}"))
                .unwrap();
            let prepared = p.case(row, 0).unwrap();
            let f = p.rule().fields_of(prepared.case.insn.word());
            assert_eq!(prepared.case.state.regs[f.get('n') as usize] % 4, offset);
        }
    }
    assert!(
        !plan("CMP (register)", "T3")
            .others()
            .iter()
            .any(|r| r.name.starts_with("unaligned"))
    );
}

/// A base that is its own index holds the address divided by 1 + 2^shift: the address is in the data window.
#[test]
fn a_base_that_is_its_own_index_addresses_the_data_window() {
    let p = plan("LDR (register)", "T2");
    let mut seen = 0;
    for row in p.design().rows {
        let prepared = p.case(&row, 0).unwrap();
        let f = p.rule().fields_of(prepared.case.insn.word());
        let (n, m) = (f.get('n') as usize, f.get('m') as usize);
        if n == m && n < 13 {
            let base = prepared.case.state.regs[n];
            let address = base.wrapping_add(base << f.get('i'));
            let window = crate::oracle::layout::DATA
                ..crate::oracle::layout::DATA + crate::oracle::layout::DATA_SIZE;
            assert!(window.contains(&address), "{}: {address:#x}", row.name);
            seen += 1;
        }
    }
    assert!(seen > 0);
}

/// A value masked to a multiple of 4 only where the word writes SP, MSP, or PSP.
#[test]
fn a_value_is_masked_only_where_the_word_writes_sp() {
    let p = plan("MOV (register)", "T1");
    let (mut sp, mut other) = (0, 0);
    for row in p.design().rows {
        let prepared = p.case(&row, 0).unwrap();
        let f = p.rule().fields_of(prepared.case.insn.word());
        let m = f.get('m') as usize;
        if m >= 13 {
            continue;
        }
        let value = prepared.case.state.regs[m];
        if f.get('d') == 13 {
            assert_eq!(value % 4, 0, "{}", row.name);
            sp += 1;
        } else {
            other += usize::from(!value.is_multiple_of(4));
        }
    }
    assert!(sp > 0 && other > 0, "{sp} {other}");
    let msr = plan("MSR (register)", "T1");
    for row in msr.design().rows {
        let prepared = msr.case(&row, 0).unwrap();
        let f = msr.rule().fields_of(prepared.case.insn.word());
        if matches!(f.get('x'), 8 | 9) && f.get('n') < 13 {
            assert_eq!(
                prepared.case.state.regs[f.get('n') as usize] % 4,
                0,
                "{}",
                row.name
            );
        }
    }
}

/// Four vectors in IT blocks: executed and skipped, last and not last.
#[test]
fn an_encoding_has_four_rows_in_it_blocks() {
    let p = plan("UDIV", "T1");
    let others = p.others();
    for (name, last, executes) in [
        ("it-run-last", true, true),
        ("it-skip-last", true, false),
        ("it-run-inner", false, true),
        ("it-skip-inner", false, false),
    ] {
        let row = others.iter().find(|r| r.name == name).unwrap();
        let prepared = p.case(row, 0).unwrap();
        let xpsr = prepared.case.state.xpsr;
        assert_eq!(condition_passed(xpsr), executes, "{name}");
        let it = (xpsr >> 25 & 3) | (xpsr >> 10 & 0x3F) << 2;
        assert_eq!(it & 0xF == 8, last, "{name} {it:#x}");
    }
}

/// MOV (immediate) T1: each condition with each NZCV, and every ITSTATE an IT instruction makes, passed and failed.
#[test]
fn mov_immediate_has_every_condition_and_itstate() {
    let p = plan("MOV (immediate)", "T1");
    let mut states = BTreeSet::new();
    for row in p
        .others()
        .iter()
        .filter(|r| r.name.starts_with("it") && r.xpsr.is_some())
    {
        let prepared = p.case(row, 0).unwrap();
        let x = prepared.case.state.xpsr;
        states.insert((
            (x >> 25 & 3) | (x >> 10 & 0x3F) << 2,
            x >> 28,
            condition_passed(x),
        ));
    }
    for cond in 0..15 {
        for nzcv in 0..16 {
            assert!(
                states.contains(&(cond << 4 | 8, nzcv, true))
                    || states.contains(&(cond << 4 | 8, nzcv, false))
            );
        }
    }
    for it in (0..0xF0).filter(|it| it & 0xF != 0 && it >> 4 < 14) {
        assert!(states.iter().any(|s| s.0 == it && s.2), "{it:#x} passed");
        assert!(states.iter().any(|s| s.0 == it && !s.2), "{it:#x} failed");
    }
    assert!(plan("UDIV", "T1").others().iter().all(|r| r.xpsr.is_none()));
}

/// The cases of `p`'s design rows and other rows, each at the attempts 0 to 7.
fn cases(p: &Plan<'_>) -> Vec<Case> {
    let rows: Vec<Row> = p.design().rows.into_iter().chain(p.others()).collect();
    let attempts = rows.iter().flat_map(|row| (0..8).map(move |a| (row, a)));
    attempts
        .filter_map(|(row, a)| Some(p.case(row, a)?.case))
        .collect()
}

/// A modified immediate's byte of the forms 00XY00XY and the others is never 0, which is UNPREDICTABLE [DDI0553 rB.z
/// §E2.1.399 p.2078]; a rotated byte has every rotation from 8 to 31.
#[test]
fn a_modified_immediate_has_its_forms_with_a_byte_not_0_and_every_rotation() {
    let mut rng = Rng::new(13);
    for form in 0..4 {
        for _ in 0..200 {
            let (v, _) = value(&mut rng, Kind::ModImm, 12, form);
            assert_eq!(v >> 8, u32::try_from(form).unwrap(), "{v:#x}");
            assert_ne!(v & 0xFF, 0, "{v:#x}");
        }
    }
    let rotations: BTreeSet<u32> = (0..2000)
        .map(|_| value(&mut rng, Kind::ModImm, 12, 4).0 >> 7)
        .collect();
    assert_eq!(rotations, (8..32).collect());
    assert_eq!([0, 1].map(|c| value(&mut rng, Kind::Imm, 5, c).0), [0, 31]);
    assert!((0..50).all(|_| (1..31).contains(&value(&mut rng, Kind::Imm, 5, 2).0)));
}

/// A branch starts at both alignments of a halfword and goes to the code window, with the Thumb bit and without.
#[test]
fn a_branch_starts_at_any_halfword_and_goes_to_the_code_window_with_either_thumb_bit() {
    let p = plan("BX, BXNS", "T1");
    let code = layout::CODE..layout::CODE + layout::CODE_SIZE;
    let (mut pcs, mut targets) = (BTreeSet::new(), BTreeSet::new());
    for case in cases(&p) {
        let m = p.rule().fields_of(case.insn.word()).get('m') as usize;
        if m < 13 || m == 14 {
            let target = case.state.regs[m];
            assert!(code.contains(&target), "{target:#x}");
            targets.insert(target);
        }
        pcs.insert(case.state.regs[15]);
    }
    assert!(
        pcs.len() > 50 && targets.len() > 50,
        "{} {}",
        pcs.len(),
        targets.len()
    );
    for alignment in [0, 2] {
        assert!(pcs.iter().any(|pc| pc % 4 == alignment), "{alignment}");
    }
    let thumb = targets.iter().filter(|t| *t & 1 == 1).count();
    // The Thumb bit 7 times in 8; targets over the whole window.
    assert!(
        (targets.len() / 2..targets.len()).contains(&thumb),
        "{thumb} of {}",
        targets.len()
    );
    assert!(
        targets
            .iter()
            .any(|&t| t >= layout::CODE + layout::CODE_SIZE / 2)
    );
}

/// A store-exclusive's monitor is its own address and size where its column says so; a load-exclusive's and
/// CLREX's anywhere in the data window, aligned to its size, or open.
#[test]
fn a_monitor_is_the_stores_own_or_anywhere_aligned_or_open() {
    let data = layout::DATA..layout::DATA + layout::DATA_SIZE;
    for (instruction, size) in [
        ("STREX", Some(4)),
        ("STLEXH", Some(2)),
        ("LDREX", None),
        ("CLREX", None),
    ] {
        let p = plan(instruction, "T1");
        let (mut set, mut open) = (0, 0);
        for case in cases(&p) {
            let Some(m) = case.state.exclusive else {
                open += 1;
                continue;
            };
            set += 1;
            assert!(
                m.addr.is_multiple_of(u32::from(m.size)),
                "{instruction} {m:?}"
            );
            match size {
                Some(size) => assert_eq!(
                    (m.addr, m.size),
                    (store_address(&p, &case), size),
                    "{instruction}"
                ),
                None => assert!(data.contains(&m.addr), "{instruction} {m:?}"),
            }
        }
        assert!(set > 10 && open > 10, "{instruction}: {set} {open}");
    }
}

/// The operation columns: a shift's type, a selector, one bit, and the carry of ADC and SBC; none of a division.
#[test]
fn the_operations_are_the_columns_that_choose_the_operation() {
    let ops = |instruction: &str, encoding: &str| {
        let p = columns_of(instruction, encoding);
        p.operations()
            .into_iter()
            .map(|c| p.columns[c])
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ops("MOV, MOVS (register-shifted register)", "T2"),
        [Column::Field('y'), Column::Field('S')]
    );
    assert_eq!(
        ops("ADC (register)", "T2"),
        [Column::Field('S'), Column::Field('y'), Column::Carry]
    );
    assert_eq!(
        ops("ADD (register)", "T3"),
        [Column::Field('S'), Column::Field('y')]
    );
    assert_eq!(ops("UDIV", "T1"), []);
}

/// The carry column is the xPSR's C, the flags column a condition's NZCV; the other bits are the hash's.
#[test]
fn the_carry_and_the_flags_are_their_columns() {
    for (instruction, encoding, column, shift, mask) in [
        ("UDIV", "T1", Column::Carry, 29, 1),
        ("B", "T1", Column::Flags, 28, 0xF),
    ] {
        let p = plan(instruction, encoding);
        let at = p.columns.iter().position(|c| *c == column).unwrap();
        let mut others = BTreeSet::new();
        for row in p.design().rows {
            let x = p.case(&row, 0).unwrap().case.state.xpsr;
            assert_eq!(
                x >> shift & mask,
                u32::try_from(row.levels[at]).unwrap(),
                "{instruction} {}",
                row.name
            );
            others.insert(x & 0x080F_0000);
        }
        assert!(others.len() > 4, "{instruction}: Q and GE drawn");
    }
}

/// A store-exclusive's monitor is set exactly where its column's level is 1 and the address is aligned to the size.
#[test]
fn a_store_exclusives_monitor_follows_its_column() {
    let p = plan("STLEXH", "T1");
    let at = p
        .columns
        .iter()
        .position(|c| *c == Column::Monitor)
        .unwrap();
    for row in p.design().rows {
        let case = p.case(&row, 0).unwrap().case;
        let aligned = store_address(&p, &case).is_multiple_of(2);
        let expected = row.levels[at] == 1 && aligned;
        assert_eq!(case.state.exclusive.is_some(), expected, "{}", row.name);
    }
}

/// The address a store-exclusive's case stores to: Rn, plus STREX's offset in words.
fn store_address(p: &Plan<'_>, case: &Case) -> u32 {
    let f = p.rule().fields_of(case.insn.word());
    let offset = if p.rule().instruction == "STREX" {
        f.get('i') * 4
    } else {
        0
    };
    case.state.regs[f.get('n') as usize].wrapping_add(offset)
}

/// ITSTATE is one an IT instruction makes [DDI0553 rB.z §C1.3.2 p.462]: the end mark of its place, a base condition of 0
/// to 6, or AL alone, last.
#[test]
fn itstate_takes_only_the_values_an_it_instruction_produces() {
    for (instruction, encoding) in [
        ("UDIV", "T1"),
        ("MOV (immediate)", "T1"),
        ("CMP (register)", "T3"),
    ] {
        let p = plan(instruction, encoding);
        for row in p
            .others()
            .iter()
            .filter(|r| r.position != Position::Outside)
        {
            let Position::Left(n) = row.position else {
                continue;
            };
            let x = p.case(row, 0).unwrap().case.state.xpsr;
            let it = (x >> 25 & 3) | (x >> 10 & 0x3F) << 2;
            let mark = 1 << (4 - u32::from(n));
            assert_eq!(
                it & (2 * mark - 1),
                mark,
                "{} {it:#x}: the end mark",
                row.name
            );
            assert!(it >> 5 < 7 || it == 0xE8 && n == 1, "{} {it:#x}", row.name);
        }
    }
}

/// PRIMASK and FAULTMASK 0, which the run sets only where a case completes; BASEPRI with 4 priority bits; CONTROL's
/// nPRIV and SPSEL; both stack pointers multiples of 4 in the stack window, R13 the selected one; IPSR 0, T 1.
#[test]
fn the_special_registers_are_drawn_within_what_this_isa_keeps() {
    let mut seen = (BTreeSet::new(), BTreeSet::new());
    for case in cases(&plan("UDIV", "T1")) {
        let s = &case.state;
        assert!(s.primask == 0 && s.faultmask == 0 && s.control < 4);
        assert_eq!(s.basepri & !0xF0, 0, "{:#x}", s.basepri);
        for sp in [s.msp, s.psp] {
            assert!(
                sp.is_multiple_of(4) && (layout::STACK..layout::STACK_TOP).contains(&sp),
                "{sp:#x}"
            );
        }
        assert_eq!(
            s.regs[13],
            if s.control & SPSEL == 0 { s.msp } else { s.psp }
        );
        assert_eq!((s.xpsr & 0x1FF, s.xpsr >> 24 & 1), (0, 1));
        seen.0.insert(s.basepri);
        seen.1.insert(s.control);
    }
    assert_eq!((seen.0.len(), seen.1.len()), (16, 4));
}

/// The pc is a halfword of the code window, a word where the rule says (LDRD (literal)).
#[test]
fn the_pc_is_a_halfword_of_the_code_window_and_a_word_where_the_rule_says() {
    for (instruction, encoding, word) in [("UDIV", "T1", false), ("LDRD (literal)", "T1", true)] {
        let p = plan(instruction, encoding);
        let (mut halfwords, mut words) = (0, 0);
        for case in cases(&p) {
            let pc = case.state.regs[15];
            assert!((layout::CODE..layout::CODE + layout::CODE_SIZE - 4).contains(&pc));
            let aligned = (p.rule().roles.pc_aligned)(p.rule().fields_of(case.insn.word()));
            words += usize::from(aligned);
            assert!(
                pc.is_multiple_of(if aligned { 4 } else { 2 }),
                "{instruction} {pc:#x}"
            );
            halfwords += usize::from(!pc.is_multiple_of(4));
        }
        // An LDRD (literal) word of P 0 and W 0 is none: it may stand at a halfword.
        assert!(
            halfwords > 0 && (words > 0) == word,
            "{instruction} {halfwords} {words}"
        );
    }
}

/// A pc write stands only last in an IT block, a compare anywhere.
#[test]
fn a_pc_write_stands_only_last_in_an_it_block_and_a_compare_anywhere() {
    let names = |p: &Plan<'_>| p.others().into_iter().map(|r| r.name).collect::<Vec<_>>();
    assert_eq!(
        names(&plan("BX, BXNS", "T1")),
        ["it-run-last", "it-skip-last"]
    );
    for encoding in ["T1", "T2"] {
        let tst = names(&plan("TST (register)", encoding));
        assert_eq!(
            tst,
            [
                "it-run-last",
                "it-skip-last",
                "it-run-inner",
                "it-skip-inner"
            ],
            "{encoding}"
        );
    }
}

/// A word of a later choice and words whose irregular field isn't the first, pinned as the committed files' are: UBFX's
/// first tuple whose first choice doesn't stand (lsb + width over 31), and shifted registers of cmp-register.txt.
#[test]
fn the_later_choices_and_fields_never_change() {
    let p = plan("UBFX", "T1");
    let slots = p.slots();
    let levels = [0, 2, 0, 2];
    assert_eq!(p.choice(&slots, &levels, p.seed(&levels, 0)), None);
    assert_eq!(p.standing.get(&levels), Some(Insn::Wide(0xF3C0, 0x1088)));
    let first = p.standing.find_map(|l, _| {
        p.choice(&slots, l, p.seed(l, 0))
            .is_none()
            .then(|| l.to_vec())
    });
    assert_eq!(first, Some(levels.to_vec()));
    let p = plan("CMP (register)", "T3");
    let rows = p.design().rows;
    for (name, word) in [
        ("001", Insn::Wide(0xEBB0, 0x7FC2)),
        ("002", Insn::Wide(0xEBB0, 0x0F14)),
        ("003", Insn::Wide(0xEBB0, 0x0F56)),
        ("005", Insn::Wide(0xEBB0, 0x0F6A)),
    ] {
        let row = rows.iter().find(|r| r.name == name).unwrap();
        assert_eq!(p.word(row), Some(word), "{name}");
    }
}

/// The columns every word shows (the carry, the flags, the monitor, the privilege) come after the others, as
/// [`Plan::can_show`] has it.
#[test]
fn the_columns_every_word_shows_come_last() {
    for (instruction, encoding) in [
        ("ADC (register)", "T2"),
        ("STREX", "T1"),
        ("MSR (register)", "T1"),
        ("MOV (immediate)", "T1"),
    ] {
        let p = columns_of(instruction, encoding);
        let every: Vec<bool> = (0..p.columns.len())
            .map(|c| p.shown(c, 0).is_empty())
            .collect();
        let first = every.iter().position(|&e| e).unwrap();
        assert!(
            every[first..].iter().all(|&e| e),
            "{instruction} {:?}",
            p.columns
        );
    }
}

/// A base that is TBB's or TBH's own index holds the table's address divided by 1 + 2^H.
#[test]
fn a_table_branchs_base_that_is_its_own_index_addresses_the_data_window() {
    let p = plan("TBB, TBH", "T1");
    let mut seen = 0;
    for row in p.design().rows {
        let prepared = p.case(&row, 0).unwrap();
        let f = p.rule().fields_of(prepared.case.insn.word());
        let (n, m) = (f.get('n') as usize, f.get('m') as usize);
        if n == m && n < 13 {
            let base = prepared.case.state.regs[n];
            let address = base.wrapping_add(base << f.get('H'));
            let window = layout::DATA..layout::DATA + layout::DATA_SIZE;
            assert!(window.contains(&address), "{}: {address:#x}", row.name);
            seen += 1;
        }
    }
    assert!(seen > 0);
}

/// A row shows a value's edge only where its register holds it in the case: MSR's fix of the bits of MSP, PSP,
/// BASEPRI, and CONTROL that this ISA hasn't makes those edges held by no register, and their pairs say so.
#[test]
fn an_edge_the_rules_fix_changes_isnt_shown() {
    let p = plan("MSR (register)", "T1");
    let n = p
        .columns
        .iter()
        .position(|c| *c == Column::Value('n'))
        .unwrap();
    let (mut shown, mut lost) = (0, 0);
    for row in p.design().rows {
        let prepared = p.case(&row, 0).unwrap();
        let insn = prepared.case.insn;
        let f = p.rule().fields_of(insn.word());
        let held = p.held(&row.levels, insn)[n];
        let edge = match meaning('n', row.levels[n]) {
            Meaning::Edge(v) => Some(v),
            Meaning::Irregular(_) => None,
        };
        let holds = edge.map(|v| prepared.case.state.regs[f.get('n') as usize] == v);
        assert!(!held || holds != Some(false), "{}", row.name);
        shown += usize::from(held && holds == Some(true));
        lost += usize::from(holds == Some(false));
    }
    assert!(shown > 0 && lost > 0, "{shown} {lost}");
    // The edge 1 isn't held where the word writes MSP: a pair of it with that SYSm is named.
    let one = (0..p.counts[n])
        .find(|&l| p.level_name(n, l) == "n:1")
        .unwrap();
    let named: Vec<String> = p
        .design()
        .left
        .iter()
        .filter(|(pair, why)| *why == "no register holds the value" && pair.2 == n && pair.3 == one)
        .map(|(pair, _)| p.level_name(pair.0, pair.1))
        .collect();
    assert_ne!(named.len(), 0);
}

/// A plan of a rule whose every word is UNPREDICTABLE has no row; each pair is named for want of a word, those of a
/// column every word shows too.
#[test]
fn a_rule_without_a_word_names_every_pair() {
    let class = Class::find("strexb").unwrap();
    let never = class.rule(0).unwrap().u(|_| true);
    let p = Plan::new(class, 0, &never);
    let design = p.design();
    assert!(design.rows.is_empty() && p.others().is_empty());
    assert_eq!(design.left.len(), pairs(&p.counts).count());
    assert!(
        design
            .left
            .iter()
            .all(|(_, why)| *why == "no word the rules let stand")
    );
    let col = |c: Column| p.columns.iter().position(|x| *x == c).unwrap();
    assert!(!p.can_show((col(Column::Carry), 1, col(Column::Monitor), 1)));
    let row = outside("x".into(), vec![0; p.counts.len()]);
    assert!(p.case(&row, 0).is_none());
}

/// Nor an IT block's row.
#[test]
fn a_rule_without_a_word_has_no_row_in_an_it_block() {
    let class = Class::find("mov-immediate").unwrap();
    let never = class.rule(0).unwrap().u(|_| true);
    assert_eq!(Plan::new(class, 0, &never).others().len(), 0);
}

/// Nor a triple's.
#[test]
fn a_rule_without_a_word_has_no_triples_row() {
    let class = Class::find("cmp-register").unwrap();
    let never = class.rule(2).unwrap().u(|_| true);
    let p = Plan::new(class, 2, &never);
    let triples = p.triples(&[]);
    assert_eq!(triples.rows.len(), 0);
    assert_eq!(triples.left.len(), p.wanted().len());
    assert!(
        triples
            .left
            .iter()
            .all(|(_, why)| *why == "no word holds both values")
    );
}

/// A row stands only where its word classifies back to its levels: a list drawn as "another set" that happens to be
/// one register is no word of that level, a list of several registers is.
#[test]
fn a_word_that_doesnt_classify_back_doesnt_stand() {
    let p = plan("LDM, LDMIA, LDMFD", "T1");
    let slots = p.slots();
    let r = p.fields.iter().position(|f| f.0 == 'r').unwrap() as u64;
    // n 1, the list "another set".
    let levels = [1, 2];
    let list = |seed: u64| value(&mut Rng::new(seed ^ r << 32), Kind::List, 8, 2).0;
    let one = (0..100_000).find(|&s| list(s).is_power_of_two()).unwrap();
    let several = (0..100_000)
        .find(|&s| list(s).count_ones() > 1 && list(s) != 0xFF)
        .unwrap();
    assert_eq!(p.choice(&slots, &levels, one), None);
    assert!(p.choice(&slots, &levels, several).is_some());
}

/// A value column whose register is also the base holds no value: the base's address replaces it, so the row shows
/// none of its pairs.
#[test]
fn a_value_in_a_role_register_is_not_held() {
    let p = plan("STR (immediate)", "T4");
    let t = p
        .columns
        .iter()
        .position(|c| *c == Column::Value('t'))
        .unwrap();
    let mut seen = 0;
    for row in p.design().rows {
        let f = p.rule().fields_of(p.word(&row).unwrap().word());
        if f.get('t') != f.get('n') {
            continue;
        }
        seen += 1;
        let pairs = p.shows(&row).unwrap();
        assert!(
            !pairs.iter().any(|&(a, _, b, _)| a == t || b == t),
            "{}",
            row.name
        );
    }
    assert!(seen > 0);
}

/// A replacement is the design row it replaces with the pair's levels and one other column changed, where such a row
/// shows the pair.
fn a_replacement_changes_one_other_column((instruction, encoding): (&str, &str)) {
    let p = plan(instruction, encoding);
    let base = design(&p.counts);
    let rows = p.design().rows;
    let replacements: Vec<&Row> = rows.iter().filter(|r| r.name.contains('+')).collect();
    assert!(!replacements.is_empty(), "{instruction}");
    let mut one = 0;
    for row in &replacements {
        let i = usize::from_str_radix(row.name.split('+').next().unwrap(), 16).unwrap();
        let changed = row
            .levels
            .iter()
            .zip(&base[i])
            .filter(|(a, b)| a != b)
            .count();
        one += usize::from(changed <= 3);
    }
    assert!(
        one * 10 >= replacements.len() * 9,
        "{instruction}: {one} of {}",
        replacements.len()
    );
}

mod a_replacement_changes_one_other_column {
    use super::a_replacement_changes_one_other_column as check;

    sim_test_support::test_each!(check; [
        udiv_t1 = ("UDIV", "T1"),
        cmp_register_t3 = ("CMP (register)", "T3"),
        mla_t1 = ("MLA", "T1"),
    ]);
}

/// The classes whose values have parts drawn, which get 16 choices: another immediate (not of one bit), a list but
/// all registers, a shift with an amount, a modified immediate, an IT mask; the others have one value a level.
#[test]
fn a_class_with_drawn_parts_is_irregular() {
    let shift = Kind::Shift('i');
    for (kind, width, class, drawn) in [
        (Kind::Imm, 5, 2, true),
        (Kind::Imm, 5, 1, false),
        (Kind::Imm, 1, 1, false),
        (Kind::List, 8, 0, true),
        (Kind::List, 8, 1, false),
        (Kind::List, 8, 2, true),
        (shift, 2, 1, true),
        (shift, 2, 2, false),
        (Kind::ModImm, 12, 0, true),
        (Kind::Mask, 4, 3, true),
        (Kind::Reg, 4, 7, false),
        (Kind::Cond, 4, 2, false),
        (Kind::Amount, 5, 0, false),
        (Kind::Values(&[1, 2]), 2, 1, false),
    ] {
        assert_eq!(irregular(kind, class), drawn, "{kind:?} {width} {class}");
    }
}

/// A base of an access that may be unaligned is unaligned one time in 8, by 1 to 3; an index is small, half the time one
/// of the small values themselves.
#[test]
fn a_base_is_sometimes_unaligned_and_an_index_small() {
    let p = plan("LDR (register)", "T2");
    let (mut offsets, mut bases, mut exact, mut indexes) = (BTreeSet::new(), 0, 0, 0);
    for case in cases(&p) {
        let f = p.rule().fields_of(case.insn.word());
        let (n, m) = (f.get('n') as usize, f.get('m') as usize);
        if n >= 13 || n == m {
            continue;
        }
        bases += 1;
        offsets.insert(case.state.regs[n] % 4);
        if m < 13 {
            let index = case.state.regs[m];
            indexes += 1;
            exact += usize::from(case::SMALL_INDEX.contains(&index));
            assert!(!(100..=0xFFFF_FF00).contains(&index), "{index:#x}");
        }
    }
    assert_eq!(offsets, [0, 1, 2, 3].into());
    let unaligned = cases(&p)
        .iter()
        .filter(|c| {
            let n = p.rule().fields_of(c.insn.word()).get('n') as usize;
            n < 13 && c.state.regs[n] % 4 != 0
        })
        .count();
    assert!(
        (bases / 20..bases / 4).contains(&unaligned),
        "{unaligned} of {bases}"
    );
    assert!(exact * 3 > indexes, "{exact} of {indexes}");
}

/// A load's memory column fills every word with its edge, random words at an irregular level, and random words for a
/// load of the pc.
#[test]
fn a_loads_memory_is_its_columns_edge() {
    let p = plan("LDR (immediate)", "T4");
    let memory = p.columns.iter().position(|c| *c == Column::Memory).unwrap();
    let mut seen = BTreeSet::new();
    for row in p.design().rows {
        let prepared = p.case(&row, 0).unwrap();
        let t = p.rule().fields_of(prepared.case.insn.word()).get('t');
        let expected = match (t, row.levels[memory]) {
            (15, _) | (_, 5..) => None,
            (_, l) => Some(EDGES[l]),
        };
        assert_eq!(prepared.fill, expected, "{}", row.name);
        seen.insert(expected);
    }
    assert_eq!(seen.len(), 6, "{seen:?}");
}

/// The nPRIV column of CPS, MRS, and MSR is CONTROL's bit 0; SPSEL stays the hash's, both values seen.
#[test]
fn the_unprivileged_column_is_controls_npriv() {
    for instruction in ["CPS", "MRS", "MSR (register)"] {
        let p = plan(instruction, "T1");
        let at = p
            .columns
            .iter()
            .position(|c| *c == Column::Unprivileged)
            .unwrap();
        let mut spsel = BTreeSet::new();
        for row in p.design().rows {
            let control = p.case(&row, 0).unwrap().case.state.control;
            assert_eq!(
                control & 1,
                u32::try_from(row.levels[at]).unwrap(),
                "{instruction} {}",
                row.name
            );
            spsel.insert(control & 2);
        }
        assert_eq!(spsel.len(), 2, "{instruction}");
    }
}

/// CLZ's second copy of Rm (`kkkk`) is no column and holds Rm's register in every word: else the rules forbid it.
#[test]
fn a_copy_of_rm_holds_rms_register() {
    let p = plan("CLZ", "T1");
    assert!(!p.columns.contains(&Column::Field('k')));
    let rows = p.design().rows;
    assert!(rows.len() > 100, "{}", rows.len());
    let mut others = 0;
    for row in rows {
        let f = p.rule().fields_of(p.word(&row).unwrap().word());
        assert_eq!(f.get('k'), f.get('m'), "{}", row.name);
        others += usize::from(f.get('d') != f.get('m'));
    }
    // Rm's own register, not the destination's.
    assert!(others > 100, "{others}");
}

/// A load of the pc shows no memory column: what it loads is the next pc, whose edges no oracle runs.
#[test]
fn a_load_of_the_pc_shows_no_memory() {
    let p = plan("LDR (immediate)", "T4");
    let memory = p.columns.iter().position(|c| *c == Column::Memory).unwrap();
    let mut seen = 0;
    for row in p.design().rows {
        let f = p.rule().fields_of(p.word(&row).unwrap().word());
        let pairs = p.shows(&row).unwrap();
        let shown = pairs.iter().any(|&(a, _, b, _)| a == memory || b == memory);
        assert_eq!(shown, f.get('t') != 15, "{}", row.name);
        seen += usize::from(f.get('t') == 15);
    }
    assert!(seen > 0);
}

/// The cases of two rows of the committed add-immediate.txt, word and state, so that the files can be made again
/// forever: a change of the hash, of the enumeration's seeds, or of a part's name fails here.
#[test]
fn the_cases_of_the_committed_files_never_change() {
    let p = plan("ADD (immediate)", "T3");
    let row = p
        .design()
        .rows
        .into_iter()
        .find(|r| r.name == "000")
        .unwrap();
    let s = p.case(&row, 0).unwrap().case;
    assert_eq!(s.insn, Insn::Wide(0xF100, 0x0080));
    let st = &s.state;
    assert_eq!(
        (st.regs[1], st.regs[14], st.regs[15]),
        (0xB58A_C9D6, 0x4DC3_0DA9, 0x1011_97A2)
    );
    assert_eq!(
        (st.xpsr, st.msp, st.psp, st.basepri, st.control),
        (0xC907_0000, 0x1030_0748, 0x1030_0648, 0xB0, 1)
    );
    // Words whose bytes are irregular: 1 of 254, from the hash of the fields' levels.
    let rows = p.design().rows;
    for (name, word) in [
        ("001", Insn::Wide(0xF112, 0x0361)),
        ("003", Insn::Wide(0xF116, 0x05D4)),
        ("004", Insn::Wide(0xF108, 0x0CDE)),
        ("00d", Insn::Wide(0xF119, 0x0498)),
    ] {
        let row = rows.iter().find(|r| r.name == name).unwrap();
        assert_eq!(p.word(row), Some(word), "{name}");
    }
    let p = plan("ADD (immediate)", "T1");
    let row = p
        .others()
        .into_iter()
        .find(|r| r.name == "it-run-last")
        .unwrap();
    let s = p.case(&row, 0).unwrap().case;
    assert_eq!(s.insn, Insn::Narrow(0x1C37));
    assert_eq!(
        (s.state.regs[0], s.state.regs[6], s.state.xpsr),
        (0xE040_DF15, 1, 0xC103_7800)
    );
}

/// The committed vectors of `encoding` in tests/vectors/thumb/`file`, by their row's name.
fn committed(file: &str, encoding: &str) -> BTreeMap<String, Vector> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/vectors/thumb")
        .join(file);
    let text = std::fs::read_to_string(path).unwrap();
    // Its lines alone, after the header.
    let of = format!("{encoding} ");
    let lines = text.lines().enumerate();
    let lines = lines.filter(|(i, l)| *i == 0 || l.starts_with(&of));
    let lines: Vec<&str> = lines.map(|(_, l)| l).collect();
    let file = VectorFile::parse(&lines.join("\n")).unwrap();
    file.tests
        .into_iter()
        .map(|v| (v.name.clone(), v))
        .collect()
}

/// Whether a case of `row` at one of its attempts is the committed `v`: its word and its whole state but what the run
/// adds, the memory whose bytes the oracles' trace places and PRIMASK and FAULTMASK, drawn where both oracles complete.
fn is_committed(p: &Plan<'_>, row: &Row, v: &Vector) -> bool {
    let key = |s: &State| {
        (
            s.regs,
            s.xpsr,
            s.msp,
            s.psp,
            s.basepri,
            s.control,
            s.exclusive,
        )
    };
    (0..crate::generate::ATTEMPTS)
        .filter_map(|attempt| p.case(row, attempt))
        .any(|prepared| {
            prepared.case.insn == v.insn && key(&prepared.case.state) == key(&v.initial)
        })
}

/// Pins the first `n` rows of the plan of `instruction` `encoding` that `pick` takes, of its design, its triples, and
/// its other rows, to their lines in the committed `file`.
fn pin(
    (instruction, encoding): (&str, &str),
    file: &str,
    pick: impl Fn(&Plan<'_>, &Row) -> bool,
    n: usize,
) {
    let p = plan(instruction, encoding);
    let design = p.design();
    let mut rows = p.triples(&design.rows).rows;
    rows.extend(design.rows);
    rows.extend(p.others());
    let lines = committed(file, encoding);
    let picked: Vec<&Row> = rows
        .iter()
        .filter(|r| lines.contains_key(&r.name) && pick(&p, r))
        .take(n)
        .collect();
    assert_eq!(picked.len(), n, "{instruction} {encoding}");
    for row in picked {
        assert!(
            is_committed(&p, row, &lines[&row.name]),
            "{instruction} {encoding} {}",
            row.name
        );
    }
}

/// The level of the column `c` of `row`, if the plan has it.
fn level_of(p: &Plan<'_>, row: &Row, c: Column) -> Option<usize> {
    p.columns
        .iter()
        .position(|x| *x == c)
        .map(|i| row.levels[i])
}

/// The committed lines of each kind of row and role, word and state, so that each part of the hash is pinned: a base
/// with an index, a replacement row, a branch target, a store-exclusive's monitor, a triple's row, a greedy design, the
/// irregular level of a list and of an immediate.
mod the_committed_lines_of_each_kind_of_row_never_change {
    use super::{Column, Plan, Row, level_of, pin};

    #[test]
    fn a_base_with_an_index() {
        pin(
            ("LDR (register)", "T2"),
            "ldr-register.txt",
            |_, r| !r.name.contains('+'),
            2,
        );
    }

    #[test]
    fn a_replacement() {
        pin(
            ("LDR (register)", "T2"),
            "ldr-register.txt",
            |_, r| r.name.contains('+'),
            2,
        );
    }

    #[test]
    fn a_branch_target() {
        pin(("BX, BXNS", "T1"), "bx-bxns.txt", |_, _| true, 2);
    }

    #[test]
    fn a_monitor() {
        let set = |p: &Plan<'_>, r: &Row| level_of(p, r, Column::Monitor) == Some(1);
        pin(("STREX", "T1"), "strex.txt", set, 2);
    }

    #[test]
    fn a_triple() {
        pin(
            ("CMP (register)", "T3"),
            "cmp-register.txt",
            |_, r| r.name.starts_with('e'),
            2,
        );
    }

    #[test]
    fn a_greedy_design() {
        pin(
            ("MOV (immediate)", "T3"),
            "mov-immediate.txt",
            |_, _| true,
            3,
        );
    }

    #[test]
    fn an_irregular_list() {
        let list = |p: &Plan<'_>, r: &Row| level_of(p, r, Column::Field('r')) == Some(2);
        pin(("LDM, LDMIA, LDMFD", "T1"), "ldm-ldmia-ldmfd.txt", list, 23);
    }

    #[test]
    fn an_irregular_immediate() {
        let imm = |p: &Plan<'_>, r: &Row| level_of(p, r, Column::Field('i')) == Some(2);
        pin(("ADD (immediate)", "T1"), "add-immediate.txt", imm, 2);
    }
}

/// A row's word is its encoding's, as the tables find it, and stands where the row is.
fn each_rows_word_is_its_encodings_and_stands_where_the_row_is(instruction: &str, encoding: &str) {
    let p = plan(instruction, encoding);
    let rows = p.design().rows.into_iter().chain(p.others());
    for row in rows {
        let insn = p.word(&row).unwrap();
        let found = found(insn).map(|(i, e)| (Class::Described(i), e));
        assert_eq!(
            found,
            Some((p.class, p.encoding)),
            "{instruction} {}",
            row.name
        );
        assert!(allowed(
            p.rule(),
            p.rule().fields_of(insn.word()),
            row.position
        ));
    }
}
