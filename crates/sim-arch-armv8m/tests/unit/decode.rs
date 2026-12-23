//! What the vectors leave out: the M33's choices for UNPREDICTABLE encodings (100230 r1p0-08 Appendix C), the order
//! of the state writes against a memory fault, and the exclusive monitor's alignment check and granule.

use sim::CoreState;

use crate::{fault_at, stacked, sync, took};
use sim::{AccessKind, Fault, FaultKind};
use sim_arch_armv8m::{CostClass, Exception};

use crate::{
    CODE, RAM, RAM_SIZE, core, cycles, halt, now, program, raised, run, set_word, step, word,
};

/// Runs `code`, one instruction, and checks it raised UNDEFINSTR at its own address.
fn undefined(insn: &[u16]) {
    let mut core = core(insn);
    assert_eq!(step(&mut core), sync(&core), "{insn:x?}");
    assert_eq!(core.state().pc, CODE, "{insn:x?}");
    assert!(raised(&core, Exception::UndefInstr), "{insn:x?}");
}

/// An LDM of no register is a NOP on the M33, also with writeback [100230 r1p0-08 §C.4 p.122].
#[test]
fn ldm_with_an_empty_list_is_a_nop() {
    for ldm in [[0xE891, 0x0000], [0xE8B1, 0x0000]] {
        let mut core = core(&ldm);
        core.state_mut().r[1] = RAM;
        assert_eq!(step(&mut core), CoreState::Running);
        assert_eq!(
            (core.state().pc, core.state().r[1]),
            (CODE + 4, RAM),
            "{ldm:x?}"
        );
        assert_eq!(now(&core), cycles(CostClass::LoadMultiple(0)));
    }
}

/// An LDM of one register loads it [100230 r1p0-08 §C.4 p.122].
#[test]
fn ldm_with_one_register_loads_it() {
    let mut core = core(&[0xE891, 0x0004]); // ldm r1, {r2}
    core.state_mut().r[1] = RAM;
    set_word(&mut core, RAM, 0x1234_5678);
    step(&mut core);
    assert_eq!(core.state().r[2], 0x1234_5678);
    assert_eq!(now(&core), cycles(CostClass::LoadMultiple(1)));
}

/// An LDM with writeback of a base it loads leaves the loaded value in the base [100230 r1p0-08 §C.4 p.122].
#[test]
fn ldm_with_writeback_of_a_loaded_base_leaves_the_loaded_value() {
    let mut core = core(&[0xE8B1, 0x0006]); // ldm r1!, {r1, r2}
    core.state_mut().r[1] = RAM;
    set_word(&mut core, RAM, 0x11);
    set_word(&mut core, RAM + 4, 0x22);
    step(&mut core);
    assert_eq!((core.state().r[1], core.state().r[2]), (0x11, 0x22));
}

/// An STM with writeback of a base it stores stores the initial base, then writes back the updated base
/// [100230 r1p0-08 §C.4 p.122].
#[test]
fn stm_with_writeback_of_a_stored_base_stores_the_initial_base() {
    let mut core = core(&[0xE8A1, 0x0006]); // stm r1!, {r1, r2}
    core.state_mut().r[1] = RAM + 0x10;
    core.state_mut().r[2] = 0x22;
    step(&mut core);
    assert_eq!(
        (word(&core, RAM + 0x10), word(&core, RAM + 0x14)),
        (RAM + 0x10, 0x22)
    );
    assert_eq!(core.state().r[1], RAM + 0x18);
}

/// SP in the list of an LDM or STM, and PC in the list of an STM, raise UNDEFINSTR [100230 r1p0-08 §C.4 p.122].
#[test]
fn sp_in_a_list_and_pc_in_a_store_list_are_undefined() {
    undefined(&[0xE891, 0x2004]); // ldm r1, {r2, sp}
    undefined(&[0xE881, 0x2004]); // stm r1, {r2, sp}
    undefined(&[0xE881, 0x8004]); // stm r1, {r2, pc}
}

/// Inside an IT block, a branch, IT, CBZ, CBNZ, and a write of the pc other than as the last instruction raise
/// UNDEFINSTR whatever the condition; B<cond>, CBZ, CBNZ, and IT always [100230 r1p0-08 §C.4 p.122]
/// [100230 r1p0-08 §C.7 p.123-124]. The condition fails (Z is 0), so only the decoder can raise it.
#[test]
fn branches_in_an_it_block_follow_the_m33() {
    let blocks: [&[u16]; 10] = [
        &[0xBF08, 0xD0FE],         // it eq; beq .
        &[0xBF08, 0xB100],         // it eq; cbz r0, .+4
        &[0xBF08, 0xB900],         // it eq; cbnz r0, .+4
        &[0xBF04, 0xBF08],         // itt eq; it eq
        &[0xBF04, 0xE7FE],         // itt eq; b .
        &[0xBF04, 0xF7FF, 0xFFFE], // itt eq; bl .
        &[0xBF04, 0x4700],         // itt eq; bx r0
        &[0xBF04, 0x4687],         // itt eq; mov pc, r0
        &[0xBF04, 0xE8D1, 0xF002], // itt eq; tbb [r1, r2]
        &[0xBF04, 0xE891, 0x8004], // itt eq; ldm r1, {r2, pc}
    ];
    for block in blocks {
        let mut core = core(block);
        assert_eq!(run(&mut core, 100_000), sync(&core), "{block:x?}");
        // The exception taken: its frame keeps the return address and ITSTATE [DDI0553 rB.z §B3.18 p.105].
        let (ret, stacked_itstate) = stacked(&core);
        assert_eq!(ret, CODE + 2, "{block:x?}");
        assert!(raised(&core, Exception::UndefInstr), "{block:x?}");
        let itstate = u32::from(block[0] & 0xFF);
        assert_eq!(stacked_itstate, itstate, "{block:x?}");
    }
}

/// TEQ.W, CMP.W, TST.W, and CMN.W hold 1111 in their Rd field but discard their result [DDI0553 rB.z §C2.4.251 p.959]
/// [DDI0553 rB.z §C2.4.41 p.602] [DDI0553 rB.z §C2.4.253 p.962] [DDI0553 rB.z §C2.4.39 p.598]: no write of the pc, so
/// they may sit anywhere in an IT block (only a write of the pc must be its last instruction,
/// [100230 r1p0-08 §C.7 p.123-124]). Each runs on its condition and the block goes on [DDI0553 rB.z §C2.4.66 p.644].
/// Found by feature 4: libgcc's soft-float code (`ittte ne; ands.w; teq ...`).
#[test]
fn test_instructions_inside_an_it_block_execute_on_their_condition() {
    // itete ne                  Z = 0: NE holds
    // teqne.w r0, r1            runs: 1 EOR 1 = 0, Z = 1
    // cmpeq.w r0, r2            runs (EQ): 1 - 0, Z = 0, C = 1
    // movne r3, #7              runs (NE): r3 = 7, no flags in an IT block
    // moveq r4, #9              skipped (EQ fails): r4 = 0
    let teq_cmp = [0xBF15, 0xEA90, 0x0F01, 0xEBB0, 0x0F02, 0x2307, 0x2409];
    // itete ne                  Z = 0: NE holds
    // tstne.w r0, r2            runs: 1 AND 0 = 0, Z = 1, C kept (no shift)
    // cmneq.w r0, r1            runs (EQ): 1 + 1 = 2, Z = 0, C = 0
    // movne r5, #5              runs (NE): r5 = 5
    // moveq r6, #6              skipped (EQ fails): r6 = 0
    // bkpt
    let tst_cmn = [0xBF15, 0xEA10, 0x0F02, 0xEB10, 0x0F01, 0x2505, 0x2606];
    let mut core = core(&program(&[&teq_cmp, &tst_cmn]));
    core.state_mut().r[0] = 1;
    core.state_mut().r[1] = 1;
    halt(&mut core);
    assert_eq!(core.state().pc, CODE + 28);
    assert!(!raised(&core, Exception::UndefInstr));
    assert_eq!((core.state().r[3], core.state().r[4]), (7, 0));
    assert_eq!((core.state().r[5], core.state().r[6]), (5, 0));
    assert_eq!((core.state().z, core.state().c), (0, 0));
    assert_eq!(core.state().itstate, 0);
}

/// A load whose writeback base is its destination leaves the loaded value in the base [100230 r1p0-08 §C.11 p.126].
#[test]
fn a_load_with_writeback_into_its_destination_leaves_the_loaded_value() {
    let mut core = core(&[0xF851, 0x1B04]); // ldr r1, [r1], #4
    core.state_mut().r[1] = RAM;
    set_word(&mut core, RAM, 0x55);
    step(&mut core);
    assert_eq!(core.state().r[1], 0x55);
}

/// A store with writeback of the register it stores stores the initial base, then writes back the updated base
/// [100230 r1p0-08 §C.11 p.127].
#[test]
fn a_store_with_writeback_of_its_source_stores_the_initial_base() {
    let mut core = core(&[0xF841, 0x1F04]); // str r1, [r1, #4]!
    core.state_mut().r[1] = RAM;
    step(&mut core);
    assert_eq!((word(&core, RAM + 4), core.state().r[1]), (RAM, RAM + 4));
}

/// A long multiply with `RdHi == RdLo` raises UNDEFINSTR [100230 r1p0-08 §C.11 p.127]; so do R13 and R15 where they are
/// UNPREDICTABLE [100230 r1p0-08 §C.2 p.121] [100230 r1p0-08 §C.3 p.121].
#[test]
fn unpredictable_registers_are_undefined() {
    undefined(&[0xFBA2, 0x0003]); // umull r0, r0, r2, r3
    undefined(&[0xEB01, 0x000D]); // add.w r0, r1, sp
    undefined(&[0xFB01, 0xF00F]); // mul r0, r1, pc
}

/// SP bits 1:0 are RAZ/WI on the M33 [100230 r1p0-08 §C.3 p.121]; a write of SP stores the value with bits 1:0
/// zero [DDI0553 rB.z §B3.8 p.79].
#[test]
fn a_write_of_the_sp_clears_bits_1_0() {
    let mut core = core(&[0x4685]); // mov sp, r0
    core.state_mut().r[0] = 0x2000_1003;
    step(&mut core);
    assert_eq!(core.state().sp, 0x2000_1000);
}

/// A fault inside an LDM leaves the base and the loaded registers as they were: the instruction restarts
/// [DDI0553 rB.z §B3.27.5 p.132].
#[test]
fn a_faulting_load_multiple_leaves_its_registers() {
    let end = RAM + RAM_SIZE;
    let mut core = core(&[0xC90C]); // ldm r1!, {r2, r3}
    core.state_mut().r[1] = end - 4;
    core.state_mut().r[2] = 0xAA;
    core.state_mut().r[3] = 0xBB;
    set_word(&mut core, end - 4, 0x11);
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: end,
        access: AccessKind::Read,
    };
    assert_eq!(step(&mut core), CoreState::Running);
    assert_eq!(took(&core), Some(fault_at(CODE, fault)));
    let registers = [core.state().r[1], core.state().r[2], core.state().r[3]];
    assert_eq!(registers, [end - 4, 0xAA, 0xBB]);
}

/// A POP whose second load faults leaves the stack pointer and the loaded register.
#[test]
fn a_faulting_pop_leaves_the_stack_pointer() {
    let end = RAM + RAM_SIZE;
    let mut core = core(&[0xBD01]); // pop {r0, pc}
    core.state_mut().sp = end - 4;
    core.state_mut().r[0] = 0xAA;
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: end,
        access: AccessKind::Read,
    };
    assert_eq!(step(&mut core), CoreState::Running);
    assert_eq!(took(&core), Some(fault_at(CODE, fault)));
    // The POP left SP at end - 4, bit 2 set: the entry's frame lies 0x20 below it with bit 2 cleared, SPREALIGN set
    // [DDI0553 rB.z §E2.1.335 p.2061 lines 21-27].
    assert_eq!(
        (core.state().sp, core.state().r[0]),
        ((end - 4 - 0x20) & !4, 0xAA)
    );
    assert_eq!(word(&core, core.state().sp + 0x1C) & 1 << 9, 1 << 9);
}

/// ITSTATE advances only when an instruction completes normally [DDI0553 rB.z §C1.3.5 p.464]: a faulting load in an
/// IT block leaves it.
#[test]
fn a_faulting_instruction_in_an_it_block_leaves_itstate() {
    let mut core = core(&[0xBF08, 0x6808]); // it eq; ldreq r0, [r1]
    core.state_mut().z = 1;
    core.state_mut().r[1] = 0x4000_0000;
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: 0x4000_0000,
        access: AccessKind::Read,
    };
    let end = run(&mut core, 100_000);
    assert_eq!(end, sync(&core));
    assert_eq!(took(&core), Some(fault_at(CODE + 2, fault)));
    // The frame's RETPSR keeps ITSTATE 0x08, IT[7:2] at bits 15:10, Z, and T [DDI0553 rB.z §E2.1.335 p.2061 line 26];
    // the entry clears it in the state [DDI0553 rB.z §E2.1.16 p.1932 line 13].
    let retpsr = word(&core, core.state().sp + 0x1C);
    assert_eq!(
        (retpsr, core.state().r[0]),
        (1 << 30 | 1 << 24 | 0b10 << 10, 0)
    );
}

/// STREX checks the alignment before the monitor, whatever the monitor's state, and an unaligned address raises
/// UNALIGNED [DDI0553 rB.z §E2.1.125 p.1976]: the status register and the memory stay, and so does the monitor,
/// which the check leaves before it clears it. The fault is the store's, a write (L21).
#[test]
fn strex_checks_the_alignment_before_the_monitor() {
    for exclusive in [0, 1] {
        let mut core = core(&[0xE842, 0x0100]); // strex r1, r0, [r2]
        core.state_mut().r[0] = 0x77;
        core.state_mut().r[1] = 7;
        core.state_mut().r[2] = RAM + 2;
        core.state_mut().exclusive = exclusive;
        let fault = Fault {
            kind: FaultKind::Unaligned,
            addr: RAM + 2,
            access: AccessKind::Write,
        };
        assert_eq!(step(&mut core), CoreState::Running);
        assert_eq!(took(&core), Some(fault_at(CODE, fault)));
        assert_eq!((core.state().r[1], word(&core, RAM)), (7, 0), "{exclusive}");
        // The entry clears the local monitor [DDI0553 rB.z §E2.1.122 p.1974 line 83].
        assert_eq!(core.state().exclusive, 0);
    }
}

/// The M33's monitor tags no address: its granule is the whole memory [100230 r1p0-08 §C.9 p.125], so a STREX to
/// another address than the LDREX's passes, and leaves the monitor open [DDI0553 rB.z §E2.1.125 p.1976].
#[test]
fn the_monitor_tags_no_address() {
    let text = program(&[&[0xE852, 0x0F00, 0xE843, 0x0100]]); // ldrex r0, [r2]; strex r1, r0, [r3]
    let mut core = core(&text);
    core.state_mut().r[1] = 7;
    core.state_mut().r[2] = RAM;
    core.state_mut().r[3] = RAM + 0x100;
    set_word(&mut core, RAM, 0x77);
    crate::halt(&mut core);
    assert_eq!((core.state().r[1], word(&core, RAM + 0x100)), (0, 0x77));
    assert_eq!(core.state().exclusive, 0);
}
