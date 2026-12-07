use std::collections::BTreeSet;

use super::*;
use crate::format::Insn;

/// The same plan, the same inputs; every id once.
#[test]
fn the_inputs_are_the_same_on_every_run_and_their_ids_unique() {
    for slug in ["cmp-register", "ldr-immediate"] {
        let class = Class::find(slug).unwrap();
        let first = inputs(class);
        assert_eq!(inputs(class), first, "{slug}");
        let ids: BTreeSet<String> = first.inputs.iter().map(Input::id).collect();
        assert_eq!(ids.len(), first.inputs.len(), "{slug}");
        assert_eq!(first.class, class.name());
    }
}

/// The rows of each encoding in order: the design's, the triples', and the others', those whose word stands, then the
/// rows past the plan, each with its case.
#[test]
fn an_encodings_inputs_are_its_standing_rows_in_order() {
    let class = Class::find("cmp-register").unwrap();
    let file = inputs(class);
    let (mut at, mut past_rows) = (0, 0);
    let Class::Described(i) = class else {
        panic!("cmp-register is described")
    };
    for e in 0..class.encodings().len() {
        let plan = Plan::new((i, e));
        let rows = Rows::of(&plan);
        let standing: Vec<&Row> = rows.all().filter(|r| plan.word(r).is_some()).collect();
        assert!(standing.len() >= rows.design.rows.len());
        let past = Rows::unpredictable(&plan);
        past_rows += past.len();
        let named = standing.into_iter().chain(past.iter().map(|(row, _)| row));
        for row in named {
            let input = &file.inputs[at];
            assert_eq!(input.id(), format!("{} {}", plan.names().1, row.name));
            at += 1;
        }
    }
    assert_eq!(at, file.inputs.len());
    assert_ne!(past_rows, 0);
}

/// An input's masks are its case's own, its pattern its case's memory, without the low two bits where it loads SP.
#[test]
fn an_inputs_masks_and_pattern_are_its_cases() {
    let class = Class::find("cmp-register").unwrap();
    let file = inputs(class);
    let masks: BTreeSet<(u32, u32)> = file.inputs.iter().map(Input::masks).collect();
    assert_eq!(masks.len(), 4, "{masks:?}");
    assert!(file.inputs.iter().all(|i| i.pattern
        == Pattern {
            memory: Memory::Store,
            sp: false
        }));
    let loads = inputs(Class::find("ldr-immediate").unwrap());
    assert!(loads.inputs.iter().any(|i| i.pattern.sp), "a load of SP");
    let functions = loads
        .inputs
        .iter()
        .filter(|i| matches!(i.pattern.memory, Memory::Function(_)));
    assert_ne!(functions.count(), 0);
}

/// The undefined words, each with the bytes no store writes, one in 8 last in an IT block of AL, numbered by encoding.
#[test]
fn the_undefined_words_stand_outside_it_blocks_or_last_under_al() {
    let file = inputs(Class::Undefined);
    assert_eq!(file.class, "undefined");
    let words = undefined(false).len() + undefined(true).len();
    assert_eq!(file.inputs.len(), words);
    let first = &file.inputs[0];
    assert_eq!((first.encoding.as_str(), first.row.as_str()), ("T16", "00"));
    assert!(matches!(first.insn, Insn::Narrow(_)));
    let wide = file.inputs.iter().find(|i| i.encoding == "T32").unwrap();
    assert_eq!(wide.row, "00");
    let narrow = file.inputs.iter().filter(|i| i.encoding == "T16");
    narrow.enumerate().for_each(check_undefined);
}

/// The undefined word `i`, the `n`-th of its width: last in an IT block of AL where `n` is 7 mod 8, its number's masks,
/// the store bytes.
fn check_undefined((n, i): (usize, &Input)) {
    let it = i.state.xpsr >> 10 & 0x3F;
    assert_eq!(it, if n % 8 == 7 { 0x3A } else { 0 }, "{}", i.id());
    assert_eq!(i.masks(), masks(n));
    let store = Pattern {
        memory: Memory::Store,
        sp: false,
    };
    assert_eq!(i.pattern, store);
}
