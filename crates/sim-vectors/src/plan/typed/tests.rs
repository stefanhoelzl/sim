//! The test values of each field type, and an encoding's fields as the plan sees them.

use super::*;
use crate::plan::Plan;

/// The test values of the field `name` of `instruction`'s `encoding`.
fn of(instruction: &str, encoding: &str, name: &str) -> Vec<Level> {
    values(&column(instruction, encoding, name)).expect("the column has levels")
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

/// The values the plan keeps of the field `name` of values of its own of `instruction`'s `encoding`.
fn kept(instruction: &str, encoding: &str, name: &str) -> Vec<u32> {
    Plan::new(at(instruction, encoding)).accepted_values(name)
}

/// A type of values of its own lists every value of its field, and the plan keeps those the decode tables accept
/// [DDI0553 rB.z §C2.4.125, §C2.4.66, §C2.4.121].
#[test]
fn values_of_their_own_are_those_the_decoder_accepts() {
    assert_eq!(
        of("MRS", "T1", "SYSm"),
        plain(&(0..256).collect::<Vec<_>>())
    );
    let sysm = [0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19, 20];
    assert_eq!(kept("MRS", "T1", "SYSm"), sysm);
    assert_eq!(kept("IT", "T1", "firstcond"), (0..15).collect::<Vec<_>>());
    assert_eq!(
        kept("MOV, MOVS (register-shifted register)", "T1", "op"),
        [2, 3, 4, 7]
    );
    assert_eq!(kept("UXTB", "T2", "rotate"), [0, 1, 2, 3]);
    assert_eq!(
        kept("Reserved hint", "T1", "hint"),
        (5..16).collect::<Vec<_>>()
    );
}

/// The plan's fields are the decoder's but the should-be ones, with its names.
#[test]
fn the_fields_take_the_decoders_names_and_the_types_roles() {
    let all = fields(at("ADD (register)", "T3"));
    let named: Vec<(&str, FieldKind)> = all.iter().map(|f| (f.name, f.kind)).collect();
    assert_eq!(
        named,
        [
            ("S", FieldKind::SBit),
            ("Rn", FieldKind::Src),
            ("imm5", FieldKind::ShiftAmount),
            ("Rd", FieldKind::Dst),
            ("sr_type", FieldKind::ShiftType),
            ("Rm", FieldKind::Src),
        ]
    );
    let by = |name: &str| {
        all.iter()
            .find(|f| f.name == name)
            .expect("the name is in the list")
    };
    assert!(by("Rn").is_read() && !by("Rd").is_read() && by("Rd").is_register());
    assert!(by("sr_type").is_shift() && by("sr_type").is_operation() && by("S").is_operation());
    assert!(by("imm5").is_amount() && !by("Rn").is_operation() && !by("Rn").is_condition());
}

#[test]
fn a_hints_number_a_condition_and_the_roles_are_told_by_their_types() {
    let field = |kind, width: u32| Field {
        name: "x",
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

/// A field's value joins its parts in pattern order: ADD (immediate) T3's `i:imm3:imm8`, and ADD (register) T2's Rdn
/// `D:ddd` beside its Rm; a name the encoding hasn't is 0.
#[test]
fn fields_concatenate_their_bits_in_order() {
    let all = fields(at("ADD (immediate)", "T3"));
    let f = Fields::new(0xF102_0301, &all);
    assert_eq!(
        (
            f.get("Rn"),
            f.get("Rd"),
            f.get("imm12"),
            f.get("S"),
            f.get("x")
        ),
        (2, 3, 1, 0, 0)
    );
    assert_eq!(f.of_kind(FieldKind::ModImm), 1);
    assert_eq!(f.of_kind(FieldKind::RegList), 0);
    let g = Fields::new(0xF50E_330B, &all);
    assert_eq!(g.get("imm12"), 0b1011_0000_1011);
    let split = fields(at("ADD (register)", "T2"));
    let h = Fields::new(0x4488, &split);
    assert_eq!((h.get("Rm"), h.get("Rdn")), (1, 8));
}

/// An encoding's fixed bits are its pattern's and its should-be fields' at their values.
#[test]
fn a_pattern_gives_its_width_and_its_fixed_bits() {
    let encoding = |instruction, name| {
        let (i, e) = at(instruction, name);
        &TABLES.instructions()[i].encodings()[e]
    };
    let t1 = encoding("ADD (immediate)", "T1");
    assert_eq!((t1.pattern().bits(), fixed(t1)), (16, 0x1C00));
    let t3 = encoding("ADD (immediate)", "T3");
    assert_eq!((t3.pattern().bits(), fixed(t3)), (32, 0xF100_0000));
    // MRS T1's should-be bits 19:16 are ones [DDI0553 rB.z §C2.4.125 p.755].
    assert_eq!(fixed(encoding("MRS", "T1")) & 0x000F_0000, 0x000F_0000);
}

/// A field's bits stand alone, its value deposited and extracted in their order.
#[test]
fn a_split_field_has_its_bits_alone_and_its_value_in_their_order() {
    let all = fields(at("ADD (immediate)", "T3"));
    let widths: Vec<(&str, usize)> = all.iter().map(|f| (f.name, f.bits.len())).collect();
    assert_eq!(widths, [("imm12", 12), ("S", 1), ("Rn", 4), ("Rd", 4)]);
    for (name, v) in [("imm12", 0x9A3), ("Rn", 0b1101), ("Rd", 0b0010)] {
        let bits = all
            .iter()
            .find(|f| f.name == name)
            .expect("the name is in the list")
            .bits;
        assert_eq!(bits.extract(bits.deposit(v)), v, "{name}");
        let f = Fields::new(bits.deposit(v), &all);
        assert_eq!(f.get(name), v, "{name}");
        let others = all.iter().filter(|o| o.name != name);
        assert!(others.into_iter().all(|o| f.get(o.name) == 0), "{name}");
    }
    assert_eq!(Bits::NONE.extract(u32::MAX), 0);
}

/// A barrier's option is a type of values of its own (the human, 2026-12-07): every value of DMB and ISB, DSB's but 0
/// and 4, which are SSBB and PSSBB [DDI0553 rB.z §C2.4.59 p.633].
#[test]
fn a_barriers_options_are_every_value_the_decoder_accepts() {
    assert_eq!(
        of("DMB", "T1", "option"),
        plain(&(0..16).collect::<Vec<_>>())
    );
    assert_eq!(kept("DMB", "T1", "option"), (0..16).collect::<Vec<_>>());
    assert_eq!(kept("ISB", "T1", "option"), (0..16).collect::<Vec<_>>());
    let dsb: Vec<u32> = (1..16).filter(|&v| v != 4).collect();
    assert_eq!(kept("DSB", "T1", "option"), dsb);
}

/// Depositing and extracting an FP register's five bits are inverses for each rotation, where the bits lie apart and where
/// they lie next to each other.
#[test]
fn a_rotated_value_is_extracted_as_it_was_deposited() {
    for mask in [1 << 22 | 0xF << 12, 0b1_1111 << 3] {
        for turn in 0..5 {
            let bits = Bits { mask, turn };
            for v in 0..32 {
                let word = bits.deposit(v);
                assert_eq!(word & !mask, 0);
                assert_eq!(bits.extract(word), v, "{mask:08x} turned by {turn}");
                assert_eq!(bits.deposit(bits.extract(word)), word);
            }
        }
    }
}
