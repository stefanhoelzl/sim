//! Passes preserve the evaluator results (exit or fault, registers, memory, helper calls with the register
//! file they saw), on generated blocks.

use proptest::prelude::*;
use sim_ir::eval::eval;
use sim_ir::passes::{eliminate_dead, fold_constants};
use sim_ir::*;

use crate::space::SPACE;
use crate::state::TestState;

proptest! {
    #![proptest_config(ProptestConfig { cases: crate::cases::cases(1000), ..ProptestConfig::default() })]

    #[test]
    fn passes_preserve_evaluation(program in SPACE.program(), seed: u64) {
        let block = SPACE.build(&program).unwrap();
        let mut reference = TestState::seeded(seed);
        let expected = eval(&block, &mut reference);
        for pass in [optimize, fold_constants, eliminate_dead] {
            let mut opt = block.clone();
            pass(&mut opt);
            opt.assert_well_formed();
            prop_assert!(opt.ops().len() <= block.ops().len());
            let mut state = TestState::seeded(seed);
            prop_assert_eq!(eval(&opt, &mut state), expected);
            prop_assert_eq!(&state, &reference);
        }
    }
}

/// Guards the generator: the property above is only meaningful if the passes actually change blocks and
/// faults and all op kinds occur.
#[test]
fn generated_blocks_exercise_the_passes() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let (mut shrunk, mut faulted, mut ops, mut removed, mut folded) = (0, 0, 0, 0, 0);
    let mut kinds = std::collections::BTreeSet::new();
    for seed in 0..300u64 {
        let program = SPACE.program().new_tree(&mut runner).unwrap().current();
        let block = SPACE.build(&program).unwrap();
        let mut opt = block.clone();
        optimize(&mut opt);
        ops += block.ops().len();
        removed += block.ops().len() - opt.ops().len();
        shrunk += usize::from(opt.ops().len() < block.ops().len());
        let mut folded_block = block.clone();
        fold_constants(&mut folded_block);
        folded += folded_block
            .ops()
            .iter()
            .zip(block.ops())
            .filter(|(a, b)| a != b)
            .count();
        faulted += usize::from(eval(&block, &mut TestState::seeded(seed)).is_err());
        kinds.extend(block.ops().iter().map(|op| {
            format!("{op:?}")
                .split(['(', ' '])
                .next()
                .unwrap()
                .to_owned()
        }));
    }
    println!(
        "ops {ops}, removed {removed}, folded {folded}, shrunk {shrunk}/300, faulted {faulted}/300"
    );
    assert!(
        shrunk > 150 && removed > ops / 10 && folded > 100 && faulted > 10,
        "weak generator"
    );
    assert_eq!(kinds.len(), 15, "{kinds:?}");
}
