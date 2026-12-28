//! The author's tests of waking (specs/architecture/interrupts.md, "Waking"): what ends the sleep of `WFI` and of
//! `WFE`, by the clauses of DDI0553 rB.z §B2.1 p.63-64, under each mask and two at once, in Thread mode and in a
//! handler; the event register through an entry, a return, `SEV`, and a reset; and `SysTick`'s wrap, at whose cycle a
//! sleeping core wakes. An exception pends between two runs through the state's seam, or by the timer. Each scenario
//! runs whole and cut at every cycle, and ends alike. Every expected value is worked out by hand from the rule cited at
//! its test, never taken from a run of the code. The cycles are the test's cost classes: BKPT 3, an entry 12, a return
//! 10, BX 3, others 1.

use super::{BKPT, BX_LR, CODE, FLASH, MSP, Machine, SV_CALL, handler, machine};
use sim::memory::{Transfer, Width};
use sim::time::CycleCount;
use sim::{CoreState, Execution, Moved, Translate as _};
use sim_arch_armv8m::{Armv8m, Armv8mState, ExecutionState};

/// WFI, WFE, SEV, NOP, and MOVS r0, #9 (T1 [§C2.4.491 p.1436, §C2.4.490 p.1435, §C2.4.179 p.843]).
const WFI: u16 = 0xBF30;
const WFE: u16 = 0xBF20;
const SEV: u16 = 0xBF40;
const NOP: u16 = 0xBF00;
const MOVS_R0_9: u16 = 0x2009;
/// The exception numbers [§B3.9 p.80].
const PEND_SV: u32 = 14;
const SYS_TICK: u32 = 15;
/// The cycle at which a scenario ends, asleep where it doesn't halt before.
const END: u64 = 300;

/// The machine of `build`, run to cycle `at`, changed there by `seam`, and run on until it halts or to [`END`], by runs
/// of `step` cycles at most.
fn stepped(
    step: u64,
    build: &impl Fn() -> Machine,
    (at, seam): (u64, &impl Fn(&mut Armv8mState)),
) -> Machine {
    let mut m = build();
    while m.cycles < at {
        let left = at - m.cycles;
        assert_eq!(m.run(step.min(left)), CoreState::Running, "before the seam");
    }
    seam(m.state_mut());
    let mut end = CoreState::Running;
    while end == CoreState::Running && m.cycles < END {
        end = m.run(step.min(END - m.cycles));
    }
    m
}

/// The machine of `build` with `seam` at cycle `at`, whole and cut at every cycle, which end the same.
fn ended(build: impl Fn() -> Machine, at: u64, seam: impl Fn(&mut Armv8mState)) -> Machine {
    let whole = stepped(END, &build, (at, &seam));
    let cut = stepped(1, &build, (at, &seam));
    assert_eq!(cut.cycles, whole.cycles, "cut");
    assert_eq!(cut.state(), whole.state(), "cut");
    assert!(
        cut.bus.bus() == whole.bus.bus(),
        "the memory of the cut run"
    );
    whole
}

/// Whether the core sleeps.
fn asleep(m: &Machine) -> bool {
    m.state().execution_state == u32::from(ExecutionState::Sleeping)
}

// ---- the rule ----

/// What a pending exception does to a core asleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    /// It sleeps on.
    Sleeps,
    /// It wakes, and the exception is entered before the next instruction.
    Takes,
    /// It wakes and goes on at the next instruction, the exception pending.
    GoesOn,
}
use Then::{GoesOn, Sleeps, Takes};

/// What holds the exception, whose priority is 0x40: PRIMASK, BASEPRI, FAULTMASK, and the priority of an active
/// `SVCall` where the core sleeps in its handler.
type Holds = (u32, u32, u32, Option<u8>);

/// The state of `holds`, `PendSV`'s priority 0x40.
fn hold(s: &mut Armv8mState, (primask, basepri, faultmask, svcall): Holds) {
    (s.primask, s.basepri, s.faultmask) = (primask, basepri, faultmask);
    s.shpr[2] = 0x40 << 16;
    if let Some(priority) = svcall {
        s.shpr[1] = u32::from(priority) << 24;
        (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
    }
}

/// What `PendSV` pended does to a core that `wait` left asleep under `holds`; pended before `wait`, the same, but where
/// it is taken before it, which the caller knows by [`Takes`].
fn then(wait: u16, holds: Holds) -> Then {
    let build = || {
        let mut m = machine(&[wait, MOVS_R0_9, BKPT], &[]);
        hold(m.state_mut(), holds);
        m
    };
    let read = |m: &Machine| match (asleep(m), m.state().pc) {
        (true, pc) => {
            assert_eq!((pc, m.cycles), (CODE + 2, END));
            assert_eq!(m.state().pending, 1 << PEND_SV);
            Sleeps
        }
        (false, pc) if pc == handler(PEND_SV) => {
            assert_eq!((m.state().pending, m.state().r[0]), (0, 0));
            Takes
        }
        (false, pc) => {
            assert_eq!((pc, m.state().r[0]), (CODE + 4, 9));
            assert_eq!(m.state().pending, 1 << PEND_SV);
            GoesOn
        }
    };
    let pend = |s: &mut Armv8mState| s.pending |= 1 << PEND_SV;
    let m = ended(build, 20, pend);
    let then = read(&m);
    match then {
        // The entry with its frame's return address, the instruction after the wait, from the seam's cycle on.
        Takes => {
            assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2);
            assert_eq!(m.cycles, 20 + 12 + 3);
        }
        GoesOn => assert_eq!(m.cycles, 20 + 1 + 3),
        Sleeps => {}
    }
    if then != Takes {
        assert_eq!(read(&ended(build, 0, pend)), then, "pended before the wait");
    }
    then
}

/// `WFI` sleeps until an asynchronous exception that would preempt with PRIMASK 0 [RHRMJ §B2.1 p.64], and `WFE` until
/// one that would preempt under every mask as it is [RDCMH, RNNDK §B2.1 p.63]. An exception preempts with a lower value
/// than the execution priority [§B3.13 p.93], which is the lowest of BASEPRI, 0 under PRIMASK, -1 under FAULTMASK, and
/// the active handler's [§E2.1.128 p.1978-1979]. The rows: what holds the exception of 0x40, then `WFI`'s, then
/// `WFE`'s.
#[test]
fn a_wait_ends_by_the_execution_priority_and_wfi_s_without_primask() {
    let rows: [(Holds, Then, Then); 20] = [
        // In Thread mode, one mask.
        ((0, 0, 0, None), Takes, Takes),
        ((1, 0, 0, None), GoesOn, Sleeps),
        ((0, 0x60, 0, None), Takes, Takes),
        ((0, 0x40, 0, None), Sleeps, Sleeps),
        ((0, 0x20, 0, None), Sleeps, Sleeps),
        ((0, 0, 1, None), Sleeps, Sleeps),
        // Two masks.
        ((1, 0x60, 0, None), GoesOn, Sleeps),
        ((1, 0x40, 0, None), Sleeps, Sleeps),
        ((1, 0, 1, None), Sleeps, Sleeps),
        ((0, 0x60, 1, None), Sleeps, Sleeps),
        // In a handler of a lower, an equal, and a higher priority.
        ((0, 0, 0, Some(0x60)), Takes, Takes),
        ((0, 0, 0, Some(0x40)), Sleeps, Sleeps),
        ((0, 0, 0, Some(0x20)), Sleeps, Sleeps),
        // In a handler with a mask, and with two.
        ((1, 0, 0, Some(0x60)), GoesOn, Sleeps),
        ((1, 0, 0, Some(0x40)), Sleeps, Sleeps),
        ((0, 0x50, 0, Some(0x60)), Takes, Takes),
        ((0, 0x20, 0, Some(0x60)), Sleeps, Sleeps),
        ((0, 0, 1, Some(0x60)), Sleeps, Sleeps),
        ((1, 0x50, 0, Some(0x60)), GoesOn, Sleeps),
        ((1, 0x20, 0, Some(0x60)), Sleeps, Sleeps),
    ];
    for (holds, wfi, wfe) in rows {
        assert_eq!(then(WFI, holds), wfi, "WFI, {holds:x?}");
        assert_eq!(then(WFE, holds), wfe, "WFE, {holds:x?}");
    }
}

/// An exception that PRIMASK alone held is taken once CPSIE clears it, behind the `WFI` it ended.
#[test]
fn an_exception_that_ended_a_wfi_under_primask_is_taken_after_cpsie() {
    let build = || {
        // WFI; MOVS r0, #9; CPSIE i; NOP.
        let mut m = machine(&[WFI, MOVS_R0_9, 0xB662, NOP], &[]);
        m.state_mut().primask = 1;
        m
    };
    let m = ended(build, 20, |s| s.pending |= 1 << PEND_SV);
    assert_eq!((m.state().pc, m.state().r[0]), (handler(PEND_SV), 9));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 6);
}

/// A sleeping core with nothing pending sleeps through any budget: its cycles are spent and no instruction runs.
#[test]
fn a_core_with_nothing_to_wake_it_sleeps_on() {
    for wait in [WFI, WFE] {
        let m = ended(|| machine(&[wait, BKPT], &[]), 20, |_| {});
        assert!(asleep(&m));
        assert_eq!((m.state().pc, m.cycles), (CODE + 2, END));
    }
}

/// A line that rises while the core sleeps pends its interrupt, enabled, and wakes it [RHRMJ, RNNDK §B2.1 p.63-64;
/// RGYCN §B12.2 p.294]: exception 19 is entered at the boundary of the hand-over.
#[test]
fn a_line_that_rises_wakes_a_sleeping_core() {
    const LINE: u32 = 3;
    let run = |wait, step: u64| {
        let mut m = machine(&[wait, BKPT], &[]);
        m.set_word(FLASH + 4 * (16 + LINE), handler(16 + LINE) | 1);
        m.set_word(handler(16 + LINE), u32::from(BKPT));
        let bus = m.bus.bus().clone();
        let arch = m.core.arch_mut();
        *arch = arch.clone().with_interrupts(4).expect("a valid count");
        arch.reset(&bus, FLASH, true);
        arch.state_mut().enable_interrupts(0, 1 << LINE);
        while m.cycles < 20 {
            assert_eq!(m.run(step.min(20 - m.cycles)), CoreState::Running);
        }
        assert!(asleep(&m));
        m.core.arch_mut().input(LINE, Moved::Rose);
        while m.run(step) == CoreState::Running {}
        m
    };
    for wait in [WFI, WFE] {
        let (whole, cut) = (run(wait, END), run(wait, 1));
        assert_eq!((whole.state(), whole.cycles), (cut.state(), cut.cycles));
        assert_eq!(whole.state().pc, handler(16 + LINE));
        assert_eq!(whole.frame(MSP - 0x20)[6], CODE + 2);
        assert_eq!(whole.cycles, 20 + 12 + 3);
    }
}

// ---- the event register ----

/// The core once it sleeps or halts, no exception pended but `PendSV`, at cycle `at`, where it is given.
fn waited(code: &[u16], at: Option<u64>) -> Machine {
    let build = || machine(code, &[(PEND_SV, &[BX_LR])]);
    ended(build, at.unwrap_or(0), |s| {
        if at.is_some() {
            s.pending |= 1 << PEND_SV;
        }
    })
}

/// `SEV` sets the event register, and one `WFE` clears it and goes on [RHDXV §B2.1 p.63]: the second sleeps.
#[test]
fn a_wfe_after_sev_goes_on_once() {
    let m = waited(&[SEV, WFE, MOVS_R0_9, WFE, BKPT], None);
    assert!(asleep(&m));
    assert_eq!((m.state().pc, m.state().r[0]), (CODE + 8, 9));
    assert_eq!(m.state().event, 0);
}

/// An entry and a return set the event register [RBPBR §B2.1 p.63]: a `WFE` that an exception ended is followed by one
/// that goes on, and the third sleeps. `WFI` neither reads nor clears it: the `WFE` after a `WFI` that an exception
/// ended goes on too.
#[test]
fn a_wfe_after_an_exception_goes_on_once() {
    let m = waited(&[WFE, WFE, MOVS_R0_9, WFE, BKPT], Some(20));
    assert!(asleep(&m));
    assert_eq!((m.state().pc, m.state().r[0]), (CODE + 8, 9));
    let m = waited(&[WFI, WFE, MOVS_R0_9, WFE, BKPT], Some(20));
    assert!(asleep(&m));
    assert_eq!((m.state().pc, m.state().r[0]), (CODE + 8, 9));
}

/// The event register that a `SEV` set doesn't end a `WFI` [RHRMJ §B2.1 p.64].
#[test]
fn a_wfi_sleeps_with_the_event_register_set() {
    let m = waited(&[SEV, WFI, BKPT], None);
    assert!(asleep(&m));
    assert_eq!((m.state().pc, m.state().event), (CODE + 4, 1));
}

/// A reset clears the event register [RCXMT §B2.1 p.63]: the first `WFE` after it sleeps, also where the register was
/// set before; and a core that a reset finds asleep runs.
#[test]
fn a_wfe_after_a_reset_sleeps() {
    let build = || {
        let mut m = waited(&[WFE, BKPT], None);
        assert!(asleep(&m));
        m.state_mut().event = 1;
        let bus = m.bus.bus().clone();
        m.core.arch_mut().reset(&bus, FLASH, true);
        assert!(!asleep(&m));
        m.cycles = 0;
        m
    };
    let m = ended(build, 0, |_| {});
    assert!(asleep(&m));
    assert_eq!((m.state().pc, m.cycles), (CODE + 2, END));
}

// ---- SysTick ----

/// `SysTick` started at cycle 0 with the reload `reload` and `SYST_CSR` `csr` [§D1.2.241 p.1855].
fn start(s: &mut Armv8mState, reload: u32, csr: u32) {
    for (addr, value) in [(0xE000_E014, reload), (0xE000_E018, 0), (0xE000_E010, csr)] {
        let word = Transfer::new(addr, Width::W32).expect("an aligned word");
        Armv8m::write_own(s, word, value, CycleCount::ZERO).expect("a built register");
    }
}

/// A core asleep wakes at the cycle of `SysTick`'s wrap [§B11.1 p.291, RHRMJ, RNNDK]: with a reload of 99 at cycle 100,
/// where the entry starts. Under PRIMASK a `WFI` goes on there, and a `WFE` sleeps on.
#[test]
fn a_sleeping_core_wakes_at_systick_s_wrap() {
    let run = |wait, primask| {
        let build = || {
            let mut m = machine(&[wait, MOVS_R0_9, BKPT], &[]);
            start(m.state_mut(), 99, 0b111);
            m.state_mut().primask = primask;
            m
        };
        ended(build, 0, |_| {})
    };
    for wait in [WFI, WFE] {
        let m = run(wait, 0);
        assert_eq!(m.state().pc, handler(SYS_TICK));
        assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2);
        assert_eq!(m.cycles, 100 + 12 + 3);
    }
    let m = run(WFI, 1);
    assert_eq!((m.state().pc, m.cycles), (CODE + 4, 100 + 1 + 3));
    assert_eq!(m.state().pending, 1 << SYS_TICK);
    let m = run(WFE, 1);
    assert!(asleep(&m));
    assert_eq!(m.state().pending, 1 << SYS_TICK);
}

/// A wrap with TICKINT 0 pends nothing, and the core sleeps on through it.
#[test]
fn a_wrap_with_tickint_0_wakes_nothing() {
    let build = || {
        let mut m = machine(&[WFI, BKPT], &[]);
        start(m.state_mut(), 99, 0b101);
        m
    };
    let m = ended(build, 0, |_| {});
    assert!(asleep(&m));
    assert_eq!((m.state().pending, m.cycles), (0, END));
}

/// The kind of a sleep is its own instruction's: a `WFI` under PRIMASK goes on at a wrap also after a `WFE` slept. The
/// reload is 99: the tick at cycle 100 ends the `WFE`, and the wrap at 200 the `WFI`.
#[test]
fn a_wfi_after_a_wfe_s_sleep_wakes_as_a_wfi() {
    let build = || {
        // WFE; CPSID i; WFI; MOVS r0, #9; BKPT.
        let code = [WFE, 0xB672, WFI, MOVS_R0_9, BKPT];
        let mut m = machine(&code, &[(SYS_TICK, &[BX_LR])]);
        start(m.state_mut(), 99, 0b111);
        m
    };
    let m = ended(build, 0, |_| {});
    assert_eq!((m.state().pc, m.state().r[0]), (CODE + 8, 9));
    assert_eq!(m.cycles, 200 + 1 + 3);
}

/// Asked again with nothing in between, the architecture answers the same and changes nothing, on which a core's loop
/// relies that asks whether the core sleeps before its run does (`Translate::execution`): a core asleep by `WFI` and
/// by `WFE` and one that runs, with `PendSV` pending and not, under each mask; a halted core, and one locked up.
#[test]
fn asked_twice_the_architecture_answers_the_same_and_changes_nothing() {
    let twice = |m: &mut Machine| {
        let first = m.core.arch_mut().execution();
        let state = *m.state();
        let again = m.core.arch_mut().execution();
        assert_eq!((again, *m.state()), (first, state));
        first
    };
    let mut answers = Vec::new();
    for wait in [WFI, WFE, NOP] {
        for holds in [(0, 0, 0, None), (1, 0, 0, None), (0, 0x20, 0, None)] {
            for pending in [0, 1 << PEND_SV] {
                let mut m = machine(&[wait, MOVS_R0_9, BKPT], &[]);
                hold(m.state_mut(), holds);
                assert_eq!(m.run(1), CoreState::Running);
                m.state_mut().pending |= pending;
                answers.push(twice(&mut m) == Execution::Sleeping);
            }
        }
    }
    // `WFI` sleeps with nothing pending and under the BASEPRI, `WFE` under PRIMASK too, and `NOP` never.
    let wfi = [true, false, true, false, true, true];
    let wfe = [true, false, true, true, true, true];
    assert_eq!(answers, [wfi, wfe, [false; 6]].concat());
    for stop in [ExecutionState::Halted, ExecutionState::Lockup] {
        let mut m = machine(&[NOP], &[]);
        m.state_mut().execution_state = stop.into();
        assert!(matches!(twice(&mut m), Execution::Stopped(_)));
    }
}
