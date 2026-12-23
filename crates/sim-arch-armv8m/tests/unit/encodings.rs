//! Encodings no vector reaches: the unallocated and UNPREDICTABLE ones, which decode as undefined
//! (specs/architecture/translator.md, "A block, written"), and a few allocated ones the generator didn't draw.

use sim::CoreState;

use crate::sync;
use sim_arch_armv8m::Exception;

use crate::{CODE, RAM, core, halt, program, raised, set_word, step, word};

/// Unallocated encodings and UNPREDICTABLE uses of registers, each with the table or rule that leaves it so
/// [DDI0553 rB.z §C2.2 p.479-488] [DDI0553 rB.z §C2.3 p.489-525].
const UNDEFINED: [(&[u16], &str); 35] = [
    (
        &[0xB800],
        "16-bit miscellaneous, op0 1000: unallocated (C2.2.9 p.485)",
    ),
    (
        &[0xBA80],
        "reverse bytes, op 10: unallocated (C2.2.9.3 p.486)",
    ),
    (
        &[0xF000, 0xC000],
        "BLX (immediate): Arm state (C2.3.4 p.511)",
    ),
    (
        &[0xF3BF, 0x8F7F],
        "miscellaneous system, opc 0111 (C2.3.4.2 p.512)",
    ),
    (
        &[0xEAE0, 0x0000],
        "shifted register, op 0111 (C2.3.3 p.508)",
    ),
    (
        &[0xEB0D, 0x1D00],
        "add.w sp, sp, r0, lsl #4: SP with a shift above 3",
    ),
    (&[0xEA4F, 0x0D0D], "mov.w sp, sp"),
    (&[0xEA4F, 0x0F00], "mov.w pc, r0"),
    (
        &[0xF04F, 0x1000],
        "a replicated modified immediate with a zero byte (C1.5.1 p.474)",
    ),
    (
        &[0xF0A0, 0x0000],
        "modified immediate, op 0101 (C2.3.5 p.514)",
    ),
    (
        &[0xF220, 0x0000],
        "plain binary immediate, op 00010 (C2.3.6 p.514)",
    ),
    (
        &[0xFA00, 0x0000],
        "data processing (register), hw2[15:12] not 1111 (C2.3.8 p.522)",
    ),
    (
        &[0xFAC0, 0xF080],
        "data processing (register), op1 1100 op2 1000 (C2.3.8 p.522)",
    ),
    (&[0xFA01, 0xF00D], "lsl.w r0, r1, sp"),
    (&[0xFA5D, 0xF081], "uxtab r0, sp, r1"),
    (&[0xFA60, 0xF080], "extend, op1 011x (C2.3.8.1 p.523)"),
    (
        &[0xFAB0, 0xF000],
        "parallel add and subtract, op1 011 (C2.3.8.2 p.523)",
    ),
    (
        &[0xFA90, 0xF030],
        "parallel add and subtract, op2 x11 (C2.3.8.2 p.523)",
    ),
    (
        &[0xFAA0, 0xF090],
        "miscellaneous operations, op1 10 op2 01 (C2.3.8.3 p.524)",
    ),
    (
        &[0xE800, 0x0000],
        "load and store multiple, op 00 (C2.3.2.1 p.505)",
    ),
    (
        &[0xE980, 0x0000],
        "load and store multiple, op 11 (C2.3.2.1 p.505)",
    ),
    (
        &[0xE8C1, 0x0F30],
        "store exclusive, op3 0011 (C2.3.2.2 p.506)",
    ),
    (
        &[0xE8D1, 0x0F30],
        "load exclusive, op3 0011 (C2.3.2.2 p.506)",
    ),
    (&[0xF860, 0x0000], "store single, size 11 (C2.3.7 p.516)"),
    (
        &[0xF841, 0x0040],
        "store single, hw2[11:6] 000001 (C2.3.7 p.516)",
    ),
    (
        &[0xF851, 0x0040],
        "load single, hw2[11:6] 000001 (C2.3.7 p.516)",
    ),
    (&[0xF851, 0x0A00], "load single, P 0 and W 0 (C2.3.7 p.516)"),
    (&[0xF851, 0x000D], "ldr r0, [r1, sp]"),
    (&[0xF870, 0x0000], "load single, size 11 (C2.3.7 p.516)"),
    (&[0xF950, 0x0000], "a signed word load (C2.3.7 p.516)"),
    (&[0xF900, 0x0000], "op1 11, op2 0010000 (C2.3 p.489)"),
    (&[0xFB00, 0xF0C0], "multiply, op2 11xx (C2.3.9 p.525)"),
    (
        &[0xFB70, 0xF010],
        "multiply, op1 111 with op2 01 (C2.3.9 p.525)",
    ),
    (
        &[0xFB00, 0xF010],
        "multiply, op1 000 with op2 01 and Ra PC: no MLS without Ra (C2.3.9 p.525)",
    ),
    (
        &[0xFB80, 0x00F0],
        "long multiply, op1 000 with op2 1111 (C2.3.10 p.525)",
    ),
];

#[test]
fn unallocated_and_unpredictable_encodings_are_undefined() {
    for (encoding, what) in UNDEFINED {
        let mut core = core(encoding);
        assert_eq!(step(&mut core), sync(&core), "{what}");
        assert_eq!(core.state().pc, CODE, "{what}");
        assert!(raised(&core, Exception::UndefInstr), "{what}");
    }
}

/// IT of a condition DDI0553 reserves, which may set ITSTATE as of AL [DDI0553 rB.z §C2.4.66 p.644]: the Cortex-M33
/// sets ITSTATE to `firstcond:mask` [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/it.txt,
/// T1 unpredictable-firstcond-f and unpredictable-mask-6].
const RESERVED_IT: [(u16, &str); 2] = [
    (0xBFF8, "IT with firstcond 1111 (C2.4.66 p.644)"),
    (0xBFE6, "IT AL with more than one mask bit (C2.4.66 p.644)"),
];

#[test]
fn an_it_of_a_reserved_condition_sets_itstate() {
    for (it, what) in RESERVED_IT {
        let mut core = core(&[it, 0xBF00]);
        assert_eq!(step(&mut core), CoreState::Running, "{what}");
        assert!(raised(&core, Exception::None), "{what}");
        let itstate = u32::from(it & 0xFF);
        assert_eq!(
            (core.state().pc, core.state().itstate),
            (CODE + 2, itstate),
            "{what}"
        );
    }
}

/// CMP and ORRS on low registers [DDI0553 rB.z §C2.2.2 p.481]: 5 - 3 sets C (no borrow); 0xF0 | 0x0F.
#[test]
fn cmp_and_orrs_on_low_registers() {
    let mut cmp = core(&program(&[&[0x4288]])); // cmp r0, r1
    cmp.state_mut().r[0] = 5;
    cmp.state_mut().r[1] = 3;
    halt(&mut cmp);
    let flags = [cmp.state().n, cmp.state().z, cmp.state().c, cmp.state().v];
    assert_eq!(flags, [0, 0, 1, 0]);
    let mut orrs = core(&program(&[&[0x4308]])); // orrs r0, r1
    orrs.state_mut().r[0] = 0xF0;
    orrs.state_mut().r[1] = 0x0F;
    orrs.state_mut().z = 1;
    halt(&mut orrs);
    assert_eq!((orrs.state().r[0], orrs.state().z), (0xFF, 0));
}

/// STRH and LDRB with a register offset [DDI0553 rB.z §C2.2.4 p.483]: little-endian memory.
#[test]
fn strh_and_ldrb_with_a_register_offset() {
    let mut core = core(&program(&[&[0x5288, 0x5C8B]])); // strh r0, [r1, r2]; ldrb r3, [r1, r2]
    core.state_mut().r[0] = 0x1234_ABCD;
    core.state_mut().r[1] = RAM;
    core.state_mut().r[2] = 2;
    halt(&mut core);
    assert_eq!(word(&core, RAM), 0xABCD_0000);
    assert_eq!(core.state().r[3], 0xCD);
}

/// MOV.W of a register and SXTH.W [DDI0553 rB.z §C2.3.3 p.508] [DDI0553 rB.z §C2.3.8.1 p.523].
#[test]
fn mov_w_and_sxth_w() {
    let mut core = core(&program(&[&[0xEA4F, 0x0001, 0xFA0F, 0xF283]])); // mov.w r0, r1; sxth.w r2, r3
    core.state_mut().r[1] = 0xDEAD_BEEF;
    core.state_mut().r[3] = 0x0001_8000;
    halt(&mut core);
    assert_eq!(
        (core.state().r[0], core.state().r[2]),
        (0xDEAD_BEEF, 0xFFFF_8000)
    );
}

/// MSR of IPSR, EPSR, and IEPSR writes nothing: only `SYSm[2]` 0 includes the APSR
/// [DDI0553 rB.z §C2.4.126 p.762 lines 10-19].
#[test]
fn msr_of_the_ipsr_and_epsr_views_writes_nothing() {
    let mut core = core(&program(&[&[
        0xF380, 0x8805, 0xF380, 0x8806, 0xF380, 0x8807,
    ]]));
    core.state_mut().r[0] = u32::MAX;
    halt(&mut core);
    let s = *core.state();
    let flags = [s.n, s.z, s.c, s.v, s.q, s.ge, s.ipsr];
    assert_eq!(flags, [0; 7]);
}

/// An STM of no register is a NOP on the M33 [100230 r1p0-08 §C.4 p.122].
#[test]
fn stm_with_an_empty_list_is_a_nop() {
    let mut core = core(&program(&[&[0xE8A1, 0x0000]])); // stm r1!, {}
    core.state_mut().r[1] = RAM + 4;
    set_word(&mut core, RAM + 4, 7);
    halt(&mut core);
    assert_eq!((core.state().r[1], word(&core, RAM + 4)), (RAM + 4, 7));
}
