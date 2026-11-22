//! Background compilation, `EngineConfig::production()` (specs/architecture/execution.md "Background compilation",
//! execution.md "Concepts"): blocks are interpreted, and whole blocks are compiled by a pool of `workers` threads (with
//! no workers: by the main thread) and installed at dispatch.
//!
//! - After its `threshold`-th execution (K) a whole block is queued for compilation; the queue is ordered by
//!   execution count (`Mutex<BinaryHeap>`; a block is pushed again whenever its count reaches a power of two
//!   above K). Prefixes and single steps are never queued. Entries of blocks invalidated or already taken are
//!   skipped; a code reset clears the queue; dropping the engine cancels it (each worker finishes at most the
//!   block it compiles). The pool's threads share the queue; `Job::take` lets exactly one of them compile a job.
//! - Without workers nothing is queued: the K-th execution marks the job due, and the main thread compiles it at
//!   the block's next dispatch and installs it before the block runs; a block that is not dispatched again is
//!   never compiled.
//! - The main thread builds everything that depends on its state when it builds the block's IR, before it is
//!   queued ([`Job`]: the IR, the plan the interpreter shares, the block's identity and chain cells; the plan's
//!   baked pages are registered with the block, so a page that gets `SLOW_ACCESS` under one of them kills the
//!   block and cancels the job); the worker lowers and compiles it into position-independent bytes and never
//!   touches guest memory, the environment, entry cells or the page table.
//! - Install on demand: the worker leaves its result in the job; the main thread installs it when, and only when,
//!   the job's own block is dispatched again (the dispatcher asks the block's job whether it is ready), before the
//!   block runs: until then the block keeps running interpreted, and a result whose block is never dispatched
//!   again is never installed (the job, and with it the result, is dropped with the block: invalidation, code
//!   reset or the end of the engine). A canceled job (the block was invalidated) is never done, and a code
//!   reset drops every block, so stale code never runs. Installing links the block if it is linkable (no block
//!   starts at a breakpoint: setting one invalidates the blocks covering it), and drops the block's IR and
//!   program.
//! - A panic of a worker (or of the main thread's compile, without workers) is caught and reported by every
//!   later interpreted dispatch (no silent fallback to interpreting).
//! - Lockstep (execution.md "Lockstep", tests and the perf gate): the K-th execution of a block schedules its job on one
//!   virtual serial worker (`ready_at = max(clock, worker_free) + latency`, the clock being guest time: the
//!   core's cycles at the run's start, sleep included, as the owner sets them (`Engine::set_guest_time`), plus the
//!   cycles the run has spent, read at the dispatch) and queues nothing. At the first dispatch of the block from
//!   `ready_at` on, the main thread queues the job, waits until the pool's worker made it (or canceled it, or died: [`JitError::CompileWorker`]), and installs
//!   the result before the block runs. Which dispatch installs a block then depends only on the guest program and
//!   the latency, and the worker compiles exactly the jobs that get installed.
//! - Loop regions ([`former`], crate docs "Loop regions"): interpreted dispatches observe their predecessors, the
//!   former forms a region at a block's region threshold, and the region's job replaces its entry's job.
#![forbid(unsafe_code)]

mod former;

pub use former::LoopRegionStats;
pub(crate) use former::{Found, Lookup, Node, NodeShape, Observer, Region, form};

use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::iter;
use std::num::NonZeroU32;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{self, AtomicBool, AtomicU8, AtomicU64};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use crate::plan::PlannedBlock as Block;

use crate::cache::{Body, Parts};
use crate::env::Env;
use crate::exit::JitError;
use crate::hooks::{CodeHooks, Pinned};
use crate::interp::{self, Exec, Kept, Program, Resume};
use crate::lower::{Chain, Edge};
use crate::plan::Plan;
use crate::runtime::{CodeError, Compiled, Runtime};

const QUEUED: u8 = 0;
const TAKEN: u8 = 1;
const CANCELED: u8 = 2;
const DONE: u8 = 3;
/// The result was handed to the dispatcher (to be installed), or the main thread took the job to compile it.
const COLLECTED: u8 = 4;
/// Without workers: the block reached its threshold, and the main thread compiles it at the block's next dispatch.
const DUE: u8 = 5;

/// A block to compile, with everything the main thread decided for it: its identity (its cache index), its IR,
/// the plan the interpreter shares and its chaining inputs (a whole block at the default entry state).
pub(crate) struct Unit {
    pub(crate) index: u32,
    pub(crate) block: Block,
    pub(crate) plan: Plan,
    pub(crate) chain: Option<Chain>,
}

/// A compilation to make: one block, or a loop region (crate docs "Loop regions") entered at its first block.
pub(crate) struct Job {
    /// The block whose code the result becomes (a region's entry).
    pub(crate) unit: Arc<Unit>,
    /// Loop regions: the region's other blocks (positions 1..; a block twice is a callee copy) and the edges
    /// between all of them; both empty for a single block.
    pub(crate) rest: Box<[Arc<Unit>]>,
    pub(crate) edges: Box<[Edge]>,
    state: AtomicU8,
    /// The worker's result, kept until the block is dispatched again; empty while the job is not [`DONE`]
    /// (and after the result was installed or the job canceled).
    result: Mutex<Option<Result<Built, CodeError>>>,
}

impl Job {
    /// A queued job for block `index`. The job keeps the block until it is compiled (most are never), so the
    /// block gives up the unused capacity the passes leave.
    pub(crate) fn new(index: u32, mut block: Block, plan: Plan, chain: Option<Chain>) -> Self {
        block.shrink_to_fit();
        let unit = Unit {
            index,
            block,
            plan,
            chain,
        };
        Self::region(Arc::new(unit), Box::default(), Box::default())
    }

    /// A queued job for the loop region entered at block `unit`, with its other blocks `rest` and the `edges`
    /// between them (by position, the entry is 0).
    pub(crate) fn region(unit: Arc<Unit>, rest: Box<[Arc<Unit>]>, edges: Box<[Edge]>) -> Self {
        Self {
            unit,
            rest,
            edges,
            state: AtomicU8::new(QUEUED),
            result: Mutex::new(None),
        }
    }

    /// The identity of the block whose code the result becomes.
    pub(crate) fn index(&self) -> u32 {
        self.unit.index
    }

    /// Marks the job canceled: a queued job is skipped, a result is dropped and not installed.
    pub(crate) fn cancel(&self) {
        self.state.store(CANCELED, atomic::Ordering::Release);
        lock(&self.result).take();
    }

    /// The worker's result: kept for the block's next dispatch, unless the job was canceled meanwhile.
    fn complete(&self, result: Result<Built, CodeError>) {
        let mut slot = lock(&self.result);
        let done = self.state.compare_exchange(
            TAKEN,
            DONE,
            atomic::Ordering::Release,
            atomic::Ordering::Relaxed,
        );
        if done.is_ok() {
            *slot = Some(result);
        }
    }

    /// Whether the block's next dispatch has work: a finished compilation to install, or (without workers) a
    /// compilation due on the main thread; not canceled, not collected (one atomic load: asked at every
    /// dispatch of an interpreted block).
    #[inline]
    pub(crate) fn ready(&self) -> bool {
        matches!(self.state.load(atomic::Ordering::Acquire), DONE | DUE)
    }

    /// Whether a thread waiting for the job's compilation can stop waiting: the job is done or canceled (a job
    /// the worker took and that was canceled meanwhile never becomes done).
    fn settled(&self) -> bool {
        matches!(self.state.load(atomic::Ordering::Acquire), DONE | CANCELED)
    }

    /// Moves the job from state `from` to `to`; `false` if it was in another state (canceled, or taken before).
    fn advance(&self, from: u8, to: u8) -> bool {
        let moved = self.state.compare_exchange(
            from,
            to,
            atomic::Ordering::AcqRel,
            atomic::Ordering::Relaxed,
        );
        moved.is_ok()
    }

    /// Without workers: marks the job due (its block reached the threshold). A job that is canceled or already
    /// collected stays so.
    fn make_due(&self) {
        self.advance(QUEUED, DUE);
    }

    /// Takes a due job to compile it on the main thread; `false` if it is not due.
    fn take_due(&self) -> bool {
        self.advance(DUE, COLLECTED)
    }

    /// The finished compilation, once: `None` while it is queued or running, after the job was canceled and
    /// after the result was collected.
    pub(crate) fn take_result(&self) -> Option<Result<Built, CodeError>> {
        lock(&self.result)
            .take()
            .inspect(|_| self.state.store(COLLECTED, atomic::Ordering::Release))
    }

    /// Takes the job for compilation; `false` if it was canceled or taken before.
    fn take(&self) -> bool {
        self.advance(QUEUED, TAKEN)
    }
}

/// What the worker does with a job: lower and compile it.
pub(crate) type CompileFn = Box<dyn FnMut(&Job) -> Result<Built, CodeError> + Send>;

/// A compiled block: its code and its `Resume` exits (tail-less Stop), which it keeps with its program; for a loop
/// region, those of the entry and, in `rest`, those of each other block (by position, [`Job::rest`]).
pub(crate) struct Built {
    pub(crate) code: Compiled,
    pub(crate) resumes: Vec<Resume>,
    pub(crate) rest: Vec<Vec<Resume>>,
    /// The cell blocks the code's actions update (kept with the code).
    pub(crate) pinned: Pinned,
}

/// A queue entry: higher execution counts first, then the older entry.
struct Entry {
    count: u32,
    seq: u64,
    job: Arc<Job>,
}

impl Ord for Entry {
    fn cmp(&self, other: &Self) -> Ordering {
        self.count.cmp(&other.count).then(other.seq.cmp(&self.seq))
    }
}

impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Entry {}

#[derive(Default)]
struct Queue {
    heap: BinaryHeap<Entry>,
    seq: u64,
    /// The worker stops (the engine is dropped).
    stop: bool,
}

impl Queue {
    /// Cancels and removes every queued job.
    fn cancel_all(&mut self) {
        for e in self.heap.drain() {
            e.job.cancel();
        }
    }
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    /// Signals the workers: a new job, or stop.
    wake: Condvar,
    /// Signals the main thread waiting for a job (lockstep): a job finished, or a worker died. Waits on the
    /// `queue` mutex.
    finished: Condvar,
    /// A worker died (the main thread reads it at every interpreted dispatch).
    failed: AtomicBool,
    /// Why the first worker died (empty while all live).
    failure: Mutex<String>,
    /// The clock the workers time their jobs with (host ticks), if any (profiling.md "Time the workers are busy").
    clock: Mutex<Option<fn() -> u64>>,
    /// The ticks the workers spent in timed jobs, all workers together.
    busy: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// The next job to compile; `None` when the worker stops.
    fn next(&self) -> Option<Arc<Job>> {
        let mut q = lock(&self.queue);
        loop {
            if q.stop {
                return None;
            }
            match q.heap.pop() {
                Some(e) if e.job.take() => return Some(e.job),
                // Stale: canceled, or taken from an earlier entry of the same block.
                Some(_) => {}
                None => q = self.wake.wait(q).unwrap_or_else(PoisonError::into_inner),
            }
        }
    }

    /// A worker died of `why`; the first death is the one reported.
    fn fail(&self, why: String) {
        {
            let mut failure = lock(&self.failure);
            if !self.failed.load(atomic::Ordering::Relaxed) {
                *failure = why;
                self.failed.store(true, atomic::Ordering::Release);
            }
        }
        self.notify_finished();
    }

    /// Wakes the main thread if it waits for a job. The queue lock is taken (and dropped) first: the waiter
    /// checks its condition under that lock, so it either saw the change already or is waiting by now.
    fn notify_finished(&self) {
        drop(lock(&self.queue));
        self.finished.notify_all();
    }
}

/// The message of a compile panic: a string literal, a formatted string, or none.
fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic without a message".to_owned())
}

/// The worker thread's loop.
fn work(shared: &Shared, mut compile: CompileFn) {
    while let Some(job) = shared.next() {
        // A job is timed when there is a clock: one branch per job.
        let clock = *lock(&shared.clock);
        let began = clock.map(|now| now());
        let compiled = catch_unwind(AssertUnwindSafe(|| compile(&job)));
        if let (Some(now), Some(began)) = (clock, began) {
            let ticks = now().saturating_sub(began);
            shared.busy.fetch_add(ticks, atomic::Ordering::Relaxed);
        }
        match compiled {
            Ok(result) => {
                job.complete(result);
                // The main thread drops the job's last reference (its block's IR and plan) when it installs the
                // result; the worker's is gone before it is woken, so the frees are not raced for (a free costs
                // different instructions on the thread that did not allocate: the counts of lockstep would vary).
                drop(job);
                shared.notify_finished();
            }
            Err(panic) => {
                shared.fail(panic_message(&*panic));
                return;
            }
        }
    }
}

/// The compile workers of one engine and their queue.
pub(crate) struct Pool {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Pool {
    /// Starts `workers` threads (threading.md: the engine's compile workers, which never touch machine state),
    /// each compiling with a [`CompileFn`] of its own from `factory`.
    ///
    /// # Panics
    /// If a thread cannot be created (resource exhaustion, like a failed allocation).
    pub(crate) fn spawn(workers: u16, mut factory: impl FnMut() -> CompileFn) -> Self {
        let mut pool = Self {
            shared: Arc::new(Shared::default()),
            threads: Vec::with_capacity(usize::from(workers)),
        };
        for _ in 0..workers {
            let shared = Arc::clone(&pool.shared);
            let compile = factory();
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: host-resources spawning fails only on resource exhaustion"
            )]
            let thread = std::thread::Builder::new()
                .name("sim-compile".into())
                .spawn(move || work(&shared, compile))
                .expect("the compile worker starts");
            // Pushed one by one: a failed spawn drops the pool, which stops the threads started so far.
            pool.threads.push(thread);
        }
        pool
    }

    /// Times the jobs from now on with `clock` (`None`: none).
    fn set_clock(&self, clock: Option<fn() -> u64>) {
        *lock(&self.shared.clock) = clock;
    }

    /// The ticks the workers spent in timed jobs.
    fn busy(&self) -> u64 {
        self.shared.busy.load(atomic::Ordering::Relaxed)
    }

    /// Queues `job` with execution count `count`.
    pub(crate) fn push(&self, count: u32, job: &Arc<Job>) {
        let mut q = lock(&self.shared.queue);
        q.seq += 1;
        let seq = q.seq;
        q.heap.push(Entry {
            count,
            seq,
            job: Arc::clone(job),
        });
        // Woken after the unlock: a worker that wakes into a held lock pays a contended lock (a varying cost).
        drop(q);
        self.shared.wake.notify_all();
    }

    /// Waits until `job` is done or canceled (lockstep: the main thread waits for the job it released).
    ///
    /// # Errors
    /// A worker died, before or while waiting (a queued job might never be taken then).
    fn wait_settled(&self, job: &Job) -> Result<(), JitError> {
        let mut queue = lock(&self.shared.queue);
        let failed = loop {
            if job.settled() {
                break false;
            }
            if self.failed() {
                break true;
            }
            queue = self
                .shared
                .finished
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        };
        drop(queue);
        if failed { Err(self.failure()) } else { Ok(()) }
    }

    /// Whether a worker died.
    pub(crate) fn failed(&self) -> bool {
        self.shared.failed.load(atomic::Ordering::Acquire)
    }

    /// The error of the first dead worker (the same at every call).
    pub(crate) fn failure(&self) -> JitError {
        JitError::CompileWorker(lock(&self.shared.failure).clone())
    }
}

impl Drop for Pool {
    /// Cancels the queue (it is not drained: execution.md "Details and edge cases") and waits for the workers, which
    /// finish at most the job they compile.
    fn drop(&mut self) {
        let mut q = lock(&self.shared.queue);
        q.stop = true;
        q.cancel_all();
        self.shared.wake.notify_all();
        drop(q);
        for thread in self.threads.drain(..) {
            // A panic is caught inside the thread and reported at dispatch; at drop nobody is left to report to.
            drop(thread.join());
        }
    }
}

/// How whole blocks reach generated code in the background (execution.md "Concepts"): at the `threshold`-th execution
/// (K) of an interpreted block, then at every power of two above K.
pub(crate) struct Background {
    threshold: NonZeroU32,
    compile: Compile,
    /// Lockstep (only with a pool): jobs are released to the pool on demand, as a virtual serial worker would
    /// finish them.
    lockstep: Option<VirtualWorker>,
    /// Jobs handed to the compiler so far (queued on the pool, released in lockstep, compiled on the main thread).
    started: Cell<u64>,
    /// The guest time at the start of the current run (the owner's, [`Background::set_time`], else the cycles of
    /// the engine's earlier runs), and the budget the run started with (0 before the first, whose runtime has
    /// budget 0): with the budget left, the clock of lockstep ([`Background::now`]).
    elapsed: Cell<u64>,
    start: Cell<i64>,
    /// The guest time at the entry of the interpreted block that runs ([`interpret`]).
    entered: Cell<u64>,
    /// The number (`Stats::blocks`) of the current run's first dispatch if that is a slice-stop suffix
    /// ([`Background::set_suffix`]).
    suffix: Cell<Option<u64>>,
    /// Loop regions: the observation of interpreted dispatches.
    pub(crate) observer: Observer,
}

/// The virtual serial worker of lockstep (execution.md "Lockstep"): a job takes `latency` cycles of guest time (the
/// core's cycles, [`Background::now`]) after the worker is free; a backlog delays later jobs as one
/// production worker would. Guest time, not the dispatch count: chained blocks advance it too, so how often the
/// dispatcher runs does not stretch a job.
struct VirtualWorker {
    latency: u32,
    /// The guest time at which the worker finishes the last job scheduled.
    free: Cell<u64>,
}

impl VirtualWorker {
    /// Schedules `job`, queued at guest time `clock`: the time from which its block installs it. A job of n
    /// blocks (a loop region) takes n times the latency.
    fn schedule(&self, clock: u64, job: &Job) -> u64 {
        let blocks = 1 + job.rest.len() as u64;
        let ready = clock
            .max(self.free.get())
            .saturating_add(u64::from(self.latency).saturating_mul(blocks));
        self.free.set(ready);
        ready
    }
}

/// Who compiles.
enum Compile {
    /// `workers >= 1`: the pool's threads; the dispatcher installs finished results.
    Pool(Pool),
    /// `workers = 0`: the main thread compiles a due job at its block's next dispatch, with this function. A
    /// panic of it is caught as a worker's is and kept (`failure`) to be reported at every later dispatch.
    Main {
        compile: CompileFn,
        failure: Option<String>,
    },
}

impl Background {
    /// Background compilation at `threshold` with `workers` threads (none: the main thread), each compiling with
    /// a function from `factory`. `lockstep`: the latency of the virtual worker, in guest cycles (ignored without
    /// workers: the main thread's compilation is deterministic already).
    pub(crate) fn start(
        threshold: NonZeroU32,
        workers: u16,
        lockstep: Option<u32>,
        mut factory: impl FnMut() -> CompileFn,
    ) -> Self {
        let (compile, lockstep) = if workers == 0 {
            (
                Compile::Main {
                    compile: factory(),
                    failure: None,
                },
                None,
            )
        } else {
            let worker = |latency| VirtualWorker {
                latency,
                free: Cell::new(0),
            };
            (
                Compile::Pool(Pool::spawn(workers, factory)),
                lockstep.map(worker),
            )
        };
        Self {
            threshold,
            compile,
            lockstep,
            observer: Observer::default(),
            started: Cell::new(0),
            elapsed: Cell::new(0),
            start: Cell::new(0),
            entered: Cell::new(0),
            suffix: Cell::new(None),
        }
    }

    /// A run starts: `first`, the number (`Stats::blocks`) of its first dispatch, if that is a slice-stop suffix
    /// (execution.md "Slice-stop suffixes"), the rest of an execution the budget cut, which counted when it was cut
    /// ([`interpret`]): that dispatch has no background work. A number, not a flag: no later dispatch of the run
    /// clears it, so the dispatch loop does nothing for it.
    pub(crate) fn set_suffix(&self, first: Option<u64>) {
        self.suffix.set(first);
    }

    /// Whether dispatch number `dispatch` (`Stats::blocks`) is a slice-stop suffix.
    #[inline]
    pub(crate) fn is_suffix(&self, dispatch: u64) -> bool {
        self.suffix.get() == Some(dispatch)
    }

    /// Jobs handed to the compiler so far (a counter: work the compile worker has begun).
    pub(crate) fn started(&self) -> u64 {
        self.started.get()
    }

    /// Guest time now, the clock of lockstep: the guest time at the start of the current run and the cycles the
    /// run has spent of its budget (`rt`'s is what is left).
    #[inline]
    pub(crate) fn now(&self, rt: &Runtime) -> u64 {
        let run = (self.start.get() - rt.budget()).cast_unsigned();
        self.elapsed.get().saturating_add(run)
    }

    /// Between runs (`rt` holds the budget the last one left): guest time is `cycles` now. The owner's clock (the
    /// machine's core cycles, sleep included) replaces what the engine counted, so time that passed outside the
    /// engine's runs moves the virtual worker on too.
    pub(crate) fn set_time(&self, rt: &Runtime, cycles: u64) {
        self.elapsed.set(cycles);
        self.start.set(rt.budget());
    }

    /// A run with `budget` starts, before `rt` gets it: the previous run, which left `rt`'s budget (also one that
    /// failed), moves guest time on by the cycles it spent. Read at the start, not at the end of a run, so the
    /// dispatch loop is untouched.
    pub(crate) fn begin(&self, rt: &Runtime, budget: i64) {
        self.elapsed.set(self.now(rt));
        self.start.set(budget);
    }

    /// The guest time from which the virtual worker is idle: when it finishes the last job scheduled on it (0
    /// before the first, and without lockstep). A job it has finished is off it, whether or not its block has
    /// installed it since.
    pub(crate) fn idle_at(&self) -> u64 {
        self.lockstep.as_ref().map_or(0, |worker| worker.free.get())
    }

    /// Worker busy time (profiling.md "Time the workers are busy"): the pool times its jobs with `clock` from now on. Nothing to time without a pool: the main thread's compilation is the engine's `Install` frame.
    pub(crate) fn set_worker_clock(&self, clock: Option<fn() -> u64>) {
        if let Compile::Pool(pool) = &self.compile {
            pool.set_clock(clock);
        }
    }

    /// The ticks the pool's workers spent in timed jobs (0 without a pool).
    pub(crate) fn busy(&self) -> u64 {
        match &self.compile {
            Compile::Pool(pool) => pool.busy(),
            Compile::Main { .. } => 0,
        }
    }

    /// Whether a compile died (a worker, or the main thread's compile): [`Background::error`] is to be reported.
    #[inline]
    pub(crate) fn dead(&self) -> bool {
        match &self.compile {
            Compile::Pool(pool) => pool.failed(),
            Compile::Main { failure, .. } => failure.is_some(),
        }
    }

    /// The error of the compile that died, if one did (the same at every call).
    pub(crate) fn error(&self) -> Option<JitError> {
        match &self.compile {
            Compile::Pool(pool) => pool.failed().then(|| pool.failure()),
            Compile::Main { failure, .. } => failure.clone().map(JitError::CompileWorker),
        }
    }

    /// `upgrade`'s block ran interpreted as dispatch `clock`, entered at guest time [`Background::entered`], and
    /// returned exit word `w`: counts the execution, promotes its job ([`Background::promote`]) and observes it
    /// ([`Observer::interpreted`]); whether its region is due. Inlined into [`interpret`] (measured: out of line it
    /// cost `s1_coremark`'s main thread 20 more instructions per interpreted dispatch).
    #[inline]
    fn ran(&self, upgrade: &Upgrade, clock: u64, w: u64) -> bool {
        let count = self.count(upgrade, self.entered.get());
        self.observer.interpreted(upgrade, count, clock, w)
    }

    /// An execution of `upgrade`'s block, entered at guest time `clock`: counts it and promotes its job
    /// ([`Background::promote`]); the count.
    #[inline]
    fn count(&self, upgrade: &Upgrade, clock: u64) -> u32 {
        let count = upgrade.count.get().saturating_add(1);
        upgrade.count.set(count);
        self.promote(count, upgrade, clock);
        count
    }

    /// Execution number `count` of `upgrade`'s block, entered at guest time `clock` ([`Background::now`]):
    /// queues its job (without workers: marks it due) at the threshold and at every power of two above it. In
    /// lockstep nothing is queued: the threshold only schedules the job on the virtual worker, and the block
    /// releases it when it is dispatched from the scheduled time on ([`Background::collect`]); a job scheduled
    /// before (a loop region, at its formation) keeps its schedule.
    fn promote(&self, count: u32, upgrade: &Upgrade, clock: u64) {
        let k = self.threshold.get();
        let due = if self.lockstep.is_some() {
            count == k && upgrade.ready_at.get() == NOT_SCHEDULED
        } else {
            count == k || (count > k && count.is_power_of_two())
        };
        if due {
            self.queue(count, upgrade, clock);
        }
    }

    /// Queues `upgrade`'s job at execution number `count`, guest time `clock` (without workers: marks it due; in
    /// lockstep: schedules it on the virtual worker).
    fn queue(&self, count: u32, upgrade: &Upgrade, clock: u64) {
        if let Some(worker) = &self.lockstep {
            upgrade.ready_at.set(worker.schedule(clock, &upgrade.job));
            return;
        }
        match &self.compile {
            Compile::Pool(pool) => {
                self.started.set(self.started.get() + 1);
                pool.push(count, &upgrade.job);
            }
            Compile::Main { .. } => upgrade.job.make_due(),
        }
    }

    /// Loop regions (crate docs "Loop regions"): `job`, the region entered at `upgrade`'s block and formed at
    /// guest time `clock`, replaces the block's own job, which is canceled (the block stays interpreted until the
    /// region's code is installed at its dispatch), and is queued now.
    pub(crate) fn adopt(&self, upgrade: &mut Upgrade, job: Arc<Job>, clock: u64) {
        upgrade.job.cancel();
        upgrade.job = job;
        self.queue(upgrade.count.get(), upgrade, clock);
    }

    /// The compilation of a ready `upgrade` (in the dispatcher, before its block runs): a worker's finished
    /// result, or, without workers, the result of compiling the due job now. In lockstep a scheduled job that
    /// reached its dispatch is released to the pool first and awaited. `None`: nothing to install (the job was
    /// canceled).
    ///
    /// # Errors
    /// A worker died while the job was awaited (lockstep).
    pub(crate) fn collect(
        &mut self,
        upgrade: &Upgrade,
    ) -> Result<Option<Result<Built, CodeError>>, JitError> {
        let job = &*upgrade.job;
        match &mut self.compile {
            Compile::Pool(pool) => {
                if upgrade.take_schedule() {
                    self.started.set(self.started.get() + 1);
                    pool.push(upgrade.count.get(), &upgrade.job);
                    pool.wait_settled(job)?;
                }
                Ok(job.take_result())
            }
            Compile::Main { compile, failure } => {
                if !job.take_due() {
                    return Ok(None);
                }
                self.started.set(self.started.get() + 1);
                catch_unwind(AssertUnwindSafe(|| compile(job)))
                    .map(Some)
                    .map_err(|panic| {
                        let why = panic_message(&*panic);
                        *failure = Some(why.clone());
                        JitError::CompileWorker(why)
                    })
            }
        }
    }

    /// A code reset: cancels the queue (its blocks are gone); jobs due on the main thread die with their
    /// blocks, and so does the observation's previous block.
    pub(crate) fn clear(&self) {
        if let Compile::Pool(pool) = &self.compile {
            lock(&pool.shared.queue).cancel_all();
        }
        self.observer.forget();
    }
}

/// Background compilation's data of an interpreted whole block: how often it ran (a `Cell`: counted while its program
/// runs), in lockstep the guest time from which the block releases its job, its compile job (the job holds the
/// block's IR and plan until its code is installed), and what the loop-region former knows of it.
pub(crate) struct Upgrade {
    count: Cell<u32>,
    /// Lockstep: the guest time ([`Background::now`]) from which the job is released, [`NOT_SCHEDULED`] before
    /// the threshold and after the release (and always without lockstep).
    ready_at: Cell<u64>,
    pub(crate) job: Arc<Job>,
    /// The block's cache index and guest PC (the job's, kept here for the observation).
    idx: u32,
    pc: u32,
    /// Loop regions: its observed entries and its region.
    seen: Cell<former::Seen>,
}

/// `Upgrade::ready_at` of a job that is not scheduled on the virtual worker: later than any guest time.
const NOT_SCHEDULED: u64 = u64::MAX;

impl Upgrade {
    pub(crate) fn new(job: Arc<Job>) -> Self {
        Self {
            count: Cell::new(0),
            ready_at: Cell::new(NOT_SCHEDULED),
            idx: job.index(),
            pc: job.unit.block.entry_pc(),
            job,
            seen: Cell::new(former::Seen::default()),
        }
    }

    /// The former's view of the block, of the `shape` the cache keeps (its unit, the job's).
    pub(crate) fn node(&self, shape: NodeShape) -> Node<Arc<Unit>> {
        let mut targets = [None; 2];
        let cells = (self.job.unit.chain.as_ref()).map_or(&[][..], |chain| chain.cells.as_slice());
        for (slot, &(target, _)) in targets.iter_mut().zip(cells) {
            *slot = Some(target);
        }
        Node {
            idx: self.idx,
            pc: self.pc,
            shape,
            targets,
            seen: self.seen.get(),
            unit: Arc::clone(&self.job.unit),
        }
    }

    /// Makes the block a member of the region entered at block `entry`.
    pub(crate) fn join(&self, entry: u32) {
        let seen = self.seen.get();
        self.seen.set(former::Seen {
            region: Some(entry),
            ..seen
        });
    }

    /// At the dispatch number `clock` that installs the block's code: whether it is a missed header (crate docs "Loop regions"), with
    /// this entry noted by `observer`.
    pub(crate) fn missed(&self, observer: &Observer, clock: u64) -> bool {
        observer.entered(self, clock).missed(self.count.get())
    }

    /// Whether the block's dispatch at guest time `clock` has work: its job's compilation is ready (finished, or
    /// due on the main thread), or in lockstep the virtual worker has finished it. Asked at every dispatch of an
    /// interpreted whole block with background compilation.
    #[inline]
    pub(crate) fn due(&self, clock: u64) -> bool {
        self.ready_at.get() <= clock || self.job.ready()
    }

    /// Takes the lockstep schedule: whether the job was scheduled and is released now.
    fn take_schedule(&self) -> bool {
        self.ready_at.replace(NOT_SCHEDULED) != NOT_SCHEDULED
    }
}

/// Runs an interpreted block (its `program` and, with background compilation for a whole block, its `upgrade`); with
/// background compilation counts its execution, promotes its job at the threshold
/// and whenever the count reaches a power of two above it ([`Background::promote`]), and observes its entry for the
/// loop-region former ([`Observer::interpreted`]). The exit word, and whether the dispatcher has cold work after it:
/// a worker died (to be reported), or else the block's region is due. Kept out of the inlined dispatch loop.
#[cold]
#[inline(never)]
pub(crate) fn interpret<E: Env>(
    (program, upgrade): (&Program, Option<&Upgrade>),
    background: Option<&Background>,
    x: Exec<'_, '_, E>,
) -> (u64, bool) {
    // Without background compilation nothing else is done (measured: testing the background first keeps
    // `interpreted/direct_flash` at main's cost).
    let Some(background) = background else {
        return (interp::run(program, x), false);
    };
    // A slice-stop suffix is no execution of its own: nothing to count or observe.
    let upgrade = upgrade.filter(|_| !background.is_suffix(x.h.clock));
    // A block the budget refuses does not run (tested before the run: a test of the exit word after it cost
    // `interpreted/direct_flash` 4 instructions per dispatch). With budget left its shortened variant runs instead
    // and the next run starts with the rest of the block, a slice-stop suffix (execution.md), which does no background
    // work: the execution counts here, at its entry, as one run would count the whole block's. Without budget
    // nothing runs: a run split before the block counts it once, in the run that executes it. Neither is observed.
    if !program.runs_with(x.rt.budget()) {
        if let Some(upgrade) = upgrade.filter(|_| x.rt.budget() > 0) {
            background.count(upgrade, background.now(x.rt));
        }
        return (interp::run(program, x), false);
    }
    // The dispatch number, the clock of the observation: only read (and kept across the run) where it is used. The
    // guest time at the block's entry, the clock of lockstep, waits in memory (measured: a second value kept
    // across the run cost `interpreted/direct_flash`, which never gets here, 4 instructions per dispatch).
    let clock = if upgrade.is_some() {
        background.entered.set(background.now(x.rt));
        x.h.clock
    } else {
        0
    };
    let w = interp::run(program, x);
    let form = upgrade.is_some_and(|upgrade| background.ran(upgrade, clock, w));
    (w, form || background.dead())
}

/// In the dispatcher, before the interpreted block of `job` runs again (install on demand): installs the job's
/// finished compilation `result` and links the block if it is linkable (no block starts at a breakpoint). The
/// block is live and of the current code generation (the dispatcher found it), and a canceled job has no result.
/// A loop region's other blocks with `Resume` exits keep their programs (made from their planned blocks) for them, since
/// the exit words name them.
///
/// # Errors
/// A code generation error of the block, or an install error.
pub(crate) fn install(
    (job, result): (&Job, Result<Built, CodeError>),
    (rt, hooks, kept): (&mut Runtime, &dyn CodeHooks, &mut Pinned),
    parts: &mut Parts<'_>,
) -> Result<(), JitError> {
    let Built {
        code,
        resumes,
        rest,
        pinned,
    } = result?;
    kept.merge(pinned);
    for (unit, exits) in job.rest.iter().zip(rest) {
        let program = || Box::new(Program::new(&unit.block, &unit.plan, unit.index, hooks));
        if let Some(kept) = Kept::of(exits, program) {
            parts.kept[unit.index as usize] = Some(kept);
        }
    }
    // The hooks learn the hot code of each translation (a loop region's is shared equally by its members).
    let (hot, units) = (code.hot_instructions(), 1 + job.rest.len());
    let share = u32::try_from(hot / units).unwrap_or(u32::MAX);
    for unit in iter::once(&job.unit).chain(job.rest.iter()) {
        hooks.installed(unit.plan.unit, share, unit.plan.costs.iter().sum());
    }
    let installed = rt.install_compiled(code).map_err(JitError::from);
    installed.map(|(code, size)| {
        // Tail-less Stop: a block with `Resume` exits keeps its program (the body was interpreted) for the rest
        // of an instruction after a stop request.
        let idx = job.index();
        let i = idx as usize;
        let old = std::mem::replace(&mut parts.bodies[i], Body::Compiled(code));
        if let (false, Body::Interpreted(program, _)) = (resumes.is_empty(), old) {
            parts.kept[i] = Some(Box::new(Kept::new(program, resumes)));
        }
        let (pc, linkable) = parts.blocks.installed(idx, size);
        if linkable {
            rt.link(pc, code);
        }
    })
}

#[cfg(test)]
mod tests;
