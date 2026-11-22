//! Background compilation with loop regions on, the production combination: the gated tests of
//! the parent module run without regions; here the counting loop forms its region at its second interpreted
//! execution (R = 2), and the region's job replaces the block's own, which is canceled, while the worker may already
//! hold it. Stale results are still dropped, results of an earlier code generation discarded, a result is installed
//! only at its entry's dispatch, and a breakpoint invalidates the region. Free-running workers at K = 1 change no
//! result. A hang ends at the runner's test timeout (`.config/nextest.toml`, 10 s), as in the parent module.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use super::regions::{FUNC, INNER, LATCH, Loops, OUTER, RETURN};
use super::{Counter, LOOP, built, layout, once, returns_zero, run, wait_result};
use crate::hybrid::{CompileFn, Job};
use crate::runtime::{Compiler, RegionKind, Runtime};
use crate::{Engine, EngineConfig, Exit};

/// A production engine (K = 1, one free-running worker, regions on) with RAM at the loop, whose worker compiles a
/// job with `compile` only when the returned gate lets one through (one `send` per job), or once the gate is
/// dropped. A job canceled while it waits passes without a `send`: a region cancels its entry's block job, which the
/// worker may or may not have taken by then (a race), so only the jobs that stay live take the test's sends. A send
/// received for a job canceled meanwhile is kept for the next job (one worker).
fn gated(mut compile: CompileFn) -> (Engine<u32, (), (), [u32; 2]>, mpsc::Sender<()>) {
    let (gate, held) = mpsc::channel::<()>();
    crate::testing::reset();
    let mut jit = Engine::new(
        sim_types::LayoutOf::fit(layout()).unwrap(),
        EngineConfig::production(),
        crate::testing::no_hooks(),
    );
    jit.add_region(LOOP, 0x1000, RegionKind::Ram).unwrap();
    let mut spare = 0_u32;
    jit.set_compile_fn(once(Box::new(move |job: &Job| {
        // A job the worker compiles is taken or canceled, so `settled` is canceled here. The cancellation, made
        // in a run, comes before the test's next send: a send received is checked against it.
        loop {
            if job.settled() {
                break;
            }
            if spare > 0 {
                spare -= 1;
                break;
            }
            match held.recv_timeout(Duration::from_millis(1)) {
                Ok(()) => spare += 1,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        compile(job)
    })));
    (jit, gate)
}

/// [`gated`] with a result the tests never run.
fn gated_zero() -> (Engine<u32, (), (), [u32; 2]>, mpsc::Sender<()>) {
    let rt = Runtime::new();
    let mut compiler: Compiler = rt.compiler();
    let func = returns_zero(&rt);
    gated(Box::new(move |_| built(&mut compiler, &func)))
}

/// [`gated`] with the engine's own compilation.
fn gated_own() -> (Engine<u32, (), (), [u32; 2]>, mpsc::Sender<()>) {
    let own = Engine::<u32, (), (), [u32; 2]>::new(
        sim_types::LayoutOf::fit(layout()).unwrap(),
        EngineConfig::production(),
        crate::testing::no_hooks(),
    )
    .own_compile_fn();
    gated(own)
}

/// Budget 2 executes the loop block twice (a third dispatch ends at the budget; refused, it is no execution): its
/// second execution forms the self-loop's region, whose job waits at the gate.
fn formed(jit: &mut Engine<u32, (), (), [u32; 2]>, env: &mut Counter) {
    run(jit, env, 2);
    assert_eq!(jit.regions(), [(vec![LOOP], false)]);
}

/// A region invalidated after its code was compiled is not installed; its retranslation is interpreted again.
#[test]
fn results_of_invalidated_regions_are_not_installed() {
    let (mut jit, gate) = gated_zero();
    let mut env = Counter([0, 1000]);
    formed(&mut jit, &mut env);
    gate.send(()).unwrap();
    wait_result(&jit, 0);
    assert!(jit.write_memory(LOOP, &[0; 4]));
    // The invalidation dropped the region and its result.
    assert!(!jit.compile_waits(0));
    assert_eq!(jit.regions(), []);
    let before = crate::testing::tally().interpreted;
    run(&mut jit, &mut env, 3);
    let s = crate::testing::tally();
    assert!(s.interpreted >= before + 3, "{} {before}", s.interpreted);
    assert_eq!((jit.is_compiled(0), jit.is_compiled(1)), (false, false));
    assert_eq!((s.translations, env.0[0]), (2, 5));
    drop(gate);
}

/// After a code reset, a region compiled for the earlier code generation is not installed.
#[test]
fn regions_of_an_earlier_code_generation_are_not_installed() {
    let (mut jit, gate) = gated_zero();
    let mut env = Counter([0, 1000]);
    formed(&mut jit, &mut env);
    gate.send(()).unwrap();
    wait_result(&jit, 0);
    jit.flush();
    let before = crate::testing::tally().interpreted;
    // The new generation's jobs wait at the gate: code for block 0 could only be the earlier region's.
    run(&mut jit, &mut env, 3);
    let s = crate::testing::tally();
    assert!(s.interpreted >= before + 3, "{} {before}", s.interpreted);
    assert!(!jit.is_compiled(0));
    assert_eq!((s.translations, env.0[0]), (2, 5));
    drop(gate);
}

/// A region's result is installed at its entry's dispatch; the result of a block that is not dispatched again
/// is not installed.
#[test]
fn a_region_is_installed_at_its_entry_and_a_block_not_dispatched_again_is_not() {
    let (mut jit, gate) = gated_own();
    let mut env = Counter([0, 3]);
    // The loop (block 0) runs three times and forms its region, then the block after it (block 1) once and traps:
    // two live jobs, the region's and block 1's.
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Trap(sim_ir::TrapId(1)));
    gate.send(()).unwrap();
    gate.send(()).unwrap();
    wait_result(&jit, 0);
    wait_result(&jit, 1);
    env.0 = [10, 1000];
    assert_eq!(run(&mut jit, &mut env, 2), Exit::Budget);
    assert_eq!(
        (jit.is_compiled(0), jit.is_compiled(1), jit.compile_waits(1)),
        (true, false, true)
    );
    assert_eq!(jit.regions(), [(vec![LOOP], true)]);
    assert_eq!(env.0[0], 12);
}

/// A breakpoint set on the entry of a region whose compilation finished invalidates the region (its job and
/// cell with it): a run from there stops before it at once (debug.md "Breakpoints"). Once the breakpoint is removed,
/// the block is translated again, runs and forms its region again.
#[test]
fn a_breakpoint_invalidates_a_compiled_region() {
    let (mut jit, gate) = gated_own();
    let mut env = Counter([0, 1000]);
    formed(&mut jit, &mut env);
    gate.send(()).unwrap();
    wait_result(&jit, 0);
    jit.set_breakpoint(LOOP, true);
    assert_eq!(jit.regions(), []);
    let r = jit.run(LOOP, &mut env, 100).unwrap();
    assert_eq!((r.exit, r.pc, env.0[0]), (Exit::Breakpoint, LOOP, 2));
    let translations = crate::testing::tally().translations;
    jit.set_breakpoint(LOOP, false);
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Budget);
    assert!(
        crate::testing::tally().translations > translations,
        "translated again"
    );
    assert_eq!(env.0[0], 102);
    assert_eq!(jit.regions(), [(vec![LOOP], false)]);
    drop(gate);
}

/// One whole run of `program` from [`OUTER`]: its exit, PC, cycles and registers.
fn whole(
    jit: &mut Engine<u32, (), (), [u32; 2]>,
    program: fn() -> Loops,
) -> (Exit<u32>, u32, u64, [u32; 2]) {
    let mut env = program();
    let r = jit.run(OUTER, &mut env, 1 << 20).unwrap();
    (r.exit, r.pc, r.cycles, env.regs)
}

/// With the production compiler (K = 1, one free-running worker, regions on), every whole run of a loop ends as
/// the interpreter's, until a run interprets nothing (every dispatched block has its code). The loop's region is
/// then installed, unless its header's own code came first (a missed header, a race the worker may win).
#[test]
fn free_running_workers_with_regions_change_no_result() {
    /// A program and its region's blocks (the entry first).
    type Case = (fn() -> Loops, &'static [u32]);
    let cases: [Case; 4] = [
        (Loops::nested, &[INNER]),
        (Loops::pair, &[OUTER, LATCH]),
        (Loops::call, &[OUTER, FUNC, RETURN]),
        (Loops::rotated, &[LATCH, INNER]),
    ];
    for (program, pcs) in cases {
        let mut reference = Engine::new(
            sim_types::LayoutOf::fit(layout()).unwrap(),
            EngineConfig::interpret_only(),
            crate::testing::no_hooks(),
        );
        reference.add_region(LOOP, 0x1000, RegionKind::Ram).unwrap();
        let expected = whole(&mut reference, program);
        crate::testing::reset();
        let mut jit = Engine::new(
            sim_types::LayoutOf::fit(layout()).unwrap(),
            EngineConfig::production(),
            crate::testing::no_hooks(),
        );
        jit.add_region(LOOP, 0x1000, RegionKind::Ram).unwrap();
        loop {
            let before = crate::testing::tally().interpreted;
            assert_eq!(whole(&mut jit, program), expected, "{pcs:x?}");
            if crate::testing::tally().interpreted == before {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let regions = jit.regions();
        let missed = crate::testing::tally().loop_regions[20];
        assert!(
            regions == [(pcs.to_vec(), true)] || (regions.is_empty() && missed > 0),
            "{pcs:x?}: {regions:x?}, {missed} missed"
        );
    }
}
