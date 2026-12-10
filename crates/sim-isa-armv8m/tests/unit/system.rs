//! MRS, MSR, and CPS: the stack pointers, the stack limits, the masks, CONTROL, the privilege checks, and the sync
//! after a write that can unmask an interrupt. The `mrs_msr` vectors cover only the xPSR views in Thread mode.

use sim::CoreState;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, CostClass, Exception, ExecutionState, PriorityBits};

use crate::sysm::{
    BASEPRI, BASEPRI_MAX, CONTROL, FAULTMASK, IPSR, MSP, MSPLIM, PRIMASK, PSP, PSPLIM, XPSR,
};
use crate::{
    CODE, STACK, core, cost, cycles, halt, halted_at, mrs, msr, now, program, raised, run, stacked,
    state_is, step, sync,
};

const A: u32 = 0x2000_1000;
const B: u32 = 0x2000_2000;
/// The exception numbers of NMI, `HardFault`, and `SVCall` [DDI0553 rB.z §B3.9 p.80].
const NMI: u32 = 2;
const HARD_FAULT: u32 = 3;
const SV_CALL: u32 = 11;
/// CONTROL.nPRIV and CONTROL.SPSEL [DDI0553 rB.z §D1.2.13 p.1480].
const NPRIV: u32 = 1;
const SPSEL: u32 = 2;

/// `MRS MSP` and `MRS PSP` read `SP_Main` and `SP_Process` [DDI0553 rB.z §C2.4.125 p.756-757]: the active stack is the
/// main one in Handler mode, and in Thread mode the one CONTROL.SPSEL selects [DDI0553 rB.z §B3.8 p.78].
#[test]
fn mrs_reads_the_main_and_the_process_stack_by_mode_and_spsel() {
    let cases = [
        (0, 0, (A, B)),
        (0, SPSEL, (B, A)),
        (SV_CALL, SPSEL, (A, B)),
        (SV_CALL, 0, (A, B)),
    ];
    for (ipsr, control, (main, process)) in cases {
        let mut core = core(&program(&[&mrs(0, MSP), &mrs(1, PSP)]));
        core.state_mut().ipsr = ipsr;
        core.state_mut().control = control;
        core.state_mut().sp = A;
        core.state_mut().other_sp = B;
        halt(&mut core);
        assert_eq!(
            (core.state().r[0], core.state().r[1]),
            (main, process),
            "{ipsr} {control}"
        );
    }
}

/// `MSR MSP` and `MSR PSP` write `R[n][31:2]:'00'` into `SP_Main` and `SP_Process`, without a limit check
/// [DDI0553 rB.z §C2.4.126 p.762].
#[test]
fn msr_writes_the_main_and_the_process_stack_by_mode_and_spsel_word_aligned() {
    let (main, process) = (0x2000_3000, 0x2000_4004);
    let cases = [
        (0, 0, (main, process)),
        (0, SPSEL, (process, main)),
        (SV_CALL, SPSEL, (main, process)),
    ];
    for (ipsr, control, (sp, other)) in cases {
        let mut core = core(&program(&[&msr(MSP, 0), &msr(PSP, 1)]));
        core.state_mut().ipsr = ipsr;
        core.state_mut().control = control;
        core.state_mut().r[0] = main | 3;
        core.state_mut().r[1] = process | 2;
        halt(&mut core);
        assert_eq!(
            (core.state().sp, core.state().other_sp),
            (sp, other),
            "{ipsr} {control}"
        );
    }
}

/// Unprivileged, `MRS` of a stack pointer gives 0 and `MSR` is ignored [DDI0553 rB.z §C2.4.125 p.756 lines 3, 24]
/// [DDI0553 rB.z §C2.4.126 p.762 line 21].
#[test]
fn unprivileged_access_to_the_stack_pointers_reads_0_and_ignores_writes() {
    let mut core = core(&program(&[
        &mrs(0, MSP),
        &mrs(1, PSP),
        &msr(MSP, 2),
        &msr(PSP, 2),
    ]));
    core.state_mut().control = NPRIV;
    core.state_mut().sp = A;
    core.state_mut().other_sp = B;
    core.state_mut().r[0] = u32::MAX;
    core.state_mut().r[1] = u32::MAX;
    core.state_mut().r[2] = 0x2000_3000;
    halt(&mut core);
    assert_eq!((core.state().r[0], core.state().r[1]), (0, 0));
    assert_eq!((core.state().sp, core.state().other_sp), (A, B));
}

/// MSPLIM and PSPLIM hold `LIMIT` = `R[n][31:3]` and read back as `LIMIT:'000'` [DDI0553 rB.z §C2.4.125 p.757]
/// [DDI0553 rB.z §C2.4.126 p.762] [DDI0553 rB.z §D1.2.177 p.1757].
#[test]
fn the_stack_limits_keep_bits_31_to_3() {
    let text = program(&[
        &msr(MSPLIM, 0),
        &msr(PSPLIM, 1),
        &mrs(2, MSPLIM),
        &mrs(3, PSPLIM),
    ]);
    let mut core = core(&text);
    core.state_mut().r[0] = 0x2000_0107;
    core.state_mut().r[1] = 0x2000_020F;
    halt(&mut core);
    assert_eq!(
        (core.state().limits.msplim(), core.state().limits.psplim()),
        (0x2000_0100, 0x2000_0208)
    );
    assert_eq!(
        (core.state().r[2], core.state().r[3]),
        (0x2000_0100, 0x2000_0208)
    );
}

/// The stack limits are privileged as the stack pointers are [DDI0553 rB.z §C2.4.125 p.756-757]
/// [DDI0553 rB.z §C2.4.126 p.762].
#[test]
fn unprivileged_access_to_the_stack_limits_reads_0_and_ignores_writes() {
    let text = program(&[
        &msr(MSPLIM, 0),
        &msr(PSPLIM, 0),
        &mrs(2, MSPLIM),
        &mrs(3, PSPLIM),
    ]);
    let mut core = core(&text);
    core.state_mut().control = NPRIV;
    core.state_mut().limits.set_msplim(0x2000_0100);
    core.state_mut().limits.set_psplim(0x2000_0200);
    core.state_mut().r[0] = 0x3000_0000;
    core.state_mut().r[2] = u32::MAX;
    core.state_mut().r[3] = u32::MAX;
    halt(&mut core);
    assert_eq!(
        (core.state().limits.msplim(), core.state().limits.psplim()),
        (0x2000_0100, 0x2000_0200)
    );
    assert_eq!((core.state().r[2], core.state().r[3]), (0, 0));
}

/// PRIMASK.PM is `R[n][0]`, and reads back in bit 0 [DDI0553 rB.z §C2.4.125 p.757 line 72]
/// [DDI0553 rB.z §C2.4.126 p.763 line 84].
#[test]
fn primask_holds_bit_0() {
    let text = program(&[
        &msr(PRIMASK, 0),
        &mrs(2, PRIMASK),
        &msr(PRIMASK, 1),
        &mrs(3, PRIMASK),
    ]);
    let mut core = core(&text);
    core.state_mut().r[0] = u32::MAX;
    core.state_mut().r[1] = 0xFFFF_FFFE;
    halt(&mut core);
    assert_eq!(
        (core.state().r[2], core.state().r[3], core.state().primask),
        (1, 0, 0)
    );
}

/// Unprivileged, the masks read as 0 and their writes are ignored [DDI0553 rB.z §C2.4.125 p.757]
/// [DDI0553 rB.z §C2.4.126 p.763].
#[test]
fn unprivileged_access_to_the_masks_reads_0_and_ignores_writes() {
    let text = program(&[
        &msr(PRIMASK, 0),
        &msr(BASEPRI, 0),
        &msr(BASEPRI_MAX, 5),
        &msr(FAULTMASK, 0),
        &mrs(1, PRIMASK),
        &mrs(2, BASEPRI),
        &mrs(3, FAULTMASK),
        &mrs(4, BASEPRI_MAX),
    ]);
    let mut core = core(&text);
    core.state_mut().control = NPRIV;
    core.state_mut().primask = 1;
    core.state_mut().basepri = 0x40;
    core.state_mut().faultmask = 1;
    core.state_mut().r[5] = 0x20;
    for r in [access!(r[1]), access!(r[2]), access!(r[3]), access!(r[4])] {
        *r(core.state_mut()) = u32::MAX;
    }
    halt(&mut core);
    let masks = [
        core.state().primask,
        core.state().basepri,
        core.state().faultmask,
    ];
    assert_eq!(masks, [1, 0x40, 1]);
    let read = [
        core.state().r[1],
        core.state().r[2],
        core.state().r[3],
        core.state().r[4],
    ];
    assert_eq!(read, [0; 4]);
}

/// BASEPRI is `R[n][7:0]` [DDI0553 rB.z §C2.4.126 p.763 line 88]; its low bits beyond the implemented priority bits
/// are RAZ/WI [DDI0553 rB.z §B3.13 p.94]. `BASEPRI_MAX` reads BASEPRI [DDI0553 rB.z §C2.4.125 p.756].
#[test]
fn basepri_keeps_the_implemented_priority_bits() {
    let text = program(&[&msr(BASEPRI, 0), &mrs(1, BASEPRI), &mrs(2, BASEPRI_MAX)]);
    for (bits, written, kept) in [(4, 0x1234_56FF, 0xF0), (3, 0xFF, 0xE0), (8, 0x1F, 0x1F)] {
        let mut core = core(&text);
        let priority_bits = PriorityBits::new(bits).expect("a valid count of priority bits");
        core.set_isa(
            Armv8m::new(
                Armv8mConfig {
                    priority_bits,
                    dsp: true,
                },
                cost,
            )
            .expect("a valid Armv8-M configuration"),
        );
        core.state_mut().r[0] = written;
        halt(&mut core);
        let values = [core.state().basepri, core.state().r[1], core.state().r[2]];
        assert_eq!(values, [kept; 3], "{bits} bits");
    }
}

/// `MSR BASEPRI_MAX` writes BASEPRI only with a nonzero value that is a higher priority (lower number) than
/// BASEPRI's, or when BASEPRI is 0 [DDI0553 rB.z §C2.4.126 p.763 lines 92-97].
#[test]
fn basepri_max_writes_only_a_higher_priority() {
    let cases = [
        (0x40, 0x60, 0x40),
        (0x40, 0x20, 0x20),
        (0x40, 0x00, 0x40),
        (0x40, 0x40, 0x40),
        (0x00, 0x80, 0x80),
    ];
    for (basepri, written, expected) in cases {
        let mut core = core(&program(&[&msr(BASEPRI_MAX, 0)]));
        core.state_mut().basepri = basepri;
        core.state_mut().r[0] = written;
        halt(&mut core);
        assert_eq!(core.state().basepri, expected, "{basepri:#x} {written:#x}");
    }
}

/// `MSR FAULTMASK` writes `R[n][0]` when the execution priority is above -1 or the bit is 0
/// [DDI0553 rB.z §C2.4.126 p.763 lines 100-104]; `HardFault` runs at -1, NMI at -2 [DDI0553 rB.z §B3.9 p.80].
#[test]
fn faultmask_is_set_only_above_priority_minus_1() {
    let cases = [
        (0, 0, 1, 1),
        (SV_CALL, 0, 1, 1),
        (HARD_FAULT, 0, 1, 0),
        (NMI, 0, 1, 0),
        (HARD_FAULT, 1, 0, 0),
        (0, 1, 0, 0),
    ];
    for (ipsr, faultmask, written, expected) in cases {
        let mut core = core(&program(&[&msr(FAULTMASK, 0), &mrs(1, FAULTMASK)]));
        core.state_mut().ipsr = ipsr;
        core.state_mut().faultmask = faultmask;
        core.state_mut().r[0] = written | 0xFFFF_FFFE;
        halt(&mut core);
        let values = (core.state().faultmask, core.state().r[1]);
        assert_eq!(values, (expected, expected), "{ipsr} {faultmask} {written}");
    }
}

/// A privileged `MSR CONTROL` writes nPRIV and SPSEL, nothing else without the FPU and PACBTI
/// [DDI0553 rB.z §C2.4.126 p.763 lines 107-118]; an unprivileged one is ignored [DDI0553 rB.z §B3.4 p.73]. `MRS
/// CONTROL` reads bits 1:0 at any privilege [DDI0553 rB.z §C2.4.125 p.757 lines 91-97]. In Thread mode SPSEL selects
/// the stack [DDI0553 rB.z §B3.8 p.78], so a change swaps the active and the inactive stack pointer.
#[test]
fn control_writes_npriv_and_spsel_and_a_change_of_spsel_swaps_the_stacks_in_thread_mode() {
    let text = program(&[
        &msr(CONTROL, 0),
        &mrs(3, CONTROL),
        &msr(CONTROL, 1),
        &msr(CONTROL, 2),
        &mrs(4, CONTROL),
    ]);
    let mut core = core(&text);
    core.state_mut().sp = A;
    core.state_mut().other_sp = B;
    core.state_mut().r[0] = 0xFFFF_FFFE;
    core.state_mut().r[1] = NPRIV;
    core.state_mut().r[2] = 0;
    // msr control, r0: SPSEL 1, the process stack B; msr control, r1: nPRIV 1, SPSEL 0, the main stack A again;
    // msr control, r2: now unprivileged, ignored.
    halt(&mut core);
    assert_eq!((core.state().r[3], core.state().r[4]), (SPSEL, NPRIV));
    assert_eq!(core.state().control, NPRIV);
    assert_eq!((core.state().sp, core.state().other_sp), (A, B));
}

/// In Handler mode the main stack is active whatever SPSEL says [DDI0553 rB.z §B3.8 p.78]: SPSEL changes, the stack
/// pointers stay.
#[test]
fn control_spsel_in_handler_mode_keeps_the_stacks() {
    let mut core = core(&program(&[&msr(CONTROL, 0)]));
    core.state_mut().ipsr = SV_CALL;
    core.state_mut().sp = A;
    core.state_mut().other_sp = B;
    core.state_mut().r[0] = SPSEL;
    halt(&mut core);
    assert_eq!(core.state().control, SPSEL);
    assert_eq!((core.state().sp, core.state().other_sp), (A, B));
}

/// Privileged `MRS` of IPSR and XPSR returns the exception number; EPSR reads as zero
/// [DDI0553 rB.z §C2.4.125 p.756 lines 10-22].
#[test]
fn mrs_of_the_xpsr_views_in_handler_mode_returns_the_ipsr() {
    let mut core = core(&program(&[&mrs(0, IPSR), &mrs(1, XPSR)]));
    core.state_mut().ipsr = SV_CALL;
    for flag in [access!(n), access!(c), access!(q)] {
        *flag(core.state_mut()) = 1;
    }
    core.state_mut().ge = 0b1010;
    halt(&mut core);
    assert_eq!(
        (core.state().r[0], core.state().r[1]),
        (SV_CALL, 0xA80A_000B)
    );
}

/// A write that can unmask an interrupt ends in a sync at the next instruction (armv8m-isa.md, "System
/// instructions"): `MSR` of PRIMASK, BASEPRI, FAULTMASK, and `CPSIE`; and `MSR BASEPRI_MAX`, which compares the
/// written byte but keeps only the implemented bits, so that a byte below them unmasks
/// [DDI0553 rB.z §C2.4.126 p.763 lines 92-97] [DDI0553 rB.z §B3.13 p.94].
#[test]
fn a_write_that_can_unmask_an_interrupt_ends_in_a_sync() {
    let writes: [&[u16]; 6] = [
        &msr(PRIMASK, 0),
        &msr(BASEPRI, 0),
        &msr(BASEPRI_MAX, 0),
        &msr(FAULTMASK, 0),
        &[0xB662], // cpsie i
        &[0xB661], // cpsie f
    ];
    for write in writes {
        let mut core = core(&program(&[write, &[0xBF00]]));
        assert_eq!(step(&mut core), CoreState::Running, "{write:x?}");
        let len = 2 * u32::try_from(write.len()).expect("a write length that fits u32");
        assert_eq!(core.state().pc, CODE + len, "{write:x?}");
        assert!(state_is(&core, ExecutionState::Running));
        assert_eq!(now(&core), cycles(CostClass::System));
    }
}

/// A write that can't unmask runs on to the BKPT: `CPSID`, `MSR` of a stack pointer and of CONTROL.
#[test]
fn a_write_that_cannot_unmask_runs_on() {
    let writes: [&[u16]; 4] = [
        &[0xB672], // cpsid i
        &[0xB671], // cpsid f
        &msr(PSP, 0),
        &msr(CONTROL, 1),
    ];
    for write in writes {
        let mut core = core(&program(&[write]));
        core.state_mut().r[0] = 0x40;
        core.state_mut().r[1] = 0;
        let len = 2 * u32::try_from(write.len()).expect("a write length that fits u32");
        let end = run(&mut core, 100_000);
        assert_eq!(end, halted_at(CODE + len), "{write:x?}");
        assert_eq!(core.state().pc, CODE + len, "{write:x?}");
    }
}

/// `MRS` and `MSR` with a reserved `SYSm`, MSR with a mask other than 0b10 for a non-xPSR register or with mask 0b00,
/// the _NS registers without the Security Extension, and SP or PC as the register are UNPREDICTABLE
/// [DDI0553 rB.z §C2.4.125 p.755-757] [DDI0553 rB.z §C2.4.126 p.760-764]. The Cortex-M33 raises UNDEFINSTR for SP or
/// the pc; MRS of a register it hasn't reads zero, which DDI0553 permits (Rd UNKNOWN, p.757-758); MSR to one writes
/// nothing; MSR of a mask other than 0b10 writes another register whatever the mask, 0b00 among them, and the APSR the
/// fields the mask selects, none of 0b00, which it permits (mask and `SYSm` UNKNOWN, p.760) [NUCLEO-U575ZI-Q,
/// `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/mrs.txt and msr-register.txt, the rows named, privileged].
#[test]
fn unpredictable_mrs_and_msr_read_zero_or_write_their_register_or_are_undefined() {
    let undefined = [
        [0xF3EF, 0x8D08], // mrs sp, msp: T1 unpredictable-Rd-sp
        [0xF3EF, 0x8F08], // mrs pc, msp: T1 unpredictable-Rd-pc
        [0xF38D, 0x8808], // msr msp, sp: as T1 unpredictable-Rn-sp
    ];
    for encoding in undefined {
        let mut core = core(&encoding);
        assert_eq!(step(&mut core), sync(&core), "{encoding:x?}");
        assert_eq!(core.state().pc, CODE, "{encoding:x?}");
        assert!(raised(&core, Exception::UndefInstr), "{encoding:x?}");
    }
    let executed = [
        ([0xF3EF, 0x8004], 0, STACK), // mrs r0, SYSm 4: T1 unpredictable-SYSm-4, r0 = 0
        ([0xF3EF, 0x8015], 0, STACK), // mrs r0, SYSm 0x15: T1 unpredictable-SYSm-15
        ([0xF3EF, 0x8088], 0, STACK), // mrs r0, MSP_NS: T1 unpredictable-SYSm-88
        ([0xF380, 0x8008], 0x40, 0x40), // msr msp, r0 with mask 0b00: T1 unpredictable-mask-0, msp written
        ([0xF380, 0x8408], 0x40, 0x40), // msr msp, r0 with mask 0b01: as T1 unpredictable-SYSm-8 (r8), msp written
        ([0xF380, 0x8000], 0x40, STACK), // msr apsr, r0 with mask 0b00: T1 unpredictable-mask-0-SYSm-0, no field
        ([0xF380, 0x8888], 0x40, STACK), // msr MSP_NS, r0: T1 unpredictable-SYSm-88
    ];
    for (encoding, r0, sp) in executed {
        let mut core = core(&encoding);
        core.state_mut().r[0] = 0x40;
        assert_eq!(step(&mut core), CoreState::Running, "{encoding:x?}");
        assert!(raised(&core, Exception::None), "{encoding:x?}");
        assert_eq!(core.state().pc, CODE + 4, "{encoding:x?}");
        assert_eq!(
            (core.state().r[0], core.state().sp),
            (r0, sp),
            "{encoding:x?}"
        );
    }
}

/// CPSID sets and CPSIE clears PRIMASK (`i`) and FAULTMASK (`f`) [DDI0553 rB.z §C2.4.43 p.607].
#[test]
fn cps_sets_and_clears_primask_and_faultmask() {
    let text = program(&[
        &[0xB672, 0xB671], // cpsid i; cpsid f
        &mrs(0, PRIMASK),
        &mrs(1, FAULTMASK),
        &[0xB662, 0xB661], // cpsie i; cpsie f
    ]);
    let mut core = core(&text);
    halt(&mut core);
    assert_eq!((core.state().r[0], core.state().r[1]), (1, 1));
    assert_eq!((core.state().primask, core.state().faultmask), (0, 0));
}

/// `CPSID f` sets FAULTMASK only when the execution priority is above -1 [DDI0553 rB.z §C2.4.43 p.607 line 11];
/// `CPSID i` sets PRIMASK at any priority.
#[test]
fn cpsid_f_is_ignored_in_hardfault_and_nmi() {
    for ipsr in [HARD_FAULT, NMI] {
        let mut core = core(&program(&[&[0xB671, 0xB672]]));
        core.state_mut().ipsr = ipsr;
        halt(&mut core);
        assert_eq!(
            (core.state().faultmask, core.state().primask),
            (0, 1),
            "{ipsr}"
        );
    }
}

/// CPS changes nothing unprivileged [DDI0553 rB.z §C2.4.43 p.607 line 2].
#[test]
fn unprivileged_cps_is_ignored() {
    let mut core = core(&program(&[&[0xB672, 0xB671, 0xB661]]));
    core.state_mut().control = NPRIV;
    core.state_mut().faultmask = 1;
    halt(&mut core);
    assert_eq!((core.state().primask, core.state().faultmask), (0, 1));
}

/// CPS anywhere in an IT block raises UNDEFINSTR on the M33, whatever the condition [100230 r1p0-08 §C.7 p.124];
/// an undefined instruction raises at its own address and leaves ITSTATE (armv8m-isa.md, the table of "Halting,
/// waiting, exceptions").
#[test]
fn cps_in_an_it_block_is_undefined_whatever_the_condition() {
    let mut core = core(&[0xBF08, 0xB672]); // it eq; cpsid i
    assert_eq!(run(&mut core, 100_000), sync(&core));
    // Taken: its frame keeps its own address and ITSTATE [DDI0553 rB.z §B3.18 p.105].
    assert_eq!(stacked(&core), (CODE + 2, 0x08));
    assert!(raised(&core, Exception::UndefInstr));
    assert_eq!(core.state().primask, 0);
}

/// CPS with neither I nor F is CONSTRAINED UNPREDICTABLE, UNDEFINED or a NOP [DDI0553 rB.z §C2.4.43 p.606]: the
/// Cortex-M33 executes it as a NOP, the masks kept [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`,
/// tests/vectors/results/cps.txt, T1 unpredictable-F-0].
#[test]
fn cps_without_i_and_f_is_a_nop() {
    let mut core = core(&[0xB670]);
    core.state_mut().primask = 1;
    assert_eq!(step(&mut core), CoreState::Running);
    assert!(raised(&core, Exception::None));
    assert_eq!((core.state().pc, core.state().primask), (CODE + 2, 1));
}

/// With the Main Extension the implemented priority bits are 3 to 8: 8 to 256 priority numbers
/// [DDI0553 rB.z §B3.9 p.82 RGGCP].
#[test]
fn priority_bits_are_3_to_8() {
    for bits in [0, 1, 2, 9] {
        assert_eq!(PriorityBits::new(bits), None, "{bits}");
    }
    for bits in 3..=8 {
        assert_eq!(PriorityBits::new(bits).map(u8::from), Some(bits));
    }
}
