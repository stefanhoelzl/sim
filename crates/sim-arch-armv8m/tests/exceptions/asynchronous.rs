//! The author's tests of an exception that pends between two runs (specs/architecture/interrupts.md, "Taking an
//! asynchronous exception"), through the state's seam: which pending exception is due, by the pseudocode's functions;
//! one taken at a run's start; a decision whose entry hasn't begun made again; a raised cause, a return block, and an
//! address with the prefix in Thread mode; a core asleep, which wakes, and a halted one; and the vectors of a derived
//! exception's entry. Each scenario runs twice from its seam's cycle, whole and cut at every cycle, and ends alike.
//! Every expected value is worked out by hand from the pseudocode and the rules of DDI0553 rB.z, cited at its test,
//! never taken from a run of the code. The cycles are the test's cost classes: SVC and BKPT 3, an entry 12, a return
//! 10, BX 3, others 1.

use super::{
    BKPT, BX_LR, BX_R0, CODE, FLASH, FORCED, HANDLER, HARD_FAULT, IACCVIOL, INVSTATE, MSP, Machine,
    SV_CALL, SVC, T, THREAD_MSP, THREAD_PSP, handler, machine,
};
use sim::CoreState;
use sim_arch_armv8m::{Armv8mState, ExecutionState, Stop};

/// `BusFault`, `PendSV`, and `SysTick`'s exception [DDI0553 rB.z §B3.9 p.80].
const BUS_FAULT: u32 = 5;
const PEND_SV: u32 = 14;
const SYS_TICK: u32 = 15;
/// SHCSR's BUSFAULTENA [§D1.2.233 p.1836].
const BUSFAULTENA: u32 = 1 << 17;
/// BFSR's STKERR, CFSR bit 12 [§D1.2.7 p.1467-1469].
const STKERR: u32 = 1 << 12;
/// An address no target of the test chip holds.
const NOWHERE: u32 = 0x3000_0000;

/// CPSIE i [§C2.4.43 p.607], WFI (T1 [§C2.4.491 p.1436]), MOVS r0, #9, and MOVS r1, #9 (T1 [§C2.4.119 p.741]).
const CPSIE_I: u16 = 0xB662;
const WFI: u16 = 0xBF30;
const MOVS_R0_9: u16 = 0x2009;
const MOVS_R1_9: u16 = 0x2109;

/// The state's word `exception` with a decision in it, an entry's and a tail chain's, beside the exception's number
/// (`state.rs`, `TAKING` and `TAKING_NO_FRAME`): the tests that make a decision again check that the run ended with
/// one.
const TAKING: u32 = 1 << 16;
const TAKING_NO_FRAME: u32 = 1 << 17;

/// UFSR's STKOF, CFSR bit 20 [§D1.2.270 p.1897-1899].
const STKOF: u32 = 1 << 20;

/// The cycle at which a scenario that doesn't halt ends.
const END: u64 = 1_000;

/// The priority of exception `n`, 4 to 15, in SHPR1 to SHPR3: byte `n - 4` [§D1.2.234 p.1844, §D1.2.235 p.1846,
/// §D1.2.236 p.1847].
fn set_priority(s: &mut Armv8mState, n: u32, priority: u8) {
    let mut bytes = s.shpr[((n - 4) / 4) as usize].to_le_bytes();
    bytes[((n - 4) % 4) as usize] = priority;
    s.shpr[((n - 4) / 4) as usize] = u32::from_le_bytes(bytes);
}

/// Pends exception `n` at `priority`.
fn pend(s: &mut Armv8mState, n: u32, priority: u8) {
    set_priority(s, n, priority);
    s.pending |= 1 << n;
}

/// The machine of `build`, run to the boundary at cycle `at`, changed there by `seam`, and run on until it stops or to
/// [`END`]: by runs of `step` cycles at most, cut at `at`.
fn stepped(
    step: u64,
    build: &impl Fn() -> Machine,
    at: u64,
    seam: &impl Fn(&mut Machine),
) -> (Machine, CoreState<Stop>) {
    let mut m = build();
    while m.cycles < at {
        let left = at - m.cycles;
        assert_eq!(m.run(step.min(left)), CoreState::Running, "before the seam");
    }
    assert_eq!(m.cycles, at, "the seam's cycle is a boundary");
    seam(&mut m);
    let mut end = CoreState::Running;
    while end == CoreState::Running && m.cycles < END {
        end = m.run(step.min(END - m.cycles));
    }
    (m, end)
}

/// The machine of `build` with `seam` at cycle `at` and its end, one run on each side of the seam: a run cut at every
/// cycle besides ends the same, the whole state, the cycles, and the memory.
fn ended(
    build: impl Fn() -> Machine,
    at: u64,
    seam: impl Fn(&mut Machine),
) -> (Machine, CoreState<Stop>) {
    let (whole, end) = stepped(u64::MAX, &build, at, &seam);
    let (cut, cut_end) = stepped(1, &build, at, &seam);
    assert_eq!((cut_end, cut.cycles), (end, whole.cycles), "cut");
    assert_eq!(cut.state(), whole.state(), "cut");
    assert!(
        cut.core.bus() == whole.core.bus(),
        "the memory of the cut run"
    );
    (whole, end)
}

/// As [`ended`], of a scenario that halts: the machine and the pc it halted at.
fn halted(build: impl Fn() -> Machine, at: u64, seam: impl Fn(&mut Machine)) -> (Machine, u32) {
    let (m, end) = ended(build, at, seam);
    let pc = m.state().pc;
    let stop = Stop::Halted;
    assert_eq!(end, CoreState::Stopped { stop, pc }, "a halt");
    (m, pc)
}

/// The exception that a run's start takes before the instruction at `CODE`, a BKPT, in the state that `setup` leaves;
/// `None` where the BKPT halts first, with every pending bit as it was and no exception being taken. The exception
/// taken is active and no longer pending, the others wait.
fn taken_first(setup: impl Fn(&mut Armv8mState)) -> Option<u32> {
    let before = {
        let mut m = machine(&[BKPT], &[]);
        setup(m.state_mut());
        *m.state()
    };
    let (m, pc) = halted(|| machine(&[BKPT], &[]), 0, |m| setup(m.state_mut()));
    let s = m.state();
    if pc == CODE {
        assert_eq!((s.pending, s.active), (before.pending, before.active));
        assert_eq!((s.ipsr, s.exception), (before.ipsr, 0));
        return None;
    }
    let n = s.ipsr;
    assert_eq!(pc, handler(n));
    assert_eq!(s.pending, before.pending & !(1 << n));
    assert_eq!(s.active, before.active | 1 << n);
    assert_eq!(m.frame(before.sp - 0x20)[6], CODE);
    Some(n)
}

/// `SVCall` active in Handler mode at `priority`.
fn in_svcall(s: &mut Armv8mState, priority: u8) {
    set_priority(s, SV_CALL, priority);
    (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
}

// ---- the pseudocode ----

/// `ExceptionPriority` reads `PendSV`'s priority from byte 2 of SHPR3 and `SysTick`'s from byte 3 [§E2.1.120
/// p.1971-1972], and of two pending exceptions the one of the lowest priority value is taken [§B3.13 p.95].
#[test]
fn of_two_pending_exceptions_the_lowest_priority_value_is_taken() {
    // SHPR3: PRI_15 at 31:24, PRI_14 at 23:16.
    for (shpr3, taken) in [(0x2040_0000, SYS_TICK), (0x4020_0000, PEND_SV)] {
        let first = taken_first(|s| {
            s.shpr[2] = shpr3;
            s.pending = 1 << PEND_SV | 1 << SYS_TICK;
        });
        assert_eq!(first, Some(taken), "{shpr3:#x}");
    }
}

/// Of two pending exceptions of one priority the one of the lowest number is taken [§B3.13 p.95] (`ComparePriorities`
/// [§E2.1.53 p.1943]).
#[test]
fn of_two_pending_exceptions_of_one_priority_the_lowest_number_is_taken() {
    let first = taken_first(|s| {
        pend(s, PEND_SV, 0x40);
        pend(s, SYS_TICK, 0x40);
    });
    assert_eq!(first, Some(PEND_SV));
}

/// Under PRIGROUP 0, bit 0 of a priority is its subpriority [§B3.13 p.93-94]: it orders two pending exceptions of one
/// group priority [§B3.13 p.95], and an exception of the active one's group priority doesn't preempt it, whatever the
/// subpriorities [§B3.13 p.93]: `ExceptionPriority` with `groupPri` drops the bit [§E2.1.120 p.1972], and
/// `ExecutionPriority` drops BASEPRI's [§E2.1.128 p.1978]. The bit exists on a core of 8 priority bits; the state's
/// words hold it on any.
#[test]
fn a_subpriority_orders_the_pending_exceptions_and_preempts_nothing() {
    let first = taken_first(|s| {
        pend(s, PEND_SV, 0x41);
        pend(s, SYS_TICK, 0x40);
    });
    assert_eq!(first, Some(SYS_TICK));
    let first = taken_first(|s| {
        in_svcall(s, 0x41);
        pend(s, PEND_SV, 0x40);
    });
    assert_eq!(first, None, "an active handler at 0x41");
    let first = taken_first(|s| {
        s.basepri = 0x41;
        pend(s, PEND_SV, 0x40);
    });
    assert_eq!(first, None, "BASEPRI 0x41");
}

/// BASEPRI boosts the execution priority to its value, and 0 doesn't [§E2.1.128 p.1978-1979]: an exception is due only
/// with a lower value than it, not with an equal one [§B3.13 p.93].
#[test]
fn basepri_holds_an_exception_of_its_priority_and_of_a_lower_one() {
    let first = |basepri, priority| {
        taken_first(move |s| {
            s.basepri = basepri;
            pend(s, PEND_SV, priority);
        })
    };
    assert_eq!(first(0x40, 0x30), Some(PEND_SV));
    assert_eq!(first(0x40, 0x40), None);
    assert_eq!(first(0x40, 0x50), None);
    assert_eq!(first(0, 0xF0), Some(PEND_SV));
}

/// PRIMASK boosts the execution priority to 0 [§E2.1.128 p.1978]: it holds every exception of a configurable priority,
/// 0 the highest, and not `HardFault`, whose priority is -1 [§E2.1.120 p.1971].
#[test]
fn primask_holds_every_configurable_priority_and_not_hard_fault() {
    let first = taken_first(|s| {
        s.primask = 1;
        pend(s, PEND_SV, 0);
    });
    assert_eq!(first, None);
    let first = taken_first(|s| {
        (s.primask, s.pending) = (1, 1 << HARD_FAULT | 1 << PEND_SV);
    });
    assert_eq!(first, Some(HARD_FAULT));
}

/// FAULTMASK boosts the execution priority to -1 [§E2.1.128 p.1978-1979], which `HardFault`'s -1 doesn't beat either.
#[test]
fn faultmask_holds_hard_fault_too() {
    let first = taken_first(|s| {
        (s.faultmask, s.pending) = (1, 1 << HARD_FAULT | 1 << PEND_SV);
    });
    assert_eq!(first, None);
}

/// `RawExecutionPriority` is the active handler's priority [§E2.1.340 p.2063-2064]: `SVCall` at 0x40 is preempted by
/// 0x30, and not by 0x40 or 0x50 [§B3.13 p.93]. `ExecutionPriority` is the lower value of it and the boosted one
/// [§E2.1.128 p.1979]: 0x60 under BASEPRI 0x80, and 0x30 under BASEPRI 0x20, preempt nothing.
#[test]
fn an_active_handler_is_preempted_by_a_higher_priority_only() {
    for (basepri, priority, taken) in [
        (0, 0x30, Some(PEND_SV)),
        (0, 0x40, None),
        (0, 0x50, None),
        (0x80, 0x60, None),
        (0x80, 0x30, Some(PEND_SV)),
        (0x20, 0x30, None),
    ] {
        let first = taken_first(|s| {
            in_svcall(s, 0x40);
            s.basepri = basepri;
            pend(s, PEND_SV, priority);
        });
        assert_eq!(first, taken, "BASEPRI {basepri:#x}, PendSV {priority:#x}");
    }
}

// ---- at a run's start ----

/// `PendSV` pended between two runs, after the first MOVS: taken before the second one. An asynchronous exception's
/// return address is the next instruction's [§B3.18 p.105]; the frame holds R0 to R3, R12, LR, it, and RETPSR
/// [§E2.1.335 p.2061 lines 32-41]; `ExceptionTaken` writes LR, IPSR, the active and the pending bit [§E2.1.122
/// p.1973-1974, §E2.1.16 p.1932-1933]. The cycles: MOVS 1, the entry 12, BKPT 3.
#[test]
fn an_exception_pended_between_two_runs_is_taken_before_the_next_instruction() {
    let (m, pc) = halted(
        || machine(&[MOVS_R0_9, MOVS_R1_9, BKPT], &[]),
        1,
        |m| pend(m.state_mut(), PEND_SV, 0x40),
    );
    assert_eq!(pc, handler(PEND_SV));
    assert_eq!(m.taken(), (PEND_SV, 1 << PEND_SV, 0, 0, 0));
    let lr = 0xFFFF_FFFF; // TakeReset's [§E2.1.402 p.2081].
    assert_eq!(m.frame(MSP - 0x20), [9, 0, 0, 0, 0, lr, CODE + 2, T]);
    let s = m.state();
    assert_eq!((s.r[1], s.sp, s.lr), (0, MSP - 0x20, THREAD_MSP));
    assert_eq!(m.cycles, 1 + 12 + 3);
}

/// Under PRIMASK it stays pending, and the code runs on [§E2.1.128 p.1978].
#[test]
fn an_exception_pended_under_primask_stays_pending() {
    let build = || {
        let mut m = machine(&[MOVS_R0_9, MOVS_R1_9, BKPT], &[]);
        m.state_mut().primask = 1;
        m
    };
    let (m, pc) = halted(build, 1, |m| pend(m.state_mut(), PEND_SV, 0x40));
    assert_eq!(pc, CODE + 4);
    assert_eq!(m.taken(), (0, 0, 1 << PEND_SV, 0, 0));
    assert_eq!((m.state().exception, m.cycles), (0, 1 + 1 + 3));
}

/// SVC whose handler, `SVCall` at 0x40, is MOVS r0, #9; MOVS r1, #9; BX LR.
fn svc_with_a_handler() -> Machine {
    let mut m = machine(&[SVC, BKPT], &[(SV_CALL, &[MOVS_R0_9, MOVS_R1_9, BX_LR])]);
    set_priority(m.state_mut(), SV_CALL, 0x40);
    m
}

/// `PendSV` at 0x20 pended after the first MOVS of `SVCall`'s handler, cycle 3 + 12 + 1, preempts it [§B3.13 p.93]: a
/// second frame, its return address the handler's second instruction, `EXC_RETURN` to Handler mode, both active.
#[test]
fn an_exception_pended_in_a_handler_of_lower_priority_preempts_it() {
    let (m, pc) = halted(svc_with_a_handler, 16, |m| {
        pend(m.state_mut(), PEND_SV, 0x20);
    });
    assert_eq!(pc, handler(PEND_SV));
    let both = 1 << PEND_SV | 1 << SV_CALL;
    assert_eq!(m.taken(), (PEND_SV, both, 0, 0, 0));
    let stacked = [handler(SV_CALL) + 2, T | SV_CALL];
    assert_eq!(m.frame(MSP - 0x40)[6..], stacked);
    assert_eq!((m.state().r[1], m.state().lr), (0, HANDLER));
}

/// `PendSV` at `SVCall`'s own 0x40 waits for the handler's end [§B3.13 p.93]: `ExceptionReturn` deactivates `SVCall`
/// and tail-chains `PendSV`, whose 0x40 beats 256 [§E2.1.121 p.1972 lines 44-55, §E2.1.400 p.2079]: R0 and R1 the
/// handler's, SP at `SVCall`'s frame, LR the return's value. The cycles: SVC 3, the entry 12, the handler 1 + 1 + 3,
/// the return 10, the entry 12, BKPT 3.
#[test]
fn an_exception_pended_in_a_handler_of_equal_priority_is_tail_chained_at_its_return() {
    let (m, pc) = halted(svc_with_a_handler, 16, |m| {
        pend(m.state_mut(), PEND_SV, 0x40);
    });
    assert_eq!(pc, handler(PEND_SV));
    assert_eq!(m.taken(), (PEND_SV, 1 << PEND_SV, 0, 0, 0));
    let s = m.state();
    assert_eq!((s.r[0], s.r[1]), (9, 9));
    assert_eq!((s.sp, s.lr), (MSP - 0x20, THREAD_MSP));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2);
    assert_eq!(m.cycles, 3 + 12 + 5 + 10 + 12 + 3);
}

// ---- a decision made again ----

/// CPSIE makes a pending `PendSV` at 0x40 due; the run ends after it, at cycle 1, the decision in the state.
/// `SysTick`'s exception at 0x20 then pends: no instruction runs between, so the exception of the highest priority at
/// that boundary is the one to take [§B3.13 p.93, p.95], with the same return address, the instruction after CPSIE;
/// `PendSV` waits.
#[test]
fn an_entry_decided_before_the_run_ended_goes_to_an_exception_of_higher_priority() {
    let build = || {
        let mut m = machine(&[CPSIE_I, BKPT], &[]);
        m.state_mut().primask = 1;
        pend(m.state_mut(), PEND_SV, 0x40);
        m
    };
    let (m, pc) = halted(build, 1, |m| {
        let s = m.state_mut();
        assert_eq!(s.exception, TAKING | PEND_SV, "a decision at the seam");
        pend(s, SYS_TICK, 0x20);
    });
    assert_eq!(pc, handler(SYS_TICK));
    assert_eq!(m.taken(), (SYS_TICK, 1 << SYS_TICK, 1 << PEND_SV, 0, 0));
    assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 2, T]);
    assert_eq!((m.state().sp, m.state().lr), (MSP - 0x20, THREAD_MSP));
    assert_eq!(m.cycles, 1 + 12 + 3);
}

/// `SVCall`'s handler at `SVCall`'s 0x40 about to return by BX LR to `CODE` + 2, its frame below MSP.
fn at_a_return() -> Machine {
    let mut m = machine(&[BX_LR, BKPT], &[]);
    let frame = MSP - 0x20;
    for (k, word) in [1, 2, 3, 4, 5, 6, CODE + 2, T].into_iter().enumerate() {
        m.set_word(frame + 4 * u32::try_from(k).expect("a frame word"), word);
    }
    let s = m.state_mut();
    in_svcall(s, 0x40);
    (s.sp, s.lr) = (frame, THREAD_MSP);
    m
}

/// `PendSV` at 0x60 waits while `SVCall` is active, and the return decides its tail chain; the run ends after the
/// return, at cycle 3 + 10, before the entry. `SysTick`'s exception at 0x20 then pends and is the one tail-chained
/// [§B3.13 p.95, §E2.1.400 p.2079]: the same frame, no other below it, and LR the return's value; `PendSV` waits.
#[test]
fn a_tail_chain_decided_before_the_run_ended_goes_to_an_exception_of_higher_priority() {
    let build = || {
        let mut m = at_a_return();
        pend(m.state_mut(), PEND_SV, 0x60);
        m
    };
    let (m, pc) = halted(build, 13, |m| {
        let s = m.state_mut();
        let decided = TAKING_NO_FRAME | PEND_SV;
        assert_eq!(s.exception, decided, "a decision at the seam");
        pend(s, SYS_TICK, 0x20);
    });
    assert_eq!(pc, handler(SYS_TICK));
    assert_eq!(m.taken(), (SYS_TICK, 1 << SYS_TICK, 1 << PEND_SV, 0, 0));
    assert_eq!((m.state().sp, m.state().lr), (MSP - 0x20, THREAD_MSP));
    assert_eq!(m.frame(MSP - 0x40), [0; 8]);
    assert_eq!(m.cycles, 13 + 12 + 3);
}

// ---- a raised cause ----

/// SVC, `SVCall` at 0x40, with `PendSV` pended at `priority` after it, before the exception block; `PendSV`'s handler
/// `pend_sv`.
fn pended_after_svc(pend_sv: &[u16], priority: u8) -> (Machine, u32) {
    let build = || {
        let mut m = machine(&[SVC, BKPT], &[(PEND_SV, pend_sv)]);
        set_priority(m.state_mut(), SV_CALL, 0x40);
        m
    };
    halted(build, 3, |m| pend(m.state_mut(), PEND_SV, priority))
}

/// SVC pends `SVCall` (`HandleException` [§E2.1.195 p.2011]), and `PendingExceptionDetails` picks `PendSV` at 0x20
/// before it [§E2.1.196 p.2012 lines 69-92, §B3.13 p.95]: `PendSV`'s frame has SVC's return address, the next
/// instruction's [§B3.18 p.105], and `SVCall` waits.
#[test]
fn an_exception_of_higher_priority_is_entered_in_place_of_a_raised_svcall() {
    let (m, pc) = pended_after_svc(&[BKPT], 0x20);
    assert_eq!(pc, handler(PEND_SV));
    assert_eq!(m.taken(), (PEND_SV, 1 << PEND_SV, 1 << SV_CALL, 0, 0));
    assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 2, T]);
}

/// `PendSV`'s return then tail-chains `SVCall` [§E2.1.121 p.1972 lines 44-55]: R0 `PendSV`'s, one frame. The cycles:
/// SVC 3, the entry 12, MOVS 1, BX 3, the return 10, the entry 12, BKPT 3.
#[test]
fn the_raised_svcall_is_tail_chained_at_the_return_of_the_exception_before_it() {
    let (m, pc) = pended_after_svc(&[MOVS_R0_9, BX_LR], 0x20);
    assert_eq!(pc, handler(SV_CALL));
    assert_eq!(m.taken(), (SV_CALL, 1 << SV_CALL, 0, 0, 0));
    let s = m.state();
    assert_eq!((s.r[0], s.sp, s.lr), (9, MSP - 0x20, THREAD_MSP));
    assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 2, T]);
    assert_eq!(m.cycles, 3 + 12 + 1 + 3 + 10 + 12 + 3);
}

/// `PendSV` of a lower priority, or of `SVCall`'s own with a higher number, waits: `SVCall` is entered [§B3.13 p.95].
#[test]
fn a_raised_svcall_is_entered_before_an_exception_that_does_not_beat_it() {
    for priority in [0x40, 0x60] {
        let (m, pc) = pended_after_svc(&[BKPT], priority);
        assert_eq!(pc, handler(SV_CALL), "{priority:#x}");
        let taken = (SV_CALL, 1 << SV_CALL, 1 << PEND_SV, 0, 0);
        assert_eq!(m.taken(), taken, "{priority:#x}");
        assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2, "{priority:#x}");
    }
}

// ---- a prefix address ----

/// BX to an `EXC_RETURN` value in Handler mode pends a return, which runs before any exception is taken [§E2.1.196
/// p.2012 lines 8-16]: `PendSV` at 0x20 pended between the two, at cycle 3, is tail-chained by it, though it would
/// preempt `SVCall`: `SVCall` inactive, SP at its frame, and no frame below it with the value as its return address.
#[test]
fn an_exception_pended_before_a_return_is_tail_chained_by_it() {
    let (m, pc) = halted(at_a_return, 3, |m| {
        let s = m.state_mut();
        assert_eq!((s.pc, s.ipsr), (THREAD_MSP, SV_CALL), "before the return");
        pend(s, PEND_SV, 0x20);
    });
    assert_eq!(pc, handler(PEND_SV));
    assert_eq!(m.taken(), (PEND_SV, 1 << PEND_SV, 0, 0, 0));
    assert_eq!((m.state().sp, m.state().lr), (MSP - 0x20, THREAD_MSP));
    assert_eq!(m.frame(MSP - 0x40), [0; 8]);
    assert_eq!(m.cycles, 3 + 10 + 12 + 3);
}

/// In Thread mode the prefix makes no return (`IsReturn` [§E2.1.263 p.2033]): BX completes, EPSR.T its bit 0
/// [§E2.1.34 p.1937], and the address is the next instruction's. `PendSV` pended there is taken with it as the return
/// address, before its fetch, whose fault, IACCVIOL [§E2.1.137 p.1981], comes after `PendSV`'s return: escalated to
/// `HardFault`, FORCED, its return address the address too. The cycles to it: BX 3, the entry 12, BX 3, the return 10,
/// the entry 12, BKPT 3.
#[test]
fn an_exception_pended_at_a_prefix_address_in_thread_mode_is_taken_before_its_fetch() {
    for (target, t) in [(0xFFFF_FFB9, T), (0xFFFF_FFB8, 0)] {
        let run = |pend_sv: &[u16]| {
            let build = || {
                let mut m = machine(&[BX_R0, BKPT], &[(PEND_SV, pend_sv)]);
                m.state_mut().r[0] = target;
                m
            };
            halted(build, 3, |m| pend(m.state_mut(), PEND_SV, 0x40))
        };
        let (m, pc) = run(&[BKPT]);
        assert_eq!(pc, handler(PEND_SV), "{target:#x}");
        assert_eq!(m.taken(), (PEND_SV, 1 << PEND_SV, 0, 0, 0), "{target:#x}");
        assert_eq!(m.frame(MSP - 0x20)[6..], [0xFFFF_FFB8, t], "{target:#x}");
        let (m, pc) = run(&[BX_LR]);
        assert_eq!(pc, handler(HARD_FAULT), "{target:#x}");
        let taken = (HARD_FAULT, 1 << HARD_FAULT, 0, IACCVIOL, FORCED);
        assert_eq!(m.taken(), taken, "{target:#x}");
        assert_eq!(m.frame(MSP - 0x20)[6..], [0xFFFF_FFB8, t], "{target:#x}");
        assert_eq!(m.cycles, 3 + 12 + 3 + 10 + 12 + 3, "{target:#x}");
    }
}

// ---- a sleeping and a halted core ----

/// A core asleep after WFI with an exception due wakes and takes it [§B2.1.2 p.64], the instruction after the WFI its
/// return address.
#[test]
fn a_sleeping_core_wakes_and_takes_an_exception_due() {
    let build = || machine(&[WFI, BKPT], &[]);
    let (m, pc) = halted(build, 1, |m| {
        let s = m.state_mut();
        assert_eq!(s.execution_state, u32::from(ExecutionState::Sleeping));
        pend(s, PEND_SV, 0x40);
    });
    assert_eq!(pc, handler(PEND_SV));
    assert_eq!(m.taken(), (PEND_SV, 1 << PEND_SV, 0, 0, 0));
    assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 2, T]);
    assert_eq!(m.cycles, 1 + 12 + 3);
}

/// A core halted in Debug state runs nothing and takes no exception [§B13.5 p.337, RRMKS]: with `PendSV` pended it
/// answers the same stop at the same pc. After the debugger's resume at CODE + 2, `PendSV` is taken there, before the
/// instruction.
#[test]
fn a_halted_core_takes_an_exception_only_after_its_resume() {
    let build = || {
        let mut m = machine(&[BKPT, MOVS_R0_9, BKPT], &[]);
        assert_eq!(m.halt(), CODE);
        m
    };
    let (m, pc) = halted(build, 3, |m| {
        pend(m.state_mut(), PEND_SV, 0x40);
        assert_eq!(m.halt(), CODE, "the same stop");
        assert_eq!((m.state().exception, m.cycles), (0, 3));
        m.core.resume(CODE + 2);
    });
    assert_eq!(pc, handler(PEND_SV));
    assert_eq!(m.taken(), (PEND_SV, 1 << PEND_SV, 0, 0, 0));
    assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 2, T]);
    assert_eq!((m.state().r[0], m.cycles), (0, 3 + 12 + 3));
}

// ---- the vectors of a derived exception's entry ----

/// SVC on the process stack, which lies where no memory is, `SVCall` at 0x40 and `BusFault` enabled at 0x20, its vector
/// `vector`: the frame's first store faults, STKERR, and the derived `BusFault` beats `SVCall`, which waits
/// (`DerivedLateArrival` [§E2.1.103 p.1962 lines 32-59]). The handlers run on the main stack.
fn derived_bus_fault(vector: u32) -> (Machine, u32) {
    let build = || {
        let mut m = machine(&[SVC, BKPT], &[]);
        m.set_word(FLASH + 4 * BUS_FAULT, vector);
        let s = m.state_mut();
        (s.control, s.sp, s.other_sp) = (0b10, NOWHERE, MSP);
        s.shcsr = BUSFAULTENA;
        set_priority(s, SV_CALL, 0x40);
        set_priority(s, BUS_FAULT, 0x20);
        m
    };
    halted(build, 0, |_| {})
}

/// A vector with bit 0 set: the derived exception's handler runs, no frame of its own on the main stack.
#[test]
fn a_derived_exception_enters_its_handler() {
    let (m, pc) = derived_bus_fault(handler(BUS_FAULT) | 1);
    assert_eq!(pc, handler(BUS_FAULT));
    let taken = (BUS_FAULT, 1 << BUS_FAULT, 1 << SV_CALL, STKERR, 0);
    assert_eq!(m.taken(), taken);
    let s = m.state();
    assert_eq!((s.sp, s.other_sp, s.control), (MSP, NOWHERE - 0x20, 0));
    assert_eq!((s.lr, s.t), (THREAD_PSP, 1));
    // SVC 3, the entry 12, BKPT 3: the fault gives the first entry's cycles back.
    assert_eq!(m.cycles, 3 + 12 + 3);
}

/// A vector with bit 0 clear: EPSR.T 0 [§E2.1.122 p.1974 line 88], so the handler's first instruction raises INVSTATE
/// [§B3.30 p.142], a `UsageFault` that isn't enabled and escalates to `HardFault`: its frame on the main stack, the
/// handler's address and `RETPSR.T` 0.
#[test]
fn a_derived_exception_s_vector_with_bit_0_clear_takes_invstate_at_the_handler() {
    let (m, pc) = derived_bus_fault(handler(BUS_FAULT));
    assert_eq!(pc, handler(HARD_FAULT));
    assert_eq!(m.frame(MSP - 0x20)[6..], [handler(BUS_FAULT), BUS_FAULT]);
    let both = 1 << HARD_FAULT | 1 << BUS_FAULT;
    let cfsr = STKERR | INVSTATE;
    assert_eq!(m.taken(), (HARD_FAULT, both, 1 << SV_CALL, cfsr, FORCED));
    assert_eq!(m.state().lr, HANDLER);
}

/// A vector with the prefix, an `EXC_RETURN` value but for its bit 0: an address, whose fetch faults [§E2.1.122 p.1974
/// line 92, §E2.1.137 p.1981], IACCVIOL, escalated. No return runs: `BusFault` stays active under `HardFault`.
#[test]
fn a_derived_exception_s_vector_with_the_prefix_takes_the_fetch_s_fault() {
    let (m, pc) = derived_bus_fault(0xFFFF_FFB9);
    assert_eq!(pc, handler(HARD_FAULT));
    assert_eq!(m.frame(MSP - 0x20)[6..], [0xFFFF_FFB8, T | BUS_FAULT]);
    let both = 1 << HARD_FAULT | 1 << BUS_FAULT;
    let cfsr = STKERR | IACCVIOL;
    assert_eq!(m.taken(), (HARD_FAULT, both, 1 << SV_CALL, cfsr, FORCED));
    assert_eq!(m.state().other_sp, NOWHERE - 0x20);
}

/// The prefix holds from its first value on [§D1.2.96 p.1628, §E2.1.263 p.2033]: BX to `0xFF00_0001` in Handler mode is a
/// return, whose value's bit 3, Mode, 0 returns to Handler mode, here into `PendSV`'s handler at 0x60, which `SVCall`
/// preempted. `SysTick`'s exception at 0x20 pended before it is tail-chained by it: `SVCall` inactive, no frame pushed.
#[test]
fn a_return_to_the_first_value_of_the_prefix_is_a_return() {
    let build = || {
        let mut m = machine(&[BX_R0, BKPT], &[]);
        let s = m.state_mut();
        in_svcall(s, 0x40);
        set_priority(s, PEND_SV, 0x60);
        s.active |= 1 << PEND_SV;
        (s.r[0], s.sp) = (0xFF00_0001, MSP - 0x20);
        m
    };
    let (m, pc) = halted(build, 3, |m| pend(m.state_mut(), SYS_TICK, 0x20));
    assert_eq!(pc, handler(SYS_TICK));
    let both = 1 << PEND_SV | 1 << SYS_TICK;
    assert_eq!(m.taken(), (SYS_TICK, both, 0, 0, 0));
    assert_eq!(m.state().sp, MSP - 0x20);
    assert_eq!(m.cycles, 3 + 10 + 12 + 3);
}

/// The fetch's fault of a derived exception's vector with the prefix charges no cycle of its own: SVC 3, the entry of
/// `BusFault` 12, the entry of `HardFault` 12, BKPT 3.
#[test]
fn a_derived_exception_s_fetch_fault_charges_its_entry_once() {
    let (m, pc) = derived_bus_fault(0xFFFF_FFB9);
    assert_eq!((pc, m.cycles), (handler(HARD_FAULT), 3 + 12 + 12 + 3));
}

/// `PendSV`, pended between two runs, with its frame below the main stack's limit: the return address, that of the next
/// instruction, and the xPSR are stored above the limit, as of a synchronous exception (`derived`), and STKOF's
/// `HardFault` comes first, `PendSV` still pending.
#[test]
fn an_asynchronous_entry_below_the_limit_stores_its_last_two_words() {
    let limit = MSP - 0x10;
    let build = || machine(&[MOVS_R0_9, BKPT], &[]);
    let (m, pc) = halted(build, 1, |m| {
        let s = m.state_mut();
        pend(s, PEND_SV, 0);
        s.limits.set_msplim(limit);
    });
    assert_eq!(pc, handler(HARD_FAULT));
    let pending = (HARD_FAULT, 1 << HARD_FAULT, 1 << PEND_SV, STKOF, FORCED);
    assert_eq!(m.taken(), pending);
    assert_eq!(m.frame(MSP - 0x20), [0, 0, 0, 0, 0, 0, CODE + 2, T]);
    assert_eq!((m.state().sp, m.state().lr), (limit, THREAD_MSP));
}
