//! The test values of each field type, and an encoding's fields as the plan sees them.

use super::*;
use crate::rules::rule;

/// The test values of the field `name` of `instruction`'s `encoding`.
fn of(instruction: &str, encoding: &str, name: &str) -> Vec<Level> {
    values(&column(instruction, encoding, name)).unwrap()
}

/// The first values of each list.
fn plain(values: &[u32]) -> Vec<Level> {
    values.iter().map(|&v| (v, 0)).collect()
}

#[test]
fn a_register_has_each_of_its_values() {
    assert_eq!(
        of("ADD (register)", "T3", "Rn"),
        plain(&(0..16).collect::<Vec<_>>())
    );
    assert_eq!(
        of("ADD (register)", "T1", "Rm"),
        plain(&(0..8).collect::<Vec<_>>())
    );
    assert_eq!(of("LDR (immediate)", "T4", "Rn").len(), 16, "a base");
    assert_eq!(of("BX, BXNS", "T1", "Rm").len(), 16, "a target");
}

#[test]
fn a_condition_has_0_to_13_and_a_mask_each_but_0() {
    assert_eq!(of("B", "T1", "cond"), plain(&(0..14).collect::<Vec<_>>()));
    assert_eq!(of("IT", "T1", "mask"), plain(&(1..16).collect::<Vec<_>>()));
}

#[test]
fn an_immediate_has_its_ends_and_patterns() {
    let imm = of("ADD (immediate)", "T1", "imm3");
    assert_eq!(imm, plain(&[0, 7, 1, 4, 5, 6]));
    assert_eq!(of("LDR (immediate)", "T4", "P"), plain(&[0, 1]), "a flag");
    assert_eq!(of("NOCP", "T1", "o"), plain(&[0, 1]), "an opaque bit");
}

#[test]
fn a_shift_type_holds_four_amounts_each() {
    let shift = of("ADD (register)", "T3", "sr_type");
    let amounts = |y: u32| {
        shift
            .iter()
            .filter(|l| l.0 == y)
            .map(|l| l.1)
            .collect::<Vec<_>>()
    };
    assert_eq!(amounts(0), [0, 1, 31, 21]);
    assert_eq!(amounts(1), [0, 1, 31, 6]);
    assert_eq!(amounts(3), [0, 1, 31, 21]);
    assert_eq!(
        of("ADD (register)", "T3", "imm5"),
        [(0, 0)],
        "the amount alone"
    );
}

#[test]
fn a_list_has_all_ends_patterns_and_their_complements() {
    let list = of("LDM, LDMIA, LDMFD", "T1", "register_list");
    assert_eq!(&list[..3], plain(&[0xFF, 1, 0x80]));
    assert!(list.contains(&(0x55, 0)) && list.contains(&(0xAA, 0)));
}

#[test]
fn a_modified_immediate_has_each_form() {
    let forms: Vec<u32> = of("ADD (immediate)", "T3", "imm12")
        .iter()
        .map(|l| l.0 >> 8)
        .collect();
    assert_eq!(forms.len(), 16);
    assert!((0..16).all(|f| forms.contains(&f) || f > 3), "{forms:?}");
}

/// A type of values of its own gives those the decode tables accept [DDI0553 rB.z §C2.4.125, §C2.4.66, §C2.4.121].
#[test]
fn values_of_their_own_are_those_the_decoder_accepts() {
    let sysm = plain(&[0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19, 20]);
    assert_eq!(of("MRS", "T1", "SYSm"), sysm);
    assert_eq!(
        of("IT", "T1", "firstcond"),
        plain(&(0..15).collect::<Vec<_>>())
    );
    assert_eq!(
        of("MOV, MOVS (register-shifted register)", "T1", "op"),
        plain(&[2, 3, 4, 7])
    );
    assert_eq!(of("UXTB", "T2", "rotate"), plain(&[0, 1, 2, 3]));
    let hints = of("Reserved hint", "T1", "hint");
    assert_eq!(hints, plain(&(5..16).collect::<Vec<_>>()));
}

/// The plan's fields are the decoder's but the should-be ones, named by the rule's letter of their bits.
#[test]
fn the_fields_take_the_rules_letters_and_the_types_roles() {
    let rule = rule("ADD (register)", "T3").unwrap();
    let all = fields(at("ADD (register)", "T3"), rule);
    let named: Vec<(char, FieldKind)> = all.iter().map(|f| (f.letter, f.kind)).collect();
    assert_eq!(
        named,
        [
            ('S', FieldKind::SBit),
            ('n', FieldKind::Src),
            ('i', FieldKind::ShiftAmount),
            ('d', FieldKind::Dst),
            ('y', FieldKind::ShiftType),
            ('m', FieldKind::Src),
        ]
    );
    let by = |c: char| all.iter().find(|f| f.letter == c).unwrap();
    assert!(by('n').is_read() && !by('d').is_read() && by('d').is_register());
    assert!(by('y').is_shift() && by('y').is_operation() && by('S').is_operation());
    assert!(by('i').is_amount() && !by('n').is_operation() && !by('n').is_condition());
}

#[test]
fn a_hints_number_a_condition_and_the_roles_are_told_by_their_types() {
    let field = |kind, width: u32| Field {
        letter: 'x',
        kind,
        bits: Bits::new(u32::MAX >> (32 - width)),
        levels: Vec::new(),
    };
    assert!(field(FieldKind::Hint, 4).is_number() && !field(FieldKind::Hint, 4).is_operation());
    assert!(field(FieldKind::Cond, 4).is_condition());
    assert!(field(FieldKind::SysM, 8).is_operation() && !field(FieldKind::Imm, 8).is_operation());
    for kind in [
        FieldKind::Base,
        FieldKind::WbBase,
        FieldKind::Index,
        FieldKind::Target,
    ] {
        assert!(
            field(kind, 4).is_register() && !field(kind, 4).is_read(),
            "{kind:?}"
        );
        assert!(field(kind, 4).of(&[kind]));
    }
    assert!(field(FieldKind::SrcDstPc, 4).is_read());
}
