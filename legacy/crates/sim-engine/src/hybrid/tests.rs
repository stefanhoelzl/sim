//! Background compilation with a counting loop of prepared blocks (results are installed only when the test
//! waited for them, so every path is reached deterministically), the promotion thresholds, compiling on the main
//! thread (no workers), and the compile pool on its own: queue order, stale entries, several threads,
//! cancellation at drop, and reported panics.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::sync::mpsc;
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

use cranelift_codegen::ir::{
    ExtFuncData, ExternalName, Function, InstBuilder, Signature, UserExternalName, UserFuncName,
    types,
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use sim_ir::{
    BinOp, Block, BlockStart, Builder, CmpOp, HelperId, RegId, Terminator, Translation, TrapId, Ty,
};
use sim_types::{StateLayout, StateSlot};

use super::{
    Background, Built, CANCELED, Compile, CompileFn, DONE, DUE, Entry, Job, Pool, QUEUED, TAKEN,
    Upgrade, lock,
};
use crate::plan::{PlanCx, plan};
use crate::runtime::{CodeError, Compiler, Runtime};
use crate::tests::warmup;
use crate::{
    Access, BusCx, Engine, EngineConfig, EngineFrame, EngineProbe, Env, Exit, JitError, RegionKind,
};

mod background;
mod lockstep;
mod region_code;
mod regions;
mod suffix;

/// The loop block: `r0 += 1`, again while `r0 != r1`.
const LOOP: u32 = 0x2000_0000;
/// The block after the loop: a trap.
const EXIT: u32 = 0x2000_0010;

/// Two registers; blocks come from [`counter_block`].
struct Counter([u32; 2]);

/// The block at `pc`: the loop at [`LOOP`], a trap elsewhere.
fn counter_block(pc: u32) -> Block {
    let mut b = Builder::new(pc);
    b.instr(pc, 1);
    if pc != LOOP {
        return b.finish(Terminator::Trap(TrapId(1))).unwrap();
    }
    let r0 = b.get_reg(Ty::I32, RegId(0));
    let one = b.constant(Ty::I32, 1);
    let next = b.bin(BinOp::Add, r0, one);
    b.set_reg(RegId(0), next);
    let limit = b.get_reg(Ty::I32, RegId(1));
    let again = b.cmp(CmpOp::Ne, next, limit);
    b.finish(Terminator::Branch {
        cond: again,
        taken: LOOP,
        not_taken: EXIT,
    })
    .unwrap()
}

impl Env for Counter {
    type Fault = u32;
    type State = [u32; 2];
    type Config = ();
    type Entry = ();

    fn probe(&mut self, probe: EngineProbe<'_>) {
        crate::testing::probe(probe);
    }

    fn registers(&mut self) -> &mut [u32; 2] {
        &mut self.0
    }

    fn config(&self) {}

    fn entry(&self) {}

    fn translate(
        &mut self,
        _: &mut BusCx<'_>,
        start: BlockStart<()>,
        (): (),
        _: u32,
    ) -> Result<Translation, u32> {
        Ok(Translation {
            block: counter_block(start.pc),
            len: 4,
            leaves_default: true,
        })
    }

    fn read(&mut self, a: Access, _: &mut BusCx<'_>) -> Result<u32, u32> {
        Err(a.addr.get())
    }

    fn write(&mut self, a: Access, _: u32, _: &mut BusCx<'_>) -> Result<(), u32> {
        Err(a.addr.get())
    }

    fn helper(&mut self, id: HelperId, _: &[u64], _: &mut BusCx<'_>) -> Result<u64, u32> {
        Err(u32::from(id.0))
    }
}

/// [`Counter`] as a profiling environment (profiling.md "Choosing the instantiation"): the probes it got, in order.
struct Probed(Counter, Vec<EngineProbe<'static>>);

impl Env for Probed {
    type Fault = u32;
    type State = [u32; 2];
    type Config = ();
    type Entry = ();

    fn probe(&mut self, probe: EngineProbe<'_>) {
        if let EngineProbe::Open(f) = probe {
            self.1.push(EngineProbe::Open(f));
        }
        if let EngineProbe::Close(f) = probe {
            self.1.push(EngineProbe::Close(f));
        }
        crate::testing::probe(probe);
    }

    fn registers(&mut self) -> &mut [u32; 2] {
        self.0.registers()
    }

    fn config(&self) {}

    fn entry(&self) {}

    fn translate(
        &mut self,
        cx: &mut BusCx<'_>,
        start: BlockStart<()>,
        (): (),
        max: u32,
    ) -> Result<Translation, u32> {
        self.0.translate(cx, start, (), max)
    }

    fn read(&mut self, a: Access, cx: &mut BusCx<'_>) -> Result<u32, u32> {
        self.0.read(a, cx)
    }

    fn write(&mut self, a: Access, v: u32, cx: &mut BusCx<'_>) -> Result<(), u32> {
        self.0.write(a, v, cx)
    }

    fn helper(&mut self, id: HelperId, args: &[u64], cx: &mut BusCx<'_>) -> Result<u64, u32> {
        self.0.helper(id, args, cx)
    }
}

/// Both variants (profiling.md "Choosing the instantiation"): a profiling environment gets the frames of the translation, the
/// interpretation and the main thread's install of a block, each closed before the next opens; the run is the
/// one without profiling. An environment that does not profile ignores probes.
#[test]
fn a_profiled_run_reports_the_engines_frames_and_runs_as_an_unprofiled_one() {
    let (mut plain_jit, mut plain) = (engine(execution(1, 0)), Counter([0, 1000]));
    let (mut jit, mut probed) = (
        engine(execution(1, 0)),
        Probed(Counter([0, 1000]), Vec::new()),
    );
    let before = crate::testing::tally();
    let r = jit.run(LOOP, &mut probed, 100).unwrap();
    let between = crate::testing::tally();
    assert_eq!(r, plain_jit.run(LOOP, &mut plain, 100).unwrap());
    let counted = between.since(&before);
    let plain_counted = crate::testing::tally().since(&between);
    assert_eq!((probed.0.0, counted), (plain.0, plain_counted));
    let frames = [
        EngineFrame::Translate { pc: LOOP },
        EngineFrame::Interpret { pc: LOOP },
        EngineFrame::Install { pc: LOOP },
    ];
    let expected: Vec<_> = frames
        .into_iter()
        .flat_map(|f| [EngineProbe::Open(f), EngineProbe::Close(f)])
        .collect();
    assert_eq!(probed.1, expected);
    plain.probe(expected[0]);
    assert_eq!(plain.0, [100, 1000]);
}

fn layout() -> StateLayout {
    let slot = |offset| StateSlot {
        name: "r",
        offset,
        width: 4,
    };
    StateLayout::from_vec(vec![slot(0), slot(4)]).unwrap()
}

/// An engine in `mode` with RAM at the loop.
fn engine(mode: EngineConfig) -> Engine<u32, (), (), [u32; 2]> {
    // The scheduler and former-count tests run without regions (their code is not compiled); region code has its own
    // tests (`region_code`), and the gated tests below have their production twins with regions (`background`).
    let config = mode.with_regions(false);
    crate::testing::reset();
    let mut jit = Engine::new(
        sim_types::LayoutOf::fit(layout()).unwrap(),
        config,
        crate::testing::no_hooks(),
    );
    jit.add_region(LOOP, 0x1000, RegionKind::Ram).unwrap();
    jit
}

/// Waits until the compilation of block `idx` finished (its result waits for the block's next dispatch). No time
/// bound: a wall-clock limit fails on a loaded host; a hang ends at the runner's test timeout.
fn wait_result(jit: &Engine<u32, (), (), [u32; 2]>, idx: u32) {
    loop {
        if jit.compile_waits(idx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Runs the loop from `r0` = 0 with limit 1000 for `cycles`; then the state.
fn run(jit: &mut Engine<u32, (), (), [u32; 2]>, env: &mut Counter, cycles: i64) -> Exit<u32> {
    jit.run(LOOP, env, cycles).unwrap().exit
}

#[test]
fn whole_blocks_are_compiled_in_the_background_and_installed_at_dispatch() {
    let mut jit = engine(EngineConfig::production());
    // The loop block is dispatched exactly once and queued, then the block after it (block 1) traps: no second
    // dispatch of block 0 can find the worker's result early.
    let mut env = Counter([0, 1]);
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Trap(TrapId(1)));
    let interpreted = crate::testing::tally().interpreted;
    assert_eq!(interpreted, 2);
    wait_result(&jit, 0);
    // The block's next dispatch installs its code before it runs; the loop then chains to itself in generated
    // code.
    env.0 = [0, 1000];
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Budget);
    let s = crate::testing::tally();
    assert_eq!(
        (s.interpreted, s.translations, env.0[0]),
        (interpreted, 2, 100)
    );
    // To the end of the loop: the state the JIT and the interpreter give.
    let r = jit.run(LOOP, &mut env, 10_000).unwrap();
    assert_eq!(r.exit, Exit::Trap(TrapId(1)));
    for mode in [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
    ] {
        let mut reference = engine(mode);
        let mut env_ref = Counter([0, 1000]);
        let r_ref = reference.run(LOOP, &mut env_ref, 10_000).unwrap();
        assert_eq!((&r.exit, r.pc, env.0), (&r_ref.exit, r_ref.pc, env_ref.0));
    }
}

/// A finished compilation is installed exactly at the next dispatch of its own block, not before.
#[test]
fn a_result_is_installed_at_the_next_dispatch_of_its_block() {
    let mut jit = engine(EngineConfig::production());
    // Block 0 is dispatched once (a second dispatch in the same run could take the result early), then block 1
    // traps.
    let mut env = Counter([0, 1]);
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Trap(TrapId(1)));
    wait_result(&jit, 0);
    // The result has arrived, but nothing dispatched the block since.
    assert!(!jit.is_compiled(0));
    env.0 = [0, 1000];
    run(&mut jit, &mut env, 1);
    assert!(jit.is_compiled(0));
    assert!(!jit.compile_waits(0));
}

/// A block that is not dispatched again is never installed: only the dispatched block takes its result.
#[test]
fn a_result_of_a_block_that_is_not_dispatched_again_is_not_installed() {
    // Gated, with the engine's own compilation: the loop block is dispatched three times in the first run, and
    // an ungated worker could finish its job between two dispatches, install it there and leave nothing to wait
    // for.
    let (mut jit, gate) = gated_with(engine(EngineConfig::production()).own_compile_fn());
    let mut env = Counter([0, 3]);
    // The loop (block 0) runs three times, then the block after it (block 1) once and traps.
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Trap(TrapId(1)));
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
}

/// A function returning 0: a compile result the tests never run.
fn returns_zero(rt: &Runtime) -> Function {
    let mut func = Function::with_name_signature(UserFuncName::default(), rt.signature());
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut fctx);
    let block = b.create_block();
    b.append_block_params_for_function_params(block);
    b.switch_to_block(block);
    let w = b.ins().iconst(types::I64, 0);
    b.ins().return_(&[w]);
    b.seal_all_blocks();
    b.finalize(rt.isa().frontend_config());
    func
}

/// A hybrid engine whose worker compiles a queued job only when the returned gate lets one through (one
/// `send` per job), or when the gate is dropped: what a test queues stays uncompiled, however fast the worker
/// is, until it says so.
fn gated_engine() -> (Engine<u32, (), (), [u32; 2]>, mpsc::Sender<()>) {
    let rt = Runtime::new();
    let mut compiler: Compiler = rt.compiler();
    let func = returns_zero(&rt);
    gated_with(Box::new(move |_| built(&mut compiler, &func)))
}

/// [`gated_engine`] with `compile` as the work a released job does (the engine's own for real code).
fn gated_with(mut compile: CompileFn) -> (Engine<u32, (), (), [u32; 2]>, mpsc::Sender<()>) {
    let (gate, held) = mpsc::channel::<()>();
    let mut jit = engine(EngineConfig::production());
    jit.set_compile_fn(once(Box::new(move |job| {
        // An error means the gate is dropped: no more holding.
        let _ = held.recv();
        compile(job)
    })));
    (jit, gate)
}

/// A block invalidated after its code was compiled is not installed; its retranslation is interpreted again.
#[test]
fn results_of_invalidated_blocks_are_not_installed() {
    let (mut jit, gate) = gated_engine();
    let mut env = Counter([0, 1000]);
    run(&mut jit, &mut env, 1);
    gate.send(()).unwrap();
    wait_result(&jit, 0);
    assert!(jit.write_memory(LOOP, &[0; 4]));
    // The invalidation dropped the result.
    assert!(!jit.compile_waits(0));
    let before = crate::testing::tally().interpreted;
    run(&mut jit, &mut env, 3);
    let s = crate::testing::tally();
    assert!(s.interpreted >= before + 3, "{} {before}", s.interpreted);
    assert_eq!((jit.is_compiled(0), jit.is_compiled(1)), (false, false));
    assert_eq!((s.translations, env.0[0]), (2, 4));
    drop(gate);
}

/// After a code reset, results compiled for the earlier code generation are not installed.
#[test]
fn results_of_an_earlier_code_generation_are_not_installed() {
    let (mut jit, gate) = gated_engine();
    let mut env = Counter([0, 1000]);
    run(&mut jit, &mut env, 1);
    gate.send(()).unwrap();
    wait_result(&jit, 0);
    jit.flush();
    let before = crate::testing::tally().interpreted;
    run(&mut jit, &mut env, 3);
    let s = crate::testing::tally();
    assert!(s.interpreted >= before + 3, "{} {before}", s.interpreted);
    assert!(!jit.is_compiled(0));
    assert_eq!((s.translations, env.0[0]), (2, 4));
    drop(gate);
}

/// A breakpoint set on a block whose compilation finished invalidates the block (its job and cell with it): a
/// run from there stops before it at once (debug.md "Breakpoints"). Once the breakpoint is removed, the block is
/// translated again and runs.
#[test]
fn a_breakpoint_invalidates_a_compiled_block() {
    // Gated, as above: an ungated worker could finish while the first run still dispatches the block.
    let (mut jit, gate) = gated_with(engine(EngineConfig::production()).own_compile_fn());
    let mut env = Counter([0, 1000]);
    run(&mut jit, &mut env, 1);
    gate.send(()).unwrap();
    wait_result(&jit, 0);
    jit.set_breakpoint(LOOP, true);
    let r = jit.run(LOOP, &mut env, 100).unwrap();
    assert_eq!((r.exit, r.pc, env.0[0]), (Exit::Breakpoint, LOOP, 1));
    let translations = crate::testing::tally().translations;
    jit.set_breakpoint(LOOP, false);
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Budget);
    assert!(
        crate::testing::tally().translations > translations,
        "translated again"
    );
    assert_eq!(env.0[0], 101);
}

/// A worker's result for `func` (a function without `Resume` exits), compiled with `compiler`.
fn built(compiler: &mut Compiler, func: &Function) -> Result<Built, CodeError> {
    let code = compiler.compile(func.clone())?;
    Ok(Built {
        code,
        resumes: Vec::new(),
        rest: Vec::new(),
        pinned: crate::hooks::Pinned::default(),
    })
}

/// A function that calls another function by name: code that needs a relocation.
fn needs_relocation(rt: &Runtime) -> Function {
    let mut func = Function::with_name_signature(UserFuncName::default(), rt.signature());
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut fctx);
    let block = b.create_block();
    b.append_block_params_for_function_params(block);
    b.switch_to_block(block);
    let name = b
        .func
        .declare_imported_user_function(UserExternalName::new(0, 0));
    let signature = b.import_signature(Signature::new(rt.isa().default_call_conv()));
    let callee = b.import_function(ExtFuncData {
        name: ExternalName::user(name),
        signature,
        colocated: false,
        patchable: false,
    });
    b.ins().call(callee, &[]);
    let w = b.ins().iconst(types::I64, 0);
    b.ins().return_(&[w]);
    b.seal_all_blocks();
    b.finalize(rt.isa().frontend_config());
    func
}

/// Runs one cycle of the loop at a time until a run fails (the worker's result arrived); the error.
fn first_error(jit: &mut Engine<u32, (), (), [u32; 2]>, env: &mut Counter) -> JitError {
    loop {
        match jit.run(LOOP, env, 1) {
            Err(e) => return e,
            Ok(_) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

/// A code generation error of the worker is an error of the run that installs the result (as in the JIT mode).
#[test]
fn compile_errors_are_run_errors() {
    let rt = Runtime::new();
    let mut compiler: Compiler = rt.compiler();
    let func = needs_relocation(&rt);
    let mut jit = engine(EngineConfig::production());
    jit.set_compile_fn(once(Box::new(move |_| built(&mut compiler, &func))));
    let e = first_error(&mut jit, &mut Counter([0, 1000]));
    assert!(matches!(e, JitError::Codegen(_)), "{e}");
    assert!(e.to_string().contains("needs relocations"), "{e}");
}

/// A panic of the worker is reported by every later dispatch (no silent fallback to the interpreter).
#[test]
fn worker_panics_are_reported_at_every_dispatch() {
    let mut jit = engine(EngineConfig::production());
    jit.set_compile_fn(once(Box::new(|_| panic!("lowering bug"))));
    let mut env = Counter([0, 1000]);
    let first = first_error(&mut jit, &mut env);
    let again = jit.run(LOOP, &mut env, 1).unwrap_err();
    for e in [first, again] {
        assert!(matches!(e, JitError::CompileWorker(_)), "{e}");
        assert_eq!(e.to_string(), "the compile worker failed: lowering bug");
    }
}

/// Without workers a panic of the main thread's compile is reported like a worker's: by every later dispatch, not
/// out of `run` as a panic.
#[test]
fn main_thread_compile_panics_are_reported_at_every_dispatch() {
    let mut jit = engine(execution(1, 0));
    jit.set_compile_fn(once(Box::new(|_| panic!("lowering bug"))));
    let mut env = Counter([0, 1000]);
    let first = first_error(&mut jit, &mut env);
    let again = jit.run(LOOP, &mut env, 1).unwrap_err();
    for e in [first, again] {
        assert!(matches!(e, JitError::CompileWorker(_)), "{e}");
        assert_eq!(e.to_string(), "the compile worker failed: lowering bug");
    }
}

/// A job for block `index` (the counter loop's block, planned).
fn job(index: u32) -> Arc<Job> {
    let rt = Runtime::new();
    let block = counter_block(LOOP);
    let cx = PlanCx {
        layout: &layout(),
        mem: rt.memory(),
        sticky: &BTreeSet::new(),
        env: &Counter([0, 0]),
        specialize: true,
        images: true,
    };
    let planned = plan(block, &cx).unwrap();
    Arc::new(Job::new(index, planned.block, planned.plan, None))
}

/// A worker that records the index of each job, waiting for a permit per job.
fn gated() -> (Pool, mpsc::Sender<()>, Arc<Mutex<Vec<u32>>>) {
    let (permit, permits) = mpsc::channel::<()>();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    let mut compiler = Runtime::new().compiler();
    let func = needs_relocation(&Runtime::new());
    let worker = Pool::spawn(
        1,
        once(Box::new(move |job: &Job| {
            permits.recv().unwrap();
            record.lock().unwrap().push(job.index());
            built(&mut compiler, &func)
        })),
    );
    (worker, permit, seen)
}

/// Waits until `n` jobs were compiled.
fn wait_seen(seen: &Mutex<Vec<u32>>, n: usize) {
    loop {
        if seen.lock().unwrap().len() >= n {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Waits until the compilation of `job` finished.
fn wait_finished(job: &Job) {
    loop {
        if job.ready() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Waits until the worker took `job`.
fn wait_taken(job: &Job) {
    loop {
        if job.state.load(std::sync::atomic::Ordering::Relaxed) != QUEUED {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The queue gives higher execution counts first, then older entries; entries of jobs taken or canceled
/// before are skipped.
#[test]
fn the_queue_orders_by_execution_count_and_skips_stale_entries() {
    let (worker, permit, seen) = gated();
    let (first, low, high, canceled) = (job(0), job(1), job(2), job(3));
    // The worker takes the first job and waits; the others queue up behind it.
    worker.push(1, &first);
    wait_taken(&first);
    worker.push(1, &low);
    worker.push(8, &high);
    worker.push(4, &canceled);
    worker.push(2, &first);
    worker.push(1, &high);
    canceled.cancel();
    for _ in 0..3 {
        permit.send(()).unwrap();
    }
    wait_seen(&seen, 3);
    assert_eq!(*seen.lock().unwrap(), [0, 2, 1]);
    for j in [&first, &low, &high] {
        wait_finished(j);
    }
    let results = [&first, &low, &high, &canceled].map(|j| j.take_result().map(|r| r.is_err()));
    assert_eq!(results, [Some(true), Some(true), Some(true), None]);
    assert!(first.take_result().is_none());
    let a = Entry {
        count: 1,
        seq: 1,
        job: job(0),
    };
    let b = Entry {
        count: 1,
        seq: 1,
        job: job(1),
    };
    assert!(a == b);
}

/// A job canceled while the worker compiles it keeps no result.
#[test]
fn a_job_canceled_while_compiling_keeps_no_result() {
    let (worker, permit, seen) = gated();
    let j = job(0);
    worker.push(1, &j);
    wait_taken(&j);
    j.cancel();
    permit.send(()).unwrap();
    wait_seen(&seen, 1);
    // Dropping the worker waits for the job it compiles.
    drop(worker);
    assert_eq!(
        (
            j.take_result().is_none(),
            j.state.load(std::sync::atomic::Ordering::Relaxed)
        ),
        (true, CANCELED)
    );
}

/// Canceling a job whose compilation finished drops its result (the memory is released, nothing is installed).
#[test]
fn canceling_a_finished_job_drops_its_result() {
    let (worker, permit, _seen) = gated();
    let j = job(0);
    worker.push(1, &j);
    permit.send(()).unwrap();
    wait_finished(&j);
    j.cancel();
    assert_eq!((j.ready(), j.take_result().is_none()), (false, true));
}

/// Dropping the worker cancels the queue: queued jobs are not compiled (the worker finishes at most the one it
/// compiles; here that one fails, as its permit never comes).
#[test]
fn dropping_the_worker_cancels_the_queue() {
    let (worker, permit, seen) = gated();
    let jobs: Vec<_> = (0..4).map(job).collect();
    for j in &jobs {
        worker.push(1, j);
    }
    permit.send(()).unwrap();
    wait_seen(&seen, 1);
    wait_taken(&jobs[1]);
    drop(permit);
    drop(worker);
    assert_eq!(*seen.lock().unwrap(), [0]);
    let states: Vec<u8> = jobs
        .iter()
        .map(|j| j.state.load(std::sync::atomic::Ordering::Relaxed))
        .collect();
    assert_eq!(states, [DONE, TAKEN, CANCELED, CANCELED]);
}

/// The message of a worker panic: a string literal, a formatted string, or none.
#[test]
fn worker_panic_messages() {
    let reasons: [CompileFn; 3] = [
        Box::new(|_| panic!("plain")),
        Box::new(|job: &Job| panic!("job {}", job.index())),
        Box::new(|_| std::panic::panic_any(5)),
    ];
    let mut messages = Vec::new();
    for compile in reasons {
        let worker = Pool::spawn(1, once(compile));
        worker.push(1, &job(7));
        loop {
            if worker.failed() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        match worker.failure() {
            JitError::CompileWorker(why) => messages.push(why),
            other => panic!("{other}"),
        }
    }
    assert_eq!(messages, ["plain", "job 7", "a panic without a message"]);
}

/// Compiled code must be position independent: code that needs a relocation is rejected.
#[test]
fn compiled_code_needs_no_relocations() {
    let rt = Runtime::new();
    let e = rt.compiler().compile(needs_relocation(&rt)).err().unwrap();
    assert_eq!(
        e.to_string(),
        "code generation failed: generated code needs relocations"
    );
}

/// A factory for the compile function of the one worker (or of the main thread) of a test.
fn once(compile: CompileFn) -> impl FnMut() -> CompileFn {
    let mut compile = Some(compile);
    move || compile.take().expect("a test with one compile function")
}

/// The production mode with threshold `k` and `workers` compile threads.
fn execution(k: u32, workers: u16) -> EngineConfig {
    warmup(k, workers, None)
}

/// The production mode with threshold `k` and `workers` compile threads in lockstep with `latency`.
fn locked(k: u32, workers: u16, latency: u32) -> EngineConfig {
    warmup(k, workers, Some(latency))
}

/// A background compiler whose pool has no thread: it only queues what it is asked to.
fn queue_only(k: u32) -> Background {
    Background {
        threshold: NonZeroU32::new(k).unwrap(),
        compile: Compile::Pool(Pool::spawn(0, || {
            panic!("a pool without threads needs no function")
        })),
        lockstep: None,
        observer: super::Observer::default(),
        started: std::cell::Cell::new(0),
        elapsed: std::cell::Cell::new(0),
        start: std::cell::Cell::new(0),
        entered: std::cell::Cell::new(0),
        suffix: std::cell::Cell::new(None),
    }
}

/// The execution counts of the jobs queued in `background` (a pool), ascending.
fn queued_counts(background: &Background) -> Vec<u32> {
    let Compile::Pool(pool) = &background.compile else {
        panic!("not a pool");
    };
    let mut counts: Vec<u32> = lock(&pool.shared.queue)
        .heap
        .iter()
        .map(|e| e.count)
        .collect();
    counts.sort_unstable();
    counts
}

/// K = 1 is the push at counts 1, 2, 4, 8, ... of today; a later K pushes at K and at every power of two above it.
#[test]
fn a_job_is_queued_at_the_threshold_and_at_every_power_of_two_above_it() {
    let table: [(u32, &[u32]); 6] = [
        (1, &[1, 2, 4, 8, 16]),
        (3, &[3, 4, 8, 16]),
        (4, &[4, 8, 16]),
        (5, &[5, 8, 16]),
        (7, &[7, 8, 16]),
        (16, &[16]),
    ];
    for (k, expected) in table {
        let background = queue_only(k);
        let upgrade = Upgrade::new(job(0));
        for count in 1..=20 {
            background.promote(count, &upgrade, 0);
        }
        assert_eq!(queued_counts(&background), expected, "K = {k}");
        assert_eq!(background.started(), expected.len() as u64, "K = {k}");
    }
}

/// Without workers nothing is queued: the job is due from the threshold on, and the main thread compiles it once.
#[test]
fn without_workers_a_job_is_due_at_the_threshold_and_compiled_by_the_main_thread_once() {
    let rt = Runtime::new();
    let mut compiler: Compiler = rt.compiler();
    let func = needs_relocation(&rt);
    let compile = Box::new(move |_: &Job| built(&mut compiler, &func));
    let mut background = Background::start(NonZeroU32::new(3).unwrap(), 0, None, once(compile));
    let [due, later, canceled] = [0, 1, 2].map(|index| Upgrade::new(job(index)));
    canceled.job.cancel();
    for count in 1..=2 {
        background.promote(count, &due, 0);
    }
    assert!(!due.job.ready());
    for u in [&due, &later, &canceled] {
        background.promote(3, u, 0);
    }
    let state = |u: &Upgrade| {
        (
            u.job.ready(),
            u.job.state.load(std::sync::atomic::Ordering::Relaxed),
        )
    };
    assert_eq!(
        [&due, &later, &canceled].map(state),
        [(true, DUE), (true, DUE), (false, CANCELED)]
    );
    // The result is the compile function's; a second collection finds nothing, and later counts do not make the
    // job due again.
    assert!(
        background
            .collect(&due)
            .unwrap()
            .is_some_and(|r| r.is_err())
    );
    assert!(background.collect(&due).unwrap().is_none());
    background.promote(4, &due, 0);
    assert!(!due.job.ready());
    // A canceled job is not collected.
    assert!(background.collect(&canceled).unwrap().is_none());
}

/// The compile jobs begun count the main thread's compilations: one per due job, none for a canceled or collected one.
#[test]
fn the_main_threads_compilations_are_counted_as_begun_jobs() {
    let rt = Runtime::new();
    let mut compiler: Compiler = rt.compiler();
    let func = needs_relocation(&rt);
    let compile = Box::new(move |_: &Job| built(&mut compiler, &func));
    let mut background = Background::start(NonZeroU32::MIN, 0, None, once(compile));
    let [due, canceled] = [0, 1].map(|index| Upgrade::new(job(index)));
    canceled.job.cancel();
    for u in [&due, &canceled] {
        background.promote(1, u, 0);
    }
    assert_eq!(background.started(), 0);
    assert!(background.collect(&due).unwrap().is_some());
    assert!(background.collect(&due).unwrap().is_none());
    assert!(background.collect(&canceled).unwrap().is_none());
    assert_eq!(background.started(), 1);
}

/// Whole blocks are compiled at the dispatch after their K-th execution; without workers by the main thread.
#[test]
fn without_workers_a_block_is_compiled_at_the_dispatch_after_its_threshold() {
    for k in [1, 3] {
        let mut jit = engine(execution(k, 0));
        let mut env = Counter([0, 1000]);
        // One dispatch per cycle: K executions run interpreted, the next dispatch compiles and installs the
        // block, which chains to itself for the rest of the run.
        assert_eq!(run(&mut jit, &mut env, 100), Exit::Budget);
        let s = crate::testing::tally();
        assert_eq!(
            (s.interpreted, jit.is_compiled(0), env.0[0]),
            (u64::from(k), true, 100),
            "K = {k}"
        );
        assert!(!jit.compile_waits(0));
    }
}

/// A block that reached its threshold and is not dispatched again is never compiled.
#[test]
fn without_workers_a_block_that_is_not_dispatched_again_is_never_compiled() {
    let mut jit = engine(execution(1, 0));
    let mut env = Counter([0, 1]);
    // The loop block runs once, then the block after it traps.
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Trap(TrapId(1)));
    assert_eq!((jit.is_compiled(0), jit.compile_waits(0)), (false, true));
    // Its next dispatch compiles it.
    env.0 = [0, 1000];
    run(&mut jit, &mut env, 1);
    assert_eq!((jit.is_compiled(0), jit.compile_waits(0)), (true, false));
}

/// A code generation error of the main thread's compilation is an error of the run that dispatches the block.
#[test]
fn without_workers_compile_errors_are_run_errors() {
    let rt = Runtime::new();
    let mut compiler: Compiler = rt.compiler();
    let func = needs_relocation(&rt);
    let mut jit = engine(execution(1, 0));
    jit.set_compile_fn(once(Box::new(move |_| built(&mut compiler, &func))));
    let mut env = Counter([0, 1000]);
    // The first dispatch is interpreted; the second compiles.
    let e = jit.run(LOOP, &mut env, 3).unwrap_err();
    assert!(matches!(e, JitError::Codegen(_)), "{e}");
    assert!(e.to_string().contains("needs relocations"), "{e}");
}

/// A code reset drops the jobs of the old blocks: the retranslated block starts counting again.
#[test]
fn a_code_reset_drops_due_jobs() {
    let mut jit = engine(execution(3, 0));
    // The loop block runs three times, then the block after it traps: the loop block is due.
    let mut env = Counter([0, 3]);
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Trap(TrapId(1)));
    assert!(jit.compile_waits(0));
    jit.flush();
    // The retranslated block has run once (and a second time when the budget ended): not due.
    env.0 = [0, 1000];
    run(&mut jit, &mut env, 1);
    assert_eq!((jit.is_compiled(0), jit.compile_waits(0)), (false, false));
}

/// With a threshold above 1 and a pool, the block is compiled in the background from its K-th execution on and
/// installed at its next dispatch.
#[test]
fn a_pool_compiles_a_block_after_its_threshold() {
    let mut jit = engine(execution(3, 2));
    // The loop block runs three times, then the block after it traps.
    let mut env = Counter([0, 3]);
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Trap(TrapId(1)));
    assert_eq!(crate::testing::tally().interpreted, 4);
    wait_result(&jit, 0);
    env.0 = [0, 1000];
    assert_eq!(run(&mut jit, &mut env, 100), Exit::Budget);
    assert_eq!(
        (crate::testing::tally().interpreted, jit.is_compiled(0)),
        (4, true)
    );
}

/// A pool whose workers rendezvous: each reports the index of the job it starts, then waits for a release (one
/// `send` per job) and records the job as compiled. The workers' compile functions share the channels.
struct Rendezvous {
    pool: Pool,
    started: mpsc::Receiver<u32>,
    release: mpsc::Sender<()>,
    log: Arc<Mutex<Vec<u32>>>,
}

/// A pool of `workers` rendezvous workers; a worker lingers `linger` after its release.
fn rendezvous(workers: u16, linger: Duration) -> Rendezvous {
    let (start, started) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Arc::new(Mutex::new(released));
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&log);
    let func = needs_relocation(&Runtime::new());
    let pool = Pool::spawn(workers, move || {
        let start = start.clone();
        let released = Arc::clone(&released);
        let seen = Arc::clone(&seen);
        let func = func.clone();
        let mut compiler = Runtime::new().compiler();
        Box::new(move |job: &Job| {
            start.send(job.index()).unwrap();
            released.lock().unwrap().recv().unwrap();
            std::thread::sleep(linger);
            seen.lock().unwrap().push(job.index());
            built(&mut compiler, &func)
        })
    });
    Rendezvous {
        pool,
        started,
        release,
        log,
    }
}

impl Rendezvous {
    /// The index of the next job a worker started.
    fn next_started(&self) -> u32 {
        self.started.recv().expect("a worker starts a job")
    }
}

/// The pool's threads compile jobs at the same time (each job's worker waits for the other's start).
#[test]
fn a_pool_compiles_several_jobs_at_once() {
    let r = rendezvous(2, Duration::ZERO);
    let jobs = [job(0), job(1)];
    for j in &jobs {
        r.pool.push(1, j);
    }
    let mut started = [r.next_started(), r.next_started()];
    started.sort_unstable();
    assert_eq!(started, [0, 1]);
    for _ in 0..2 {
        r.release.send(()).unwrap();
    }
    for j in &jobs {
        wait_finished(j);
    }
}

/// A job pushed twice (a power of two above the threshold) is compiled once, however many threads there are.
#[test]
fn a_job_pushed_twice_is_compiled_once_by_a_pool() {
    let r = rendezvous(2, Duration::ZERO);
    let (twice, other) = (job(0), job(1));
    r.pool.push(1, &twice);
    r.pool.push(2, &twice);
    assert_eq!(r.next_started(), 0);
    // The next job started is the other one: the second entry of the first was skipped as stale.
    r.pool.push(1, &other);
    assert_eq!(r.next_started(), 1);
    for _ in 0..2 {
        r.release.send(()).unwrap();
    }
    wait_finished(&twice);
    wait_finished(&other);
    let mut compiled = r.log.lock().unwrap().clone();
    compiled.sort_unstable();
    assert_eq!(compiled, [0, 1]);
}

/// Dropping a pool waits for every thread: the jobs they compile are finished when it returns.
#[test]
fn dropping_a_pool_joins_every_thread() {
    let r = rendezvous(2, Duration::from_millis(50));
    for index in 0..2 {
        r.pool.push(1, &job(index));
    }
    r.next_started();
    r.next_started();
    for _ in 0..2 {
        r.release.send(()).unwrap();
    }
    let Rendezvous { pool, log, .. } = r;
    drop(pool);
    assert_eq!(log.lock().unwrap().len(), 2);
}

/// When several workers die, the first death is the one reported, the same at every call.
#[test]
fn a_pool_reports_the_first_of_several_dead_workers() {
    let barrier = Arc::new(Barrier::new(2));
    let pool = Pool::spawn(2, || {
        let barrier = Arc::clone(&barrier);
        Box::new(move |job: &Job| {
            // Both workers hold a job before either dies.
            barrier.wait();
            panic!("job {}", job.index())
        })
    });
    pool.push(1, &job(0));
    pool.push(1, &job(1));
    loop {
        if pool.failed() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let first = pool.failure().to_string();
    assert!(
        first.starts_with("the compile worker failed: job "),
        "{first}"
    );
    // Dropping waits for both threads: the second death has been recorded (and ignored) by then.
    let shared = Arc::clone(&pool.shared);
    drop(pool);
    let reported = format!("the compile worker failed: {}", lock(&shared.failure));
    assert_eq!(reported, first);
}
