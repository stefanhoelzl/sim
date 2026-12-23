//! The tests of the choosing: the classes' names, the UNPREDICTABLE edges by probing, the values of a type of its own
//! given the fields before it, and a register's classes.

use super::*;
use crate::plan::typed::at;

/// The plan of `instruction`'s `encoding`.
fn plan(instruction: &str, encoding: &str) -> Plan {
    Plan::new(at(instruction, encoding))
}

/// The choices of the field `name` of `p` after the word `word`'s earlier fields, at no rotation.
fn choices_of(p: &Plan, name: &str, word: u32) -> Vec<Choice> {
    let slot = p
        .slots
        .iter()
        .find(|s| s.name == name)
        .expect("the name is in the list");
    let mut out = Vec::new();
    p.choices(&slot.chooser, word, 0, &mut out);
    out
}

/// The values of the class `class` among `choices`.
fn of_class(choices: &[Choice], class: Class) -> Vec<u32> {
    let chosen = choices.iter().filter(|c| c.class == class);
    chosen.map(|c| c.value).collect()
}

/// The classes of the field `name` of `p` in `word`.
fn classes(p: &Plan, name: &str, word: u32) -> Vec<Class> {
    let slot = p
        .slots
        .iter()
        .find(|s| s.name == name)
        .expect("the name is in the list");
    let mut out = Vec::new();
    p.classes_of(&slot.chooser, word, &mut out);
    out
}

/// The word of `p` with the fields `values` set, by name.
fn word(p: &Plan, values: &[(&str, u32)]) -> u32 {
    let set = values.iter().map(|&(name, v)| {
        let field = p
            .fields
            .iter()
            .find(|f| f.name == name)
            .expect("the name is in the list");
        field.bits.deposit(v)
    });
    set.fold(p.fixed.1, |w, bits| w | bits)
}

#[test]
fn each_class_has_its_name() {
    let names = [
        Class::Group(Group::Sp),
        Class::Same("Rn"),
        Class::Pattern(0x55, 0),
        Class::Pattern(2, 21),
        Class::Edge(Edge::Below),
        Class::Edge(Edge::Above),
        Class::Number,
    ]
    .map(Class::name);
    assert_eq!(
        names,
        ["sp", "sameRn", "55", "2/21", "below", "above", "number"]
    );
}

/// UBFX's width: "if msbit > 31 then UNPREDICTABLE" [DDI0553 rB.z §C2.4.258 p.969]. Given the lsb, the width of msbit
/// 31 is the edge below; at lsb 0 no width is UNPREDICTABLE, and none is an edge.
#[test]
fn a_width_has_its_edge_below_msbit_32() {
    let p = plan("UBFX", "T1");
    for lsb in [1, 6, 16, 21, 24, 31] {
        let choices = choices_of(&p, "widthm1", word(&p, &[("lsb", lsb)]));
        assert_eq!(
            of_class(&choices, Class::Edge(Edge::Below)),
            [31 - lsb],
            "{lsb}"
        );
        assert_eq!(of_class(&choices, Class::Edge(Edge::Above)), [], "{lsb}");
    }
    let at_0 = choices_of(&p, "widthm1", word(&p, &[("lsb", 0)]));
    assert!(at_0.iter().all(|c| !matches!(c.class, Class::Edge(_))));
}

/// BFI's msb: "if msbit < lsbit then UNPREDICTABLE" [DDI0553 rB.z §C2.4.22 p.573]: the msb at the lsb is the edge above.
/// The lsb before it has no edge, though with the msb 0 an lsb above 0 is UNPREDICTABLE: the condition is the msb's, and
/// with the msb at its last test value the lsb's edge lies elsewhere.
#[test]
fn an_edge_is_of_the_field_whose_condition_it_is() {
    let p = plan("BFI", "T1");
    let choices = choices_of(&p, "msb", word(&p, &[("lsb", 6)]));
    assert_eq!(of_class(&choices, Class::Edge(Edge::Above)), [6]);
    let lsb = choices_of(&p, "lsb", 0);
    assert!(lsb.iter().all(|c| !matches!(c.class, Class::Edge(_))));
}

/// An edge that is one of the type's test values has both classes, the pattern's and the edge's; a value next to no
/// UNPREDICTABLE one has only its pattern's.
#[test]
fn an_edge_that_is_a_test_value_has_both_classes() {
    let p = plan("BFI", "T1");
    let w = word(&p, &[("lsb", 6), ("msb", 6)]);
    assert_eq!(
        classes(&p, "msb", w),
        [Class::Pattern(6, 0), Class::Edge(Edge::Above)]
    );
    let w = word(&p, &[("lsb", 6), ("msb", 16)]);
    assert_eq!(classes(&p, "msb", w), [Class::Pattern(16, 0)]);
}

/// A list of LDM T1 is UNPREDICTABLE empty [DDI0553 rB.z §C2.4.76 p.659]: the list of R0 is the edge above the empty
/// one; POP's empty list with the pc stands (P 1), and is no edge.
#[test]
fn a_lists_edge_is_next_to_the_empty_list() {
    let ldm = plan("LDM, LDMIA, LDMFD", "T1");
    let choices = choices_of(&ldm, "register_list", word(&ldm, &[("Rn", 1)]));
    assert_eq!(of_class(&choices, Class::Edge(Edge::Above)), [1]);
    let pop = plan("LDM, LDMIA, LDMFD", "T3");
    let with_pc = choices_of(&pop, "register_list", word(&pop, &[("P", 1)]));
    assert!(with_pc.iter().all(|c| !matches!(c.class, Class::Edge(_))));
    assert!(with_pc.iter().any(|c| c.value == 0));
}

/// An edge is between this encoding's standing and UNPREDICTABLE words: LDRD's imm8 with P 0 and W 0, of which the
/// tables find other encodings, has none.
#[test]
fn no_edge_lies_at_another_encodings_word() {
    let p = plan("LDRD (immediate)", "T1");
    let choices = choices_of(
        &p,
        "imm8",
        word(&p, &[("P", 0), ("W", 0), ("Rn", 1), ("Rt", 2), ("Rt2", 3)]),
    );
    assert!(choices.iter().all(|c| !matches!(c.class, Class::Edge(_))));
}

/// MSR's `SYSm` given its `mask`: with 01 only the xPSR's views 0 to 3, since `mask` other than 10 with `SYSm` above 3
/// is UNPREDICTABLE [DDI0553 rB.z §C2.4.126]; with 10 every special register the decoder knows.
#[test]
fn values_of_their_own_are_those_accepted_after_the_fields_before() {
    let p = plan("MSR (register)", "T1");
    let sysm = |mask: u32| {
        let choices = choices_of(&p, "SYSm", word(&p, &[("Rn", 1), ("mask", mask)]));
        choices.iter().map(|c| c.value).collect::<Vec<u32>>()
    };
    assert_eq!(sysm(0b01), [0, 1, 2, 3]);
    let all = sysm(0b10);
    assert!(
        all.len() > 4 && all.contains(&20) && !all.contains(&4),
        "{all:?}"
    );
    let mask = choices_of(&p, "mask", word(&p, &[("Rn", 1)]));
    assert_eq!(mask.iter().map(|c| c.value).collect::<Vec<_>>(), [1, 2, 3]);
}

/// A reserved hint's number is one value the decoder accepts, by the rotation, of the class "number".
#[test]
fn a_number_rotates_over_the_accepted_values() {
    let p = plan("Reserved hint", "T1");
    let slot = p
        .slots
        .iter()
        .find(|s| s.name == "hint")
        .expect("the name is in the list");
    let mut out = Vec::new();
    let values: Vec<u32> = (0..11)
        .map(|rotation| {
            p.choices(&slot.chooser, 0, rotation, &mut out);
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].class, Class::Number);
            out[0].value
        })
        .collect();
    assert_eq!(values, (5..16).collect::<Vec<_>>());
    assert_eq!(classes(&p, "hint", word(&p, &[("hint", 2)])), []);
}

/// A register is its group's or the same as an earlier register field's, whatever the verdict says of it: the word's
/// standing is the leaf's.
#[test]
fn a_register_is_its_group_or_an_earlier_fields() {
    let p = plan("UDIV", "T1");
    let w = word(&p, &[("Rn", 3), ("Rd", 13), ("Rm", 3)]);
    assert_eq!(classes(&p, "Rd", w), [Class::Group(Group::Sp)]);
    assert_eq!(classes(&p, "Rm", w), [Class::Same("Rn")]);
    let choices = choices_of(&p, "Rd", word(&p, &[("Rn", 3)]));
    let groups = [Group::Low, Group::High, Group::Sp, Group::Lr, Group::Pc];
    for g in groups {
        assert_eq!(of_class(&choices, Class::Group(g)).len(), 1, "{g:?}");
    }
    assert_eq!(of_class(&choices, Class::Same("Rn")), [3]);
}

/// Each register is among its own group's registers: [`Group::of`]'s match restates [`Group::registers`].
#[test]
fn each_register_is_among_its_groups_registers() {
    for r in 0..16 {
        assert!(Group::of(r).registers().contains(&r), "R{r}");
    }
}

/// A register field of every encoding of the tables has at most 4 bits, so that its register is a bit of a set of 16
/// ([`registers`]).
#[test]
fn every_register_field_has_at_most_4_bits() {
    let tables = sim_arch_armv8m::descriptions::TABLES.instructions();
    for (i, instruction) in tables.iter().enumerate() {
        for (e, encoding) in instruction.encodings().iter().enumerate() {
            for field in crate::plan::typed::fields((i, e)) {
                assert!(
                    !field.is_register() || field.bits.len() <= 4,
                    "{} {}: {}",
                    instruction.name(),
                    encoding.name(),
                    field.name
                );
            }
        }
    }
}

/// A combination's classes give no word where a field doesn't choose its first class after the fields before it: UBFX's
/// width has no edge at lsb 0.
#[test]
fn a_class_the_field_doesnt_choose_there_gives_no_word() {
    let p = plan("UBFX", "T1");
    let class_of = |name: &str, class: Class| {
        let slot = p
            .slots
            .iter()
            .find(|s| s.name == name)
            .expect("the name is in the list");
        1 << slot
            .classes
            .iter()
            .position(|c| *c == class)
            .expect("the item is in the list")
    };
    let levels = [
        class_of("Rn", Class::Group(Group::Low)),
        class_of("lsb", Class::Pattern(0, 0)),
        class_of("Rd", Class::Group(Group::Low)),
        class_of("widthm1", Class::Edge(Edge::Below)),
    ];
    assert_eq!(p.slots.len(), levels.len());
    assert_eq!(p.instantiate(&levels, &[0; 4]), None);
    let shown = [
        levels[0],
        levels[1],
        levels[2],
        class_of("widthm1", Class::Pattern(0x1F, 0)),
    ];
    assert!(p.instantiate(&shown, &[0; 4]).is_some());
}
