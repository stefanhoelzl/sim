//! The reference evaluator of the description IR: each op against its definition, the branches, the variables,
//! faults, and the step; then the conformance cases on the described test ISA, each against its expected outcome in
//! one run and split at every cycle.

use sim::conformance::described::{
    BINARY, CONSTANTS, Case, End, Expected, MISSING, OUT, TABLES, TestException, TestIsa,
    TestState, cases, check_case, check_expected, check_slicing, constant, every_cycle, run,
};
use sim::conformance::{DATA_BASE, Inputs, Stop, evaluate, evaluate_nodes};
use sim::desc::__private::{Builder, Node, V, ops};
use sim::desc::{Bits, Bool, CoreState, Decode, Isa, Reg, RegNotPc, Word};
use sim::memory::{
    Access, AccessKind, AddressSpace, AddressSpaceBuilder, Align, Fault, FaultKind, Width,
};
use sim::time::CycleAt;

/// A read-write region of 16 bytes at 0x100, its bytes 0, 1, ..., 15.
fn memory() -> AddressSpace {
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(0x100, Access::ReadWrite, (0..16).collect())
        .unwrap();
    builder.build()
}

/// The value of the last node of `nodes`, run without arguments on a state of 4 words.
fn value_of(nodes: &[Node]) -> Result<u32, Stop> {
    let inputs = Inputs {
        args: &[7, 9],
        inputs: &[4, 0x40],
        arguments: &[],
    };
    evaluate_nodes(nodes, &inputs, &mut [0; 4], &mut memory()).map(|v| v[v.len() - 1])
}

/// `a op b` on words.
fn binary(op: fn(&mut Builder, V<Word>, V<Word>) -> V<Word>, a: u32, b: u32) -> u32 {
    let mut builder = Builder::new();
    let (x, y) = (ops::lit(&mut builder, a), ops::lit(&mut builder, b));
    op(&mut builder, x, y);
    value_of(builder.nodes()).unwrap()
}

/// `a op b` on words, a truth value.
fn compare(op: fn(&mut Builder, V<Word>, V<Word>) -> V<Bool>, a: u32, b: u32) -> u32 {
    let mut builder = Builder::new();
    let (x, y) = (ops::lit(&mut builder, a), ops::lit(&mut builder, b));
    op(&mut builder, x, y);
    value_of(builder.nodes()).unwrap()
}

#[test]
#[expect(clippy::cognitive_complexity, reason = "a list of cases")]
fn word_arithmetic_wraps() {
    assert_eq!(binary(ops::add, 0xFFFF_FFFF, 2), 1);
    assert_eq!(binary(ops::sub, 0, 1), 0xFFFF_FFFF);
    assert_eq!(binary(ops::mul, 0x1_0001, 0x1_0001), 0x2_0001);
    assert_eq!(
        binary(ops::mul_high_unsigned, 0xFFFF_FFFF, 0xFFFF_FFFF),
        0xFFFF_FFFE
    );
    assert_eq!(
        binary(ops::mul_high_signed, 0x8000_0000, 0x7FFF_FFFF),
        0xC000_0000
    );
    assert_eq!(binary(ops::div_unsigned, 7, 2), 3);
    assert_eq!(binary(ops::div_unsigned, 7, 0), 0);
    assert_eq!(binary(ops::div_signed, 0xFFFF_FFF9, 2), 0xFFFF_FFFD);
    assert_eq!(
        binary(ops::div_signed, 0x8000_0000, 0xFFFF_FFFF),
        0x8000_0000
    );
    assert_eq!(binary(ops::div_signed, 5, 0), 0);
}

#[test]
fn the_logic_ops_act_on_each_bit() {
    assert_eq!(binary(ops::and, 0xF0F0, 0xFF00), 0xF000);
    assert_eq!(binary(ops::or, 0xF0F0, 0x0F0F), 0xFFFF);
    assert_eq!(binary(ops::xor, 0xFFFF, 0x0FF0), 0xF00F);
    let mut b = Builder::new();
    let x = ops::lit::<Word>(&mut b, 0x0F0F_0F0F);
    ops::not(&mut b, x);
    assert_eq!(value_of(b.nodes()), Ok(0xF0F0_F0F0));
}

#[test]
fn shifts_by_32_or_more_follow_the_pseudocode() {
    assert_eq!(binary(ops::shl, 1, 31), 0x8000_0000);
    assert_eq!(binary(ops::shl, 1, 32), 0);
    assert_eq!(binary(ops::shl, 3, 0xFFFF_FFFF), 0);
    assert_eq!(binary(ops::shr, 0x8000_0000, 31), 1);
    assert_eq!(binary(ops::shr, 0x8000_0000, 32), 0);
    assert_eq!(binary(ops::asr, 0x8000_0000, 31), 0xFFFF_FFFF);
    assert_eq!(binary(ops::asr, 0x8000_0000, 32), 0xFFFF_FFFF);
    assert_eq!(binary(ops::asr, 0x7FFF_FFFF, 40), 0);
    assert_eq!(binary(ops::asr, 0x7FFF_FFFF, 30), 1);
}

#[test]
fn the_comparisons_give_a_truth_value() {
    assert_eq!(compare(ops::eq, 5, 5), 1);
    assert_eq!(compare(ops::ne, 5, 5), 0);
    assert_eq!(compare(ops::lt, 0x7FFF_FFFF, 0x8000_0000), 1);
    assert_eq!(compare(ops::le, 3, 3), 1);
    assert_eq!(compare(ops::gt, 3, 3), 0);
    assert_eq!(compare(ops::ge, 3, 3), 1);
    assert_eq!(compare(ops::less_signed, 0x8000_0000, 0x7FFF_FFFF), 1);
    assert_eq!(compare(ops::less_signed, 0x7FFF_FFFF, 0x8000_0000), 0);
}

#[test]
fn a_narrow_result_is_masked_to_its_width() {
    let mut b = Builder::new();
    let x = ops::lit::<Bits<4>>(&mut b, 0xF);
    let one = ops::lit::<Bits<4>>(&mut b, 1);
    let sum = ops::add(&mut b, x, one);
    assert_eq!(value_of(b.nodes()), Ok(0));
    ops::shl(&mut b, x, one);
    assert_eq!(value_of(b.nodes()), Ok(0xE));
    ops::not(&mut b, sum);
    assert_eq!(value_of(b.nodes()), Ok(0xF));
    let w = ops::lit::<Word>(&mut b, 0x1234);
    ops::bits::<8, Word>(&mut b, w);
    assert_eq!(value_of(b.nodes()), Ok(0x34));
}

#[test]
fn the_inputs_are_the_instance_and_its_arguments() {
    let mut b = Builder::new();
    ops::input::<Word>(&mut b, 1);
    assert_eq!(value_of(b.nodes()), Ok(0x40));
    ops::input::<Word>(&mut b, 0);
    assert_eq!(value_of(b.nodes()), Ok(4));
    ops::arg(&mut b, 1, |s: &(Word, Word)| &s.1);
    assert_eq!(value_of(b.nodes()), Ok(9));
}

#[test]
fn a_select_gives_one_of_two_values() {
    for (cond, expected) in [(1, 7), (0, 9)] {
        let mut b = Builder::new();
        let c = ops::lit::<Bool>(&mut b, cond);
        let (x, y) = (ops::lit::<Word>(&mut b, 7), ops::lit::<Word>(&mut b, 9));
        ops::select(&mut b, c, x, y);
        assert_eq!(value_of(b.nodes()), Ok(expected));
    }
}

/// `if cond { r = 1 } else { r = 2 }` into variable `r`, then its value.
fn branch(cond: u32, with_else: bool) -> u32 {
    let mut b = Builder::new();
    let c = ops::lit::<Bool>(&mut b, cond);
    let zero = ops::lit::<Word>(&mut b, 0);
    let r = ops::var_init(&mut b, zero);
    ops::if_begin(&mut b, c);
    let one = ops::lit(&mut b, 1);
    ops::var_set(&mut b, r, one);
    if with_else {
        ops::else_begin(&mut b);
        let two = ops::lit(&mut b, 2);
        ops::var_set(&mut b, r, two);
    }
    ops::end_if(&mut b);
    ops::var_get(&mut b, r);
    value_of(b.nodes()).unwrap()
}

#[test]
fn a_branch_runs_only_when_taken_and_an_else_only_when_not() {
    assert_eq!(branch(1, false), 1);
    assert_eq!(branch(0, false), 0);
    assert_eq!(branch(1, true), 1);
    assert_eq!(branch(0, true), 2);
}

#[test]
fn the_state_is_read_and_written_by_slot_and_register() {
    let mut b = Builder::new();
    let mode = ops::get(&mut b, TestState::MODE);
    let n = ops::lit::<Reg>(&mut b, 3);
    let d = ops::lit::<RegNotPc>(&mut b, 4);
    let r3 = ops::get_register(&mut b, TestState::R, n);
    let sum = ops::add(&mut b, mode, r3);
    ops::set_register(&mut b, TestState::R, d, sum);
    ops::set(&mut b, TestIsa::PC, sum);
    let mut state = vec![0; TestState::SLOTS];
    state[TestState::MODE.index()] = 5;
    state[TestState::R.slot(Reg::new(3)).index()] = 6;
    let inputs = Inputs {
        args: &[],
        inputs: &[],
        arguments: &[],
    };
    evaluate_nodes(b.nodes(), &inputs, &mut state, &mut memory()).unwrap();
    assert_eq!(state[TestState::R.slot(Reg::new(4)).index()], 11);
    assert_eq!(state[TestIsa::PC.index()], 11);
}

#[test]
fn loads_and_stores_reach_the_memory_and_a_fault_keeps_the_earlier_writes() {
    let mut b = Builder::new();
    let at = ops::lit(&mut b, 0x104);
    let word = ops::load(&mut b, at, Width::W32, Align::Natural);
    ops::set(&mut b, TestState::MODE, word);
    let to = ops::lit(&mut b, 0x101);
    ops::store(&mut b, to, word, Width::W8, Align::Any);
    let odd = ops::lit(&mut b, 0x102);
    ops::load(&mut b, odd, Width::W32, Align::Natural);
    ops::set(&mut b, TestIsa::PC, word);
    let mut state = vec![0; TestState::SLOTS];
    let mut space = memory();
    let inputs = Inputs {
        args: &[],
        inputs: &[],
        arguments: &[],
    };
    let fault = Fault {
        kind: FaultKind::Unaligned,
        addr: 0x102,
        access: AccessKind::Read,
    };
    assert_eq!(
        evaluate_nodes(b.nodes(), &inputs, &mut state, &mut space),
        Err(Stop::Fault(fault))
    );
    assert_eq!(state[TestState::MODE.index()], 0x0706_0504);
    assert_eq!(state[TestIsa::PC.index()], 0);
    assert_eq!(space.read(0x101, Width::W8, Align::Any), Ok(4));
    let mut b = Builder::new();
    let at = ops::lit(&mut b, 0x200);
    let value = ops::lit(&mut b, 1);
    ops::store(&mut b, at, value, Width::W16, Align::Any);
    let fault = Fault {
        kind: FaultKind::Unmapped,
        addr: 0x200,
        access: AccessKind::Write,
    };
    assert_eq!(value_of(b.nodes()), Err(Stop::Fault(fault)));
}

#[test]
fn undefined_and_unpredictable_stop_the_nodes() {
    let mut b = Builder::new();
    let kind = ops::lit::<TestException>(&mut b, TestException::Undefined as u32);
    ops::raise(&mut b, kind);
    ops::lit::<Word>(&mut b, 1);
    assert_eq!(
        value_of(b.nodes()),
        Err(Stop::Raise(TestException::Undefined as u32))
    );
    let mut b = Builder::new();
    ops::unpredictable(&mut b);
    assert_eq!(value_of(b.nodes()), Err(Stop::Unpredictable));
}

#[test]
fn a_call_runs_the_ir_argument() {
    let mut argument = Builder::new();
    let one = ops::lit(&mut argument, 1);
    ops::set(&mut argument, TestState::MODE, one);
    let mut b = Builder::new();
    ops::call(&mut b, 0);
    ops::call(&mut b, 0);
    let mut state = vec![0; TestState::SLOTS];
    let inputs = Inputs {
        args: &[],
        inputs: &[],
        arguments: &[argument.nodes()],
    };
    evaluate_nodes(b.nodes(), &inputs, &mut state, &mut memory()).unwrap();
    assert_eq!(state[TestState::MODE.index()], 1);
}

#[test]
fn evaluate_runs_a_record_through_the_isas_step() {
    let mut state = vec![0; TestState::SLOTS];
    state[TestIsa::PC.index()] = 0x40;
    // set r2 to the constant 0x55: 1110_0101 0010 kkkkkkkk 0000_0000_0000
    let insn = 0xE520_0000 | constant(0x55) << 12;
    let [lo, hi, ..] = insn.to_le_bytes();
    let [_, _, lo1, hi1] = insn.to_le_bytes();
    let record = TABLES.decode32(u16::from_le_bytes([lo1, hi1]), u16::from_le_bytes([lo, hi]));
    evaluate(&record, 4, &mut state, &mut memory()).unwrap();
    assert_eq!(state[TestState::R.slot(Reg::new(2)).index()], 0x55);
    assert_eq!(state[TestIsa::PC.index()], 0x44);
    let decoded = Err(Decode::Undefined);
    assert_eq!(
        evaluate::<TestIsa>(&decoded, 4, &mut state, &mut memory()),
        Err(Stop::Raise(TestException::Undefined as u32))
    );
    let decoded = Err(Decode::Unpredictable);
    assert_eq!(
        evaluate::<TestIsa>(&decoded, 4, &mut state, &mut memory()),
        Err(Stop::Unpredictable)
    );
    assert_eq!(state[TestIsa::PC.index()], 0x44);
}

#[test]
fn the_test_isas_roots_build_the_same_nodes_at_run_time() {
    let mut roots = vec![TestIsa::STEP.erase_input(), TestIsa::RESET];
    roots.extend(TestIsa::INSTRUCTIONS.iter().map(|i| i.operation()));
    assert_ne!(TestIsa::STEP.nodes().len(), 0);
    for root in roots {
        assert_eq!(root.build(), root.nodes());
    }
}

#[test]
fn the_constants_hold_every_operand_once_and_missing_values_have_their_own() {
    for (_, triples) in BINARY {
        for &(a, b, _) in triples {
            assert_eq!(CONSTANTS[constant(a) as usize], a);
            assert_eq!(CONSTANTS[constant(b) as usize], b);
        }
    }
    let distinct: std::collections::BTreeSet<_> = CONSTANTS[..CONSTANTS.len() - 1]
        .iter()
        .filter(|&&c| c != 0)
        .collect();
    let nonzero = CONSTANTS[..CONSTANTS.len() - 1]
        .iter()
        .filter(|&&c| c != 0)
        .count();
    assert_eq!(distinct.len(), nonzero);
    assert_eq!(CONSTANTS[constant(0x1234_5678) as usize], MISSING);
    assert_eq!(CONSTANTS[constant(OUT) as usize], OUT);
}

// ---- The cases ----

#[test]
fn every_case_gives_its_expected_outcome_in_one_run_and_split_at_every_cycle() {
    let failures: Vec<String> = cases()
        .iter()
        .filter_map(|(case, expected)| check_case(case, expected).err())
        .map(|m| m.0)
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn the_suite_holds_the_ir_suites_cases_but_those_of_costs_and_syncs() {
    let names: Vec<String> = cases().into_iter().map(|(c, _)| c.name).collect();
    for name in [
        "Add on constants",
        "DivS on registers",
        "Select",
        "loads",
        "stores",
        "unaligned load",
        "unaligned store",
        "store to code",
        "unmapped load",
        "loop in a unit",
        "branch forward",
        "branch out of a unit",
        "branch to next",
        "Next on a unit's last instruction",
        "Next before a non-adjacent instruction",
        "reads of the pc",
        "a jump loop",
        "one pc under two keys",
        "goto an unmapped address",
        "goto a read-write region",
        "a mode set that falls through",
        "an UNDEFINED instruction",
        "an UNPREDICTABLE instruction",
        "a word no encoding matches",
        "an UNPREDICTABLE encoding",
    ] {
        assert!(names.iter().any(|n| n == name), "{name}");
    }
    assert_eq!(names.len(), 32 + 19 + 4);
}

#[test]
fn every_case_expects_a_run() {
    for (case, expected) in cases() {
        assert!(!expected.runs.is_empty(), "{}", case.name);
    }
}

/// A case of `code` with 16 bytes of data, run for `deadline` cycles.
fn case(code: Vec<u32>, deadline: u64) -> Case {
    Case {
        name: "probe".into(),
        code,
        data: vec![0; 16],
        registers: Vec::new(),
        deadline: CycleAt::new(deadline),
    }
}

/// `set r0, 1`.
fn set_r0() -> u32 {
    0xE500_0000 | constant(1) << 12
}

#[test]
fn a_run_stops_at_its_deadline_and_goes_on_from_there() {
    let probe = case(vec![set_r0(); 4], 2);
    let mut machine = probe.machine().unwrap();
    assert_eq!(run(&mut machine), End::BudgetSpent);
    assert_eq!(machine.state[TestIsa::PC.index()], 8);
    machine.budget.set_deadline(CycleAt::new(10));
    let fault = Fault {
        kind: FaultKind::Unmapped,
        addr: 16,
        access: AccessKind::Fetch,
    };
    assert_eq!(run(&mut machine), End::Fault { pc: 16, fault });
    assert_eq!(machine.budget.now(), CycleAt::new(4));
    assert_eq!(every_cycle(&probe).len(), 2);
}

#[test]
fn a_second_halfword_past_the_code_is_a_fetch_fault_at_its_address() {
    let mut probe = case(vec![], 1);
    probe.code = vec![0];
    let mut machine = probe.machine().unwrap();
    machine.state[TestIsa::PC.index()] = 2;
    let fault = Fault {
        kind: FaultKind::Unmapped,
        addr: 4,
        access: AccessKind::Fetch,
    };
    assert_eq!(run(&mut machine), End::Fault { pc: 2, fault });
}

#[test]
fn a_divergence_from_the_expected_outcome_is_reported_with_the_case() {
    let (probe, expected) = (
        case(vec![set_r0()], 10),
        Expected {
            runs: vec![(End::BudgetSpent, 1)],
            pc: 4,
            registers: vec![],
            words: vec![],
        },
    );
    let message = check_expected(&probe, &expected).unwrap_err().0;
    assert!(message.starts_with("probe, expected: run 0"), "{message}");
    let mut probe = probe;
    probe.data = Vec::new();
    assert!(
        check_expected(&probe, &expected)
            .unwrap_err()
            .0
            .contains("empty")
    );
    assert!(
        check_slicing(&probe, &[CycleAt::new(1)])
            .unwrap_err()
            .0
            .contains("empty")
    );
}

#[test]
fn the_check_of_slicing_compares_with_the_run_in_one_piece() {
    let probe = case(vec![set_r0(); 3], 10);
    assert_eq!(check_slicing(&probe, &every_cycle(&probe)), Ok(()));
    let message = check_slicing(&probe, &[CycleAt::new(1)]).unwrap_err().0;
    assert!(
        message.starts_with("probe (1 slices): last run"),
        "{message}"
    );
    assert_eq!(DATA_BASE, 0xFFFF_0000);
}

#[test]
fn the_constants_computed_at_run_time_are_the_table_and_every_instruction_is_32_bits() {
    assert_eq!(sim::conformance::described::constants(), CONSTANTS);
    assert_eq!(TestIsa::length(0), sim::memory::Width::W32);
}

#[test]
fn a_set_of_the_pc_is_unpredictable() {
    // set r15 and r0; set r0 then load into r15
    for insn in [0xE1F0_0000_u32, 0xE800_0F00] {
        let [lo, hi, lo1, hi1] = insn.to_le_bytes();
        let decoded = TABLES.decode32(u16::from_le_bytes([lo1, hi1]), u16::from_le_bytes([lo, hi]));
        assert_eq!(
            decoded.map(|r| r.length()),
            Err(Decode::Unpredictable),
            "{insn:#x}"
        );
    }
}

#[test]
fn a_write_of_the_pc_is_unpredictable_in_every_instruction_that_writes_a_register() {
    // increment, set unless, set and branch, read the pc, read the pc and branch, set by mode: each of r15
    for insn in [
        0xE9F0_0000_u32,
        0xEC00_F000,
        0xEEF0_0000,
        0xF0F0_0000,
        0xF1F0_0000,
        0xF5F0_0000,
    ] {
        let [lo, hi, lo1, hi1] = insn.to_le_bytes();
        let decoded = TABLES.decode32(u16::from_le_bytes([lo1, hi1]), u16::from_le_bytes([lo, hi]));
        assert_eq!(
            decoded.map(|r| r.length()),
            Err(Decode::Unpredictable),
            "{insn:#x}"
        );
    }
}
