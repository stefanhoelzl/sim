//! The units `translate` builds (armv8m-isa.md, "Units"): where a unit ends, what fails a translation, and the
//! translation key.

use sim::memory::{Access, AccessKind, AddressSpace, AddressSpaceBuilder, Fault, FaultKind};
use sim::{CoreState, Executor, Isa, RunEnd};
use sim_engine_interpreter::Interpreter;
use sim_isa_armv8m::{Armv8m, Armv8mSlot as S, CostClass};

use crate::{BKPT, CODE, core, cycles, halt, isa, now};

fn code(halfwords: &[u16]) -> AddressSpace {
    let bytes = halfwords.iter().flat_map(|h| h.to_le_bytes()).collect();
    let mut builder = AddressSpaceBuilder::new();
    builder.region(CODE, Access::ReadOnly, bytes).unwrap();
    builder.build()
}

/// The key of the state at `pc` with ITSTATE `itstate` and EPSR.T 1.
fn key(pc: u32, itstate: u32) -> <Armv8m as Isa>::TranslationKey {
    let mut state = CoreState::new();
    state[S::T] = 1;
    state[S::ItState] = itstate;
    state.set_pc(pc);
    Armv8m::translation_key(&state)
}

/// Only a fault of the fetch of a unit's first instruction fails the translation; a later one ends the unit before
/// its instruction.
#[test]
fn only_the_first_instruction_s_fetch_fails_a_translation() {
    let space = code(&[0x2001, 0x2002]); // movs r0, #1; movs r0, #2
    let unit = isa().translate(&space, key(CODE, 0)).unwrap();
    assert_eq!(unit.instructions().len(), 2);
    let unmapped = |addr| Fault {
        kind: FaultKind::Unmapped,
        addr,
        access: AccessKind::Fetch,
    };
    let past = isa().translate(&space, key(CODE + 4, 0));
    assert_eq!(past.err(), Some(unmapped(CODE + 4)));
    // movs r0, #1; then the first halfword of movw r2, #0, whose second halfword is past the region.
    let space = code(&[0x2001, 0xF240]);
    let unit = isa().translate(&space, key(CODE, 0)).unwrap();
    assert_eq!(unit.instructions().len(), 1);
    let split = isa().translate(&space, key(CODE + 2, 0));
    assert_eq!(split.err(), Some(unmapped(CODE + 4)));
}

/// IT and each instruction of its block write ITSTATE, which is part of the key, so each is the last instruction of
/// its unit (`Isa::translate`'s contract).
#[test]
fn an_it_instruction_and_each_instruction_of_its_block_end_their_unit() {
    let space = code(&[0xBF0A, 0x3101, 0x2207, 0xE000, 0x2309, 0x2401]); // itet eq; addeq; movne; beq; movs; movs
    let lengths = [
        (CODE, 0),
        (CODE + 2, 0x0A),
        (CODE + 4, 0x14),
        (CODE + 6, 0x08),
    ]
    .map(|(pc, itstate)| {
        let unit = isa().translate(&space, key(pc, itstate)).unwrap();
        unit.instructions().len()
    });
    assert_eq!(lengths, [1; 4]);
}

/// A run of more instructions than a unit holds runs through them all.
#[test]
fn seventy_instructions_run_in_one_run() {
    let mut text = vec![0xBF00; 70]; // nop
    text.push(BKPT);
    let mut core = core(&text);
    halt(&mut core);
    assert_eq!(core.state.pc(), CODE + 140);
    assert_eq!(
        now(&core),
        70 * cycles(CostClass::Hint) + cycles(CostClass::Exception)
    );
}

/// One pc under two keys: `ADDS r1, #1` sets the flags outside an IT block and doesn't inside one
/// [DDI0553 rB.z §C2.4.66 p.644]; one executor runs both, so the key must tell them apart.
#[test]
fn itstate_is_part_of_the_key() {
    let mut executor = Interpreter::new();
    let mut outside = core(&[0x3101, BKPT]);
    outside.state[S::Z] = 1;
    let mut inside = core(&[0x3101, BKPT]);
    inside.state[S::Z] = 1;
    inside.state[S::ItState] = 0x08; // the last instruction of an IT EQ block
    for core in [&mut outside, &mut inside] {
        core.budget.set_deadline(sim::time::CycleAt::new(100_000));
        assert_eq!(executor.run(core), RunEnd::Sync);
    }
    assert_eq!((outside.state[S::R1], outside.state[S::Z]), (1, 0));
    assert_eq!((inside.state[S::R1], inside.state[S::Z]), (1, 1));
    assert_eq!(inside.state[S::ItState], 0);
}
