//! Property tests of the interpreter (specs/architecture/testing.md "Concepts"): one binary, built only in the props
//! profile and not counted for coverage. Random looping programs of the test ISA, run in one run, split at every
//! cycle, and split at random deadlines, all equal to the reference.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: each raw value is first reduced into its type's range, so its conversion can't fail"
)]

use proptest::prelude::*;
use sim::conformance::{
    Case, DATA_BASE, Step as S, TestInstruction, TestIsa, TestSlot, check, every_cycle,
};
use sim::ir::{BinOp, Extend};
use sim::memory::{Align, Width};
use sim::time::{CycleAt, Cycles1};
use sim_engine_interpreter::Interpreter;

const OPS: [BinOp; 16] = [
    BinOp::Add,
    BinOp::Sub,
    BinOp::And,
    BinOp::Or,
    BinOp::Xor,
    BinOp::Shl,
    BinOp::Lshr,
    BinOp::Ashr,
    BinOp::Eq,
    BinOp::LtU,
    BinOp::LtS,
    BinOp::Mul,
    BinOp::MulHiU,
    BinOp::MulHiS,
    BinOp::DivU,
    BinOp::DivS,
];
const WIDTHS: [Width; 3] = [Width::W8, Width::W16, Width::W32];
const DATA_LEN: u32 = 0x40;

/// A step drawn before its operands are known: a kind and raw numbers that pick operands, slots, and constants.
type Raw = (u8, usize, usize, usize, u32);

fn constant() -> impl Strategy<Value = u32> {
    prop_oneof![
        Just(0_u32),
        Just(1),
        Just(31),
        Just(32),
        Just(0x7FFF_FFFF),
        Just(0x8000_0000),
        Just(u32::MAX),
        0..16_u32,
        any::<u32>(),
    ]
}

/// The steps of one instruction: a constant first, so every operand has a value to name.
fn instruction(words: usize) -> impl Strategy<Value = TestInstruction> {
    (
        1..4_u64,
        prop::collection::vec(
            (
                0..16_u8,
                any::<usize>(),
                any::<usize>(),
                any::<usize>(),
                constant(),
            ),
            0..8,
        ),
    )
        .prop_map(move |(cost, raws)| {
            let mut steps = vec![S::Const(1)];
            let mut values = 1;
            for raw in raws {
                push(&mut steps, &mut values, raw, words);
            }
            TestInstruction {
                cost: Cycles1::new(cost).unwrap(),
                steps,
            }
        })
}

fn push(steps: &mut Vec<S>, values: &mut usize, (kind, a, b, c, k): Raw, words: usize) {
    let (va, vb, vc) = (a % *values, b % *values, c % *values);
    let slot = TestSlot::ALL[a % TestSlot::ALL.len()];
    let width = WIDTHS[b % 3];
    let align = if c % 8 == 1 {
        Align::Natural
    } else {
        Align::Any
    };
    let target = 4 * u32::try_from(b % words).unwrap();
    let (new, step) = match kind {
        0 | 1 => (S::Const(k), None),
        2 => (S::Get(slot), None),
        3 if slot == TestSlot::Mode && k % 4 != 0 => return,
        3 => return steps.push(S::Set(slot, va)),
        4 | 5 => (S::Binary(OPS[c % OPS.len()], va, vb), None),
        6 => (S::Select(va, vb, vc), None),
        7 => (
            S::Const(address(k)),
            Some(S::Load(
                *values,
                width,
                if a % 2 == 0 {
                    Extend::Zero
                } else {
                    Extend::Sign
                },
                align,
            )),
        ),
        8 => (
            S::Const(address(k)),
            Some(S::Store(*values, va, width, align)),
        ),
        9 => (S::Const(k % 5), Some(S::Charge(*values))),
        10 => return steps.push(S::BranchNext(va)),
        11 => return steps.push(S::BranchTo(va, target)),
        12 => (S::Const(target), Some(S::Goto(*values))),
        13 => (S::Const(target), Some(S::Sync(*values))),
        14 => (S::Pc, None),
        _ => return steps.push(S::Jump(target)),
    };
    steps.push(new);
    *values += 1;
    if let Some(step) = step {
        steps.push(step);
        *values += usize::from(matches!(step, S::Load(..)));
    }
}

/// Mostly in the data, now and then in the code or unmapped.
fn address(k: u32) -> u32 {
    match k % 64 {
        0 => k,
        1 => k % 0x40,
        _ => DATA_BASE + k % DATA_LEN,
    }
}

fn case() -> impl Strategy<Value = Case> {
    (1..12_usize)
        .prop_flat_map(|words| {
            (
                prop::collection::vec(instruction(words), words),
                prop::collection::vec(0..u32::try_from(words + 2).unwrap(), 2 * words),
                prop::collection::vec(any::<u8>(), DATA_LEN as usize),
                prop::collection::vec(constant(), TestSlot::ALL.len()),
                1..1000_u64,
            )
        })
        .prop_map(|(mut table, halves, data, registers, deadline)| {
            let mut code: Vec<u32> = halves.chunks(2).map(|h| h[0] | h[1] << 16).collect();
            let back = u32::try_from(table.len()).unwrap();
            table.push(TestInstruction {
                cost: Cycles1::ONE,
                steps: vec![S::Const(1), S::BranchTo(0, 0)],
            });
            code.push(back | back << 16);
            Case {
                name: "random".into(),
                isa: TestIsa { table },
                code,
                data,
                registers: TestSlot::ALL.into_iter().zip(registers).collect(),
                deadline: CycleAt::new(deadline),
            }
        })
}

/// Random deadlines up to the case's, ending with it.
fn slices(case: &Case, cuts: &[u64]) -> Vec<CycleAt> {
    let end = case.deadline.get();
    let mut deadlines: Vec<u64> = cuts.iter().map(|c| c % end).collect();
    deadlines.push(end);
    deadlines.sort_unstable();
    deadlines.into_iter().map(CycleAt::new).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn random_programs_match_the_reference(case in case(), cuts in prop::collection::vec(any::<u64>(), 0..12)) {
        check(&case, Interpreter::new(), &[case.deadline]).map_err(|m| TestCaseError::fail(m.0))?;
        check(&case, Interpreter::new(), &every_cycle(&case)).map_err(|m| TestCaseError::fail(m.0))?;
        check(&case, Interpreter::new(), &slices(&case, &cuts)).map_err(|m| TestCaseError::fail(m.0))?;
    }
}
