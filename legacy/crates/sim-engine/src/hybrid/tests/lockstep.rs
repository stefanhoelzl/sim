//! Lockstep (execution.md "Lockstep"): jobs are scheduled on a virtual serial worker at the threshold and released to the
//! pool on demand, at the first dispatch of their own block from the scheduled dispatch on; the main thread waits
//! for the worker, and a worker that died ends the wait. The engine tests assert exact install dispatches, with
//! no sleeps: guest time is the clock. Every test block costs one cycle, so unchained dispatch n starts at guest
//! time n - 1.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sim_ir::TrapId;

use super::{
    Counter, EXIT, LOOP, built, engine, execution, job, locked, needs_relocation, once, run,
    wait_taken,
};
use crate::hybrid::{
    Background, CANCELED, Compile, DONE, Job, NOT_SCHEDULED, Pool, QUEUED, Upgrade, VirtualWorker,
    lock,
};
use crate::runtime::{Compiler, Runtime};
use crate::{EngineConfig, Exit, JitError};

/// A background compiler in lockstep with a pool without threads (it only queues what it is asked to) and a
/// virtual worker of `latency` guest cycles per job.
fn lockstep_only(k: u32, latency: u32) -> Background {
    Background {
        threshold: std::num::NonZeroU32::new(k).unwrap(),
        compile: Compile::Pool(Pool::spawn(0, || {
            panic!("a pool without threads needs no function")
        })),
        lockstep: Some(VirtualWorker {
            latency,
            free: std::cell::Cell::new(0),
        }),
        observer: crate::hybrid::Observer::default(),
        started: std::cell::Cell::new(0),
        elapsed: std::cell::Cell::new(0),
        start: std::cell::Cell::new(0),
        entered: std::cell::Cell::new(0),
        suffix: std::cell::Cell::new(None),
    }
}

/// The number of jobs queued in the pool of `background`.
fn queued(background: &Background) -> usize {
    let Compile::Pool(pool) = &background.compile else {
        panic!("not a pool");
    };
    lock(&pool.shared.queue).heap.len()
}

/// At the threshold a job is scheduled one latency after the virtual worker is free (or after the clock, if the
/// worker is idle): a backlog delays later jobs. Nothing is queued, later counts change nothing.
#[test]
fn jobs_are_scheduled_on_one_serial_virtual_worker_and_not_queued() {
    let background = lockstep_only(2, 10);
    let [first, second, idle, other] = [0, 1, 2, 3].map(|index| Upgrade::new(job(index)));
    // Below the threshold: not scheduled.
    background.promote(1, &first, 5);
    assert_eq!(first.ready_at.get(), NOT_SCHEDULED);
    // The worker is idle: ready one latency after the clock; the next job waits for the worker.
    background.promote(2, &first, 5);
    background.promote(2, &second, 6);
    assert_eq!((first.ready_at.get(), second.ready_at.get()), (15, 25));
    // An idle worker again (the clock passed its backlog).
    background.promote(2, &idle, 100);
    assert_eq!(idle.ready_at.get(), 110);
    // Counts above the threshold (powers of two included) neither move nor re-schedule it.
    for count in 3..=64 {
        background.promote(count, &first, 500);
    }
    assert_eq!(first.ready_at.get(), 15);
    // The next job still follows the last one scheduled.
    background.promote(2, &other, 0);
    assert_eq!(other.ready_at.get(), 120);
    assert_eq!(queued(&background), 0);
}

/// A scheduled block has work from its dispatch on; an unscheduled one only when its job is ready.
#[test]
fn a_block_has_work_from_its_scheduled_dispatch_on() {
    let background = lockstep_only(1, 4);
    let upgrade = Upgrade::new(job(0));
    assert!(!upgrade.due(u64::MAX - 1));
    background.promote(1, &upgrade, 10);
    assert_eq!(
        [13, 14, 15].map(|clock| upgrade.due(clock)),
        [false, true, true]
    );
    // The release takes the schedule, once.
    assert!(upgrade.take_schedule());
    assert!(!upgrade.take_schedule());
    assert!(!upgrade.due(u64::MAX - 1));
    // A ready job has work at any dispatch.
    upgrade.job.make_due();
    assert!(upgrade.due(0));
}

/// Lockstep needs workers: with none, the main thread compiles at the next dispatch as without lockstep.
#[test]
fn lockstep_is_ignored_without_workers() {
    let rt = Runtime::new();
    let mut compiler: Compiler = rt.compiler();
    let func = needs_relocation(&rt);
    let compile = Box::new(move |_: &Job| built(&mut compiler, &func));
    let one = std::num::NonZeroU32::MIN;
    let background = Background::start(one, 0, Some(5), once(compile));
    assert!(background.lockstep.is_none());
    let upgrade = Upgrade::new(job(0));
    background.promote(1, &upgrade, 0);
    assert_eq!(upgrade.ready_at.get(), NOT_SCHEDULED);
    assert!(upgrade.job.ready());
    let with_pool = Background::start(one, 1, Some(5), || Box::new(|_| panic!("never compiles")));
    assert_eq!(with_pool.lockstep.map(|w| w.latency), Some(5));
    let without = Background::start(one, 1, None, || Box::new(|_| panic!("never compiles")));
    assert!(without.lockstep.is_none());
}

/// Runs the counting loop to `limit` in one run (it ends in the trap of the block after the loop); the state.
fn run_loop(jit: &mut crate::Engine<u32, (), (), [u32; 2]>, limit: u32) -> [u32; 2] {
    let mut env = Counter([0, limit]);
    assert_eq!(run(jit, &mut env, 100_000), Exit::Trap(TrapId(1)));
    env.0
}

/// The loop executes interpreted until the dispatch at which the virtual worker has finished it: K executions
/// (one cycle of guest time per execution of the one-block loop), then L more dispatches from the
/// K-th (at least one: the install happens at a later dispatch). The dispatch after that installs the block, which
/// then loops in generated code; the block after the loop is interpreted once.
#[test]
fn a_block_is_installed_at_the_dispatch_the_virtual_worker_finishes_it() {
    // (K, L, executions of the loop block before its install)
    let table = [
        (1, 0, 1),
        (1, 1, 1),
        (1, 3, 3),
        (3, 0, 3),
        (3, 1, 3),
        (3, 2, 4),
        (2, 5, 6),
    ];
    for (k, latency, interpreted) in table {
        let mut jit = engine(locked(k, 1, latency));
        let state = run_loop(&mut jit, 50);
        let s = crate::testing::tally();
        assert_eq!(
            (s.interpreted, jit.is_compiled(0), state),
            (interpreted + 1, true, [50, 50]),
            "K = {k}, L = {latency}"
        );
        // The install is the only compilation, and it was not asked for before the dispatch.
        assert_eq!(s.translations, 2, "K = {k}, L = {latency}");
        assert_eq!(jit.compile_jobs(), 1, "K = {k}, L = {latency}");
    }
}

/// While the virtual worker is busy the block stays interpreted, across runs; the install comes at the dispatch the
/// schedule names, whatever the real worker's speed.
#[test]
fn a_block_stays_interpreted_while_the_virtual_worker_is_busy() {
    let mut jit = engine(locked(1, 1, 100));
    // 50 loop executions and the exit block: dispatches 1..=51 (guest time 0..=50), the block is scheduled for
    // time 100 (dispatch 101).
    assert_eq!(run_loop(&mut jit, 50), [50, 50]);
    assert_eq!(
        (crate::testing::tally().interpreted, jit.is_compiled(0)),
        (51, false)
    );
    // The second run's loop dispatches are 52..=101: the last one installs the block.
    assert_eq!(run_loop(&mut jit, 50), [50, 50]);
    assert_eq!(
        (crate::testing::tally().interpreted, jit.is_compiled(0)),
        (101, true)
    );
}

/// The clock is guest time, not the dispatch count: blocks that chain (one dispatch for many executions) move it
/// as far as the same blocks dispatched one by one, so a job installs at the same guest time with or without
/// chaining.
#[test]
fn chained_blocks_advance_the_clock_like_dispatched_ones() {
    let observe = |chain: bool| {
        let mut jit = engine(locked(1, 1, 100).with_chain(chain));
        let mut seen = Vec::new();
        // Run 1 (time 0..2): the loop is scheduled for 100, the exit block behind it for 200. Run 2 (2..153)
        // interprets the loop at 2..=99 and installs it at 100; it then runs compiled (chained to itself, with
        // chaining: one dispatch). The exit block runs interpreted at 152 (run 2) and 154 (run 3), before 200;
        // run 4 (155..206) dispatches it at 205: installed.
        for limit in [1, 150, 1, 50] {
            assert_eq!(run_loop(&mut jit, limit), [limit, limit]);
            let s = crate::testing::tally();
            seen.push((s.interpreted, jit.is_compiled(0), jit.is_compiled(1)));
        }
        (seen, crate::testing::tally().blocks)
    };
    let (chained, chained_dispatches) = observe(true);
    let (dispatched, all_dispatches) = observe(false);
    assert_eq!(
        chained,
        [
            (2, false, false),
            (101, true, false),
            (102, true, false),
            (102, true, true)
        ]
    );
    assert_eq!(chained, dispatched);
    // Chaining did save dispatches: with the dispatch count as the clock the two would differ.
    assert!(chained_dispatches < all_dispatches);
}

/// One virtual worker: a second block that reaches its threshold while the first is scheduled waits behind it,
/// and the job installs at its own block's first dispatch from then on, not before.
#[test]
fn a_backlog_delays_later_blocks() {
    let mut jit = engine(locked(1, 1, 10));
    // Run r has two dispatches: the loop block (2r - 1) and the block after it (2r). The loop block reaches its
    // threshold at dispatch 1 and is scheduled for 11, the other at dispatch 2 and, behind the first, for 21.
    let mut compiled = Vec::new();
    for r in 1..=11 {
        assert_eq!(run_loop(&mut jit, 1), [1, 1]);
        compiled.push((r, jit.is_compiled(0), jit.is_compiled(1)));
        if jit.is_compiled(1) {
            break;
        }
    }
    let first = compiled.iter().find(|c| c.1).map(|c| c.0);
    let second = compiled.iter().find(|c| c.2).map(|c| c.0);
    // Dispatch 11 is the loop block's in run 6; dispatch 21 is the loop block's again and the other block, whose
    // dispatches are even, installs at 22: run 11. Without the backlog it would install at dispatch 12 (run 6).
    assert_eq!((first, second), (Some(6), Some(11)));
    assert_eq!(crate::testing::tally().blocks, 22);
}

/// A compile function that counts its calls and fails with a code generation error: the run that releases a job
/// fails, and the count says which jobs the worker was given.
fn counting_engine(latency: u32) -> (crate::Engine<u32, (), (), [u32; 2]>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let rt = Runtime::new();
    let mut compiler: Compiler = rt.compiler();
    let func = needs_relocation(&rt);
    let mut jit = engine(locked(1, 1, latency));
    jit.set_compile_fn(once(Box::new(move |_| {
        counter.fetch_add(1, Ordering::Relaxed);
        built(&mut compiler, &func)
    })));
    (jit, calls)
}

/// The worker compiles exactly the jobs that get installed: a block that reached its threshold and is not
/// dispatched again is never released.
#[test]
fn only_a_redispatched_block_is_released_to_the_worker() {
    let (mut jit, calls) = counting_engine(2);
    let mut env = Counter([0, 1]);
    // Dispatches 1 (the loop block) and 2 (the block after it): both reach their threshold, scheduled for 3 and 5.
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Trap(TrapId(1)));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert_eq!(jit.compile_jobs(), 0);
    // Dispatch 3 is the loop block's: released, compiled (the compile function fails), and the run reports it.
    env.0 = [0, 1];
    let e = jit.run(LOOP, &mut env, 100).unwrap_err();
    assert!(matches!(e, JitError::Codegen(_)), "{e}");
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(jit.compile_jobs(), 1);
    assert_eq!(crate::testing::tally().blocks, 3);
}

/// A run that fails still moves guest time on by the cycles it ran: the next job is released at the time its
/// schedule names, not later.
#[test]
fn a_failed_run_moves_the_clock_on() {
    let (mut jit, _) = counting_engine(5);
    // Run 1 (time 0..2): the loop block is scheduled for 5, the block after it for 10.
    assert_eq!(run_loop(&mut jit, 1), [1, 1]);
    // Run 2 interprets the loop at 2, 3 and 4 and fails at 5, where it releases the loop's job (3 cycles).
    let mut env = Counter([0, 10]);
    let e = jit.run(LOOP, &mut env, 100).unwrap_err();
    assert!(matches!(e, JitError::Codegen(_)), "{e}");
    assert_eq!(env.0[0], 3);
    // The block after the loop alone, one cycle a run: interpreted at 5..=9, released (and failing) at 10.
    let exit_runs = (0..10)
        .take_while(|_| jit.run(EXIT, &mut env, 100).is_ok())
        .count();
    assert_eq!(exit_runs, 5);
}

/// A panic of the worker while the main thread waits for the job is reported by that dispatch, at every later one
/// too (no hang, no silent fallback to interpreting).
#[test]
fn a_worker_that_dies_while_awaited_is_reported() {
    let mut jit = engine(locked(1, 1, 1));
    jit.set_compile_fn(once(Box::new(|_| panic!("lowering bug"))));
    let mut env = Counter([0, 1000]);
    // Dispatch 1 interprets and schedules the job for dispatch 2, which releases it and waits.
    let first = jit.run(LOOP, &mut env, 100).unwrap_err();
    assert_eq!(crate::testing::tally().blocks, 2);
    let again = jit.run(LOOP, &mut env, 100).unwrap_err();
    for e in [first, again] {
        assert!(matches!(e, JitError::CompileWorker(_)), "{e}");
        assert_eq!(e.to_string(), "the compile worker failed: lowering bug");
    }
}

/// The wait ends when the job was never taken: the only worker dies on another job.
#[test]
fn a_worker_that_dies_wakes_the_wait_for_a_job_it_never_took() {
    let (permit, permits) = mpsc::channel::<()>();
    let pool = Pool::spawn(
        1,
        once(Box::new(move |_| {
            permits.recv().unwrap();
            panic!("boom")
        })),
    );
    let (first, second) = (job(0), job(1));
    pool.push(1, &first);
    wait_taken(&first);
    pool.push(1, &second);
    std::thread::scope(|s| {
        let waiter = s.spawn(|| pool.wait_settled(&second));
        // Whether the waiter waits already or not yet, the death must reach it.
        std::thread::sleep(Duration::from_millis(20));
        permit.send(()).unwrap();
        let e = waiter.join().unwrap().unwrap_err();
        assert_eq!(e.to_string(), "the compile worker failed: boom");
    });
    assert_eq!(second.state.load(Ordering::Relaxed), QUEUED);
    // A pool that is dead already: the wait ends at once.
    let third = job(2);
    pool.push(1, &third);
    assert!(pool.wait_settled(&third).is_err());
}

/// A pool whose worker compiles a job when a permit comes, and the permits.
fn permit_pool() -> (Pool, mpsc::Sender<()>, Arc<Mutex<Vec<u32>>>) {
    super::gated()
}

/// The wait ends when the job is done, and when it was canceled while the worker compiled it (the worker then
/// leaves no result); a job that is settled already needs no wait.
#[test]
fn the_wait_ends_when_the_job_is_done_or_canceled() {
    let (pool, permit, _seen) = permit_pool();
    let (done, canceled, settled) = (job(0), job(1), job(2));
    for (j, cancel) in [(&done, false), (&canceled, true)] {
        pool.push(1, j);
        wait_taken(j);
        std::thread::scope(|s| {
            let waiter = s.spawn(|| pool.wait_settled(j));
            std::thread::sleep(Duration::from_millis(20));
            if cancel {
                j.cancel();
            }
            permit.send(()).unwrap();
            waiter.join().unwrap().unwrap();
        });
    }
    assert_eq!(done.state.load(Ordering::Relaxed), DONE);
    assert_eq!(canceled.state.load(Ordering::Relaxed), CANCELED);
    assert!(done.take_result().is_some() && canceled.take_result().is_none());
    settled.cancel();
    pool.wait_settled(&settled).unwrap();
}

/// The modes without workers (main-thread compile, compile first, interpret only) have no lockstep (the type has
/// none to give them): they compile or interpret as described.
#[test]
fn the_modes_without_workers_run_without_lockstep() {
    // (mode, interpreted executions of the run, whether the loop block runs generated code afterwards, jobs the
    // background compiler began)
    let table = [
        // The main thread compiles the loop block at its second dispatch; the exit block is interpreted.
        (execution(1, 0), 2, true, 1),
        (EngineConfig::compile_first(), 0, true, 0),
        // Nothing is compiled: the 50 loop executions and the exit block.
        (EngineConfig::interpret_only(), 51, false, 0),
    ];
    for (execution, interpreted, compiled, compiles) in table {
        let mut jit = engine(execution);
        assert_eq!(run_loop(&mut jit, 50), [50, 50]);
        assert_eq!(
            (
                crate::testing::tally().interpreted,
                jit.is_compiled(0),
                jit.compile_jobs()
            ),
            (interpreted, compiled, compiles),
            "{execution:?}"
        );
    }
}

/// Lockstep gives the guest the same behavior as compile-first, whatever K and L, and the same counters in every
/// run (the tier-dependent ones too).
#[test]
fn lockstep_runs_are_equivalent_to_compile_first_and_repeatable() {
    let reference = {
        let mut jit = engine(EngineConfig::compile_first());
        run_loop(&mut jit, 1000)
    };
    for (k, latency) in [(1, 0), (1, 1), (1, 7), (3, 2), (5, 1024)] {
        let observe = || {
            let mut jit = engine(locked(k, 1, latency));
            let mut states = Vec::new();
            for limit in [1000, 3, 1000, 1] {
                states.push(run_loop(&mut jit, limit));
            }
            let s = crate::testing::tally();
            (states, s.interpreted, s.translations, s.blocks)
        };
        let (first, again) = (observe(), observe());
        assert_eq!(first, again, "K = {k}, L = {latency}");
        assert_eq!(first.0[0], reference, "K = {k}, L = {latency}");
    }
}

/// The job of a loop region of n blocks, `Arc::clone`s of the unit of `upgrade`'s job.
fn region_of(upgrade: &Upgrade, n: usize) -> Arc<Job> {
    let unit = &upgrade.job.unit;
    let rest = std::iter::repeat_with(|| Arc::clone(unit)).take(n - 1);
    Arc::new(Job::region(
        Arc::clone(unit),
        rest.collect(),
        Box::default(),
    ))
}

/// Loop regions: a region job adopted by its entry replaces the entry's own job, which is canceled, and is
/// scheduled at once, for the latency times its blocks; the entry's threshold later keeps that schedule.
#[test]
fn an_adopted_region_is_scheduled_for_its_blocks_and_keeps_its_schedule() {
    let background = lockstep_only(3, 10);
    let mut entry = Upgrade::new(job(0));
    let own = Arc::clone(&entry.job);
    let region = region_of(&entry, 3);
    background.adopt(&mut entry, Arc::clone(&region), 5);
    assert_eq!(own.state.load(Ordering::Relaxed), CANCELED);
    assert!(Arc::ptr_eq(&entry.job, &region));
    assert_eq!(entry.ready_at.get(), 35);
    background.promote(3, &entry, 7);
    assert_eq!(entry.ready_at.get(), 35);
    // A single job follows the region on the serial worker.
    let next = Upgrade::new(job(1));
    background.promote(3, &next, 8);
    assert_eq!(next.ready_at.get(), 45);
}

/// Without lockstep an adopted region job is queued at once: pushed to the pool, or due on the main thread.
#[test]
fn an_adopted_region_is_queued_at_once() {
    let pool = super::queue_only(1000);
    let mut entry = Upgrade::new(job(0));
    let region = region_of(&entry, 2);
    pool.adopt(&mut entry, region, 5);
    assert_eq!(queued(&pool), 1);
    let main = Background::start(std::num::NonZeroU32::new(1000).unwrap(), 0, None, || {
        Box::new(|_: &Job| panic!("nothing is compiled"))
    });
    let mut entry = Upgrade::new(job(0));
    let region = region_of(&entry, 2);
    main.adopt(&mut entry, region, 5);
    assert!(entry.job.ready());
}

/// The owner's guest time (the machine's core cycles, sleep included) replaces the engine's count between runs: time
/// that passes outside the engine's runs moves the virtual worker on. Without lockstep there is no worker.
#[test]
fn the_owners_guest_time_moves_the_virtual_worker_on() {
    let mut plain = engine(EngineConfig::compile_first());
    plain.set_guest_time(500);
    assert_eq!(plain.lockstep_idle_at(), 0);
    let mut jit = engine(locked(1, 1, 100));
    assert_eq!(jit.lockstep_idle_at(), 0);
    // Run 1 (time 0..2): the loop block is scheduled for 100, the block after it for 200.
    assert_eq!(run_loop(&mut jit, 1), [1, 1]);
    assert_eq!(jit.lockstep_idle_at(), 200);
    // The core slept until 150: the loop installs at its dispatch, the block after it (at 151) waits.
    jit.set_guest_time(150);
    assert_eq!(run_loop(&mut jit, 1), [1, 1]);
    assert_eq!((jit.is_compiled(0), jit.is_compiled(1)), (true, false));
    // Until 300: the block after the loop installs too.
    jit.set_guest_time(300);
    assert_eq!(run_loop(&mut jit, 1), [1, 1]);
    assert!(jit.is_compiled(1));
    assert_eq!(jit.lockstep_idle_at(), 200);
}

/// Runs the counting loop to `limit` in runs of `budget` cycles each (every test block costs one, so every run but
/// the last ends at a block boundary with the next block refused for lack of budget); what the virtual worker and
/// the compiler did.
fn split_loop(k: u32, latency: u32, limit: u32, budget: i64) -> (u64, u64, bool, bool) {
    let mut jit = engine(locked(k, 1, latency));
    let mut env = Counter([0, limit]);
    let mut pc = LOOP;
    loop {
        let r = jit.run(pc, &mut env, budget).unwrap();
        match r.exit {
            Exit::Budget => pc = r.pc,
            exit => {
                assert_eq!(exit, Exit::Trap(TrapId(1)));
                break;
            }
        }
    }
    assert_eq!(env.0, [limit, limit]);
    let worker = (jit.lockstep_idle_at(), jit.compile_jobs());
    (worker.0, worker.1, jit.is_compiled(0), jit.is_compiled(1))
}

/// A run split anywhere installs exactly as one run: a block refused at a run's end without budget did not
/// execute, so it does not count towards the threshold (counted, the K-th execution would come one early). Splits
/// inside a block: `suffix::runs_split_inside_a_block_install_as_one_run`.
#[test]
fn split_runs_install_as_one_run() {
    for (k, latency) in [(3, 1000), (5, 1000), (2, 3), (3, 5), (1, 4)] {
        let one = split_loop(k, latency, 20, 100_000);
        for budget in 1..=4 {
            assert_eq!(
                split_loop(k, latency, 20, budget),
                one,
                "K = {k}, L = {latency}, budget {budget}"
            );
        }
    }
    // The K-th execution of the loop is at guest time K - 1: scheduled from there.
    assert_eq!(split_loop(3, 1000, 20, 1).0, 1002);
}

/// Code hooks that act at every site and time the workers' jobs, as a full recorder's do.
struct Timed(Arc<crate::testing::EverySite>);

impl crate::CodeHooks for Timed {
    fn at(&self, site: crate::Site, out: &mut crate::Actions) {
        crate::CodeHooks::at(&*self.0, site, out);
    }

    fn installed(&self, unit: crate::Unit, hot: u32, cycles: u64) {
        crate::CodeHooks::installed(&*self.0, unit, hot, cycles);
    }

    fn worker_clock(&self) -> Option<fn() -> u64> {
        Some(|| 1)
    }
}

/// PROF1-23-worker-panic: with hooks that act and time the workers, a worker's panic ends the run with the error of
/// an engine without hooks, and the counts up to it stay readable.
#[test]
fn prof1_23_a_worker_panic_under_acting_hooks_is_reported_and_the_counts_stay() {
    let sites = crate::testing::EverySite::new();
    crate::testing::reset();
    let config = locked(1, 1, 1).with_regions(false);
    let mut jit = crate::Engine::new(
        sim_types::LayoutOf::fit(super::layout()).unwrap(),
        config,
        Arc::new(Timed(Arc::clone(&sites))),
    );
    jit.add_region(LOOP, 0x1000, crate::RegionKind::Ram)
        .unwrap();
    jit.set_compile_fn(once(Box::new(|_| panic!("lowering bug"))));
    let mut env = Counter([0, 1000]);
    let e = jit.run(LOOP, &mut env, 100).unwrap_err();
    assert_eq!(e.to_string(), "the compile worker failed: lowering bug");
    let tally = crate::testing::tally();
    // As main counted the same run (`a_worker_that_dies_while_awaited_is_reported`, blocks 2 at the start tag): dispatch
    // 1 interprets and schedules the job, dispatch 2 waits for it; one run, its `Ran` booked on the error path.
    assert_eq!((tally.runs, tally.blocks, tally.interpreted), (1, 2, 1));
    assert_eq!(
        sites.count(crate::testing::SiteKind::BlockEntry),
        0,
        "nothing compiled ran"
    );
}
