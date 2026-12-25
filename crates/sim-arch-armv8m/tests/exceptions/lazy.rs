//! The author's tests of the lazy save of the FP context (specs/architecture/floating-point.md), on a core with
//! `Fpv5Single`: a save that succeeds, each fault of one with each outcome, from a block, a stepping version, an IT
//! block, and before a cold copy, with stores that end the run, change code, or both, and beside another exception.
//! Each program runs whole, cut at every cycle, and split in two at each cycle, and ends alike. Every expected value is
//! worked out by hand from the pseudocode of DDI0553 rB.z, never taken from a run of the code: `PreserveFPState`
//! [§E2.1.331 p.2058-2060], `TakePreserveFPException` [§E2.1.401 p.2079-2080], `UpdateFPCCR` [§E2.1.418 p.2086-2087],
//! and `PushStack` [§E2.1.335 p.2061-2062]. The cycles are the test's cost classes: SVC, BKPT, and a raise 3, an entry
//! 12, a return 10, one that loads an FP context 35, BX 3, the save 17, others 1.

use super::fp::{built, on};
use super::{
    BKPT, BX_LR, CODE, FORCED, HARD_FAULT, LOCKUP, MSP, Machine, NOCP, PSP, RAM, RAM_SIZE, SV_CALL,
    SVC, T, USAGE_FAULT, handler,
};
use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Model, Shape, Target, View,
};
use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Freq, Instant, SimDuration};
use sim::{Budget, CoreState};
use sim_arch_armv8m::{Armv8m, Armv8mState, Stop};
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::{Flash, Ram};

/// FPCCR's record of the context to save, and ASPEN and LSPEN, its reset value [DDI0553 rB.z §D1.2.100 p.1633-1638].
pub(super) const LSPACT: u32 = 1;
pub(super) const USER: u32 = 1 << 1;
pub(super) const THREAD: u32 = 1 << 3;
pub(super) const HFRDY: u32 = 1 << 4;
pub(super) const BFRDY: u32 = 1 << 6;
pub(super) const SPLIMVIOL: u32 = 1 << 9;
pub(super) const UFRDY: u32 = 1 << 10;
pub(super) const ENABLED: u32 = 0xC000_0000;
/// CONTROL.FPCA [§D1.2.29 p.1517].
pub(super) const FPCA: u32 = 4;
/// BFSR's UNSTKERR and LSPERR, CFSR bits 11 and 13 [§D1.2.7 p.1467-1469], and UFSR's STKOF, bit 20 [§D1.2.270
/// p.1897-1899].
const UNSTKERR: u32 = 1 << 11;
pub(super) const LSPERR: u32 = 1 << 13;
pub(super) const STKOF: u32 = 1 << 20;
/// Exception numbers [§B3.9 p.80], and SHCSR's enables of `BusFault` and `UsageFault` [§D1.2.233 p.1836].
pub(super) const BUS_FAULT: u32 = 5;
pub(super) const PEND_SV: u32 = 14;
const SYS_TICK: u32 = 15;
pub(super) const BUSFAULTENA: u32 = 1 << 17;
pub(super) const USGFAULTENA: u32 = 1 << 18;
/// CPACR with CP10 and CP11 on for privileged code alone, and an address that no target holds.
pub(super) const PRIVILEGED: u32 = 0x5 << 20;
pub(super) const NOWHERE: u32 = 0x7000_0000;
/// The state's word `exception` while the save runs.
const SAVING: u32 = 1 << 18;

/// VMOV.F32 s1, #2.0, the FP instruction of the handlers, and its value.
pub(super) const VMOV: [u16; 2] = [0xEEF0, 0x0A00];
pub(super) const TWO: u32 = 0x4000_0000;
/// CMP r0, r0, which sets Z and C.
const CMP_EQUAL: u16 = 0x4280;
/// FPSCR of the thread and FPDSCR.
pub(super) const FPSCR: u32 = 0x9000_0010;
pub(super) const FPDSCR: u32 = 0x0040_0000;

/// S0 to S31 of the thread.
pub(super) fn words() -> [u32; 32] {
    core::array::from_fn(|k| 0xB000 + u32::try_from(k).expect("small"))
}

/// The thread's FP context, active, CP10 on.
pub(super) fn context(s: &mut Armv8mState) {
    on(s);
    s.fp.set_s(words());
    s.fp.set_fpscr(FPSCR);
    s.fp.set_fpdscr(FPDSCR);
    s.control |= FPCA;
}

/// The end of `m` by runs of `step` cycles at most; `seen` counts the runs that ended inside the save, which only a
/// store that ends the run and faults does.
fn steps(m: &mut Machine, step: u64, seen: &mut u32) -> CoreState<Stop> {
    loop {
        let end = m.run(step);
        *seen += u32::from(m.state().exception == SAVING);
        if end != CoreState::Running || m.cycles > 2_000 {
            return end;
        }
    }
}

/// Both ended alike: the end, the cycles, the state, and the memory.
fn same(a: &(Machine, CoreState<Stop>), b: &(Machine, CoreState<Stop>), what: &str) {
    assert_eq!((a.1, a.0.cycles), (b.1, b.0.cycles), "{what}");
    assert_eq!(a.0.state(), b.0.state(), "{what}");
    assert!(a.0.bus.bus() == b.0.bus.bus(), "the memory: {what}");
}

/// The machine of `build` at its end: whole, cut at every cycle, and split at each.
pub(super) fn everywhere(build: impl Fn() -> Machine) -> (Machine, CoreState<Stop>) {
    let mut seen = 0;
    let run = |first: u64, step: u64, seen: &mut u32| {
        let mut m = build();
        if first > 0 {
            let end = m.run(first);
            *seen += u32::from(m.state().exception == SAVING);
            if end != CoreState::Running {
                return (m, end);
            }
        }
        let end = steps(&mut m, step, seen);
        (m, end)
    };
    let whole = run(0, 10_000, &mut seen);
    same(&run(0, 1, &mut seen), &whole, "cut at every cycle");
    for at in 1..whole.0.cycles {
        same(
            &run(at, 10_000, &mut seen),
            &whole,
            &format!("split at {at}"),
        );
    }
    assert_eq!(seen, 0, "a run ended inside the save");
    whole
}

/// The machine that halted at `pc`.
pub(super) fn halts((m, end): (Machine, CoreState<Stop>), pc: u32) -> Machine {
    let stop = Stop::Halted;
    assert_eq!(end, CoreState::Stopped { stop, pc }, "{:x?}", m.taken());
    m
}

/// The words of the FP part at `at`.
pub(super) fn saved(m: &Machine, at: u32) -> [u32; 17] {
    core::array::from_fn(|k| m.word(at + 4 * u32::try_from(k).expect("small")))
}
/// The words of the thread's context.
pub(super) fn frame_words() -> [u32; 17] {
    core::array::from_fn(|k| if k < 16 { words()[k] } else { FPSCR })
}

// ---- end to end ----

/// SVC from a thread with an FP context; the handler's VMOV saves it, and halts.
#[test]
fn a_save_that_succeeds() {
    let handler_code = [&VMOV[..], &[BKPT]].concat();
    let m = halts(
        everywhere(|| built(&[SVC, BKPT], &[(SV_CALL, &handler_code)], context)),
        handler(SV_CALL) + 4,
    );
    let s = m.state();
    assert_eq!((s.sp, s.lr), (MSP - 0x68, 0xFFFF_FFA8));
    assert_eq!(m.frame(MSP - 0x68)[6..], [CODE + 2, T]);
    assert_eq!(saved(&m, MSP - 0x48), frame_words());
    assert_eq!(s.fp.fpccr(), ENABLED | THREAD | HFRDY);
    assert_eq!(s.fp.fpcar(), MSP - 0x48);
    assert_eq!((s.fp.s()[1], s.fp.fpscr(), s.control), (TWO, FPDSCR, FPCA));
    assert_eq!((s.cfsr, s.hfsr, s.exception, s.derived), (0, 0, 0, 0));
    // The VMOV's cycle once, after the save's.
    assert_eq!(m.cycles, 3 + 12 + 17 + 1 + 3);
}

/// The save before an instruction that calls the soft float, the first FP instruction of `SVCall`'s handler, alone and in
/// an IT block: VADD.F32 s2, s0, s1, 1.5 and 3 to 4.5, and VCMP.F32 s0, s1, which writes FPSCR alone, N for less. Each
/// computes from the registers that the save stored, in the new context's FPSCR, and runs once.
#[test]
fn a_save_before_arithmetic() {
    let context_of_two = |s: &mut Armv8mState| {
        context(s);
        let mut values = words();
        (values[0], values[1]) = (0x3FC0_0000, 0x4040_0000);
        s.fp.set_s(values);
    };
    let mut stored = frame_words();
    (stored[0], stored[1]) = (0x3FC0_0000, 0x4040_0000);
    for (operation, s2, fpscr) in [
        ([0xEE30, 0x1A20], 0x4090_0000, FPDSCR),
        ([0xEEB4, 0x0A60], 0xB002, FPDSCR | 0x8000_0000),
    ] {
        // Alone; and CMP r0, r0; ITT EQ; the instruction; MOVS r4, #7.
        for (before, after) in [
            (&[][..], &[BKPT][..]),
            (&[CMP_EQUAL, 0xBF04], &[0x2407, BKPT]),
        ] {
            let code = [before, &operation, after].concat();
            let length = u32::try_from(code.len()).expect("a short handler");
            let m = halts(
                everywhere(|| built(&[SVC, BKPT], &[(SV_CALL, &code)], context_of_two)),
                handler(SV_CALL) + 2 * (length - 1),
            );
            let s = m.state();
            assert_eq!((s.fp.s()[2], s.fp.fpscr()), (s2, fpscr), "{code:x?}");
            assert_eq!(saved(&m, MSP - 0x48), stored, "{code:x?}");
            assert_eq!(s.fp.s()[..2], stored[..2], "{code:x?}");
            // The others of the handler cost 1 each, its BKPT 3.
            assert_eq!(m.cycles, 3 + 12 + 17 + u64::from(length) - 2 + 3);
        }
    }
}

/// The same with the return: the context comes back from the frame. A handler without an FP instruction returns with
/// LSPACT 1: nothing is stored or loaded, LSPACT goes.
#[test]
fn the_return_loads_the_context_or_finds_it_in_the_registers() {
    for (handler_code, cycles, stored) in [
        (
            [&VMOV[..], &[BX_LR]].concat(),
            17 + 1 + 3 + 35,
            frame_words(),
        ),
        (vec![BX_LR], 3 + 10, [0; 17]),
    ] {
        let m = halts(
            everywhere(|| built(&[SVC, BKPT], &[(SV_CALL, &handler_code)], context)),
            CODE + 2,
        );
        let s = m.state();
        assert_eq!((s.sp, s.control, s.ipsr), (MSP, FPCA, 0));
        assert_eq!((s.fp.s(), s.fp.fpscr()), (words(), FPSCR));
        assert_eq!(s.fp.fpccr(), ENABLED | THREAD | HFRDY);
        assert_eq!(saved(&m, MSP - 0x48), stored);
        assert_eq!(m.cycles, 3 + 12 + cycles + 3);
    }
}

/// A basic frame on a core with an FPU: `FType` 1, FPCCR as it was, FPCA 0 after the return.
#[test]
fn a_basic_frame_leaves_fpccr() {
    // The handler's own context ends with its return.
    let handler_code = [&VMOV[..], &[BX_LR]].concat();
    let m = halts(
        everywhere(|| built(&[SVC, BKPT], &[(SV_CALL, &handler_code)], on)),
        CODE + 2,
    );
    let s = m.state();
    assert_eq!((s.sp, s.control, s.fp.fpccr()), (MSP, 0, ENABLED));
    assert_eq!(m.cycles, 3 + 12 + 1 + 3 + 10 + 3);
}

/// The process stack, SPREALIGN, and an unprivileged thread: USER is recorded.
#[test]
fn a_context_on_the_process_stack_comes_back() {
    let handler_code = [&VMOV[..], &[BX_LR]].concat();
    let m = halts(
        everywhere(|| {
            built(&[SVC, BKPT], &[(SV_CALL, &handler_code)], |s| {
                context(s);
                s.control |= 3;
                (s.sp, s.other_sp) = (PSP + 4, MSP);
            })
        }),
        CODE + 2,
    );
    let s = m.state();
    assert_eq!((s.sp, s.other_sp, s.control), (PSP + 4, MSP, FPCA | 3));
    assert_eq!((s.fp.s(), s.fp.fpscr()), (words(), FPSCR));
    assert_eq!(s.fp.fpccr(), ENABLED | THREAD | HFRDY | USER);
    // (PSP + 4 - 0x68) & !4 is PSP - 0x68.
    assert_eq!(saved(&m, PSP - 0x48), frame_words());
}

/// `PendSV` tail-chained behind an `SVCall` that ran no FP instruction: `FType` stays 0, `PendSV`'s VMOV saves, its
/// return loads.
#[test]
fn a_tail_chain_keeps_the_fp_frame() {
    let pend_code = [&VMOV[..], &[BX_LR]].concat();
    let m = halts(
        everywhere(|| {
            // STR r0, [r1], ICSR.PENDSVSET.
            let svc_code = [0x6008, BX_LR];
            let handlers: &[(u32, &[u16])] = &[(SV_CALL, &svc_code), (PEND_SV, &pend_code)];
            built(&[SVC, BKPT], handlers, |s| {
                context(s);
                (s.r[0], s.r[1]) = (1 << 28, 0xE000_ED04);
            })
        }),
        CODE + 2,
    );
    let s = m.state();
    assert_eq!((s.sp, s.control, s.fp.s()), (MSP, FPCA, words()));
    assert_eq!(saved(&m, MSP - 0x48), frame_words());
}

/// A tail chain ends the FP context of the handler before it: `PendSV`, chained behind an `SVCall` with a context,
/// makes one of its own, FPCA 1 and FPSCR FPDSCR, with nothing to save. `SVCall`'s handler: VMOV; VMSR FPSCR, r2; STR
/// r0, [r1], ICSR.PENDSVSET; BX LR.
#[test]
fn a_tail_chain_ends_the_handler_s_context() {
    let svc_code = [&VMOV[..], &[0xEEE1, 0x2A10, 0x6008, BX_LR]].concat();
    let pend_code = [&VMOV[..], &[BKPT]].concat();
    let m = halts(
        everywhere(|| {
            let handlers: &[(u32, &[u16])] = &[(SV_CALL, &svc_code), (PEND_SV, &pend_code)];
            built(&[SVC, BKPT], handlers, |s| {
                on(s);
                s.fp.set_fpdscr(FPDSCR);
                (s.r[0], s.r[1], s.r[2]) = (1 << 28, 0xE000_ED04, FPSCR);
            })
        }),
        handler(PEND_SV) + 4,
    );
    let s = m.state();
    assert_eq!((s.control, s.fp.fpscr()), (FPCA, FPDSCR));
    assert_eq!((s.fp.fpccr(), s.lr), (ENABLED, super::THREAD_MSP));
}

/// The frame below the limit: STKOF, SPLIMVIOL recorded; the `HardFault` handler's VMOV clears LSPACT, stores nothing,
/// and leaves no cycle of a save.
#[test]
fn splimviol_skips_the_stores() {
    let handler_code = [&VMOV[..], &[BKPT]].concat();
    let limit = MSP - 0x10;
    let m = halts(
        everywhere(|| {
            built(&[SVC, BKPT], &[(HARD_FAULT, &handler_code)], |s| {
                context(s);
                s.limits.set_msplim(limit);
            })
        }),
        handler(HARD_FAULT) + 4,
    );
    let s = m.state();
    assert_eq!(
        (s.cfsr, s.hfsr, s.lr, s.sp),
        (STKOF, FORCED, 0xFFFF_FFA8, limit)
    );
    assert_eq!(s.fp.fpccr(), ENABLED | THREAD | HFRDY | SPLIMVIOL);
    assert_eq!((s.fp.s()[1], s.control), (TWO, FPCA));
    assert_eq!(saved(&m, MSP - 0x48), [0; 17]);
    assert_eq!(m.cycles, 3 + 12 + 1 + 3);
}

/// The limit inside the frame, at or below S0's word: STKOF, but SPLIMVIOL 0, as `UpdateFPCCR` compares the FP words'
/// address with it [§E2.1.418 p.2086 lines 11-14]; so the `HardFault` handler's VMOV stores the context. A limit 8
/// above S0's word sets it.
#[test]
fn a_limit_below_the_fp_words_lets_the_save_store() {
    let handler_code = [&VMOV[..], &[BKPT]].concat();
    let words_at = MSP - 0x48;
    for (limit, violates) in [
        (words_at - 0x18, false),
        (words_at, false),
        (words_at + 8, true),
    ] {
        let m = halts(
            everywhere(|| {
                built(&[SVC, BKPT], &[(HARD_FAULT, &handler_code)], |s| {
                    context(s);
                    s.limits.set_msplim(limit);
                })
            }),
            handler(HARD_FAULT) + 4,
        );
        let s = m.state();
        assert_eq!((s.cfsr, s.sp), (STKOF, limit), "{limit:#x}");
        let (viol, stored, save) = if violates {
            (SPLIMVIOL, [0; 17], 0)
        } else {
            (0, frame_words(), 17)
        };
        assert_eq!(s.fp.fpccr(), ENABLED | THREAD | HFRDY | viol, "{limit:#x}");
        assert_eq!(saved(&m, words_at), stored, "{limit:#x}");
        assert_eq!(m.cycles, 3 + 12 + save + 1 + 3, "{limit:#x}");
    }
}

// ---- the three outcomes ----

/// `SVCall` active at priority 0x40, a save pending of the context `record`, its frame at `at`, then `setup`.
fn pending(at: u32, record: u32, setup: impl Fn(&mut Armv8mState)) -> impl Fn(&mut Armv8mState) {
    move |s| {
        context(s);
        s.control = 0;
        (s.ipsr, s.active, s.shpr[1]) = (SV_CALL, 1 << SV_CALL, 0x40 << 24);
        s.fp.set_fpcar(at);
        s.fp.set_fpccr(ENABLED | LSPACT | record);
        setup(s);
    }
}

/// CMP r0, r0; VMOV; BKPT in the state `setup`: the flags are live at the check.
fn outcome(setup: impl Fn(&mut Armv8mState)) -> (Machine, CoreState<Stop>) {
    let code = [&[CMP_EQUAL][..], &VMOV, &[BKPT]].concat();
    everywhere(|| built(&code, &[], &setup))
}

/// Each cause, LSPERR at an address with no memory and NOCP of an unprivileged context whose CP10 is on for privileged
/// code alone: FPCAR, CPACR, FPCCR.USER, CFSR's bit, the exception, its *RDY, and its enable.
fn causes() -> [(u32, u32, u32, u32, u32, u32, u32); 2] {
    [
        (NOWHERE, 0xF << 20, 0, LSPERR, BUS_FAULT, BFRDY, BUSFAULTENA),
        (RAM, PRIVILEGED, USER, NOCP, USAGE_FAULT, UFRDY, USGFAULTENA),
    ]
}

/// Taken now, escalated or not, a *RDY bit without HFRDY counting as 0, which is UNPREDICTABLE and the board's
/// (`fp-choices/bfrdy-alone` and `ufrdy-alone` of tests/vectors/programs): the VMOV is the return address, LSPACT stays 1, no S register changes, the frame is
/// basic, the flags of the CMP and nothing else in it.
#[test]
fn a_fault_that_preempts_is_taken_now() {
    for (at, cpacr, user, bit, fault, ready, enable) in causes() {
        for (record, hfsr, taken) in [
            (HFRDY, FORCED, HARD_FAULT),
            (HFRDY | ready, 0, fault),
            // HardFault wasn't ready then, but preempts now.
            (0, FORCED, HARD_FAULT),
            (ready, FORCED, HARD_FAULT),
        ] {
            let m = halts(
                outcome(pending(at, record | user, |s| {
                    s.fp.set_cpacr(cpacr);
                    s.shcsr = enable;
                })),
                handler(taken),
            );
            let s = m.state();
            assert_eq!((s.cfsr, s.hfsr, s.ipsr), (bit, hfsr, taken), "{record:x}");
            assert_eq!((s.pending, s.lr), (0, 0xFFFF_FFB0));
            assert_eq!(s.fp.fpccr(), ENABLED | LSPACT | record | user);
            assert_eq!((s.fp.s(), s.fp.fpscr(), s.control), (words(), FPSCR, 0));
            let frame = m.frame(MSP - 0x20);
            assert_eq!(frame[6..], [CODE + 2, 0x6000_0000 | T | SV_CALL]);
            assert_eq!(m.word(RAM), 0);
            assert_eq!(m.cycles, 1 + 17 + 12 + 3);
        }
    }
}

/// Lockup: `HardFault` wasn't ready and can't preempt FAULTMASK: the syndrome bit alone, no FORCED, nothing pends. The
/// fault's own *RDY bit changes nothing without HFRDY (`fp-choices/bfrdy-masked` of tests/vectors/programs).
#[test]
fn a_fault_that_no_hard_fault_could_take_locks_up() {
    let each = causes()
        .into_iter()
        .flat_map(|cause| [(0, cause), (cause.5, cause)]);
    for (record, (at, cpacr, user, bit, ..)) in each {
        let (m, end) = outcome(pending(at, record | user, |s| {
            s.fp.set_cpacr(cpacr);
            s.faultmask = 1;
        }));
        let stop = Stop::Lockup;
        assert_eq!(end, CoreState::Stopped { stop, pc: LOCKUP });
        let s = m.state();
        assert_eq!((s.cfsr, s.hfsr, s.pending, s.ipsr), (bit, 0, 0, SV_CALL));
        assert_eq!((s.pc, s.exception, s.derived), (LOCKUP, 0, 0));
        assert_eq!(s.fp.fpccr(), ENABLED | LSPACT | record | user);
        assert_eq!(s.fp.s(), words());
        assert_eq!(m.cycles, 1 + 17);
    }
}

/// Pended: LSPACT 0, the VMOV runs, a new context. Not of a priority to preempt; or `HardFault` under FAULTMASK that
/// was ready; or, disabled since, of a priority that would preempt.
#[test]
fn a_fault_that_does_not_preempt_pends_and_the_instruction_runs() {
    for (at, cpacr, user, bit, fault, ready, enable) in causes() {
        for (record, shcsr, priority, faultmask, hfsr, pends) in [
            (HFRDY | ready, enable, 0x80, 0, 0, fault),
            (HFRDY, enable, 0x80, 1, FORCED, HARD_FAULT),
            (HFRDY | ready, 0, 0, 0, 0, fault),
        ] {
            let m = halts(
                outcome(pending(at, record | user, |s| {
                    s.fp.set_cpacr(cpacr);
                    (s.shcsr, s.faultmask) = (shcsr, faultmask);
                    s.shpr[0] = priority << (8 * (fault - 4));
                })),
                CODE + 6,
            );
            let s = m.state();
            assert_eq!((s.cfsr, s.hfsr, s.pending), (bit, hfsr, 1 << pends));
            assert_eq!((s.ipsr, s.z, s.c), (SV_CALL, 1, 1));
            assert_eq!(s.fp.fpccr(), ENABLED | record | user);
            assert_eq!((s.fp.s()[1], s.fp.fpscr(), s.control), (TWO, FPDSCR, FPCA));
            assert_eq!(m.cycles, 1 + 17 + 1 + 3);
        }
    }
}

/// The save checks CP10 for the privilege of the context's code, FPCCR.USER: with CP10 on for privileged code alone, a
/// privileged context is saved.
#[test]
fn a_privileged_context_is_saved_with_cp10_for_privileged_code() {
    let m = halts(
        outcome(pending(RAM, HFRDY, |s| s.fp.set_cpacr(PRIVILEGED))),
        CODE + 6,
    );
    assert_eq!((m.state().cfsr, saved(&m, RAM)), (0, frame_words()));
    assert_eq!(m.state().fp.fpccr(), ENABLED | HFRDY);
}

/// CP10 refused for the context, with SPLIMVIOL 1: `CheckCPEnabled` comes first (lines 29-33), so NOCP is taken, or
/// pends and the instruction runs, LSPACT 0; no word is stored either way.
#[test]
fn a_refused_cp10_wins_over_splimviol() {
    let run = |record: u32, priority: u32| {
        outcome(pending(RAM, record | USER | SPLIMVIOL, |s| {
            s.fp.set_cpacr(PRIVILEGED);
            (s.shcsr, s.shpr[0]) = (USGFAULTENA, priority << 16);
        }))
    };
    let m = halts(run(HFRDY, 0), handler(HARD_FAULT));
    assert_eq!((m.state().cfsr, m.state().hfsr), (NOCP, FORCED));
    let kept = ENABLED | HFRDY | USER | SPLIMVIOL;
    assert_eq!(m.state().fp.fpccr(), kept | LSPACT);
    assert_eq!((m.word(RAM), m.cycles), (0, 1 + 17 + 12 + 3));
    let m = halts(run(HFRDY | UFRDY, 0x80), CODE + 6);
    assert_eq!((m.state().cfsr, m.state().hfsr), (NOCP, 0));
    assert_eq!(m.state().pending, 1 << USAGE_FAULT);
    assert_eq!(m.state().fp.fpccr(), kept | UFRDY);
    assert_eq!((m.word(RAM), m.state().fp.s()[1]), (0, TWO));
}

/// A disabled fault that pends isn't taken, at the handler's return or behind it, since `PendingExceptionDetails` takes
/// an enabled one alone [§E2.1.118 p.1970]; once SHCSR enables it, it is taken before the next instruction. The
/// handler: VMOV; BX LR, FPCCR's BFRDY 1 with BUSFAULTENA 0.
#[test]
fn a_disabled_fault_that_pends_waits_for_its_enable() {
    let code = [&VMOV[..], &[BX_LR]].concat();
    let build = || {
        let mut m = built(
            &code,
            &[],
            pending(NOWHERE, HFRDY | BFRDY, |s| {
                (s.sp, s.lr) = (MSP - 0x20, super::THREAD_MSP);
            }),
        );
        m.set_word(MSP - 0x20 + 0x18, CODE + 0x40);
        m.set_word(MSP - 0x20 + 0x1C, T);
        // At the return address: NOP; BKPT.
        m.set_word(CODE + 0x40, 0xBE00_BF00);
        m
    };
    let m = halts(everywhere(build), CODE + 0x42);
    assert_eq!((m.state().ipsr, m.state().cfsr), (0, LSPERR));
    assert_eq!(m.state().pending, 1 << BUS_FAULT);
    let mut m = build();
    // The save, the VMOV, the BX, and the return.
    assert_eq!(m.run(17 + 1 + 3 + 10), CoreState::Running);
    assert_eq!((m.state().pc, m.state().ipsr), (CODE + 0x40, 0));
    m.state_mut().shcsr = BUSFAULTENA;
    assert_eq!(m.halt(), handler(BUS_FAULT));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 0x40);
}

/// The pended fault is tail-chained at the handler's return, with the FP frame still on the stack.
#[test]
fn a_pended_fault_is_taken_at_the_return() {
    // The handler's STR r0, [r1] moves FPCAR to where no memory is.
    let handler_code = [&[0x6008][..], &VMOV, &[BX_LR]].concat();
    let m = halts(
        everywhere(|| {
            built(&[SVC, BKPT], &[(SV_CALL, &handler_code)], |s| {
                context(s);
                (s.r[0], s.r[1]) = (NOWHERE, 0xE000_EF38);
                s.shcsr = BUSFAULTENA;
                (s.shpr[0], s.shpr[1]) = (0x80 << 8, 0x40 << 24);
            })
        }),
        handler(BUS_FAULT),
    );
    let s = m.state();
    assert_eq!((s.cfsr, s.hfsr, s.active), (LSPERR, 0, 1 << BUS_FAULT));
    assert_eq!((s.sp, s.lr, s.control), (MSP - 0x68, 0xFFFF_FFA8, 0));
}

/// Stores up to a fault: FPCAR 8 bytes before the RAM's end.
#[test]
fn the_stores_before_the_fault_stay() {
    let end = RAM + RAM_SIZE;
    let m = halts(
        outcome(pending(end - 8, HFRDY, |_| {})),
        handler(HARD_FAULT),
    );
    assert_eq!([m.word(end - 8), m.word(end - 4)], [0xB000, 0xB001]);
    assert_eq!((m.state().cfsr, m.state().fp.fpcar()), (LSPERR, end - 8));
}

/// The save's target in the System Control Space, CPACR on: a bus fault, by the word `exception` [RRJHJ].
#[test]
fn a_save_to_the_core_s_registers_faults() {
    let m = halts(
        outcome(pending(0xE000_ED88, HFRDY, |_| {})),
        handler(HARD_FAULT),
    );
    assert_eq!(m.state().cfsr, LSPERR);
}

/// The return's own faults, with LSPACT 0: CP10 refused since, and a frame whose FP part has no memory.
#[test]
fn a_return_s_fp_part_can_fault() {
    let returning = |sp: u32, cpacr: u32| {
        move |s: &mut Armv8mState| {
            context(s);
            s.fp.set_cpacr(cpacr);
            (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
            (s.sp, s.lr, s.control) = (sp, 0xFFFF_FFA8, 0);
        }
    };
    let end = RAM + RAM_SIZE;
    for (sp, cpacr, bit) in [(MSP - 0x68, 0, NOCP), (end - 0x28, 0xF << 20, UNSTKERR)] {
        let m = halts(
            everywhere(|| {
                let mut m = built(&[BX_LR], &[], returning(sp, cpacr));
                m.set_word(sp + 0x18, CODE);
                m.set_word(sp + 0x1C, T);
                m
            }),
            handler(HARD_FAULT),
        );
        let s = m.state();
        assert_eq!((s.cfsr, s.hfsr, s.sp), (bit, FORCED, sp));
        assert_eq!(s.lr, 0xFFFF_FFA8);
    }
}

// ---- leaving in the middle ----

/// In an IT block, its condition true and false: ITT EQ or NE; VMOV; MOV r4, #7; then ADDS r5, #1.
#[test]
fn a_save_inside_an_it_block() {
    for (it, runs) in [(0xBF04, true), (0xBF1C, false)] {
        let code = [&[CMP_EQUAL, it][..], &VMOV, &[0x2407, 0x3501, BKPT]].concat();
        let m = halts(
            everywhere(|| built(&code, &[], pending(RAM, HFRDY, |_| {}))),
            CODE + 12,
        );
        let s = m.state();
        let done = u32::from(runs);
        assert_eq!((s.r[4], s.r[5]), (7 * done, 1));
        assert_eq!(s.fp.fpccr() & LSPACT, 1 - done);
        assert_eq!(s.fp.s()[1], if runs { TWO } else { 0xB001 });
        assert_eq!(m.cycles, 1 + 1 + 17 * u64::from(runs) + 1 + 1 + 1 + 3);
    }
    // A fault taken inside it: ITSTATE is in the frame, bits 15:10 and 26:25.
    let code = [&[CMP_EQUAL, 0xBF04][..], &VMOV, &[0x2407, BKPT]].concat();
    let m = halts(
        everywhere(|| built(&code, &[], pending(NOWHERE, HFRDY, |_| {}))),
        handler(HARD_FAULT),
    );
    // ITSTATE 0x04 of ITT EQ: bits 7:2 at 15:10.
    let retpsr = 0x6000_0000 | T | SV_CALL | 1 << 10;
    assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 4, retpsr]);
}

/// The way back from a save goes to the instruction with its ITSTATE, also where the same instruction ran outside an IT
/// block before, from which the indirect table knows its address: CMP; ITT EQ; VMOV; MOVS r4, #7; BEQ to the BKPT; STR r0,
/// \[r1\], FPCCR with LSPACT 1; B to the CMP; BKPT, from the VMOV on. The first MOVS clears Z, and the second one, in the
/// IT block, doesn't, so the second BEQ is taken.
#[test]
fn a_save_inside_an_it_block_after_one_outside() {
    let code = [
        &[CMP_EQUAL, 0xBF04][..],
        &VMOV,
        &[0x2407, 0xD001, 0x6008, 0xE7F7, BKPT],
    ]
    .concat();
    let m = halts(
        everywhere(|| {
            built(
                &code,
                &[],
                pending(RAM, HFRDY, |s| {
                    s.pc = CODE + 4;
                    (s.r[0], s.r[1]) = (ENABLED | HFRDY | LSPACT, 0xE000_EF34);
                }),
            )
        }),
        CODE + 16,
    );
    assert_eq!((m.state().z, m.state().itstate), (1, 0));
    assert_eq!(m.cycles, (17 + 4 + 3) + (2 + 17 + 2 + 3 + 3));
}

/// A save behind an IT block whose load left its ITSTATE in the state's word: CMP r0, r0; ITT EQ; LDR r4, [r1]; CMP r4,
/// #9, which clears Z; VMOV. The way back finds ITSTATE 0, so the VMOV runs whatever Z is.
#[test]
fn a_save_behind_an_it_block_goes_back_outside_it() {
    let code = [&[CMP_EQUAL, 0xBF04, 0x680C, 0x2C09][..], &VMOV, &[BKPT]].concat();
    let m = halts(
        everywhere(|| built(&code, &[], pending(RAM, HFRDY, |s| s.r[1] = RAM + 0x100))),
        CODE + 12,
    );
    let s = m.state();
    assert_eq!((s.fp.s()[1], s.z, s.itstate), (TWO, 0, 0));
    assert_eq!(saved(&m, RAM), frame_words());
}

/// An UNPREDICTABLE word that has no instance, a VLDM past S31, on a core whose table executes the case: it can't, so it
/// raises UNDEFINSTR behind CP10's check, which saves nothing, as where the table says so.
#[test]
fn a_word_that_cannot_execute_raises_where_the_table_executes_it() {
    for (cpacr, cfsr) in [(0xF << 20, super::UNDEFINSTR), (0, NOCP)] {
        let m = halts(
            everywhere(|| {
                let setup = pending(RAM, HFRDY, |s| s.fp.set_cpacr(cpacr));
                let mut m = built(&[0xECF1, 0x0A20], &[], setup);
                let executes = |_| sim_arch_armv8m::Resolution::Execute;
                let arch = m.core.arch().clone().with_unpredictable(executes);
                *m.core.arch_mut() = arch;
                m
            }),
            handler(HARD_FAULT),
        );
        let s = m.state();
        assert_eq!((s.cfsr, saved(&m, RAM)), (cfsr, [0; 17]));
        assert_eq!(s.fp.fpccr(), ENABLED | HFRDY | LSPACT);
        assert_eq!(m.frame(MSP - 0x20)[6], CODE);
    }
}

/// The words that don't execute, UNDEFINED, VMOV.F64 d0, d1, and UNPREDICTABLE, a VLDM past S31, with a save pending: the
/// decode raises UNDEFINSTR, or NOCP where CP10 refuses the thread, before `ExecuteFPCheck` [§E2.1.46 p.1941, §C2.4.397
/// p.1235], so nothing is saved, no context made, and FPCCR stays.
#[test]
fn a_word_that_does_not_execute_saves_nothing() {
    for word in [[0xEEB0, 0x0B41], [0xECF1, 0x0A20]] {
        let code = [&[CMP_EQUAL][..], &word].concat();
        let run = |setup: fn(&mut Armv8mState)| {
            let m = everywhere(|| built(&code, &[], pending(RAM, HFRDY, setup)));
            halts(m, handler(HARD_FAULT))
        };
        let in_handler = run(|_| {});
        let refused = run(|s| {
            (s.ipsr, s.active, s.control) = (0, 0, 1);
            s.fp.set_cpacr(PRIVILEGED);
        });
        let (undefined, thread) = (super::UNDEFINSTR, super::THREAD_MSP);
        for (m, cfsr, lr) in [
            (in_handler, undefined, 0xFFFF_FFB0),
            (refused, NOCP, thread),
        ] {
            let s = m.state();
            assert_eq!((s.cfsr, s.lr, s.sp), (cfsr, lr, MSP - 0x20), "{word:x?}");
            assert_eq!(s.fp.fpccr(), ENABLED | HFRDY | LSPACT, "{word:x?}");
            assert_eq!((s.fp.s(), s.fp.fpscr()), (words(), FPSCR), "{word:x?}");
            assert_eq!((saved(&m, RAM), s.control & FPCA), ([0; 17], 0));
            assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2, "{word:x?}");
            assert_eq!(m.cycles, 1 + 3 + 12 + 3, "{word:x?}");
        }
    }
}

/// VLDM r1!, {} of no register, a NOP on the M33, makes the whole check: it saves the pending context and makes its own,
/// and the VMOV behind it, in the same block, saves nothing more. Also in an IT block, as its first instruction and the
/// VMOV as its second.
#[test]
fn an_fp_instruction_behind_an_empty_list_makes_its_check() {
    let empty = [0xECB1, 0x0A00];
    let m = halts(
        everywhere(|| {
            built(
                &[&empty[..], &[BKPT]].concat(),
                &[],
                pending(RAM, HFRDY, |_| {}),
            )
        }),
        CODE + 4,
    );
    let s = m.state();
    assert_eq!((s.fp.fpccr(), s.control), (ENABLED | HFRDY, FPCA));
    assert_eq!((saved(&m, RAM), m.cycles), (frame_words(), 17 + 1 + 3));
    for before in [&[][..], &[CMP_EQUAL, 0xBF04]] {
        let code = [before, &empty, &VMOV, &[BKPT]].concat();
        let length = u32::try_from(before.len()).expect("small");
        let m = halts(
            everywhere(|| built(&code, &[], pending(RAM, HFRDY, |_| {}))),
            CODE + 2 * length + 8,
        );
        let s = m.state();
        assert_eq!((s.fp.fpccr(), s.control), (ENABLED | HFRDY, FPCA));
        assert_eq!((saved(&m, RAM), s.fp.s()[1]), (frame_words(), TWO));
        assert_eq!(m.cycles, u64::from(length) + 1 + 17 + 1 + 3);
    }
}

/// The FP instruction itself accesses memory and leaves in the middle, into its cold copy: VSTR d0, [r1] to FPCAR and
/// FPDSCR, whose stores ask for the engine. The save runs first, by the block's check; the copy is entered behind its
/// own check.
#[test]
fn a_save_before_an_instruction_that_goes_on_in_its_cold_copy() {
    let code = [&[0xED81, 0x0B00][..], &VMOV, &[BKPT]].concat();
    let m = halts(
        everywhere(|| built(&code, &[], pending(RAM, HFRDY, |s| s.r[1] = 0xE000_EF38))),
        CODE + 8,
    );
    let s = m.state();
    assert_eq!((s.fp.fpcar(), s.fp.s()[1]), (0xB000, TWO));
    assert_eq!(saved(&m, RAM), frame_words());
    assert_eq!(m.cycles, 17 + 1 + 1 + 3);
}

/// Every way in again: a loop whose blocks, versions, and chained exits are warm. MOVS r2, #5; STR r0, [r1], FPCCR with
/// LSPACT 1; VMOV; SUBS r2, #1; BNE to the STR.
#[test]
fn a_loop_of_saves_with_warm_code() {
    let code = [&[0x2205, 0x6008][..], &VMOV, &[0x3A01, 0xD1FA, BKPT]].concat();
    let m = halts(
        everywhere(|| {
            built(
                &code,
                &[],
                pending(RAM, HFRDY, |s| {
                    (s.r[0], s.r[1]) = (ENABLED | HFRDY | LSPACT, 0xE000_EF34);
                }),
            )
        }),
        CODE + 12,
    );
    assert_eq!(m.cycles, 1 + 5 * (1 + 17 + 1 + 1 + 1) + 4 * 2 + 3);
}

// ---- code that changes ----

/// The save's stores change the code it goes on in: the core runs in the RAM, S0 and S1 hold MOVS r4, #9; MOVS r5, #8;
/// BKPT, and FPCAR is 8 past the VMOV, then the VMOV's own address, whose new bytes run in its place.
#[test]
fn a_save_over_the_code_runs_the_new_code() {
    let at = RAM + 0x100;
    for (fpcar, s1, cycles) in [(at + 8, TWO, 17 + 1 + 2 + 2 + 3), (at, 0xBE00, 17 + 2 + 3)] {
        let m = halts(
            everywhere(|| {
                let mut m = built(
                    &[BKPT],
                    &[],
                    pending(fpcar, HFRDY, |s| {
                        s.pc = at;
                        let mut words = words();
                        (words[0], words[1]) = (0x2508_2409, 0xBE00);
                        s.fp.set_s(words);
                    }),
                );
                // VMOV; NOP; NOP; MOVS r4, #1; MOVS r5, #1; BKPT.
                m.set_word(at, 0x0A00_EEF0);
                m.set_word(at + 4, 0xBF00_BF00);
                m.set_word(at + 8, 0x2501_2401);
                m.set_word(at + 12, 0xBE00);
                m
            }),
            fpcar + 4,
        );
        let s = m.state();
        assert_eq!((s.r[4], s.r[5], s.fp.s()[1]), (9, 8, s1));
        assert_eq!(m.cycles, cycles);
    }
}

// ---- an exception beside the save ----

/// `PendSV`, above `SVCall`, made pending at each run's end around the save: what its handler, a BKPT, sees.
#[test]
fn an_exception_beside_the_save_sees_it_not_begun_or_done() {
    let code = [&[CMP_EQUAL][..], &VMOV, &[0xBF00, BKPT]].concat();
    let build = || built(&code, &[], pending(RAM, HFRDY, |_| {}));
    let mut seen = Vec::new();
    for at in 0..20 {
        for step in [1, 10_000] {
            let mut m = build();
            while m.cycles < at {
                assert_eq!(m.run(at - m.cycles), CoreState::Running);
            }
            m.state_mut().pending |= 1 << PEND_SV;
            assert_eq!(
                steps(&mut m, step, &mut 0),
                CoreState::Stopped {
                    stop: Stop::Halted,
                    pc: handler(PEND_SV)
                }
            );
            let s = m.state();
            let frame = m.frame(s.sp);
            let what = (frame[6] - CODE, s.fp.fpccr() & LSPACT, m.word(RAM), s.lr);
            if seen.last() != Some(&what) {
                seen.push(what);
            }
        }
    }
    // Before the CMP; before the VMOV, not begun, if the run ends there; before the VMOV, saved, no context yet: a basic
    // frame; behind it, its own context lazily reserved.
    assert_eq!(
        seen,
        [
            (0, 1, 0, 0xFFFF_FFB0),
            (2, 1, 0, 0xFFFF_FFB0),
            (2, 0, 0xB000, 0xFFFF_FFB0),
            (6, 1, 0xB000, 0xFFFF_FFA0),
        ]
    );
}

/// `SysTick` wraps at each cycle around the save, its handler stopping it, running an FP instruction, and returning:
/// a run cut at every cycle ends as the whole one, and the frame saved first is whole.
#[test]
fn a_timer_s_wrap_during_the_save() {
    // MOVS r2, #0; STR r2, [r3]; MOVS r4, #1; VMOV; BX LR.
    let tick = [&[0x2200, 0x601A, 0x2401][..], &VMOV, &[BX_LR]].concat();
    // STR r0, [r1], SYST_RVR; STR r2, [r3], SYST_CSR; VMOV; 3 NOP; BKPT.
    let code = [
        &[0x6008, 0x601A][..],
        &VMOV,
        &[0xBF00, 0xBF00, 0xBF00, BKPT],
    ]
    .concat();
    let mut ticks = 0;
    for reload in 1..26 {
        let run = |step| {
            let mut m = built(
                &code,
                &[(SYS_TICK, &tick)],
                pending(RAM, HFRDY, |s| {
                    (s.r[0], s.r[1]) = (reload, 0xE000_E014);
                    (s.r[2], s.r[3]) = (7, 0xE000_E010);
                }),
            );
            let end = steps(&mut m, step, &mut 0);
            (m, end)
        };
        let whole = run(10_000);
        same(&run(1), &whole, &format!("{reload}"));
        let m = halts(whole, CODE + 14);
        assert_eq!(saved(&m, RAM), frame_words(), "{reload}");
        assert_eq!(m.state().fp.s()[1], TWO);
        ticks += m.state().r[4];
    }
    assert!(ticks > 20, "{ticks}");
}

// ---- a save to a peripheral ----

/// A device, right behind the RAM, so that a save can reach both, and its bytes.
const DEVICE: u32 = RAM + RAM_SIZE;
const DEVICE_SIZE: u32 = 0x80;

/// A device that records each store, and whose stores end the run at `ends`, refuse at `refuses`.
#[derive(Clone, Debug, PartialEq)]
struct Device {
    ends: Option<u32>,
    refuses: Option<u32>,
    seen: Vec<(u32, u32, u64)>,
}

impl MemoryView for Device {
    const SIZE: u32 = DEVICE_SIZE;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: DEVICE_SIZE,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let at = access.instant();
        self.seen.push((access.offset(), value, at.as_ps() / 6_250));
        if self.ends == Some(access.offset()) {
            view.wake_at(Some(at + SimDuration::from_ps(1)));
        }
        if self.refuses == Some(access.offset()) {
            return Err(BusFault::new());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Peripheral {
    flash: Flash<{ super::FLASH_SIZE }>,
    ram: Ram<RAM_SIZE>,
    device: Device,
}

impl Chip for Peripheral {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: super::FLASH,
            shape: Shape::of::<Flash<{ super::FLASH_SIZE }>>(),
            read: |m, view, access| sim::memory::read(&mut m.flash, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.flash, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |m, view, access| sim::memory::read(&mut m.ram, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.ram, view, access, value),
        },
        Target {
            base: DEVICE,
            shape: Shape::of::<Device>(),
            read: |m, view, access| sim::memory::read(&mut m.device, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.device, view, access, value),
        },
    ];
    const MODELS: &'static [Model<Self>] = &[Model {
        target: Some(DEVICE),
        wake: |_, _, _: Instant| {},
    }];
}

/// What a run on the device leaves: each run's end, its cycle, pc, FPCCR, and the word `exception`; the core.
type Ends = Vec<(u64, u32, u32, u32)>;

/// The core and the bus with the device.
type Beside = (Core<Armv8m>, TrackedBus<Peripheral>);

/// CMP; VMOV; BKPT with the save's target the device, by runs of `step` cycles at most.
fn on_device(ends: Option<u32>, refuses: Option<u32>, step: u64) -> (Beside, Ends) {
    on_device_with((ends, refuses), step, |_| {})
}

/// As [`on_device`], `seam` applied to the state where a run ended inside the save.
fn on_device_with(
    (ends, refuses): (Option<u32>, Option<u32>),
    step: u64,
    seam: impl Fn(&mut Armv8mState),
) -> (Beside, Ends) {
    let code = [&[CMP_EQUAL][..], &VMOV, &[BKPT]].concat();
    let from = built(&code, &[], pending(DEVICE, HFRDY, |_| {}));
    beside_device(&from, (ends, refuses), step, seam)
}

/// The core and the memories of `from` beside the device, by runs of `step` cycles at most, `seam` applied to the state
/// where a run ended inside the save.
fn beside_device(
    from: &Machine,
    (ends, refuses): (Option<u32>, Option<u32>),
    step: u64,
    seam: impl Fn(&mut Armv8mState),
) -> (Beside, Ends) {
    let mut bus = Bus::new(Peripheral {
        flash: Flash,
        ram: Ram,
        device: Device {
            ends,
            refuses,
            seen: Vec::new(),
        },
    });
    for base in [super::FLASH, RAM] {
        let bytes = from.bus.bus().view(base).expect("a view");
        let own = bus.view_mut(base).expect("a view");
        own.copy_from_slice(bytes);
    }
    let mut core = Core::new(from.core.arch().clone());
    let mut bus = TrackedBus::new(bus);
    let mut translator = Translator::<Armv8m, Peripheral>::new().expect("the translator builds");
    let freq = Freq::from_hz(160_000_000).expect("a nonzero frequency");
    let clock = Clock::new(freq, Instant::from_ps(0));
    let (mut cycles, mut ended) = (0, Vec::new());
    loop {
        let clock = clock.renumbered(CycleAt::new(cycles));
        bus.wake(Instant::from_ps(cycles * 6_250), Instant::MAX);
        let budget = Budget {
            clock: CoreClock::new(clock),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(step),
        };
        let progress = translator.run(&mut core, &mut bus, budget);
        cycles += progress.cycles.get();
        let s = core.arch().state();
        ended.push((cycles, s.pc, s.fp.fpccr(), s.exception));
        if progress.core != CoreState::Running {
            return ((core, bus), ended);
        }
        assert!(cycles < 1_000, "a halt");
        if s.exception == SAVING {
            seam(core.arch_mut().state_mut());
        }
    }
}

/// Both cores ended in one state, and their devices saw the same stores.
fn alike((a, a_bus): &Beside, (b, b_bus): &Beside) {
    assert_eq!(a.arch().state(), b.arch().state());
    assert_eq!(
        a_bus.bus().state().device.seen,
        b_bus.bus().state().device.seen
    );
}

/// The first, a middle, and the last store of the save end the run: it ends at the VMOV, the save done, and the next
/// run goes on there. Every store is made once, at the cycle the save starts, 1.
#[test]
fn a_store_of_the_save_that_ends_the_run() {
    let after = ENABLED | HFRDY;
    let (plain, ends) = on_device(None, None, 10_000);
    assert_eq!(ends.len(), 1);
    let stores = &plain.1.bus().state().device.seen;
    assert_eq!(stores.len(), 17);
    assert!(stores.iter().all(|s| s.2 == 1), "{stores:?}");
    for ends in [0, 0x20, 0x40] {
        let (core, runs) = on_device(Some(ends), None, 10_000);
        assert_eq!(runs[0], (1 + 17, CODE + 2, after, 0), "{ends:x}");
        assert_eq!((runs.len(), runs[1].0), (2, 1 + 17 + 1 + 3));
        alike(&core, &plain);
        let (cut, _) = on_device(Some(ends), None, 1);
        alike(&cut, &plain);
    }
}

/// The save's first two stores change the code behind the VMOV, which lies at the RAM's end, and the first or the last
/// of the device's, right behind it, ends the run: the run ends at the VMOV, the save done, and the new code runs. S0
/// and S1 hold MOVS r4, #9; MOVS r5, #8; BKPT.
#[test]
fn a_save_that_changes_code_and_ends_the_run() {
    let at = DEVICE - 12;
    let mut from = built(
        &[BKPT],
        &[],
        pending(at + 4, HFRDY, |s| {
            s.pc = at;
            let mut words = words();
            (words[0], words[1]) = (0x2508_2409, 0xBE00);
            s.fp.set_s(words);
        }),
    );
    // VMOV; MOVS r4, #1; MOVS r5, #1; BKPT.
    from.set_word(at, 0x0A00_EEF0);
    from.set_word(at + 4, 0x2501_2401);
    from.set_word(at + 8, 0xBE00);
    for ends in [0, 0x38] {
        let run = |step| beside_device(&from, (Some(ends), None), step, |_| {});
        let ((core, bus), runs) = run(10_000);
        assert_eq!(runs[0], (17, at, ENABLED | HFRDY, 0), "{ends:x}");
        assert_eq!((runs.len(), runs[1].0), (2, 17 + 1 + 2 + 3), "{ends:x}");
        let s = core.arch().state();
        assert_eq!((s.r[4], s.r[5], s.fp.s()[1]), (9, 8, TWO), "{ends:x}");
        assert_eq!(bus.bus().state().device.seen.len(), 15, "{ends:x}");
        let ((cut, cut_bus), _) = run(1);
        assert_eq!(cut.arch().state(), s, "{ends:x}");
        assert!(
            cut_bus.bus() == bus.bus(),
            "the chip of the cut run: {ends:x}"
        );
    }
}

/// A store that ends the run, and it or a later one refused: the fault is taken, the stores aren't made again.
#[test]
fn a_store_of_the_save_that_ends_the_run_before_a_fault() {
    for (ends, refuses) in [(0x20, 0x20), (0, 0x20), (0x24, 0x20)] {
        let (core, _) = on_device(Some(ends), Some(refuses), 10_000);
        let (cut, _) = on_device(Some(ends), Some(refuses), 1);
        let (plain, _) = on_device(None, Some(refuses), 10_000);
        for other in [&cut, &plain] {
            alike(&core, other);
        }
        let (core, bus) = core;
        let s = core.arch().state();
        assert_eq!((s.cfsr, s.hfsr, s.ipsr), (LSPERR, FORCED, HARD_FAULT));
        assert_eq!(bus.bus().state().device.seen.len(), 9);
    }
}

/// `PendSV`, at priority 0, becomes pending where a run ended inside the save, its fault not decided: the save's block
/// decides first. A fault that preempts is `HardFault`, above it. One that pends gives way: `PendSV` is taken at the
/// VMOV's boundary, LSPACT 0, before the VMOV.
#[test]
fn an_exception_at_a_run_s_end_inside_the_save_waits_for_the_fault() {
    for (step, faultmask) in [(1, 0), (10_000, 0), (1, 1), (10_000, 1)] {
        let ((core, _), runs) = on_device_with((Some(0x20), Some(0x20)), step, |s| {
            s.pending |= 1 << PEND_SV;
            if faultmask == 1 {
                // The fault pends as a disabled BusFault instead.
                s.fp.set_fpccr(ENABLED | LSPACT | HFRDY | BFRDY);
            }
        });
        assert!(runs.iter().any(|r| r.3 == SAVING));
        let s = core.arch().state();
        let taken = (s.ipsr, s.pending, s.fp.fpccr() & LSPACT, s.fp.s()[1]);
        if faultmask == 0 {
            assert_eq!(taken, (HARD_FAULT, 1 << PEND_SV, 1, 0xB001));
        } else {
            assert_eq!(taken, (PEND_SV, 1 << BUS_FAULT, 0, 0xB001));
        }
    }
}

/// The engine's access alone, no memory in place: the save's loop and the return's.
#[test]
fn the_slow_paths_save_and_load() {
    let handler_code = [&VMOV[..], &[BX_LR]].concat();
    let build = |fast: bool| {
        let mut m = built(&[SVC, BKPT], &[(SV_CALL, &handler_code)], context);
        if !fast {
            m.translator = sim_engine::__private::without_fast_path().expect("a translator");
        }
        m
    };
    let slow = everywhere(|| build(false));
    same(&slow, &everywhere(|| build(true)), "slow and fast");
    let m = halts(slow, CODE + 2);
    assert_eq!(saved(&m, MSP - 0x48), frame_words());
    assert_eq!((m.state().fp.s(), m.state().fp.fpscr()), (words(), FPSCR));
}

/// A loop of saves and returns that load the context, by blocks and by cut runs: once warm, neither allocates
/// (coding-guidelines.md, "Runtime hygiene").
#[test]
fn a_steady_state_of_saves_and_loads_allocates_nothing() {
    let handler_code = [&VMOV[..], &[BX_LR]].concat();
    // SVC; B to it.
    let mut m = built(&[SVC, 0xE7FD], &[(SV_CALL, &handler_code)], context);
    let turns = |m: &mut Machine| {
        for step in [7, 1_000] {
            for _ in 0..40 {
                assert_eq!(m.run(step), CoreState::Running);
            }
        }
    };
    turns(&mut m);
    assert_eq!(sim_test_support::allocations(|| turns(&mut m)), 0);
}
