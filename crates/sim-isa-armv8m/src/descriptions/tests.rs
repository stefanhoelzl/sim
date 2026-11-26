//! The helpers and roots built at run time (coverage doesn't count `const` evaluation), each helper run on the
//! reference evaluator against values worked out by hand from its DDI0553 rB.z pseudocode, and the decode-side
//! functions.

#![expect(
    clippy::many_single_char_names,
    clippy::cognitive_complexity,
    reason = "the tests name IR values as the pseudocode does (x, y, c, r) and list their cases as assertions"
)]

use sim::conformance::{Inputs, Stop, evaluate, evaluate_nodes};
use sim::desc::__private::{Builder, V, ops};
use sim::desc::{Bits, Bool, CoreState, Decode, Isa, Reg, RegNotPc, Slot, Word};
use sim::memory::{Access, AddressSpaceBuilder};

use super::helpers::{decode_imm_shift, sign_extend, t32_expand_imm, t32_expand_imm_c};
use super::{Armv8mState, Carry, SRType, SetFlags};
use crate::{Armv8m, Exception};

/// The address of the instruction the helpers run in.
const ADDRESS: u32 = 0x1000;

/// A state with R15 and `this_instr_addr` the instruction's address and the given slots set.
fn state(slots: &[(usize, u32)]) -> Vec<u32> {
    let mut state = vec![0; Armv8mState::SLOTS];
    state[Armv8m::PC.index()] = ADDRESS;
    state[slot(Armv8mState::THIS_INSTR_ADDR)] = ADDRESS;
    for &(slot, value) in slots {
        state[slot] = value;
    }
    state
}

/// Runs the nodes of `b` on `state`; the value of each node.
fn run(b: &Builder, state: &mut [u32]) -> Vec<u32> {
    let inputs = Inputs {
        args: &[],
        inputs: &[],
        arguments: &[],
    };
    let mut memory = AddressSpaceBuilder::new().build();
    evaluate_nodes(b.nodes(), &inputs, state, &mut memory).unwrap()
}

fn at<T>(values: &[u32], v: V<T>) -> u32 {
    values[usize::from(v.index())]
}

fn slot<T: sim::desc::IrType>(s: Slot<T>) -> usize {
    s.index()
}

/// The flags N, Z, C, V as state slots.
fn flags(n: u32, z: u32, c: u32, v: u32) -> Vec<(usize, u32)> {
    vec![
        (slot(Armv8mState::APSR_N), n),
        (slot(Armv8mState::APSR_Z), z),
        (slot(Armv8mState::APSR_C), c),
        (slot(Armv8mState::APSR_V), v),
    ]
}

/// A helper of two words that gives a word and a carry.
type Pair = fn(&mut Builder, V<Word>, V<Word>) -> (V<Word>, V<Bool>);

/// A word helper of two results on `x` and `y`.
fn pair(helper: Pair, x: u32, y: u32) -> (u32, u32) {
    let mut b = Builder::new();
    let (x, y) = (ops::lit(&mut b, x), ops::lit(&mut b, y));
    let (r, c) = helper(&mut b, x, y);
    let values = run(&b, &mut state(&[]));
    (at(&values, r), at(&values, c))
}

#[test]
fn every_root_and_operation_builds_the_same_nodes_at_run_time() {
    let mut roots = vec![Armv8m::STEP.erase_input(), Armv8m::RESET];
    roots.extend(Armv8m::INSTRUCTIONS.iter().map(|i| i.operation()));
    assert_eq!(Armv8m::INSTRUCTIONS.len(), 16);
    for root in roots {
        assert_ne!(root.nodes().len(), 0);
        assert_eq!(root.build(), root.nodes());
    }
}

/// Runs `Armv8m::STEP` on `state` with an operation of no nodes and the length 2.
fn step(state: &mut [u32]) -> Result<Vec<u32>, Stop> {
    let inputs = Inputs {
        args: &[],
        inputs: &[2],
        arguments: &[&[]],
    };
    let mut memory = AddressSpaceBuilder::new().build();
    evaluate_nodes(Armv8m::STEP.nodes(), &inputs, state, &mut memory)
}

#[test]
fn step_with_the_t_bit_clear_raises_invstate() {
    let mut s = state(&[]);
    assert_eq!(step(&mut s), Err(Stop::Raise(Exception::InvState as u32)));
    assert_eq!(s[Armv8m::PC.index()], ADDRESS);
}

#[test]
fn step_moves_the_pc_past_the_instruction() {
    let mut s = state(&[(slot(Armv8mState::EPSR_T), 1)]);
    assert!(step(&mut s).is_ok());
    assert_eq!(s[Armv8m::PC.index()], ADDRESS + 2);
    assert_eq!(s[slot(Armv8mState::THIS_INSTR_ADDR)], ADDRESS);
}

#[test]
fn a_fault_sets_the_pc_back_to_the_instruction() {
    let mut memory = AddressSpaceBuilder::new().build();
    let mut s = state(&[(slot(Armv8mState::EPSR_T), 1)]);
    let ldr = super::TABLES.decode16(0x6808);
    assert!(matches!(
        evaluate::<Armv8m>(&ldr, 2, &mut s, &mut memory),
        Err(Stop::Fault(_))
    ));
    assert_eq!(s[Armv8m::PC.index()], ADDRESS);
}

#[test]
fn a_rejected_decode_runs_its_built_in_operation_through_step() {
    let mut memory = AddressSpaceBuilder::new().build();
    for (decode, stop) in [
        (Decode::Undefined, Stop::Raise(Exception::UndefInstr as u32)),
        (Decode::Unpredictable, Stop::Unpredictable),
    ] {
        let mut s = state(&[(slot(Armv8mState::EPSR_T), 1)]);
        assert_eq!(
            evaluate::<Armv8m>(&Err(decode), 2, &mut s, &mut memory),
            Err(stop)
        );
    }
}

#[test]
fn reset_takes_the_stack_pointer_and_the_start_from_the_vector_table() {
    let table = [0x2000_1003_u32, 0x0000_0101]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let mut memory = AddressSpaceBuilder::new();
    memory.region(0, Access::ReadOnly, table).unwrap();
    let mut memory = memory.build();
    let mut s = state(&[(slot(Armv8mState::ITSTATE), 0x55)]);
    let inputs = Inputs {
        args: &[],
        inputs: &[],
        arguments: &[],
    };
    evaluate_nodes(Armv8m::RESET.nodes(), &inputs, &mut s, &mut memory).unwrap();
    let r = |n| Armv8mState::R.slot(Reg::new(n)).index();
    assert_eq!((s[r(13)], s[r(14)]), (0x2000_1000, 0xFFFF_FFFF));
    assert_eq!(s[Armv8m::PC.index()], 0x100);
    assert_eq!(s[slot(Armv8mState::EPSR_T)], 1);
    assert_eq!(s[slot(Armv8mState::ITSTATE)], 0);
}

#[test]
fn r_reads_the_pc_plus_4_for_r15() {
    for (n, expected) in [(3, 7), (15, ADDRESS + 4)] {
        let mut b = Builder::new();
        let n = ops::lit::<Reg>(&mut b, n);
        let v = Armv8m::r(&mut b, n);
        let r3 = Armv8mState::R.slot(Reg::new(3)).index();
        assert_eq!(at(&run(&b, &mut state(&[(r3, 7)])), v), expected);
    }
}

/// A Bool helper of the ISA on a state with ITSTATE `it`.
fn on_itstate(helper: fn(&mut Builder) -> V<Bool>, it: u32) -> u32 {
    let mut b = Builder::new();
    let v = helper(&mut b);
    at(&run(&b, &mut state(&[(slot(Armv8mState::ITSTATE), it)])), v)
}

#[test]
fn an_it_block_is_a_mask_other_than_0_and_its_last_instruction_the_mask_1000() {
    assert_eq!(on_itstate(Armv8m::in_it_block, 0x00), 0);
    assert_eq!(on_itstate(Armv8m::in_it_block, 0x08), 1);
    assert_eq!(on_itstate(Armv8m::in_it_block, 0xF0), 0);
    assert_eq!(on_itstate(Armv8m::last_in_it_block, 0x18), 1);
    assert_eq!(on_itstate(Armv8m::last_in_it_block, 0x14), 0);
    assert_eq!(on_itstate(Armv8m::last_in_it_block, 0x00), 0);
}

#[test]
fn the_current_condition_is_itstate_7_4_in_an_it_block_else_al() {
    for (it, expected) in [(0x00, 0xE), (0x1C, 0x1), (0xA8, 0xA)] {
        let mut b = Builder::new();
        let v = Armv8m::current_cond(&mut b);
        let values = run(&b, &mut state(&[(slot(Armv8mState::ITSTATE), it)]));
        assert_eq!(at(&values, v), expected, "{it:#x}");
    }
}

#[test]
fn each_condition_holds_as_conditionholds_says() {
    // (cond, the flags N Z C V, whether it holds)
    let cases = [
        (0x0, (0, 1, 0, 0), 1),
        (0x0, (0, 0, 0, 0), 0),
        (0x1, (0, 0, 0, 0), 1),
        (0x2, (0, 0, 1, 0), 1),
        (0x3, (0, 0, 1, 0), 0),
        (0x4, (1, 0, 0, 0), 1),
        (0x5, (1, 0, 0, 0), 0),
        (0x6, (0, 0, 0, 1), 1),
        (0x7, (0, 0, 0, 1), 0),
        (0x8, (0, 0, 1, 0), 1),
        (0x8, (0, 1, 1, 0), 0),
        (0x9, (0, 1, 1, 0), 1),
        (0xA, (1, 0, 0, 1), 1),
        (0xA, (1, 0, 0, 0), 0),
        (0xB, (1, 0, 0, 0), 1),
        (0xC, (0, 0, 0, 0), 1),
        (0xC, (0, 1, 0, 0), 0),
        (0xD, (0, 1, 0, 0), 1),
        (0xE, (1, 1, 1, 1), 1),
        (0xF, (0, 0, 0, 0), 1),
    ];
    for (cond, (n, z, c, v), expected) in cases {
        let mut b = Builder::new();
        let k = ops::lit::<Bits<4>>(&mut b, cond);
        let holds = Armv8m::condition_holds(&mut b, k);
        let values = run(&b, &mut state(&flags(n, z, c, v)));
        assert_eq!(at(&values, holds), expected, "{cond:#x}");
    }
}

#[test]
fn condition_passed_tests_the_current_condition() {
    let it = slot(Armv8mState::ITSTATE);
    for (it_value, z, expected) in [(0x00, 0, 1), (0x08, 0, 0), (0x08, 1, 1)] {
        let mut b = Builder::new();
        let v = Armv8m::condition_passed(&mut b);
        let mut slots = flags(0, z, 0, 0);
        slots.push((it, it_value));
        assert_eq!(at(&run(&b, &mut state(&slots)), v), expected);
    }
}

#[test]
fn it_advance_shifts_the_mask_and_ends_the_block_after_its_last() {
    for (it, expected) in [
        (0x18, 0x00),
        (0x14, 0x08),
        (0xAA, 0xB4),
        (0x00, 0x00),
        (0xF0, 0xF0),
    ] {
        let mut b = Builder::new();
        let k = ops::lit::<Bits<8>>(&mut b, it);
        let v = Armv8m::it_advance(&mut b, k);
        assert_eq!(at(&run(&b, &mut state(&[])), v), expected, "{it:#x}");
    }
}

#[test]
fn an_itstate_write_sets_the_next_itstate() {
    let mut b = Builder::new();
    let k = ops::lit::<Bits<8>>(&mut b, 0x42);
    Armv8m::set_itstate(&mut b, k);
    let mut s = state(&[(slot(Armv8mState::ITSTATE), 0x08)]);
    run(&b, &mut s);
    assert_eq!(s[slot(Armv8mState::NEXT_INSTR_ITSTATE)], 0x42);
    assert_eq!(s[slot(Armv8mState::IT_STATE_CHANGED)], 1);
    assert_eq!(s[slot(Armv8mState::ITSTATE)], 0x08);
}

#[test]
fn add_with_carry_gives_the_carry_and_the_overflow() {
    for (x, y, carry_in, expected) in [
        (0xFFFF_FFFF, 1, 0, (0, 1, 0)),
        (0x7FFF_FFFF, 1, 0, (0x8000_0000, 0, 1)),
        (0, 0, 1, (1, 0, 0)),
        (0x8000_0000, 0x8000_0000, 0, (0, 1, 1)),
        (5, 0xFFFF_FFFC, 1, (2, 1, 0)),
        (0xFFFF_FFFF, 0xFFFF_FFFF, 1, (0xFFFF_FFFF, 1, 0)),
    ] {
        let mut b = Builder::new();
        let (x, y) = (ops::lit(&mut b, x), ops::lit(&mut b, y));
        let c = ops::lit::<Bool>(&mut b, carry_in);
        let (r, carry, overflow) = Armv8m::add_with_carry(&mut b, x, y, c);
        let values = run(&b, &mut state(&[]));
        let got = (at(&values, r), at(&values, carry), at(&values, overflow));
        assert_eq!(got, expected);
    }
}

#[test]
fn the_shifts_with_carry_give_the_last_bit_shifted_out() {
    assert_eq!(pair(Armv8m::lsl_c, 0x8000_0001, 1), (2, 1));
    assert_eq!(pair(Armv8m::lsl_c, 1, 32), (0, 1));
    assert_eq!(pair(Armv8m::lsl_c, 3, 31), (0x8000_0000, 1));
    assert_eq!(pair(Armv8m::lsl_c, 1, 4), (0x10, 0));
    assert_eq!(pair(Armv8m::lsr_c, 0x8000_0001, 1), (0x4000_0000, 1));
    assert_eq!(pair(Armv8m::lsr_c, 0x8000_0000, 32), (0, 1));
    assert_eq!(pair(Armv8m::lsr_c, 0x10, 4), (1, 0));
    assert_eq!(pair(Armv8m::asr_c, 0x8000_0000, 32), (0xFFFF_FFFF, 1));
    assert_eq!(pair(Armv8m::asr_c, 0x8000_0001, 1), (0xC000_0000, 1));
    assert_eq!(pair(Armv8m::asr_c, 0x4000_0000, 32), (0, 0));
    assert_eq!(pair(Armv8m::ror_c, 1, 1), (0x8000_0000, 1));
    assert_eq!(pair(Armv8m::ror_c, 0x8000_0000, 32), (0x8000_0000, 1));
    assert_eq!(pair(Armv8m::ror_c, 0x10, 4), (1, 0));
}

#[test]
fn rrx_shifts_the_carry_in() {
    for (x, carry_in, expected) in [(3, 1, (0x8000_0001, 1)), (2, 0, (1, 0))] {
        let mut b = Builder::new();
        let x = ops::lit(&mut b, x);
        let c = ops::lit::<Bool>(&mut b, carry_in);
        let (r, carry) = Armv8m::rrx_c(&mut b, x, c);
        let values = run(&b, &mut state(&[]));
        assert_eq!((at(&values, r), at(&values, carry)), expected);
    }
}

#[test]
fn shift_c_shifts_by_its_type_and_keeps_the_carry_for_an_amount_of_0() {
    for (value, sr_type, amount, carry_in, expected) in [
        (0x11, SRType::Lsl, 0, 1, (0x11, 1)),
        (0x11, SRType::Ror, 0, 0, (0x11, 0)),
        (1, SRType::Lsl, 4, 0, (0x10, 0)),
        (0x8000_0000, SRType::Lsr, 32, 0, (0, 1)),
        (0x8000_0000, SRType::Asr, 1, 0, (0xC000_0000, 0)),
        (1, SRType::Ror, 1, 0, (0x8000_0000, 1)),
        (3, SRType::Rrx, 1, 1, (0x8000_0001, 1)),
    ] {
        let mut b = Builder::new();
        let v = ops::lit(&mut b, value);
        let t = ops::lit::<SRType>(&mut b, sr_type as u32);
        let n = ops::lit(&mut b, amount);
        let c = ops::lit::<Bool>(&mut b, carry_in);
        let (r, carry) = Armv8m::shift_c(&mut b, v, t, n, c);
        let shifted = Armv8m::shift(&mut b, v, t, n, c);
        let values = run(&b, &mut state(&[]));
        assert_eq!(
            (at(&values, r), at(&values, carry)),
            expected,
            "{sr_type:?}"
        );
        assert_eq!(at(&values, shifted), expected.0, "{sr_type:?}");
    }
}

#[test]
fn an_immediates_carry_is_apsr_c_or_the_decoded_one() {
    for (carry, apsr_c, expected) in [
        (Carry::Unchanged, 1, 1),
        (Carry::Unchanged, 0, 0),
        (Carry::Clear, 1, 0),
        (Carry::Set, 0, 1),
    ] {
        let mut b = Builder::new();
        let k = ops::lit::<Carry>(&mut b, carry as u32);
        let v = Armv8m::carry_of(&mut b, k);
        let values = run(&b, &mut state(&[(slot(Armv8mState::APSR_C), apsr_c)]));
        assert_eq!(at(&values, v), expected, "{carry:?}");
    }
}

#[test]
fn setflags_outside_an_it_block_applies_only_there() {
    for (setflags, it, expected) in [
        (SetFlags::Never, 0, 0),
        (SetFlags::Always, 0x08, 1),
        (SetFlags::OutsideItBlock, 0, 1),
        (SetFlags::OutsideItBlock, 0x08, 0),
    ] {
        let mut b = Builder::new();
        let k = ops::lit::<SetFlags>(&mut b, setflags as u32);
        let v = Armv8m::applies(&mut b, k);
        let values = run(&b, &mut state(&[(slot(Armv8mState::ITSTATE), it)]));
        assert_eq!(at(&values, v), expected, "{setflags:?}");
    }
}

/// The state after `helper` on the address `address`.
fn after_branch(helper: fn(&mut Builder, V<Word>), address: u32) -> Vec<u32> {
    let mut b = Builder::new();
    let a = ops::lit(&mut b, address);
    helper(&mut b, a);
    let mut s = state(&[(slot(Armv8mState::EPSR_T), 1)]);
    run(&b, &mut s);
    s
}

#[test]
fn a_branch_sets_the_next_address_with_bit_0_cleared() {
    let s = after_branch(Armv8m::branch_to, 0x2001);
    assert_eq!(s[Armv8m::PC.index()], 0x2000);
    assert_eq!(s[slot(Armv8mState::EPSR_T)], 1);
}

#[test]
fn a_branch_call_and_a_return_set_the_t_bit_from_bit_0() {
    for helper in [Armv8m::branch_call, Armv8m::branch_return] {
        let s = after_branch(helper, 0x2001);
        assert_eq!(s[Armv8m::PC.index()], 0x2000);
        assert_eq!(s[slot(Armv8mState::EPSR_T)], 1);
        let s = after_branch(helper, 0x2000);
        assert_eq!(s[slot(Armv8mState::EPSR_T)], 0);
    }
}

#[test]
fn load_write_pc_updates_the_base_then_returns() {
    for (update, expected_base) in [(1, 0x3000), (0, 0x1234)] {
        let mut b = Builder::new();
        let a = ops::lit(&mut b, 0x2001);
        let base = ops::lit::<RegNotPc>(&mut b, 13);
        let value = ops::lit(&mut b, 0x3000);
        let u = ops::lit::<Bool>(&mut b, update);
        Armv8m::load_write_pc(&mut b, a, base, value, u);
        let sp = Armv8mState::R.slot(Reg::new(13)).index();
        let mut s = state(&[(sp, 0x1234)]);
        run(&b, &mut s);
        assert_eq!(s[sp], expected_base);
        assert_eq!(s[Armv8m::PC.index()], 0x2000);
        assert_eq!(s[slot(Armv8mState::EPSR_T)], 1);
    }
}

#[test]
fn t32_expand_imm_c_replicates_or_rotates_the_byte() {
    assert_eq!(t32_expand_imm_c(0x0AB), Some((0xAB, Carry::Unchanged)));
    assert_eq!(
        t32_expand_imm_c(0x1AB),
        Some((0x00AB_00AB, Carry::Unchanged))
    );
    assert_eq!(
        t32_expand_imm_c(0x2AB),
        Some((0xAB00_AB00, Carry::Unchanged))
    );
    assert_eq!(
        t32_expand_imm_c(0x3AB),
        Some((0xABAB_ABAB, Carry::Unchanged))
    );
    assert_eq!(t32_expand_imm_c(0x000), Some((0, Carry::Unchanged)));
    for unpredictable in [0x100, 0x200, 0x300] {
        assert_eq!(t32_expand_imm_c(unpredictable), None);
    }
    assert_eq!(t32_expand_imm_c(0x4FF), Some((0x7F80_0000, Carry::Clear)));
    assert_eq!(t32_expand_imm_c(0x400), Some((0x8000_0000, Carry::Set)));
    assert_eq!(t32_expand_imm(0x3AB), Some(0xABAB_ABAB));
    assert_eq!(t32_expand_imm(0x200), None);
}

#[test]
fn decode_imm_shift_maps_the_type_and_the_amount() {
    assert_eq!(decode_imm_shift(0, 0), (SRType::Lsl, 0));
    assert_eq!(decode_imm_shift(0, 5), (SRType::Lsl, 5));
    assert_eq!(decode_imm_shift(1, 0), (SRType::Lsr, 32));
    assert_eq!(decode_imm_shift(1, 3), (SRType::Lsr, 3));
    assert_eq!(decode_imm_shift(2, 0), (SRType::Asr, 32));
    assert_eq!(decode_imm_shift(2, 7), (SRType::Asr, 7));
    assert_eq!(decode_imm_shift(3, 0), (SRType::Rrx, 1));
    assert_eq!(decode_imm_shift(3, 4), (SRType::Ror, 4));
}

#[test]
fn sign_extend_copies_the_top_bit() {
    assert_eq!(sign_extend(0x80, 8), 0xFFFF_FF80);
    assert_eq!(sign_extend(0x7F, 8), 0x7F);
    assert_eq!(sign_extend(0x100, 9), 0xFFFF_FF00);
    assert_eq!(sign_extend(0x8000_0000, 32), 0x8000_0000);
}
