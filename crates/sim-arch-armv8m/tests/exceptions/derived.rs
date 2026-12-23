//! The author's tests of derived exceptions and of a pending exception taken when it becomes due
//! (specs/planned/exceptions/derived-exceptions.md, "Tests that decide done"): a fault of a frame's store, of the
//! vector's load, and of a frame's load, each with its syndrome and target; a derived fault that beats the original and
//! one that doesn't, the latter taken at the handler's return and at a CPSIE; the lockups of a vector that faults twice
//! and of an unstacking fault that must escalate from FAULTMASK; a pending exception that doesn't beat a mask staying
//! pending. Every expected value is worked out by hand from the pseudocode of DDI0553 rB.z, cited at its test.

use super::{
    BKPT, BX_LR, CODE, FORCED, HANDLER, HARD_FAULT, LOCKUP, MSP, PSP, RAM, RAM_SIZE, SV_CALL, SVC,
    T, THREAD_MSP, THREAD_PSP, UDF, UNDEFINSTR, USAGE_FAULT, handler, machine,
};
use sim::CoreState;
use sim_arch_armv8m::Stop;

/// BFSR's UNSTKERR and STKERR, CFSR bits 11 and 12 [DDI0553 rB.z §D1.2.7 p.1467-1469]; UFSR's STKOF, CFSR bit 20
/// [§D1.2.270 p.1897-1899]; HFSR's VECTTBL [§D1.2.123 p.1671].
const UNSTKERR: u32 = 1 << 11;
const STKERR: u32 = 1 << 12;
const STKOF: u32 = 1 << 20;
const VECTTBL: u32 = 1 << 1;
/// SHCSR's USGFAULTENA [§D1.2.233 p.1836].
const USGFAULTENA: u32 = 1 << 18;
/// `UsageFault`'s priority 0x40, byte 2 of SHPR1 [§D1.2.234 p.1844].
const USAGE_AT_0X40: u32 = 0x40 << 16;
/// An address no target of the test chip holds.
const NOWHERE: u32 = 0x3000_0000;

/// CPSIE i, CPSID i, CPSIE f [§C2.4.43 p.607]; MSR BASEPRI, r0 [§C2.4.126 p.760, `SYSm` 0x11].
const CPSIE_I: u16 = 0xB662;
const CPSID_I: u16 = 0xB672;
const CPSIE_F: u16 = 0xB661;
const MSR_BASEPRI_R0: [u16; 2] = [0xF380, 0x8811];

/// The end of a locked-up run.
const LOCKED_UP: CoreState<Stop> = CoreState::Stopped {
    stop: Stop::Lockup,
    pc: LOCKUP,
};

/// SVC with SP where no memory is: `PushStack` sets SP to the frame [§E2.1.335 p.2062 line 95] and its first store
/// faults, STKERR [§E2.1.294 p.2041 lines 122-124], a `BusFault` that escalates to `HardFault` [§E2.1.78 p.1949-1950];
/// `DerivedLateArrival` [§E2.1.103 p.1962-1963]: `HardFault`'s -1 beats `SVCall`'s 0 (lines 32-37), so `HardFault` is
/// taken, FORCED (lines 55-58), and `SVCall` stays pending; `ExceptionTaken` writes `EXC_RETURN` into LR [§E2.1.122
/// p.1973 lines 29-36].
#[test]
fn a_frame_store_that_faults_takes_hard_fault_and_leaves_svcall_pending() {
    let mut m = machine(&[SVC, BKPT], &[]);
    m.state_mut().sp = NOWHERE;
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(
        m.taken(),
        (HARD_FAULT, 1 << HARD_FAULT, 1 << SV_CALL, STKERR, FORCED)
    );
    let s = m.state();
    assert_eq!((s.sp, s.lr), (NOWHERE - 0x20, THREAD_MSP));
}

/// A frame at the end of the RAM is stacked and popped whole. One 8 bytes higher, across the end: the stores stop at the
/// first that faults [§E2.1.335 p.2061 lines 32-41], so R0 to R3, R12, and LR are stacked and the return address isn't;
/// SP is the frame [p.2062 line 95].
#[test]
fn a_frame_across_the_end_of_its_memory_stacks_up_to_the_fault() {
    let end = RAM + RAM_SIZE;
    let mut m = machine(&[SVC, BKPT], &[(SV_CALL, &[BX_LR])]);
    (m.state_mut().r[0], m.state_mut().sp) = (0xA0, end);
    assert_eq!(m.halt(), CODE + 2);
    assert_eq!((m.state().sp, m.word(end - 0x20)), (end, 0xA0));
    let mut m = machine(&[SVC, BKPT], &[]);
    let s = m.state_mut();
    (s.r[0], s.r[1], s.r[2], s.r[3], s.r[12], s.lr) = (1, 2, 3, 4, 0x12, 0x0800_0F01);
    s.sp = end + 8;
    assert_eq!(m.halt(), handler(HARD_FAULT));
    let frame = end - 0x18;
    let stacked: [u32; 6] =
        core::array::from_fn(|k| m.word(frame + 4 * u32::try_from(k).expect("a frame word")));
    assert_eq!(stacked, [1, 2, 3, 4, 0x12, 0x0800_0F01]);
    assert_eq!(m.state().sp, frame);
    assert_eq!(m.state().cfsr, STKERR);
}

/// UDF with SP where no memory is: UNDEFINSTR escalates to `HardFault`, whose frame's store faults; the derived
/// `HardFault` doesn't beat the original one, of the same priority and number (`ComparePriorities` [§E2.1.53 p.1943]),
/// and needs no lockup, so the original is taken [§E2.1.103 p.1962 lines 47-50], FORCED.
#[test]
fn a_derived_hard_fault_of_a_hard_fault_entry_takes_the_original() {
    let mut m = machine(&[UDF, BKPT], &[]);
    m.state_mut().sp = NOWHERE;
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(
        m.taken(),
        (HARD_FAULT, 1 << HARD_FAULT, 0, UNDEFINSTR | STKERR, FORCED)
    );
}

/// The machine of SVC whose entry overflows MSPLIM, MSP less 0x10, with `UsageFault` enabled at 0x40 and `SVCall` at 0:
/// `PushStack` sets SP to the limit, stacks nothing (the simulator's choice of "push non-violating locations"), and
/// raises STKOF [§E2.1.12 p.1931 lines 23-39], a `UsageFault` that can pend, not escalated; it doesn't beat `SVCall`
/// (lines 47-50), so `SVCall` is taken and `UsageFault` stays pending [§E2.1.103 p.1962 line 59]. The test writes the
/// frame its return pops at the limit: the return address the next instruction, CODE + 2, the xPSR T.
fn svc_with_a_usage_fault_left_pending(code: &[u16], svcall: &[u16]) -> super::Machine {
    let mut m = machine(code, &[(SV_CALL, svcall)]);
    let limit = MSP - 0x10;
    for (k, word) in [0, 0, 0, 0, 0, 0, CODE + 2, T].into_iter().enumerate() {
        m.set_word(limit + 4 * u32::try_from(k).expect("a frame word"), word);
    }
    let s = m.state_mut();
    (s.shcsr, s.shpr[0]) = (USGFAULTENA, USAGE_AT_0X40);
    s.limits.set_msplim(limit);
    m
}

/// The pending `UsageFault` is taken at `SVCall`'s return, tail-chained: `ExceptionReturn` deactivates `SVCall`, and
/// `PendingExceptionDetails` finds `UsageFault`'s 0x40 above the execution priority 256 [§E2.1.121 p.1972 lines 44-55],
/// so `TailChain` takes it without unstacking [§E2.1.400 p.2079]: SP stays at the frame, LR the return's value. The entry
/// takes `SVCall`, its target, not the lowest pending number, 6.
#[test]
fn a_derived_fault_that_does_not_beat_the_original_is_tail_chained_at_its_return() {
    let mut m = svc_with_a_usage_fault_left_pending(&[SVC, BKPT], &[BX_LR]);
    assert_eq!(m.halt(), handler(USAGE_FAULT));
    assert_eq!(m.taken(), (USAGE_FAULT, 1 << USAGE_FAULT, 0, STKOF, 0));
    let s = m.state();
    assert_eq!((s.sp, s.lr), (MSP - 0x10, THREAD_MSP));
}

/// With PRIMASK set by the handler, the return can't take the pending `UsageFault`: the execution priority is 0
/// [§E2.1.128 p.1978-1979], so the return pops its frame. CPSIE then lowers it to 256, and the change of the mask takes
/// `UsageFault` [§B3.13 p.93], its return address the instruction after CPSIE, its frame at SP less 0x20.
#[test]
fn a_pending_fault_masked_at_the_return_is_taken_at_cpsie() {
    let mut m = svc_with_a_usage_fault_left_pending(&[SVC, CPSIE_I, BKPT], &[CPSID_I, BX_LR]);
    assert_eq!(m.halt(), handler(USAGE_FAULT));
    assert_eq!(m.taken(), (USAGE_FAULT, 1 << USAGE_FAULT, 0, STKOF, 0));
    let frame = MSP - 0x10;
    assert_eq!(m.frame(frame)[6..], [CODE + 4, T]);
    assert_eq!((m.state().sp, m.state().primask), (frame, 0));
}

/// A pending `UsageFault` at 0x40 with PRIMASK set: MSR BASEPRI of `basepri`, then CPSIE. BASEPRI 0x40 holds the
/// execution priority at 0x40, which 0x40 doesn't beat [§E2.1.128 p.1978-1979], so it stays pending and the BKPT halts;
/// BASEPRI 0x80 lets CPSIE take it, at the BKPT's address. FAULTMASK cleared by CPSIE f takes it too.
#[test]
fn a_pending_fault_is_taken_when_a_mask_change_makes_it_due_and_not_before() {
    // MOVS r0, #basepri; MSR BASEPRI, r0; CPSIE i; BKPT, the BKPT at CODE + 8.
    let masked = |basepri: u16, primask, faultmask| {
        let code = [
            0x2000 | basepri,
            MSR_BASEPRI_R0[0],
            MSR_BASEPRI_R0[1],
            CPSIE_I,
            BKPT,
        ];
        let mut m = machine(&code, &[]);
        let s = m.state_mut();
        (s.shcsr, s.shpr[0], s.pending) = (USGFAULTENA, USAGE_AT_0X40, 1 << USAGE_FAULT);
        (s.primask, s.faultmask) = (primask, faultmask);
        m
    };
    let mut m = masked(0x40, 1, 0);
    assert_eq!(m.halt(), CODE + 8);
    assert_eq!(m.taken(), (0, 0, 1 << USAGE_FAULT, 0, 0));
    let mut m = masked(0x80, 1, 0);
    assert_eq!(m.halt(), handler(USAGE_FAULT));
    assert_eq!(m.taken(), (USAGE_FAULT, 1 << USAGE_FAULT, 0, 0, 0));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 8);
    let mut m = machine(&[CPSIE_F, BKPT], &[]);
    let s = m.state_mut();
    (s.shcsr, s.shpr[0], s.pending) = (USGFAULTENA, USAGE_AT_0X40, 1 << USAGE_FAULT);
    s.faultmask = 1;
    assert_eq!(m.halt(), handler(USAGE_FAULT));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2);
}

/// `SVCall`'s vector beyond the end of the RAM, `HardFault`'s inside it: the vector's load faults, VECTTBL, a terminal
/// `HardFault` [§E2.1.294 p.2040 lines 42-44, §E2.1.426 p.2091]; it beats `SVCall`, so `HardFault` is taken
/// [§E2.1.103 p.1962 lines 17-37], without FORCED, its original fault `HardFault` itself (lines 55-58; the simulator's
/// choice of the IMPLEMENTATION DEFINED FORCED of a vector's fault [§B3.12 p.91]); `SVCall` stays pending.
#[test]
fn a_vector_that_faults_takes_hard_fault_with_vecttbl() {
    let vtor = RAM + RAM_SIZE - 0x20;
    let mut m = machine(&[SVC, BKPT], &[]);
    m.set_word(vtor + 4 * HARD_FAULT, handler(HARD_FAULT) | 1);
    m.state_mut().vtor = vtor;
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(
        m.taken(),
        (HARD_FAULT, 1 << HARD_FAULT, 1 << SV_CALL, 0, VECTTBL)
    );
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2);
    assert_eq!(m.state().lr, THREAD_MSP);
}

/// Every vector where no memory is: `SVCall`'s load faults, `HardFault` is taken, and its vector faults too; the derived
/// `HardFault` can't beat the original `HardFault`, so the core takes it with faults ignored and locks up
/// [§E2.1.103 p.1962 lines 23-31]: `HardFault` active, IPSR 3, `SVCall` still pending.
#[test]
fn a_vector_that_faults_twice_locks_up_in_hard_fault() {
    let mut m = machine(&[SVC, BKPT], &[]);
    m.state_mut().vtor = NOWHERE;
    assert_eq!(m.run(10_000), LOCKED_UP);
    assert_eq!(
        m.taken(),
        (HARD_FAULT, 1 << HARD_FAULT, 1 << SV_CALL, 0, VECTTBL)
    );
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2);
}

/// The same from the process stack: the frame on it, LR 0xFFFFFFBC; `ActivateException` of the locked-up `HardFault`
/// clears CONTROL.SPSEL, so the main stack is active [§E2.1.16 p.1932-1933 lines 20-22].
#[test]
fn a_vector_that_faults_twice_from_the_process_stack_locks_up_on_the_main_stack() {
    let mut m = machine(&[SVC, BKPT], &[]);
    let s = m.state_mut();
    (s.control, s.sp, s.other_sp, s.vtor) = (0b10, PSP, MSP, NOWHERE);
    assert_eq!(m.run(10_000), LOCKED_UP);
    let s = m.state();
    assert_eq!(
        (s.sp, s.other_sp, s.control, s.lr),
        (MSP, PSP - 0x20, 0, THREAD_PSP)
    );
    assert_eq!(m.frame(PSP - 0x20)[6], CODE + 2);
}

/// UDF in `SVCall`'s handler with SP where no memory is: the escalated `HardFault`'s frame faults, and `ExceptionTaken`
/// writes the `EXC_RETURN` of an entry from Handler mode into LR, 0xFFFFFFB0 [§E2.1.335 p.2062 lines 98-102];
/// `HardFault` and `SVCall` active.
#[test]
fn a_frame_store_that_faults_in_handler_mode_returns_to_handler_mode() {
    let mut m = machine(&[UDF, BKPT], &[]);
    let s = m.state_mut();
    (s.ipsr, s.active, s.sp) = (SV_CALL, 1 << SV_CALL, NOWHERE);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    let both = 1 << HARD_FAULT | 1 << SV_CALL;
    let stkerr = UNDEFINSTR | STKERR;
    assert_eq!(m.taken(), (HARD_FAULT, both, 0, stkerr, FORCED));
    assert_eq!(m.state().lr, HANDLER);
}

/// A return from `SVCall` whose frame is where no memory is, on the main stack and on the process stack: `PopStack`'s
/// load faults, UNSTKERR [§E2.1.294 p.2040 lines 45-47], a `BusFault` that escalates to `HardFault`, FORCED and pending
/// [§E2.1.196 p.2012 lines 61-67]; `HardFault` is tail-chained with the frame left on the stack (lines 81-90): SP as
/// before, LR the return's value, the handler on the main stack [§E2.1.16 p.1932-1933].
#[test]
fn a_frame_load_that_faults_tail_chains_hard_fault() {
    // The value, and the active and the other stack before and after: the frame's stack where no memory is.
    for (value, stacks) in [(THREAD_MSP, (NOWHERE, PSP)), (THREAD_PSP, (MSP, NOWHERE))] {
        let mut m = machine(&[BX_LR], &[]);
        let s = m.state_mut();
        (s.ipsr, s.active, s.lr) = (SV_CALL, 1 << SV_CALL, value);
        (s.sp, s.other_sp) = stacks;
        assert_eq!(m.halt(), handler(HARD_FAULT), "{value:#x}");
        assert_eq!(
            m.taken(),
            (HARD_FAULT, 1 << HARD_FAULT, 0, UNSTKERR, FORCED),
            "{value:#x}"
        );
        let s = m.state();
        assert_eq!((s.sp, s.other_sp), stacks, "{value:#x}");
        assert_eq!((s.lr, s.control), (value, 0), "{value:#x}");
    }
}

/// A return from `HardFault` with FAULTMASK set whose frame load faults: `DeActivate` clears `HardFault` and keeps
/// FAULTMASK [§E2.1.91 p.1953-1954], so UNSTKERR's `BusFault`, escalated, can't preempt -1 and locks up with the frame
/// consumed and IPSR 0 [§E2.1.196 p.2011-2012 lines 23-60].
#[test]
fn a_frame_load_that_must_escalate_from_faultmask_locks_up() {
    let mut m = machine(&[BX_LR], &[]);
    let s = m.state_mut();
    (s.ipsr, s.active, s.faultmask) = (HARD_FAULT, 1 << HARD_FAULT, 1);
    (s.lr, s.sp) = (THREAD_MSP, NOWHERE);
    assert_eq!(m.run(10_000), LOCKED_UP);
    assert_eq!(m.taken(), (0, 0, 0, UNSTKERR, 0));
    assert_eq!((m.state().sp, m.state().faultmask), (NOWHERE + 0x20, 1));
}

/// The tail chain of an INVPC, escalated to `HardFault`, FORCED, whose vector faults: the derived `HardFault` of
/// VECTTBL can't beat the original `HardFault`, so the core locks up in it [§E2.1.196 p.2012 lines 81-96, §E2.1.103
/// p.1962 lines 17-31]; to Handler mode as to Thread mode.
#[test]
fn a_tail_chain_whose_vector_faults_locks_up() {
    for value in [THREAD_MSP, HANDLER] {
        let mut m = machine(&[BX_LR], &[]);
        let s = m.state_mut();
        (s.ipsr, s.active, s.lr, s.vtor) = (SV_CALL, 0, value, NOWHERE);
        assert_eq!(m.run(10_000), LOCKED_UP, "{value:#x}");
        let lockup = (
            HARD_FAULT,
            1 << HARD_FAULT,
            0,
            super::INVPC,
            FORCED | VECTTBL,
        );
        assert_eq!(m.taken(), lockup, "{value:#x}");
    }
}

/// SVC whose frame lies below MSPLIM, MSP less 0x10: `PushStack`'s `_SP` sets SP to the limit and raises STKOF, its
/// `UsageFault` escalated to `HardFault` [§E2.1.12 p.1931 lines 23-39], which beats `SVCall` and is taken, FORCED; no
/// word is stacked, below the limit as `Stack` says [§E2.1.394 p.2077 lines 13-33] nor at or above it, the simulator's
/// choice of "push non-violating locations". On the process stack the same, with PSPLIM.
#[test]
fn an_entry_below_the_limit_sets_sp_to_it_and_takes_stkof() {
    let mut m = machine(&[SVC, BKPT], &[]);
    let s = m.state_mut();
    s.r[0] = 0x55;
    s.limits.set_msplim(MSP - 0x10);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(
        m.taken(),
        (HARD_FAULT, 1 << HARD_FAULT, 1 << SV_CALL, STKOF, FORCED)
    );
    assert_eq!((m.state().sp, m.state().lr), (MSP - 0x10, THREAD_MSP));
    assert_eq!(m.frame(MSP - 0x20), [0; 8]);
    let mut m = machine(&[SVC, BKPT], &[]);
    let s = m.state_mut();
    (s.control, s.sp, s.other_sp) = (0b10, PSP, MSP);
    s.limits.set_psplim(PSP - 8);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    let s = m.state();
    assert_eq!((s.sp, s.other_sp, s.lr), (MSP, PSP - 8, THREAD_PSP));
    assert_eq!(s.cfsr, STKOF);
    assert_eq!(m.frame(PSP - 0x20), [0; 8]);
}
