//! The register lists of the decrement-before multiples (L24): the SP in the list of an LDMDB or STMDB, and the pc
//! in the list of an STMDB, raise UNDEFINSTR on the M33 [100230 r1p0-08 §C.4 p.122], as they do in LDM and STM
//! (decode.rs). The encodings follow DDI0553 rB.z §C2.4.77 p.664 and §C2.4.223 p.908: bit 13 (the SP) and, in a
//! store, bit 15 (the pc) are (0) bits.

use sim::RunEnd;
use sim_isa_armv8m::{Armv8mSlot as S, CostClass, Exception};

use crate::{CODE, RAM, core, cycles, now, raised, step};

/// `insn`, one instruction with r1 in the RAM, raises UNDEFINSTR at its own address, charged the exception's cycles,
/// and leaves r1.
fn undefined(insn: [u16; 2]) {
    let mut core = core(&insn);
    core.state[S::R1] = RAM + 0x100;
    assert_eq!(step(&mut core), RunEnd::Sync, "{insn:x?}");
    assert_eq!(core.state.pc(), CODE, "{insn:x?}");
    assert!(raised(&core, Exception::UndefInstr), "{insn:x?}");
    assert_eq!(now(&core), cycles(CostClass::Exception), "{insn:x?}");
    assert_eq!(core.state[S::R1], RAM + 0x100, "{insn:x?}");
}

#[test]
fn sp_in_an_ldmdb_list_is_undefined() {
    undefined([0xE911, 0x2004]); // ldmdb r1, {r2, sp}
}

#[test]
fn sp_or_pc_in_an_stmdb_list_is_undefined() {
    undefined([0xE901, 0x2004]); // stmdb r1, {r2, sp}
    undefined([0xE901, 0x8004]); // stmdb r1, {r2, pc}
}
