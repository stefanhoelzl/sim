//! The tests of an encoding's plan: its columns, the rows that show every pair, the rows of the triples, the other
//! rows, and the cases calculated from a row.

use super::typed::{column, values};
use super::values::Memory;
use super::*;
use crate::cases::{condition_passed, found};
use crate::format::layout;
use crate::format::{ExpectedFile, Input, InputFile, SPSEL, State};
use crate::plan::values::{DIVISION, MARKERS};
use crate::rules::{self, Group, NEVER, rule};
use std::collections::{BTreeMap, BTreeSet};

/// The plan of `instruction`'s `encoding`.
fn plan(instruction: &str, encoding: &str) -> Plan<'static> {
    let (class, e) = place(instruction, encoding);
    Plan::new(class, e, rule(instruction, encoding).unwrap())
}

/// The test values of the field `name` of `instruction`'s `encoding`, its type's.
fn of_type(instruction: &str, encoding: &str, name: &str) -> Vec<(u32, u32)> {
    values(&column(instruction, encoding, name)).unwrap()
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

/// The place of the column `c` of `p`.
fn col(p: &Plan<'_>, c: Column) -> usize {
    p.columns.iter().position(|x| *x == c).unwrap()
}

/// The level of the class `class` of the field column of `letter` of `p`, if the column has it.
fn class_level(p: &Plan<'_>, letter: char, class: rules::Class) -> Option<usize> {
    let c = col(p, Column::Field(letter));
    p.column_classes(c).iter().position(|x| *x == class)
}

/// The level of the group `g` of the register field of `letter` of `p`.
fn group(p: &Plan<'_>, letter: char, g: Group) -> usize {
    class_level(p, letter, rules::Class::Group(g)).unwrap()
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

/// A register field's levels are its groups the rule allows and the same register as each earlier register field
/// [DDI0553 rB.z §C2.4.7 p.543, ADD (register) T3: "if d == 13 || (d == 15 && S == '0') || n == 15 || m IN {13,15}
/// then UNPREDICTABLE"; Rd 15 with S 1 is CMN, Rn 13 ADD (SP plus register)]; each operand has a value column.
#[test]
fn registers_are_classes_and_each_operand_has_a_value_column() {
    let p = plan("ADD (register)", "T3");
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
            // Low, high, LR.
            (Column::Field('n'), 3),
            // Low, high, LR, the same as Rn.
            (Column::Field('d'), 4),
            // Each type with four amounts.
            (Column::Field('y'), 16),
            // Low, high, LR, the same as Rn, the same as Rd.
            (Column::Field('m'), 5),
            (Column::Value('n'), 16),
            (Column::Value('m'), 16),
            (Column::Carry, 2),
        ]
    );
    let load = plan("LDR (register)", "T2");
    assert!(load.columns.contains(&Column::Memory));
    // A base and an index hold addresses, no values.
    assert!(!load.columns.iter().any(|c| matches!(c, Column::Value(_))));
    assert!(plan("B", "T1").columns.contains(&Column::Flags));
    assert!(plan("STREX", "T1").columns.contains(&Column::Monitor));
    assert!(plan("CPS", "T1").columns.contains(&Column::Unprivileged));
    assert_eq!(plan("NOP", "T1").counts(), [2]);
}

/// An Rdn field is read: its value has a column.
#[test]
fn a_read_destination_has_a_value_column() {
    let p = plan("ADD (register)", "T2");
    assert!(p.columns.contains(&Column::Value('d')), "{:?}", p.columns);
    let mla = plan("MLA", "T1");
    for c in ['n', 'm', 'a'] {
        assert!(mla.columns.contains(&Column::Value(c)), "{c}");
    }
    assert!(!mla.columns.contains(&Column::Value('d')));
}

/// Every pair of every two columns is shown by a row that stands, or named with its reason, and no named pair has a
/// combination that shows it.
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
    let all: BTreeSet<Pair> = p.all_pairs().collect();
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

/// A pair with a column every word shows (the carry, the monitor) can be shown where the other class can; a class the
/// rules forbid is none [DDI0553 rB.z §C2.4.260 p.972, UDIV: "if d IN {13,15} || n IN {13,15} || m IN {13,15} then
/// UNPREDICTABLE"].
#[test]
fn what_can_be_shown_and_why_not() {
    let udiv = plan("UDIV", "T1");
    let (d, carry) = (col(&udiv, Column::Field('d')), col(&udiv, Column::Carry));
    assert!(udiv.can_show((d, group(&udiv, 'd', Group::Low), carry, 1)));
    for g in [Group::Sp, Group::Pc] {
        for letter in ['n', 'd', 'm'] {
            assert_eq!(class_level(&udiv, letter, rules::Class::Group(g)), None);
        }
    }
    // LR is one register: Rn LR and Rd another LR can't be, the same register is the class "same as Rn".
    let n = col(&udiv, Column::Field('n'));
    let lr = (group(&udiv, 'n', Group::Lr), group(&udiv, 'd', Group::Lr));
    assert!(!udiv.can_show((n, lr.0, d, lr.1)));
    assert_eq!(udiv.why((n, lr.0, d, lr.1)), "no word the rules let stand");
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
    let mov = plan("MOV (register)", "T1");
    let (m, value) = (col(&mov, Column::Field('m')), col(&mov, Column::Value('m')));
    let (m_sp, d_sp) = (group(&mov, 'm', Group::Sp), group(&mov, 'd', Group::Sp));
    assert!(!mov.can_show((m, m_sp, value, 0)));
    // A write of SP keeps the edge 0 and changes the edge 1.
    let d = col(&mov, Column::Field('d'));
    assert!(mov.can_show((d, d_sp, value, 0)));
    assert!(!mov.can_show((d, d_sp, value, 1)));
    assert_eq!(mov.why((m, m_sp, value, 0)), "no register holds the value");
    let named = mov.design().left;
    assert!(
        named.contains(&((m, m_sp, value, 0), "no register holds the value")),
        "{named:?}"
    );
}

/// Every shift type stands with an amount of 0 and with another, whatever the other fields: no pair of the shift's
/// column is named.
#[test]
fn every_shift_stands_with_and_without_an_amount() {
    let p = plan("CMP (register)", "T3");
    let y = col(&p, Column::Field('y'));
    let design = p.design();
    let named: Vec<_> = design
        .left
        .iter()
        .filter(|((a, _, b, _), _)| *a == y || *b == y)
        .collect();
    let levels: BTreeSet<usize> = design.rows.iter().map(|r| r.levels[y]).collect();
    assert_eq!(levels, (0..16).collect());
    assert!(named.is_empty(), "{named:?}");
}

/// UDIV with a register SP or the pc is UNPREDICTABLE [DDI0553 rB.z §C2.4.260 p.972]: those values are no class, so no
/// row has them and no pair is named for them.
#[test]
fn a_value_the_rules_forbid_is_no_class() {
    let p = plan("UDIV", "T1");
    for row in p.design().rows {
        let f = p.rule().fields_of(row.word.word());
        for letter in ['n', 'd', 'm'] {
            assert!(!matches!(f.get(letter), 13 | 15), "{}", row.name);
        }
    }
    let d = col(&p, Column::Field('d'));
    let classes = p.column_classes(d);
    assert_eq!(
        classes,
        [
            rules::Class::Group(Group::Low),
            rules::Class::Group(Group::High),
            rules::Class::Group(Group::Lr),
            rules::Class::Same('n'),
        ]
    );
}

/// A row's word has the row's classes: the classifier gives them back.
fn a_rows_word_classifies_to_its_levels(instruction: &str, encoding: &str) {
    let p = plan(instruction, encoding);
    for row in p.design().rows {
        let classes = p.classify(row.word.word()).unwrap();
        assert_eq!(
            p.column_sets(&classes),
            row.classes,
            "{instruction} {}",
            row.name
        );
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
        assert_eq!(a.case(row).map(|p| p.case), b.case(row).map(|p| p.case));
    }
}

/// A level is the value its register holds: an edge, or a value of the list.
#[test]
fn a_value_columns_edge_is_held_by_its_register() {
    let p = plan("UDIV", "T1");
    let value_n = p
        .columns
        .iter()
        .position(|c| *c == Column::Value('n'))
        .unwrap();
    let names: Vec<String> = (0..16).map(|l| p.level_name(value_n, l)).collect();
    let edges = ["n:0", "n:1", "n:7fffffff", "n:80000000", "n:ffffffff"];
    assert_eq!(names[..5], edges);
    let listed: Vec<String> = DIVISION
        .iter()
        .map(|l| format!("n:{:x}", l.value))
        .collect();
    assert_eq!(names[5..], listed);
    let m = p
        .columns
        .iter()
        .position(|c| *c == Column::Value('m'))
        .unwrap();
    let mut held = BTreeSet::new();
    for row in p.design().rows {
        let prepared = p.case(&row).unwrap();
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

/// The amount of a shift by a register has edges and a list of its own, set bits above its low byte among them.
#[test]
fn a_shift_amounts_edges_are_its_own() {
    let p = plan("MOV, MOVS (register-shifted register)", "T2");
    let mut amounts = BTreeSet::new();
    for row in p.design().rows {
        let prepared = p.case(&row).unwrap();
        let f = p.rule().fields_of(prepared.case.insn.word());
        if f.get('s') != f.get('m') {
            amounts.insert(prepared.case.state.regs[f.get('s') as usize]);
        }
    }
    let expected: BTreeSet<u32> = AMOUNTS.iter().chain(AMOUNT).map(|l| l.value).collect();
    assert_eq!(amounts, expected);
    assert!([0, 1, 31, 32, 33].iter().all(|a| amounts.contains(a)));
    assert!(amounts.iter().any(|a| *a > 0xFF && a & 0xFF < 40));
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
        let Some(prepared) = p.case(row) else {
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
            let prepared = p.case(row).unwrap();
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
            let prepared = p.case(row).unwrap();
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
        let prepared = p.case(&row).unwrap();
        let f = p.rule().fields_of(prepared.case.insn.word());
        let (n, m) = (f.get('n') as usize, f.get('m') as usize);
        if n == m && n < 13 {
            let base = prepared.case.state.regs[n];
            let address = base.wrapping_add(base << f.get('i'));
            let window = crate::format::layout::DATA
                ..crate::format::layout::DATA + crate::format::layout::DATA_SIZE;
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
        let prepared = p.case(&row).unwrap();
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
        let prepared = msr.case(&row).unwrap();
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

/// Eight rows in IT blocks: executed and skipped, with 1 to 4 instructions left; conditions inverted and not among each.
#[test]
fn an_encoding_has_eight_rows_in_it_blocks() {
    let p = plan("UDIV", "T1");
    let others = p.others();
    let mut inverted = BTreeSet::new();
    for left in 1..=4u32 {
        for (kind, executes) in [("run", true), ("skip", false)] {
            let name = format!("it-{kind}-{left}");
            let row = others.iter().find(|r| r.name == name).unwrap();
            let prepared = p.case(row).unwrap();
            let xpsr = prepared.case.state.xpsr;
            assert_eq!(condition_passed(xpsr), executes, "{name}");
            let it = (xpsr >> 25 & 3) | (xpsr >> 10 & 0x3F) << 2;
            assert_eq!(4 - (it & 0xF).trailing_zeros(), left, "{name} {it:#x}");
            inverted.insert((executes, it >> 4 & 1));
        }
    }
    assert_eq!(inverted.len(), 4);
    assert_eq!(others.len(), 8);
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
        let prepared = p.case(row).unwrap();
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

/// The cases of `p`'s design rows and other rows.
fn cases(p: &Plan<'_>) -> Vec<Case> {
    let rows: Vec<Row> = p.design().rows.into_iter().chain(p.others()).collect();
    rows.iter()
        .filter_map(|row| Some(p.case(row)?.case))
        .collect()
}

/// A modified immediate's byte of the forms 00XY00XY and the others is never 0, which is UNPREDICTABLE [DDI0553 rB.z
/// §E2.1.399 p.2078]; every form has bytes of both signs, and the rotations' bits are told apart.
#[test]
fn a_modified_immediate_has_its_forms_with_a_byte_not_0_and_rotations_of_every_bit() {
    let values: Vec<u32> = of_type("ADD (immediate)", "T3", "imm12")
        .into_iter()
        .map(|l| l.0)
        .collect();
    for form in 0..4 {
        let bytes: Vec<u32> = values
            .iter()
            .filter(|v| *v >> 8 == form)
            .map(|v| v & 0xFF)
            .collect();
        assert!(bytes.iter().all(|b| *b != 0), "{form}: {bytes:x?}");
        let signs: BTreeSet<u32> = bytes.iter().map(|b| b >> 7).collect();
        assert_eq!(signs.len(), 2, "{form}");
    }
    let rotations: BTreeSet<u32> = values.iter().map(|v| v >> 7).filter(|r| *r >= 8).collect();
    assert_eq!(rotations, [8, 9, 14, 21, 24, 31].into());
    let bit = |b: u32| rotations.iter().map(|r| r >> b & 1).collect::<Vec<_>>();
    let columns: BTreeSet<Vec<u32>> = (0..5).map(bit).collect();
    assert_eq!(columns.len(), 5);
}

/// A branch to a register, with a link and without, starts at each pc and goes to each target: near, the window's ends, and
/// far, backward and forward, with the Thumb bit and without.
#[test]
fn a_branch_starts_at_any_halfword_and_goes_to_the_code_window_with_either_thumb_bit() {
    let code = layout::CODE..layout::CODE + layout::CODE_SIZE;
    for instruction in ["BX, BXNS", "BLX, BLXNS"] {
        let p = plan(instruction, "T1");
        let (mut pcs, mut targets) = (BTreeSet::new(), BTreeSet::new());
        for case in cases(&p) {
            let m = p.rule().fields_of(case.insn.word()).get('m') as usize;
            let (pc, target) = (case.state.regs[15], case.state.regs[m]);
            assert!(code.contains(&target) && code.contains(&pc), "{target:#x}");
            pcs.insert(pc);
            targets.insert(target);
        }
        assert_eq!(pcs, PCS.into(), "{instruction}");
        assert_eq!(targets.len(), 16, "{instruction}: {targets:x?}");
        assert!([0, 2].iter().all(|a| pcs.iter().any(|pc| pc % 4 == *a)));
        assert!((0..4).all(|low| targets.iter().any(|t| t % 4 == low)));
        // The window's first and last word, forward and backward of every pc.
        let (first, last) = (targets.first().unwrap(), targets.last().unwrap());
        assert_eq!((*first, *last), (code.start, code.end - 1));
    }
}

/// A store-exclusive's monitor is its own address and size where its column says so; a load-exclusive's and
/// CLREX's at one of two addresses of the data window with each size, aligned to it, or open.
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
        let (mut set, mut open) = (BTreeSet::new(), 0);
        for case in cases(&p) {
            let Some(m) = case.state.exclusive else {
                open += 1;
                continue;
            };
            set.insert((m.addr, m.size));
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
        // Two addresses with each size; the store's own, of its bases.
        let monitors = if size.is_some() { 2 } else { 6 };
        assert!(set.len() >= monitors && open > 0, "{instruction}: {set:?}");
    }
}

/// The operation columns: a shift's type, a selector, one bit, and the carry of ADC and SBC; none of a division.
#[test]
fn the_operations_are_the_columns_that_choose_the_operation() {
    let ops = |instruction: &str, encoding: &str| {
        let p = plan(instruction, encoding);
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
            let x = p.case(&row).unwrap().case.state.xpsr;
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
        let case = p.case(&row).unwrap().case;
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
            let x = p.case(row).unwrap().case.state.xpsr;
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
            let aligned = (p.rule().pc_aligned)(p.rule().fields_of(case.insn.word()));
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
    assert_eq!(names(&plan("BX, BXNS", "T1")), ["it-run-1", "it-skip-1"]);
    for encoding in ["T1", "T2"] {
        let tst = names(&plan("TST (register)", encoding));
        let places = (1..=4).flat_map(|n| [format!("it-run-{n}"), format!("it-skip-{n}")]);
        assert_eq!(tst, places.collect::<Vec<_>>(), "{encoding}");
    }
}

/// A row whose word doesn't stand at its place shows no pair and no triple: BX writes the pc, so not with two
/// instructions of its block left (the rule's `writes_pc`).
#[test]
fn a_row_that_doesnt_stand_shows_nothing() {
    let p = plan("BX, BXNS", "T1");
    let row = Row {
        position: Position::Left(2),
        ..p.design().rows[0].clone()
    };
    assert_eq!(p.shows(&row), None);
    assert_eq!(p.triples_of(&row), Vec::new());
}

/// A combination's word stands: UBFX's lsb and width over 31 don't [DDI0553 rB.z §C2.4.258 p.969, "msbit = lsbit +
/// widthminus1; if msbit > 31 then UNPREDICTABLE"]; each lsb has its width at the bound, the edge.
#[test]
fn a_combination_has_a_word_that_stands() {
    let p = plan("UBFX", "T1");
    let mut bounds = BTreeSet::new();
    for combo in &p.combos {
        let f = p.rule().fields_of(combo.word);
        assert!(f.get('i') + f.get('w') <= 31, "{:08x}", combo.word);
        if f.get('i') + f.get('w') == 31 {
            bounds.insert(f.get('i'));
        }
    }
    let lsbs: BTreeSet<u32> = of_type("UBFX", "T1", "lsb")
        .into_iter()
        .map(|l| l.0)
        .collect();
    assert_eq!(bounds, lsbs);
}

/// Columns every word shows, before another column and after it: their pairs can be shown where the other's level can.
#[test]
fn a_column_every_word_shows_pairs_in_any_order() {
    let p = plan("MSR (register)", "T1");
    let col = |c: Column| p.columns.iter().position(|x| *x == c).unwrap();
    let (n, priority) = (col(Column::Field('n')), col(Column::Basepri));
    assert!(p.can_show((n, group(&p, 'n', Group::Low), priority, 2)));
    // MSR's Rn SP is UNPREDICTABLE [DDI0553 rB.z §C2.4.126 p.760]: no class.
    assert_eq!(class_level(&p, 'n', rules::Class::Group(Group::Sp)), None);
    let spsel = col(Column::Spsel);
    let (first, second) = (spsel.min(priority), spsel.max(priority));
    assert!(p.can_show((first, 1, second, 1)));
}

/// A base that is TBB's or TBH's own index holds the table's address divided by 1 + 2^H.
#[test]
fn a_table_branchs_base_that_is_its_own_index_addresses_the_data_window() {
    let p = plan("TBB, TBH", "T1");
    let mut seen = 0;
    for row in p.design().rows {
        let prepared = p.case(&row).unwrap();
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

/// A row takes a value's edge only where its register holds it in the case: MSR's fix of the bits of MSP, PSP,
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
        let prepared = p.case(&row).unwrap();
        let insn = prepared.case.insn;
        let f = p.rule().fields_of(insn.word());
        let held = p.held(&row.levels, insn)[n];
        let edge = Some(p.value_at(f, 'n', row.levels[n]));
        let holds = edge.map(|v| prepared.case.state.regs[f.get('n') as usize] == v);
        assert!(!held || holds != Some(false), "{}", row.name);
        shown += usize::from(held && holds == Some(true));
        lost += usize::from(holds == Some(false));
    }
    // A row's other columns take only levels its word holds (the note: masks).
    assert!(shown > 0 && lost == 0, "{shown} {lost}");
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
    let never = class.rule(0).unwrap().functions(&[("n", NEVER)]);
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
    assert!(!p.can_show((col(Column::Value('t')), 1, col(Column::Carry), 1)));
    let row = Row {
        name: "x".into(),
        number: 0,
        word: p.insn(p.fixed.2),
        levels: vec![0; p.counts.len()],
        classes: Vec::new(),
        position: Position::Outside,
        executes: true,
        offset: 0,
        xpsr: None,
    };
    assert!(p.case(&row).is_none());
}

/// Nor an IT block's row.
#[test]
fn a_rule_without_a_word_has_no_row_in_an_it_block() {
    let class = Class::find("mov-immediate").unwrap();
    let never = class.rule(0).unwrap().functions(&[("d", NEVER)]);
    assert_eq!(Plan::new(class, 0, &never).others().len(), 0);
}

/// Nor a triple's.
#[test]
fn a_rule_without_a_word_has_no_triples_row() {
    let class = Class::find("cmp-register").unwrap();
    let never = class.rule(2).unwrap().functions(&[("n", NEVER)]);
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

/// A list's levels are of one register, of all, and of others, each a word of its own where it stands.
#[test]
fn each_list_is_a_word_of_its_own() {
    let p = plan("LDM, LDMIA, LDMFD", "T1");
    let lists: Vec<u32> = of_type("LDM, LDMIA, LDMFD", "T1", "register_list")
        .into_iter()
        .map(|l| l.0)
        .collect();
    // DDI0553 rB.z §C2.4.76 p.659: "if BitCount(registers) < 1 then UNPREDICTABLE": every pattern stands.
    for list in &lists {
        let class = rules::Class::Pattern(*list, 0);
        assert!(class_level(&p, 'r', class).is_some(), "{list:#x}");
        let has = |c: &Combo| p.rule().fields_of(c.word).get('r') == *list;
        assert!(p.combos.iter().any(has), "{list:#x}");
    }
    let ones: BTreeSet<u32> = lists.iter().map(|l| l.count_ones()).collect();
    assert!(
        ones.contains(&1) && ones.contains(&8) && ones.len() > 2,
        "{ones:?}"
    );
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

/// No part of a field is drawn: each level is one value, the same every time.
#[test]
fn every_level_of_a_field_is_one_value() {
    for (instruction, encoding, name) in [
        ("UBFX", "T1", "lsb"),
        ("LDM, LDMIA, LDMFD", "T1", "register_list"),
        ("ADD (register)", "T3", "sr_type"),
        ("ADD (immediate)", "T3", "imm12"),
        ("IT", "T1", "mask"),
        ("ADD (register)", "T3", "Rn"),
        ("B", "T1", "cond"),
        ("ADD (register)", "T3", "imm5"),
        ("MSR (register)", "T1", "mask"),
    ] {
        let levels = of_type(instruction, encoding, name);
        let values: BTreeSet<_> = levels.iter().collect();
        assert_eq!(values.len(), levels.len(), "{name}");
    }
}

/// A base of an access that may be unaligned has its column's offset, alone or at a page's end, where the access begins
/// with the index added; an index has its column's value.
#[test]
fn a_base_has_its_columns_offset_and_crossing_and_an_index_its_value() {
    let p = plan("LDR (register)", "T2");
    let (mut addresses, mut indexes) = (BTreeSet::new(), BTreeSet::new());
    for row in p.design().rows {
        let case = p.case(&row).unwrap().case;
        let f = p.rule().fields_of(case.insn.word());
        let (n, m) = (f.get('n') as usize, f.get('m') as usize);
        // A load of the pc has its address aligned (a_load_of_the_pc_is_from_an_aligned_address).
        if n >= 13 || n == m || m >= 13 || f.get('t') == 15 {
            continue;
        }
        let level = |c: Column| level_of(&p, &row, c).unwrap();
        let (base, index) = (case.state.regs[n], case.state.regs[m]);
        assert_eq!(index, INDEXES[level(Column::Index)].value);
        indexes.insert(index);
        let address = base.wrapping_add(index << f.get('i'));
        let offset = u32::try_from(level(Column::Offset)).unwrap();
        if level(Column::Crossing) == 1 {
            assert_eq!(address, layout::DATA + 0x1FFC + offset);
        } else {
            assert_eq!(base % 4, offset);
        }
        addresses.insert((level(Column::Crossing), offset));
    }
    assert_eq!((addresses.len(), indexes.len()), (8, INDEXES.len()));
}

/// The first word of an access at a page's end, whatever its immediate: the base is what the immediate leaves.
#[test]
fn an_access_at_a_pages_end_begins_there_with_its_immediate() {
    for (instruction, encoding, word, added) in [
        ("LDR (immediate)", "T1", 0x6871, 4),
        ("STRB (immediate)", "T1", 0x7071, 1),
        ("LDRH (immediate)", "T1", 0x8871, 2),
        ("STR (immediate)", "T3", 0xF8C2_1123, 0x123),
        ("LDRSH (immediate)", "T2", 0xF932_1D20, 0xFFFF_FFE0),
        ("LDRSH (immediate)", "T2", 0xF932_1F20, 0x20),
        ("STRH (immediate)", "T3", 0xF822_1C20, 0xFFFF_FFE0),
        ("LDRB (immediate)", "T3", 0xF812_1B20, 0),
        ("LDRT", "T1", 0xF852_1E20, 0x20),
        ("LDRD (immediate)", "T1", 0xE9D2_1303, 12),
        ("STRD (immediate)", "T1", 0xE942_1303, 0xFFFF_FFF4),
        ("LDREX", "T1", 0xE852_1F03, 12),
        ("PLD, PLDW (immediate)", "T2", 0xF812_FC20, 0xFFFF_FFE0),
        ("LDM, LDMIA, LDMFD", "T1", 0xC906, 0),
        ("ADD (register)", "T1", 0x1888, 0),
    ] {
        let p = plan(instruction, encoding);
        let offset = p.first(p.rule().fields_of(word));
        assert_eq!(offset, added, "{instruction} {encoding}");
    }
    // STMDB's last but one word is the page's last: its base is a word after it.
    let p = plan("STMDB, STMFD", "T1");
    let row = p
        .design()
        .rows
        .into_iter()
        .find(|r| level_of(&p, r, Column::Crossing) == Some(1));
    let case = p.case(&row.unwrap()).unwrap().case;
    let n = p.rule().fields_of(case.insn.word()).get('n') as usize;
    assert!(n == 13 || case.state.regs[n] == layout::DATA + 0x2004);
}

/// A load's memory is its column's edge or function, a load's of the pc a branch target of the code window, a store's bytes
/// no store writes; of SP without the low two bits. An UNDEFINED word loads neither.
#[test]
fn a_loads_memory_is_its_columns_edge_or_function() {
    let p = plan("LDR (immediate)", "T4");
    let mut seen = BTreeSet::new();
    for row in p.design().rows {
        let prepared = p.case(&row).unwrap();
        let f = p.rule().fields_of(prepared.case.insn.word());
        // A word of P 0 and W 0 is UNDEFINED: it loads nothing.
        let t = if p.undefined(f) { 0 } else { f.get('t') };
        let l = level_of(&p, &row, Column::Memory).unwrap();
        let expected = match (t, EDGES.get(l)) {
            (15, _) if l > 3 && l < 8 => Memory::Word(TARGETS[l - 4] | 1),
            (15, _) => Memory::Targets([1, 3, 0, 2][l % 4]),
            (_, Some(edge)) => Memory::Word(edge.value),
            (_, None) => Memory::Function(l - EDGES.len()),
        };
        assert_eq!(prepared.memory, expected, "{}", row.name);
        assert_eq!(prepared.loads_sp, t == 13);
        seen.insert(format!("{expected:?}"));
    }
    assert_eq!(seen.len(), 5 + 4 + 8, "{seen:?}");
    let store = plan("STRT", "T1");
    let row = &store.design().rows[0];
    assert_eq!(store.case(row).unwrap().memory, Memory::Store);
    // A table branch reads its table.
    assert!(plan("TBB, TBH", "T1").columns.contains(&Column::Memory));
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
            let control = p.case(&row).unwrap().case.state.control;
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
    let mut others = 0;
    for row in rows {
        let f = p.rule().fields_of(p.word(&row).unwrap().word());
        assert_eq!(f.get('k'), f.get('m'), "{}", row.name);
        others += usize::from(f.get('d') != f.get('m'));
    }
    // Rm's own register, not the destination's.
    assert!(others > 0, "{others}");
}

/// A load of the pc shows the memory column's first eight levels: a target's low two bits each, and each kind of target;
/// an UNDEFINED word shows none.
#[test]
fn a_load_of_the_pc_shows_its_targets() {
    let p = plan("LDR (immediate)", "T4");
    let memory = p.columns.iter().position(|c| *c == Column::Memory).unwrap();
    let mut seen = BTreeSet::new();
    for row in p.design().rows {
        let f = p.rule().fields_of(p.word(&row).unwrap().word());
        let pairs = p.shows(&row).unwrap();
        let shown = pairs.iter().any(|&(a, _, b, _)| a == memory || b == memory);
        let level = row.levels[memory];
        // A word of P 0 and W 0 is UNDEFINED: it loads nothing, and shows no memory.
        let undefined = p.undefined(f);
        let t = if undefined { 0 } else { f.get('t') };
        let expected = match t {
            _ if undefined => false,
            15 => level < 8,
            // Of the edges only 0 and the smallest are what SP keeps of them.
            13 => matches!(level, 0 | 3 | 5..),
            _ => true,
        };
        assert_eq!(shown, expected, "{}", row.name);
        if t == 15 && shown {
            seen.insert(level);
        }
    }
    assert_eq!(seen, (0..8).collect());
}

/// A load of the pc gets the address that is a multiple of 4 up front, its own index included; a load of another
/// register keeps an unaligned one.
#[test]
fn a_load_of_the_pc_is_from_an_aligned_address() {
    let p = plan("LDR (register)", "T2");
    let (mut aligned, mut own, mut other) = (0, 0, 0);
    let design = p.design();
    let mut rows = p.triples(&design.rows).rows;
    rows.extend(design.rows);
    rows.extend(p.others());
    // A row whose base is its own index, again as a load of the pc: Rt (hw2[15:12]) 15.
    let own_row = rows.iter().find_map(|row| {
        let f = p.rule().fields_of(p.word(row)?.word());
        let own = f.get('n') == f.get('m') && f.get('n') < 13 && f.get('t') != 15;
        own.then(|| Row {
            word: Insn::from_word(row.word.word() | 0xF000, true),
            ..row.clone()
        })
    });
    rows.extend(own_row);
    for row in rows {
        let Some(insn) = p.word(&row) else {
            continue;
        };
        let f = p.rule().fields_of(insn.word());
        let (n, m) = (f.get('n') as usize, f.get('m') as usize);
        if n >= 13 {
            continue;
        }
        let state = p.case(&row).unwrap().case.state;
        let address = state.regs[n].wrapping_add(state.regs[m] << f.get('i'));
        match (f.get('t') == 15, n == m) {
            (true, true) => {
                assert_eq!(state.regs[n] % 4, 0, "{}", row.name);
                own += 1;
            }
            (true, false) => {
                assert_eq!(address % 4, 0, "{}", row.name);
                aligned += 1;
            }
            (false, _) => other += usize::from(!address.is_multiple_of(4)),
        }
    }
    assert!(
        aligned > 0 && own > 0 && other > 0,
        "{aligned} {own} {other}"
    );
}

/// A load of the pc whose base is its own index, of each shift and each unaligned offset: the base is the middle
/// divided by 1 + 2^shift, a multiple of 4, plus the offset, its low bits cleared where the address, the base plus the
/// base shifted, isn't a multiple of 4.
#[test]
fn an_own_index_load_of_the_pc_is_aligned_for_each_shift_and_offset() {
    let p = plan("LDR (register)", "T2");
    let own = p.design().rows.into_iter().find(|row| {
        let f = p.rule().fields_of(row.word.word());
        f.get('n') == f.get('m') && f.get('n') < 13
    });
    let own = own.unwrap();
    let offset_column = p.columns.iter().position(|c| *c == Column::Offset);
    let (mut cleared, mut kept) = (0, 0);
    for (shift, offset) in (0..4).flat_map(|s| (1..4).map(move |o| (s, o))) {
        let mut row = own.clone();
        row.word = Insn::from_word(row.word.word() & !0x30 | 0xF000 | shift << 4, true);
        row.offset = offset;
        if let Some(c) = offset_column {
            row.levels[c] = 0;
        }
        let f = p.rule().fields_of(row.word.word());
        let n = f.get('n') as usize;
        let base = ((super::case::MIDDLE / (1 + (1 << shift))) & !3) + offset;
        let address = base.wrapping_add(base << shift);
        let want = if address.is_multiple_of(4) {
            base
        } else {
            base & !3
        };
        cleared += usize::from(want != base);
        kept += usize::from(want == base);
        let state = p.case(&row).unwrap().case.state;
        assert_eq!(state.regs[n], want, "shift {shift} offset {offset}");
    }
    assert!(cleared > 0 && kept > 0, "{cleared} {kept}");
}

/// The base that makes an address a multiple of 4: kept where it is one, its low bits cleared where it is its own index,
/// else what it adds taken off the aligned address.
#[test]
fn an_aligned_base_makes_the_address_a_multiple_of_4() {
    use super::case::aligned;
    assert_eq!(aligned(0x100, 4, false), 0x100);
    assert_eq!(aligned(0x101, 0x202, true), 0x100);
    assert_eq!(aligned(0x101, 2, false), 0xFE);
}

/// LDR (immediate) T4 of P and W 0 is UNDEFINED [DDI0553 rB.z §C2.4.78 p.668]: it loads nothing, so its base stays as
/// its row has it, a load's of the pc with the other P and W is aligned.
#[test]
fn an_undefined_load_of_the_pc_keeps_its_base() {
    let p = plan("LDR (immediate)", "T4");
    let (mut kept, mut aligned) = (0, 0);
    let offset = p.columns.iter().position(|c| *c == Column::Offset).unwrap();
    // An UNDEFINED word shows no memory, so no design row needs it: the first row also with each combination's word, at
    // offset 1.
    let design = p.design().rows;
    let words = p.combos.iter().map(|c| Row {
        word: p.insn(c.word),
        levels: design[0]
            .levels
            .iter()
            .enumerate()
            .map(|(k, &l)| if k == offset { 1 } else { l })
            .collect(),
        ..design[0].clone()
    });
    let rows: Vec<Row> = design.iter().cloned().chain(words).collect();
    for row in rows {
        let Some(prepared) = p.case(&row) else {
            continue;
        };
        let f = p.rule().fields_of(prepared.case.insn.word());
        let n = f.get('n') as usize;
        if f.get('t') != 15 || n >= 13 {
            continue;
        }
        let base = prepared.case.state.regs[n];
        let address = base.wrapping_add(p.first(f));
        if f.get('P') == 0 && f.get('W') == 0 {
            kept += usize::from(base % 4 != 0);
        } else {
            assert_eq!(address % 4, 0, "{}", row.name);
            aligned += 1;
        }
    }
    assert!(kept > 0 && aligned > 0, "{kept} {aligned}");
}

/// The registers a row sets nothing of hold their markers, and the preserved state takes both values of every bit.
#[test]
fn the_other_registers_hold_their_markers_and_the_state_both_values() {
    let p = plan("UXTB", "T1");
    let (mut set, mut clear) = (0, 0);
    for case in cases(&p) {
        let s = &case.state;
        for r in (8..15).filter(|r| *r != 13) {
            assert_eq!(s.regs[r], MARKERS[r], "R{r}");
        }
        let bits = s.xpsr & 0xF80F_0000 | s.basepri << 4 | s.control;
        set |= bits;
        clear |= !bits;
    }
    let all = 0xF80F_0000 | 0xF00 | 3;
    assert_eq!((set & all, clear & all), (all, all));
}

/// Every combination of CPS's columns has a row: an effect of it depends on the privilege, the mask, and both flags.
#[test]
fn every_combination_of_few_levels_has_a_row() {
    let p = plan("CPS", "T1");
    let product: usize = p.counts.iter().product();
    let rows = p.design().rows;
    let distinct: BTreeSet<&Vec<usize>> = rows.iter().map(|r| &r.levels).collect();
    // I and F both 0 is UNPREDICTABLE [DDI0553 rB.z §C2.4.43 p.606]: a quarter of the combinations.
    assert_eq!(
        (rows.len(), distinct.len()),
        (product * 3 / 4, product * 3 / 4)
    );
    assert!(p.columns.contains(&Column::Masks));
    // CPSIE and CPSID: `im`, one bit, a column of its own, not a register's group [DDI0553 rB.z §C2.4.43 p.606].
    assert_eq!(p.counts[col(&p, Column::Field('m'))], 2);
    // Fewer than the preserved state's rows: they repeat.
    assert_eq!(plan("NOP", "T1").design().rows.len(), 32);
}

/// MSR: a value with each state its register's write reads, in a row that is privileged.
#[test]
fn msr_has_every_value_with_the_state_its_write_reads() {
    let p = plan("MSR (register)", "T1");
    let rows = p.design().rows;
    let triples = p.triples(&rows);
    let col = |c: Column| p.columns.iter().position(|x| *x == c).unwrap();
    let mut seen = BTreeSet::new();
    for row in rows.iter().chain(&triples.rows) {
        let case = p.case(row).unwrap().case;
        let f = p.rule().fields_of(case.insn.word());
        if f.get('x') == 18 && case.state.control & 1 == 0 {
            seen.insert((row.levels[col(Column::Value('n'))], case.state.basepri));
        }
    }
    let value = col(Column::Value('n'));
    let f = p.rule().fields_of(0xF383_8812);
    let held: Vec<usize> = (0..p.counts[value])
        .filter(|&l| p.value_at(f, 'n', l).is_multiple_of(16))
        .collect();
    for (l, priority) in held.iter().flat_map(|l| PRIORITIES.map(|b| (*l, b))) {
        assert!(seen.contains(&(l, priority)), "{l} {priority:#x}");
    }
    assert!(held.len() > 4);
}

/// MRS reads the APSR's bits, the masks, BASEPRI, and SPSEL of their columns.
#[test]
fn mrs_reads_the_state_of_its_columns() {
    let p = plan("MRS", "T1");
    let (mut apsrs, mut masks) = (BTreeSet::new(), BTreeSet::new());
    for row in p.design().rows {
        let prepared = p.case(&row).unwrap();
        let x = prepared.case.state.xpsr;
        apsrs.insert((x >> 27) << 4 | x >> 16 & 0xF);
        masks.insert(prepared.masks);
        let l = level_of(&p, &row, Column::Basepri).unwrap();
        assert_eq!(prepared.case.state.basepri, PRIORITIES[l]);
    }
    assert_eq!(apsrs, values::APSRS.into());
    assert_eq!(masks.len(), 4);
}

/// The words that name SP or the pc give their columns; the others have none.
#[test]
fn an_encoding_that_names_sp_or_the_pc_has_their_columns() {
    for (instruction, encoding, spsel, pc) in [
        ("MOV (register)", "T1", true, true),
        ("UDIV", "T1", false, false),
        ("ADR", "T1", false, true),
        ("LDM, LDMIA, LDMFD", "T3", true, false),
        ("STRT", "T1", true, true),
    ] {
        let p = plan(instruction, encoding);
        let has = |c: Column| p.columns.contains(&c);
        assert_eq!(
            (has(Column::Spsel), has(Column::Pc)),
            (spsel, pc),
            "{instruction}"
        );
    }
}

/// SEL's GE is its column's level, and a relative level is the value the register holds.
#[test]
fn ge_and_the_relative_values_are_their_columns() {
    let p = plan("SEL", "T1");
    for row in p.design().rows {
        let x = p.case(&row).unwrap().case.state.xpsr;
        let ge = level_of(&p, &row, Column::Ge);
        assert_eq!(Some((x >> 16 & 0xF) as usize), ge, "{}", row.name);
    }
    let p = plan("CMP (immediate)", "T1");
    let mut seen = BTreeSet::new();
    for row in p.design().rows {
        let case = p.case(&row).unwrap().case;
        let f = p.rule().fields_of(case.insn.word());
        let l = level_of(&p, &row, Column::Value('n')).unwrap();
        if let Some(k) = l.checked_sub(12) {
            let expected = p.hint.chosen.unwrap().1[k](f);
            assert_eq!(case.state.regs[f.get('n') as usize], expected);
            seen.insert(k);
        }
    }
    assert_eq!(seen, (0..4).collect());
    let memory = plan("LDR (immediate)", "T3");
    let (c, sel) = (
        memory
            .columns
            .iter()
            .position(|c| *c == Column::Memory)
            .unwrap(),
        plan("SEL", "T1"),
    );
    assert_eq!(memory.level_name(c, 5), "mem:odd");
    let ge = sel.columns.iter().position(|c| *c == Column::Ge).unwrap();
    assert_eq!(sel.level_name(ge, 10), "GEa");
}

/// The values relative to the immediate of `word` of `instruction` `encoding`.
fn relative(instruction: &str, encoding: &str, word: u32) -> [u32; 4] {
    let p = plan(instruction, encoding);
    std::array::from_fn(|k| p.hint.chosen.unwrap().1[k](p.rule().fields_of(word)))
}

/// An operand at its immediate: equal, one below, its negative, its complement; a modified one's expanded: 0x00AB00AB,
/// 0xAB00AB00, 0xABABABAB, 0xAB rotated right by 8, a byte.
#[test]
fn the_values_relative_to_an_immediate_are_at_it() {
    let small = 0x12u32;
    let around = [0x12, 0x11, small.wrapping_neg(), !small];
    assert_eq!(relative("CMP (immediate)", "T1", 0x2812), around);
    for (word, first) in [
        (0xF1B2_1FAB, 0x00AB_00AB),
        (0xF1B2_2FAB, 0xAB00_AB00),
        (0xF1B2_3FAB, 0xABAB_ABAB),
        (0xF1B2_4F2B, 0xAB00_0000),
        (0xF1B2_0FAB, 0x0000_00AB),
    ] {
        assert_eq!(
            relative("CMP (immediate)", "T2", word)[0],
            first,
            "{word:x}"
        );
    }
    let p = plan("SSAT", "T1");
    let n = p.columns.iter().position(|c| *c == Column::Value('n'));
    assert_eq!(p.counts[n.unwrap()], 16);
    assert_eq!(p.level_name(n.unwrap(), 15), "n:rel3");
}

/// A saturation's operand at its bounds and one beyond each, before the shift: SSAT #8 without one, with LSL #4, and ASR #4,
/// USAT #8; SSAT16's and USAT16's in both halfwords.
#[test]
fn the_values_relative_to_a_saturations_width_are_at_its_bounds() {
    for (instruction, word, bounds) in [
        ("SSAT", 0xF302_0107, [127, 128, 0xFFFF_FF80, 0xFFFF_FF7F]),
        ("SSAT", 0xF302_1107, [7, 8, 0xFFFF_FFF8, 0xFFFF_FFF7]),
        (
            "SSAT",
            0xF322_1107,
            [0x7F0, 0x800, 0xFFFF_F800, 0xFFFF_F7F0],
        ),
        ("USAT", 0xF382_0108, [255, 256, 0, 0xFFFF_FFFF]),
        (
            "SSAT16",
            0xF322_0107,
            [0xFF80_007F, 0xFF7F_0080, 0x007F_FF80, 0x0080_FF7F],
        ),
        (
            "USAT16",
            0xF3A2_0108,
            [0x0000_00FF, 0xFFFF_0100, 0x00FF_0000, 0x0100_FFFF],
        ),
    ] {
        assert_eq!(relative(instruction, "T1", word), bounds, "{word:x}");
    }
}

/// A row without effect shows only the pairs of the column that takes it: a failed condition, a store-exclusive without its
/// monitor, an unprivileged word whose privilege changes what it does (the facts): MSR of MSP (not of the APSR or of a view
/// without it), MRS of MSP and of CONTROL, whose value holds nPRIV, and CPS.
#[test]
fn a_row_without_effect_shows_no_pair_of_other_columns() {
    let check = |instruction: &str, word: u32, column: Column, level: usize, without: bool| {
        let p = plan(instruction, "T1");
        let c = p.columns.iter().position(|x| *x == column).unwrap();
        let mut levels = vec![0; p.columns.len()];
        levels[c] = level;
        let f = p.rule().fields_of(word);
        assert_eq!(
            p.without_effect(&levels, f),
            without.then_some(c),
            "{instruction}"
        );
    };
    // BEQ with Z clear and set.
    check("B", 0xD001, Column::Flags, 0, true);
    check("B", 0xD001, Column::Flags, 4, false);
    check("STREX", 0xE842_1301, Column::Monitor, 0, true);
    check("STREX", 0xE842_1301, Column::Monitor, 1, false);
    check("LDREX", 0xE852_1F01, Column::Monitor, 0, false);
    check("MSR (register)", 0xF382_8808, Column::Unprivileged, 1, true);
    check(
        "MSR (register)",
        0xF382_8800,
        Column::Unprivileged,
        1,
        false,
    );
    check(
        "MSR (register)",
        0xF382_8808,
        Column::Unprivileged,
        0,
        false,
    );
    check("MRS", 0xF3EF_8108, Column::Unprivileged, 1, true);
    check("MRS", 0xF3EF_8114, Column::Unprivileged, 1, true);
    check(
        "MSR (register)",
        0xF382_8805,
        Column::Unprivileged,
        1,
        false,
    );
    check("CPS", 0xB672, Column::Unprivileged, 1, true);
    let p = plan("STREX", "T1");
    let monitor = p
        .columns
        .iter()
        .position(|c| *c == Column::Monitor)
        .unwrap();
    for row in p.design().rows.iter().filter(|r| r.levels[monitor] == 0) {
        let pairs = p.shows(row).unwrap();
        assert!(
            pairs
                .iter()
                .all(|&(a, _, b, _)| a == monitor || b == monitor)
        );
    }
}

/// The cases of two rows of the committed add-immediate.txt, word and state, as the rules give them: level 0 of each column,
/// the markers, and the state preserved of number 0. A change of one changes the files, which can't be made again then.
#[test]
fn the_cases_of_the_committed_files_never_change() {
    let p = plan("ADD (immediate)", "T3");
    let rows = p.design().rows;
    let row = rows.iter().find(|r| r.name == "000").unwrap();
    let s = p.case(row).unwrap().case;
    // The first combination: the byte 1, S 0, Rn the low group's first (R0), Rd its first free one (R1) = 0 + 1.
    assert_eq!(s.insn, Insn::Wide(0xF100, 0x0101));
    let st = &s.state;
    assert_eq!(
        (st.regs[0], st.regs[1], st.regs[14], st.regs[15]),
        (0, 0x7843_0ED9, 0x10DB_713C, 0x2000_A5AC)
    );
    assert_eq!(
        (st.xpsr, st.msp, st.psp, st.basepri, st.control),
        (0x0100_0000, 0x2001_B840, 0x2001_B984, 0, 0)
    );
    let p = plan("ADD (immediate)", "T1");
    let row = p
        .others()
        .into_iter()
        .find(|r| r.name == "it-run-1")
        .unwrap();
    let s = p.case(&row).unwrap().case;
    // The first place, the last of its block: the second ITSTATE, NE, and the second of the flags it passes with, V alone;
    // the first combination (imm3 0, Rn R0, Rd R1), Rn's value its column's level from the row's number 0 on, the
    // column's place 2: the largest.
    assert_eq!(s.insn, Insn::Narrow(0x1C01));
    assert_eq!(
        (s.state.regs[0], s.state.regs[6], s.state.xpsr),
        (0x7FFF_FFFF, 0xD19C_6732, 0x1100_1800)
    );
}

/// The committed inputs of `encoding` in tests/vectors/inputs/`file`, each with an outcome in tests/vectors/expected/,
/// by their row's name.
fn committed(file: &str, encoding: &str) -> BTreeMap<String, Input> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors");
    let read = |dir: &str| std::fs::read_to_string(root.join(dir).join(file)).unwrap();
    let inputs = InputFile::parse(&read("inputs")).unwrap();
    let expected = ExpectedFile::parse(&read("expected"), &inputs).unwrap();
    let with_outcome = inputs.inputs.into_iter().zip(expected.lines);
    with_outcome
        .filter(|(i, _)| i.encoding == encoding)
        .map(|(i, _)| (i.row.clone(), i))
        .collect()
}

/// Whether the case of `row` is the committed `v`: its word and its whole state but PRIMASK and FAULTMASK, which the
/// expected line's masks set.
fn is_committed(p: &Plan<'_>, row: &Row, v: &Input) -> bool {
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
    p.case(row).is_some_and(|prepared| {
        prepared.case.insn == v.insn && key(&prepared.case.state) == key(&v.state)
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

/// The committed lines of each kind of row and role, word and state, so that each part's rule is pinned: a base
/// with an index, a branch target, a store-exclusive's monitor, a triple's row, a greedy design, the
/// levels of a list and of an immediate.
mod the_committed_lines_of_each_kind_of_row_never_change {
    use super::{Column, Plan, Row, level_of, pin};

    #[test]
    fn a_base_with_an_index() {
        pin(("LDR (register)", "T2"), "ldr-register.txt", |_, _| true, 2);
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
    fn a_list() {
        let list = |p: &Plan<'_>, r: &Row| level_of(p, r, Column::Field('r')) == Some(2);
        // A row for each base.
        pin(("LDM, LDMIA, LDMFD", "T1"), "ldm-ldmia-ldmfd.txt", list, 8);
    }

    #[test]
    fn an_immediate() {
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

/// The rows at an offset of the encoding `name` (an entry of the rules' list of encodings) raise UNALIGNED or access memory: the
/// word isn't UNDEFINED; one that must be aligned and names a base has the three.
pub(crate) fn its_rows_at_an_offset_are_accesses(name: &str) {
    let p = named(name);
    let others = p.others();
    let offsets: Vec<&Row> = others.iter().filter(|r| r.offset != 0).collect();
    let base = p.must_align() && p.rule.pattern.contains("nnn");
    assert_eq!(offsets.len(), if base { 3 } else { 0 }, "{name}");
    for row in offsets {
        let case = p.case(row).unwrap().case;
        let f = p.rule.fields_of(case.insn.word());
        assert!(!p.undefined(f), "{name} {}", row.name);
    }
}

/// The rows in IT blocks of the encoding `name` are of words the decoder doesn't call UNDEFINED and have an effect, but for a
/// store-exclusive's rows with its monitor open, which it has at each place, and the two of an UNDEFINED word, which an
/// encoding with one has; a place has both, executed and skipped.
pub(crate) fn its_rows_in_it_blocks_have_an_effect(name: &str) {
    let p = named(name);
    let others = p.others();
    let of = |kind: &str| others.iter().filter(|r| r.name.starts_with(kind)).count();
    let store = matches!(p.summary.monitor, Monitor::Store { .. });
    let counts = (of("it-run"), of("it-open"));
    assert_eq!(counts, (of("it-skip"), if store { 4 } else { 0 }), "{name}");
    let undefined = others.iter().filter(|r| r.name.starts_with("it-undefined"));
    let executes: Vec<bool> = undefined.map(|r| r.executes).collect();
    assert!(matches!(executes[..], [] | [true, false]), "{name}");
    for row in others.iter().filter(|r| r.name.starts_with("it-")) {
        check_it_row(&p, row, name);
    }
}

/// The plan of `name`, the instruction and the encoding.
fn named(name: &str) -> Plan<'static> {
    let (instruction, encoding) = name.rsplit_once(' ').unwrap();
    plan(instruction, encoding)
}

/// An UNDEFINED word's rows: P 0 and W 0 of a P, U, W form and a pc base, of which no other form has one.
#[test]
fn an_encoding_with_an_undefined_word_has_its_rows_in_it_blocks() {
    for (name, rows) in [
        ("LDR (immediate) T4", 2),
        ("LDRD (literal) T1", 2),
        ("STRBT T1", 2),
        ("STR (register) T2", 2),
        ("LDR (immediate) T3", 0),
        ("UDIV T1", 0),
    ] {
        let others = named(name).others();
        let of = others.iter().filter(|r| r.name.starts_with("it-undefined"));
        assert_eq!(of.count(), rows, "{name}");
    }
}

/// [`rows_in_it_blocks_have_an_effect`] of one row.
fn check_it_row(p: &Plan<'_>, row: &Row, name: &str) {
    let case = p.case(row).unwrap().case;
    let f = p.rule.fields_of(case.insn.word());
    let undefined = p.undefined(f);
    let at = format!("{name} {}", row.name);
    if row.name.starts_with("it-undefined") {
        assert!(undefined, "{at}");
    } else {
        let without = p.without_effect(&row.levels, f).is_some();
        let open = row.name.starts_with("it-open");
        assert_eq!((undefined, without), (false, open), "{at}");
    }
    assert_eq!(
        condition_passed(case.state.xpsr),
        row.executes,
        "{name} {}",
        row.name
    );
}

/// The encodings' places have every ITSTATE an IT instruction makes (AL's but) and most of them with every flags: 14
/// conditions with 1, 2, 4, and 8 patterns of the later instructions, 16 NZCV each.
#[test]
fn the_encodings_have_every_itstate_together() {
    let (mut states, mut pairs) = (BTreeSet::new(), BTreeSet::new());
    for place in 0..crate::rules::RULES.len() {
        for (n, executes) in (1..5).flat_map(|n| [(n, true), (n, false)]) {
            let x = case::it_state(place, n, executes);
            assert_eq!(condition_passed(x), executes);
            states.insert(x & 0x0600_FC00);
            pairs.insert((x & 0x0600_FC00, x >> 28));
        }
    }
    assert_eq!(states.len(), 14 * 15);
    assert!(pairs.len() > 1000, "{}", pairs.len());
}

/// SPSEL's levels: MSP, PSP, and PSP with MSP the same.
#[test]
fn the_stack_pointers_are_spsels_levels() {
    let p = plan("STRT", "T1");
    let mut seen = BTreeSet::new();
    for row in p.design().rows {
        let s = p.case(&row).unwrap().case.state;
        let level = level_of(&p, &row, Column::Spsel).unwrap();
        assert_eq!(
            (s.control >> 1 == 0, s.msp == s.psp),
            (level == 0, level == 2)
        );
        assert_eq!(s.regs[13], if level == 0 { s.msp } else { s.psp });
        seen.insert(level);
    }
    assert_eq!(seen, (0..3).collect());
}

/// P 0 and W 0 of a P, U, W form is UNDEFINED by the decoder; LDM's P and W are others.
#[test]
fn a_word_of_p_0_and_w_0_is_unindexed() {
    for (instruction, encoding, word, expected) in [
        ("LDR (immediate)", "T4", 0xF852_1A20, true),
        ("LDR (immediate)", "T4", 0xF852_1B20, false),
        ("LDR (immediate)", "T4", 0xF852_1C20, false),
        ("LDRD (immediate)", "T1", 0xE8D2_1303, true),
        ("LDM, LDMIA, LDMFD", "T2", 0xE892_0003, false),
        ("LDR (immediate)", "T3", 0xF8D2_1020, false),
    ] {
        let p = plan(instruction, encoding);
        let f = p.rule.fields_of(word);
        assert_eq!(p.undefined(f), expected, "{word:x}");
    }
}

/// SMLAD's products that only Ra makes fit have a row: both 2^30, Ra -2^31, each in its own register.
#[test]
fn a_corner_has_a_row() {
    let p = plan("SMLAD, SMLADX", "T1");
    let rows = p.design().rows;
    let triples = p.triples(&rows);
    let found = rows.iter().chain(&triples.rows).any(|row| {
        let case = p.case(row).unwrap().case;
        let f = p.rule().fields_of(case.insn.word());
        let value = |c| case.state.regs[f.get(c) as usize];
        ['n', 'm', 'a'].map(value) == [0x8000_8000, 0x8000_8000, 0x8000_0000]
    });
    assert!(found);
    assert!(
        p.wanted()
            .iter()
            .any(|t| triples.left.iter().all(|l| l.0 != *t))
    );
}

/// Every level of every column has a name of its own.
#[test]
fn every_level_has_its_name() {
    for (instruction, encoding) in [
        ("MSR (register)", "T1"),
        ("MRS", "T1"),
        ("LDR (register)", "T2"),
        ("BLX, BLXNS", "T1"),
        ("B", "T1"),
        ("LDREX", "T1"),
        ("SEL", "T1"),
    ] {
        let p = plan(instruction, encoding);
        let names = (0..p.columns.len())
            .flat_map(|c| (0..p.counts[c]).map(move |l| (c, l)))
            .map(|(c, l)| p.level_name(c, l));
        let names: Vec<String> = names.collect();
        let distinct: BTreeSet<&String> = names.iter().collect();
        assert_eq!(distinct.len(), names.len(), "{instruction}");
    }
}

/// Where SP isn't a state, MSP and PSP are the same in some rows and not in others, with each SPSEL and both with each other.
#[test]
fn the_stack_pointers_are_the_same_in_some_rows() {
    let p = plan("UDIV", "T1");
    assert!(!p.columns.contains(&Column::Spsel));
    let seen: BTreeSet<(bool, u32)> = cases(&p)
        .iter()
        .map(|c| (c.state.msp == c.state.psp, c.state.control >> 1))
        .collect();
    assert_eq!(seen.len(), 4);
}

/// The bytes the access of an SP-based load or store of `instruction` takes from its first address on: a word, a byte,
/// a halfword, a doubleword, or for LDM and STM 4 a register of its list.
fn access_bytes(instruction: &str, f: Fields) -> u32 {
    let name = instruction.split([' ', ',']).next().unwrap_or_default();
    if name.starts_with("LDM")
        || name.starts_with("STM")
        || name.starts_with("PUSH")
        || name.starts_with("POP")
    {
        return 4 * f.get('r').count_ones().max(1);
    }
    match name.trim_end_matches('T') {
        n if n.ends_with('D') => 8,
        n if n.ends_with('B') || n.ends_with("SB") => 1,
        n if n.ends_with('H') || n.ends_with("SH") => 2,
        _ => 4,
    }
}

/// The cases of the SP-based loads and stores whose instruction `of` takes, each checked to stay inside the stack
/// window: SP plus what the first word of its access adds to the base ([`Plan::added`]) and the access's bytes
/// (layout.md "Tests that decide done"). How many.
fn sp_based_cases_inside_the_stack_window(of: fn(&str) -> bool) -> usize {
    let encodings = sp_based_encodings(of).into_iter();
    encodings
        .map(|(class, e, rule)| sp_based_cases_of(class, e, rule))
        .sum()
}

/// The encodings of a base field whose instruction `of` takes, in the tables' order: the class, the encoding's number,
/// and its rule.
fn sp_based_encodings(of: fn(&str) -> bool) -> Vec<(Class, usize, &'static Rule)> {
    let mut out = Vec::new();
    for class in Class::all() {
        let rules = (0..class.encodings().len()).filter_map(|e| class.rule(e).map(|r| (e, r)));
        for (e, rule) in rules.filter(|(_, r)| of(r.instruction)) {
            let Class::Described(i) = class else {
                continue;
            };
            let bases = [FieldKind::Base, FieldKind::WbBase];
            if typed::fields((i, e), rule).iter().any(|f| f.of(&bases)) {
                out.push((class, e, rule));
            }
        }
    }
    out
}

/// The cases of the encoding `e` of `class` of the base SP, each checked to stay inside the stack window, as
/// [`sp_based_cases_inside_the_stack_window`] says. How many.
fn sp_based_cases_of(class: Class, e: usize, rule: &Rule) -> usize {
    let stack = u64::from(layout::STACK)..=u64::from(layout::STACK_TOP);
    let mut seen = 0;
    let p = Plan::new(class, e, rule);
    let on_sp = cases(&p)
        .into_iter()
        .filter(|c| p.role_registers(rule.fields_of(c.insn.word()))[0] == Some(13));
    for case in on_sp {
        let f = rule.fields_of(case.insn.word());
        let index = p.role_registers(f)[1].map(|r| case.state.regs[r as usize]);
        let first = case.state.regs[13].wrapping_add(p.added(f, index));
        let end = u64::from(first) + u64::from(access_bytes(rule.instruction, f));
        assert!(
            stack.contains(&u64::from(first)) && stack.contains(&end),
            "{} {} {}: SP {:#x}, {first:#x}..{end:#x}",
            rule.instruction,
            rule.encoding,
            case.insn,
            case.state.regs[13]
        );
        seen += 1;
    }
    seen
}

/// Every case of an SP-based load other than LDR stays inside the stack window.
#[test]
fn an_sp_based_other_load_stays_inside_the_stack_window() {
    let seen =
        sp_based_cases_inside_the_stack_window(|i| i.starts_with("LD") && !i.starts_with("LDR"));
    assert!(seen > 100, "{seen}");
}

/// The SP-based LDR and STR encodings, each with the number of its cases inside the stack window: at least so many.
type SpBased = (&'static str, usize);

/// The check `check` of the SP-based encoding `entry`.
fn sp_based(entry: SpBased, check: fn(SpBased)) {
    check(entry);
}

/// A test per SP-based encoding: `stack::strd_immediate_t1::stays_inside_the_stack_window`.
mod stack {
    use super::{SpBased, sp_based, sp_based_encodings};

    /// A prefix of the instructions' names, with the predicate of it.
    type Prefix = (&'static str, fn(&str) -> bool);

    /// The SP-based LDR and STR encodings are each [`SP_BASED`]'s, in the tables' order, and each kind's cases inside the
    /// stack window are more than 300.
    #[test]
    fn every_sp_based_ldr_and_str_has_its_test() {
        let of: [Prefix; 2] = [
            ("LDR", |i| i.starts_with("LDR")),
            ("STR", |i| i.starts_with("STR")),
        ];
        for (prefix, of) in of {
            let encodings = sp_based_encodings(of).into_iter();
            let names: Vec<String> = encodings
                .map(|(_, _, r)| format!("{} {}", r.instruction, r.encoding))
                .collect();
            let listed: Vec<&SpBased> = SP_BASED
                .iter()
                .filter(|(n, _)| n.starts_with(prefix))
                .collect();
            assert_eq!(
                listed.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
                names,
                "{prefix}"
            );
            let seen: usize = listed.iter().map(|(_, min)| min).sum();
            assert!(seen > 300, "{prefix}: {seen}");
        }
    }

    sim_test_support::test_each!(sp_based; const SP_BASED: &[SpBased] = [
        ldrex_t1 = ("LDREX T1", 21),
        ldrexb_t1 = ("LDREXB T1", 12),
        ldrexh_t1 = ("LDREXH T1", 12),
        ldrt_t1 = ("LDRT T1", 14),
        ldrbt_t1 = ("LDRBT T1", 18),
        ldrht_t1 = ("LDRHT T1", 18),
        ldrsbt_t1 = ("LDRSBT T1", 18),
        ldrsht_t1 = ("LDRSHT T1", 18),
        ldr_immediate_t1 = ("LDR (immediate) T1", 0),
        ldr_immediate_t3 = ("LDR (immediate) T3", 13),
        ldr_immediate_t4 = ("LDR (immediate) T4", 23),
        ldr_register_t1 = ("LDR (register) T1", 0),
        ldr_register_t2 = ("LDR (register) T2", 11),
        ldrb_immediate_t1 = ("LDRB (immediate) T1", 0),
        ldrb_immediate_t2 = ("LDRB (immediate) T2", 17),
        ldrb_immediate_t3 = ("LDRB (immediate) T3", 27),
        ldrb_register_t1 = ("LDRB (register) T1", 0),
        ldrb_register_t2 = ("LDRB (register) T2", 11),
        ldrh_immediate_t1 = ("LDRH (immediate) T1", 0),
        ldrh_immediate_t2 = ("LDRH (immediate) T2", 17),
        ldrh_immediate_t3 = ("LDRH (immediate) T3", 27),
        ldrh_register_t1 = ("LDRH (register) T1", 0),
        ldrh_register_t2 = ("LDRH (register) T2", 11),
        ldrsb_immediate_t1 = ("LDRSB (immediate) T1", 17),
        ldrsb_immediate_t2 = ("LDRSB (immediate) T2", 27),
        ldrsb_register_t1 = ("LDRSB (register) T1", 0),
        ldrsb_register_t2 = ("LDRSB (register) T2", 11),
        ldrsh_immediate_t1 = ("LDRSH (immediate) T1", 17),
        ldrsh_immediate_t2 = ("LDRSH (immediate) T2", 27),
        ldrsh_register_t1 = ("LDRSH (register) T1", 0),
        ldrsh_register_t2 = ("LDRSH (register) T2", 11),
        ldrd_immediate_t1 = ("LDRD (immediate) T1", 21),
        strex_t1 = ("STREX T1", 33),
        strexb_t1 = ("STREXB T1", 21),
        strexh_t1 = ("STREXH T1", 21),
        strt_t1 = ("STRT T1", 24),
        strbt_t1 = ("STRBT T1", 24),
        strht_t1 = ("STRHT T1", 24),
        str_immediate_t1 = ("STR (immediate) T1", 0),
        str_immediate_t3 = ("STR (immediate) T3", 26),
        str_immediate_t4 = ("STR (immediate) T4", 18),
        str_register_t1 = ("STR (register) T1", 0),
        str_register_t2 = ("STR (register) T2", 36),
        strb_immediate_t1 = ("STRB (immediate) T1", 0),
        strb_immediate_t2 = ("STRB (immediate) T2", 28),
        strb_immediate_t3 = ("STRB (immediate) T3", 16),
        strb_register_t1 = ("STRB (register) T1", 0),
        strb_register_t2 = ("STRB (register) T2", 50),
        strh_immediate_t1 = ("STRH (immediate) T1", 0),
        strh_immediate_t2 = ("STRH (immediate) T2", 28),
        strh_immediate_t3 = ("STRH (immediate) T3", 16),
        strh_register_t1 = ("STRH (register) T1", 0),
        strh_register_t2 = ("STRH (register) T2", 50),
        strd_immediate_t1 = ("STRD (immediate) T1", 95),
    ]; [
        stays_inside_the_stack_window = crate::plan::tests::an_sp_based_encoding_stays_inside_the_stack_window,
        ]);
}

/// Every case of the SP-based encoding `name` stays inside the stack window, at least `min` of them.
pub(crate) fn an_sp_based_encoding_stays_inside_the_stack_window((name, min): SpBased) {
    let (instruction, encoding) = name.rsplit_once(' ').unwrap();
    let (class, e) = place(instruction, encoding);
    let seen = sp_based_cases_of(class, e, rule(instruction, encoding).unwrap());
    assert!(seen >= min, "{name}: {seen}");
}

/// Every case of an SP-based store other than STR stays inside the stack window.
#[test]
fn an_sp_based_other_store_stays_inside_the_stack_window() {
    let seen =
        sp_based_cases_inside_the_stack_window(|i| i.starts_with("ST") && !i.starts_with("STR"));
    assert!(seen > 100, "{seen}");
}
