//! Raw op sequences (generated blocks after random edits) through `Block::replay`: the builder accepts exactly
//! well-formed sequences, so every accepted block is kept as given, evaluates, and keeps its evaluation under
//! the passes.

use crate::testgen::{edited, edits};
use proptest::prelude::*;
use sim_ir::eval::eval;
use sim_ir::*;

use crate::space::SPACE;
use crate::state::TestState;

proptest! {
    #![proptest_config(ProptestConfig { cases: crate::cases::cases(2000), ..ProptestConfig::default() })]

    #[test]
    fn accepted_raw_sequences_are_well_formed(program in SPACE.program(), edits in edits(), seed: u64) {
        let (ops, exit) = edited(&SPACE.build(&program).unwrap(), &edits);
        if let Ok(block) = Block::replay(SPACE.entry, ops.clone(), exit) {
            prop_assert_eq!(block.ops(), &ops[..]);
            prop_assert_eq!((block.entry_pc(), block.exit()), (SPACE.entry, exit));
            let mut reference = TestState::seeded(seed);
            let expected = eval(&block, &mut reference);
            let mut opt = block.clone();
            optimize(&mut opt);
            let mut state = TestState::seeded(seed);
            prop_assert_eq!(eval(&opt, &mut state), expected);
            prop_assert_eq!(&state, &reference);
        }
    }
}

/// Guards the generator: edited sequences are both accepted and rejected, and the rejections cover every
/// rule an edit can break.
#[test]
fn edits_break_every_rule() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let mut accepted = 0;
    let mut rules = std::collections::BTreeSet::new();
    for _ in 0..3000 {
        let program = SPACE.program().new_tree(&mut runner).unwrap().current();
        let e = edits().new_tree(&mut runner).unwrap().current();
        let (ops, exit) = edited(&SPACE.build(&program).unwrap(), &e);
        match Block::replay(SPACE.entry, ops, exit) {
            Ok(_) => accepted += 1,
            Err(err) => {
                rules.insert(
                    format!("{err:?}")
                        .split([' ', '('])
                        .next()
                        .unwrap()
                        .to_owned(),
                );
            }
        }
    }
    println!("accepted {accepted}/3000, rules {rules:?}");
    assert!((600..2400).contains(&accepted), "accepted {accepted}/3000");
    let expected = [
        "BackwardBranch",
        "IndexLimit",
        "InstrStartInConditional",
        "LabelRedefined",
        "LabelUndefined",
        "NoEntryInstrStart",
        "Redefined",
        "ReservedType",
        "Type",
        "Undefined",
    ];
    for rule in expected {
        assert!(rules.contains(rule), "{rule} never broken: {rules:?}");
    }
}
