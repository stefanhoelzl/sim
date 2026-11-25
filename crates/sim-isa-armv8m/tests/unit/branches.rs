//! Direct branches in the units `translate` builds, read through the IR's ops: a branch to an instruction the unit
//! holds stays inside it, an unconditional branch ends the unit (armv8m-isa.md, "Branches").

use sim::ir::{Op, Target, Unit};
use sim::memory::{Access, AddressSpaceBuilder};
use sim::{CoreState, Isa};
use sim_isa_armv8m::{Armv8m, Armv8mSlot as S};

use crate::{BKPT, CODE, isa};

/// The unit at `CODE` of `code`, outside an IT block.
fn unit(code: &[u16]) -> Unit<S> {
    let bytes = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    let mut builder = AddressSpaceBuilder::new();
    builder.region(CODE, Access::ReadOnly, bytes).unwrap();
    let space = builder.build();
    let mut state = CoreState::new();
    state[S::T] = 1;
    state.set_pc(CODE);
    isa()
        .translate(&space, Armv8m::translation_key(&state))
        .unwrap()
}

/// The branches of instruction `index`: their targets.
fn branch_targets(unit: &Unit<S>, index: usize) -> Vec<Target> {
    unit.instructions()[index]
        .ops()
        .iter()
        .filter_map(|op| match op {
            Op::Branch { target, .. } => Some(*target),
            _ => None,
        })
        .collect()
}

/// The counted loop: `bne` goes back to `adds`, the unit's third instruction, inside the unit; the unit goes on after
/// the conditional branch to the BKPT.
#[test]
fn a_branch_back_to_an_instruction_of_the_unit_stays_inside_it() {
    // movs r0, #0; movs r1, #5; adds r0, r0, r1; subs r1, #1; bne 4; bkpt
    let unit = unit(&[0x2000, 0x2105, 0x1840, 0x3901, 0xD1FC, BKPT]);
    assert_eq!(unit.instructions().len(), 6);
    assert!(branch_targets(&unit, 4).contains(&Target::Instruction(2)));
    let ops = unit.instructions()[4].ops();
    assert!(!ops.iter().any(|op| matches!(op, Op::Goto { .. })));
}

/// `b .` branches to itself, the unit's first instruction, and ends the unit.
#[test]
fn an_unconditional_branch_to_itself_stays_inside_and_ends_the_unit() {
    let unit = unit(&[0xE7FE, 0x2001]); // b .; movs r0, #1
    assert_eq!(unit.instructions().len(), 1);
    assert_eq!(branch_targets(&unit, 0), [Target::Instruction(0)]);
}

/// A forward branch leaves the unit by a `Goto`, and the unit ends with it.
#[test]
fn an_unconditional_branch_forward_leaves_by_a_goto_and_ends_the_unit() {
    let unit = unit(&[0x2001, 0xE000, 0x2002, 0x2003]); // movs r0, #1; b .+4; movs r0, #2; movs r0, #3
    assert_eq!(unit.instructions().len(), 2);
    let ops = unit.instructions()[1].ops();
    assert!(matches!(ops.last(), Some(Op::Goto { .. })), "{ops:?}");
    assert_eq!(branch_targets(&unit, 1), []);
}
