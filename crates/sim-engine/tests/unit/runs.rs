//! The run's interface (specs/architecture/exceptions.md, "The run"): a run takes a budget and gives the cycles it
//! spent and the core's state after it. An instruction that changes the core's state without an exception leaves by an
//! exit of its own and the run goes on; a sleeping core spends its budget and stays asleep; a stop ends the run at its
//! pc with the cycles it ran. Each cycle count is worked out by hand from the test's costs (main.rs, `cost`).

use sim::time::CycleCount;
use sim::{Budget, CoreState, Progress};
use sim_arch_armv8m::{Armv8m, ExecutionState, Stop};
use sim_engine::__private::stats;
use sim_engine::{Core, TrackedBus, Translator};

use crate::{ADDS_LOOP, B_SELF, CODE, HARD_FAULT, Memories, SV_CALL, TAKEN, VECTORS, clock, core};

/// The budget of `cycles` from the machine's start at the tests' clock.
fn budget(cycles: u64) -> Budget {
    Budget {
        clock: sim::time::CoreClock::new(clock()),
        first: sim::time::CycleAt::ZERO,
        cycles: CycleCount::new(cycles),
    }
}

/// The progress of a run that spent `cycles` and ended with the core `core`.
const fn progress(cycles: u64, core: CoreState<Stop>) -> Progress<Stop> {
    Progress {
        cycles: CycleCount::new(cycles),
        core,
    }
}

/// The run of `core` with a budget of `cycles` on `translator`.
fn run(
    translator: &mut Translator<Armv8m, Memories>,
    (core, bus): &mut (Core<Armv8m>, TrackedBus<Memories>),
    cycles: u64,
) -> Progress<Stop> {
    translator.run(core, bus, budget(cycles))
}

/// The pc, r0, and the execution state in the architecture's state of `core`, through the `testing` seam.
fn seen((core, _): &(Core<Armv8m>, TrackedBus<Memories>)) -> (u32, u32, u32) {
    let state = core.arch().state();
    (state.pc, state.r[0], state.execution_state)
}

/// The core of `program` with the event register set, as after `SEV`.
fn with_event(program: &[u16]) -> (Core<Armv8m>, TrackedBus<Memories>) {
    let mut core = core(program, &[]);
    core.0.arch_mut().state_mut().event = 1;
    core
}

/// Each instruction that changes the core's state without an exception, then `B .` (T2, §C2.4.19): the run goes on
/// past it to the budget's end, at the `B`, in an entry after the one its exit left. `MSR PRIMASK, r0` (T1, §C2.4.126),
/// `CPSIE i` (T1, §C2.4.43), `SEV` (T1, §C2.4.179), and `WFE` (T1, §C2.4.490) with the event register set, which
/// clears it and runs on [DDI0553 rB.z §B2.1 p.63-64]. Before this feature, the run ended after the instruction.
fn a_state_change_without_an_exception_goes_on_in_the_run(program: &[u16]) {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = with_event(program);
    let ran = run(&mut translator, &mut core, 1000);
    assert_eq!(ran.core, CoreState::Running);
    assert!(ran.cycles >= CycleCount::new(1000), "{ran:?}");
    let b = CODE + 2 * u32::try_from(program.len() - 1).expect("a short program");
    let running = u32::from(ExecutionState::Running);
    assert_eq!(seen(&core), (b, 0, running));
    assert!(stats(&translator).entries >= 2, "{:?}", stats(&translator));
}

sim_test_support::test_each!(a_state_change_without_an_exception_goes_on_in_the_run; [
    msr_primask = &[0xF380, 0x8810, B_SELF],
    cpsie = &[0xB662, B_SELF],
    sev = &[0xBF40, B_SELF],
    wfe_with_the_event_set = &[0xBF20, B_SELF],
]);

/// A core asleep after `WFI` (T1, §C2.4.491) [DDI0553 rB.z §B2.1.2 p.64], or `WFE` with the event register clear,
/// spends its whole budget, the run ending with the core running; a second run, also at its start, spends its budget and
/// runs no instruction: the `ADDS r0, #1` after it never runs, and no entry follows. A budget of 0 spends nothing.
fn a_sleeping_core_spends_its_budget_and_stays_asleep(sleep: u16) {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[sleep, 0x3001, B_SELF], &[]);
    let sleeping = (CODE + 2, 0, u32::from(ExecutionState::Sleeping));
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        progress(1000, CoreState::Running)
    );
    assert_eq!(seen(&core), sleeping);
    let entries = stats(&translator).entries;
    assert_eq!(
        run(&mut translator, &mut core, 500),
        progress(500, CoreState::Running)
    );
    assert_eq!(
        run(&mut translator, &mut core, 0),
        progress(0, CoreState::Running)
    );
    assert_eq!(seen(&core), sleeping);
    assert_eq!(stats(&translator).entries, entries);
}

sim_test_support::test_each!(a_sleeping_core_spends_its_budget_and_stays_asleep; [
    wfi = 0xBF30,
    wfe_with_the_event_clear = 0xBF20,
]);

/// A run that ends with the core running spent at least its budget, by the rest of its last instruction: `ADDS_LOOP`'s
/// iteration is `ADDS` 1, `B` 20 and its refill 100, so the first boundary at or after 1 000 is 9 * 121; a budget of 0
/// runs nothing.
#[test]
fn a_running_run_spent_at_least_its_budget() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&ADDS_LOOP, &[]);
    assert_eq!(
        run(&mut translator, &mut core, 0),
        progress(0, CoreState::Running)
    );
    assert_eq!(seen(&core).0, CODE);
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        progress(1089, CoreState::Running)
    );
    assert_eq!(seen(&core).1, 9);
    // The next run counts its own cycles from 0, from the boundary the last one reached.
    assert_eq!(
        run(&mut translator, &mut core, 100),
        progress(121, CoreState::Running)
    );
}

/// The stop of a run that ends where `code`, with the registers `regs`, stops: the architecture's stop, its pc, and the
/// cycles it ran.
fn stopped(code: &[u16], regs: &[(crate::Field, u32)]) -> Progress<Stop> {
    let mut translator = Translator::new().expect("the translator builds");
    run(&mut translator, &mut core(code, regs), 1000)
}

/// The progress of a run stopped at `pc` with `stop` after `cycles`.
const fn stop(cycles: u64, stop: Stop, pc: u32) -> Progress<Stop> {
    progress(cycles, CoreState::Stopped { stop, pc })
}

/// The handler of exception `n` of the tests' vector table, whose `BKPT` halts the run.
const fn handler(n: u32) -> u32 {
    crate::handler(VECTORS, n)
}

/// An exception is taken inside the run, and its handler's `BKPT` halts it (`TAKEN`, the entry 50 and the `BKPT` 40):
/// `MOVS r0, #1` 1, then `UDF` (T1, §C2.4.258), its cycles the exception's, 40, which escalates to `HardFault` with the
/// enables 0 of reset [DDI0553 rB.z §E2.1.117 p.1969-1970]; `SVC` (T1, §C2.4.242), 40, taken as `SVCall` from Thread
/// mode [DDI0553 rB.z §E2.1.38 p.1939].
#[test]
fn an_exception_is_taken_and_its_handler_runs_in_the_run() {
    assert_eq!(
        stopped(&[0x2001, 0xDE00], &[]),
        stop(41 + TAKEN, Stop::Halted, handler(HARD_FAULT))
    );
    assert_eq!(
        stopped(&[0xDF00, B_SELF], &[]),
        stop(40 + TAKEN, Stop::Halted, handler(SV_CALL))
    );
}

/// An access that faults is charged nothing and taken: `MOVS r0, #1` 1, then `LDR r0, [r1]` (T1, §C2.4.78) from an
/// address outside every region, PRECISERR [DDI0553 rB.z §D1.2.7 p.1469], escalated to `HardFault`.
#[test]
fn an_access_fault_is_taken_charged_nothing() {
    let r1 = access!(r[1]);
    assert_eq!(
        stopped(&[0x2001, 0x6808, B_SELF], &[(r1, 0x1000_0000)]),
        stop(1 + TAKEN, Stop::Halted, handler(HARD_FAULT))
    );
}

/// A fetch that faults while translating, IBUSERR [DDI0553 rB.z §D1.2.7 p.1469], is taken: at a run's start, after
/// nothing ran; and after `BX r1` (T1, §C2.4.29), 20 and its refill 100, at the indirect exit's miss.
#[test]
fn a_fetch_fault_while_translating_is_taken() {
    let unmapped = 0x1000_0000;
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[B_SELF], &[]);
    core.0.arch_mut().state_mut().pc = unmapped;
    let hard_fault = handler(HARD_FAULT);
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        stop(TAKEN, Stop::Halted, hard_fault)
    );
    assert_eq!(core.0.arch().state().cfsr, 1 << 8);
    let r1 = access!(r[1]);
    assert_eq!(
        stopped(&[0x4708], &[(r1, unmapped | 1)]),
        stop(120 + TAKEN, Stop::Halted, hard_fault)
    );
}

/// `BKPT` (T1, §C2.4.25), its cycles charged, 40: without halting debug it raises `DebugMonitor`, which escalates to
/// `HardFault` with HFSR.DEBUGEVT [DDI0553 rB.z §B13.4.1 p.322, §E2.1.195 p.2011], and the handler's own `BKPT`, a
/// `HardFault` that must escalate, locks the core up [DDI0553 rB.z §E2.1.78 p.1950 lines 43-44]: the entry 50, the
/// handler's `BKPT` 40; with halting debug enabled the core halts at it [DDI0553 rB.z §B13.4.4 p.334]. A second run
/// of a stopped core runs nothing.
#[test]
fn a_breakpoint_halts_at_its_address_or_raises_debugevt() {
    let debug = access!(halting_debug);
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[0xBE00], &[(debug, 0)]);
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        stop(40 + 50 + 40, Stop::Lockup, 0xEFFF_FFFE)
    );
    assert_eq!(core.0.arch().state().hfsr, 1 << 31);
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = crate::core(&[0x2001, 0xBE00], &[(debug, 1)]);
    let halted = stop(41, Stop::Halted, CODE + 2);
    assert_eq!(run(&mut translator, &mut core, 1000), halted);
    let entries = stats(&translator).entries;
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        stop(0, Stop::Halted, CODE + 2)
    );
    assert_eq!(stats(&translator).entries, entries);
}
