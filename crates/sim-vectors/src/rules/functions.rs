//! The field functions: their verdicts, and the predicate they make.

use super::*;

/// A rule of an msb `w` not below an lsb `n`, choosing the msb at the lsb and 0.
const BOUNDED: Rule = r("X", "T1", "nnnn wwww").functions(&[(
    "w",
    Function::forbid(|f, w| w < f.get('n')).choose(&[|f| f.get('n'), |_| 0]),
)]);

#[test]
fn a_function_forbids_and_chooses() {
    let f = BOUNDED.fields_of(0x35);
    // Built at run time, as BOUNDED's.
    let function = Function::forbid(|f, w| w < f.get('n')).choose(&[|f| f.get('n'), |_| 0]);
    assert_eq!(function.verdict(f, 2), Verdict::Forbidden);
    assert_eq!(function.verdict(f, 3), Verdict::Chosen);
    assert_eq!(function.verdict(f, 4), Verdict::NotChosen);
    assert_eq!(
        function.verdict(f, 0),
        Verdict::Forbidden,
        "a forbidden pick"
    );
    assert!(BOUNDED.forbids(BOUNDED.fields_of(0x32)) && !BOUNDED.forbids(f));
    let declared = BOUNDED.functions[0].1;
    assert!((0..16).all(|v| declared.verdict(f, v) == function.verdict(f, v)));
    assert!((NO_SP.forbidden)(f, 13) && (NO_PC.forbidden)(f, 15) && !(NO_PC.forbidden)(f, 13));
}

/// A function sees only the fields before it in pattern order: MOV (register) T3's Rd 13 is forbidden by the shift
/// type after it, which the predicate gives the fields S, imm3:imm2, and Rd.
#[test]
fn a_function_sees_the_fields_before_it() {
    let mov = rule("MOV (register)", "T3").unwrap();
    let order: Vec<char> = mov.in_order().map(|(c, _, _)| c).collect();
    assert_eq!(order, ['S', 'i', 'd', 'y', 'm']);
    // MOV.W SP, R0, LSR #1 [DDI0553 rB.z §C2.4.120 p.744].
    assert!(mov.forbids(mov.fields_of(0xEA4F_0D50)));
    assert!(!mov.forbids(mov.fields_of(0xEA4F_0D00)));
}

/// Every letter a rule's functions name is one of its fields, and no field has two functions.
#[test]
fn each_function_is_of_one_field() {
    for rule in &RULES {
        let fields: Vec<char> = rule.in_order().map(|(c, _, _)| c).collect();
        let named: String = rule.functions.iter().map(|(l, _)| *l).collect();
        let name = format!("{} {}", rule.instruction, rule.encoding);
        assert!(named.chars().all(|c| fields.contains(&c)), "{name}");
        let mut unique: Vec<char> = named.chars().collect();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), named.len(), "{name}");
        if let Some((letter, _)) = rule.chosen {
            assert!(
                rule.operands().contains(&letter),
                "{name}: no value column {letter}"
            );
        }
    }
}
