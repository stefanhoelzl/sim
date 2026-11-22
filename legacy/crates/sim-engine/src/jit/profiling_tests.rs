//! What the code hooks and the environment learn about slow paths (profiling.md "Code hooks", "Roots", "Worker busy
//! time"): the PC of the instruction that makes a slow-path call is in the cell its `SlowCall` site sets when the
//! environment hears of the call (`EngineProbe::At`), in every tier; acting hooks change no result; an early exit is a
//! site with the cycles it skips; and the compile workers time their jobs with the hooks' clock.
#![forbid(unsafe_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sim_ir::{
    AccessKind, BlockStart, Builder, HelperId, RegId, Terminator, Translation, TrapId, Ty,
};
use sim_types::{Size, StateLayout, StateSlot};

use super::{Engine, EngineConfig, Env};
use crate::hooks::{Actions, CodeHooks, Site, SlowCall, Unit};
use crate::testing::{self, EverySite, SiteKind};
use crate::tests::warmup;
use crate::{Access, BusCx, EngineProbe, Exit, RegionKind};

/// The block of [`Slowpoke`]: three instructions, one slow load, store and helper call each.
const ENTRY: u32 = 0x2000_0000;
/// An address no region maps: every access is a slow path.
const MMIO: u32 = 0x4000_0000;
/// What [`Slowpoke::read`] returns.
const READ: u32 = 0x55;
/// What [`Slowpoke::helper`] returns.
const HELPED: u64 = 9;
/// The fault of a faulty access or helper call.
const FAULT: u32 = 7;

/// A slow-path probe as [`Slowpoke`] keeps it: the call with the PC its site set, or what the slow path served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slow {
    At(SlowCall, u32),
    Served { store: bool, code: bool },
}

/// Registers: 0 the address, 1 the loaded value, 2 the helper's result.
struct Slowpoke {
    regs: [u32; 3],
    /// Whether the load asks the run to stop after its instruction.
    stop: bool,
    /// Whether the helper call asks the run to stop after its instruction.
    stop_helper: bool,
    /// Whether the slow store asks the run to stop after its instruction.
    stop_store: bool,
    /// Whether the slow load, store and helper call fault.
    faulty: [bool; 3],
    /// The hooks whose `SlowCall` sites set the PC (none: plain hooks).
    hooks: Option<Arc<EverySite>>,
    probes: Vec<Slow>,
}

impl Slowpoke {
    fn new(stop: bool, hooks: Option<Arc<EverySite>>) -> Self {
        Self {
            regs: [MMIO, 0, 0],
            stop,
            stop_helper: false,
            stop_store: false,
            faulty: [false; 3],
            hooks,
            probes: Vec::new(),
        }
    }

    /// The PCs of the slow-path calls the probes announced.
    fn pcs(&self) -> Vec<u32> {
        self.probes
            .iter()
            .filter_map(|p| match *p {
                Slow::At(_, pc) => Some(pc),
                Slow::Served { .. } => None,
            })
            .collect()
    }
}

impl Env for Slowpoke {
    type Fault = u32;
    type State = [u32; 3];
    type Config = ();
    type Entry = ();

    fn probe(&mut self, probe: EngineProbe<'_>) {
        match probe {
            EngineProbe::At { call } => {
                let pc = self.hooks.as_ref().map_or(0, |h| h.count(SiteKind::SlowPc));
                self.probes.push(Slow::At(call, u32::try_from(pc).unwrap()));
            }
            EngineProbe::Served { store, code } => self.probes.push(Slow::Served { store, code }),
            _ => {}
        }
        testing::probe(probe);
    }

    fn registers(&mut self) -> &mut [u32; 3] {
        &mut self.regs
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
        let pc = start.pc;
        let mut b = Builder::new(pc);
        b.instr(pc, 1);
        let addr = b.get_reg(Ty::I32, RegId(0));
        let loaded = b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false));
        b.set_reg(RegId(1), loaded);
        b.instr(pc + 2, 1);
        b.store(addr, loaded, Size::Word, (AccessKind::Data, false));
        b.instr(pc + 4, 1);
        let helped = b.call_ret(Ty::I32, HelperId(3), &[]);
        b.set_reg(RegId(2), helped);
        let block = b.finish(Terminator::Trap(TrapId(1))).unwrap();
        Ok(Translation {
            block,
            len: 6,
            leaves_default: true,
        })
    }

    fn read(&mut self, _: Access, cx: &mut BusCx<'_>) -> Result<u32, u32> {
        if self.faulty[0] {
            return Err(FAULT);
        }
        if self.stop {
            cx.request_exit();
        }
        Ok(READ)
    }

    fn write(&mut self, _: Access, _: u32, cx: &mut BusCx<'_>) -> Result<(), u32> {
        if self.faulty[1] {
            return Err(FAULT);
        }
        if self.stop_store {
            cx.request_exit();
        }
        Ok(())
    }

    fn helper(&mut self, _: HelperId, _: &[u64], cx: &mut BusCx<'_>) -> Result<u64, u32> {
        if self.faulty[2] {
            return Err(FAULT);
        }
        if self.stop_helper {
            cx.request_exit();
        }
        Ok(HELPED)
    }
}

fn layout() -> StateLayout {
    let slot = |offset| StateSlot {
        name: "r",
        offset,
        width: 4,
    };
    StateLayout::from_vec(vec![slot(0), slot(4), slot(8)]).unwrap()
}

/// An engine in `execution` with `hooks`.
fn engine(execution: EngineConfig, hooks: Arc<dyn CodeHooks>) -> Engine<u32, (), (), [u32; 3]> {
    let mut jit = Engine::new(
        sim_types::LayoutOf::fit(layout()).unwrap(),
        execution,
        hooks,
    );
    jit.add_region(ENTRY, 0x1000, RegionKind::Ram).unwrap();
    jit
}

/// An engine in `execution` with hooks that act at every site, and the hooks.
fn acting(execution: EngineConfig) -> (Engine<u32, (), (), [u32; 3]>, Arc<EverySite>) {
    let hooks = EverySite::new();
    (engine(execution, Arc::<EverySite>::clone(&hooks)), hooks)
}

/// The tiers: compiled first, interpreted only, and interpreted until the second run, then compiled.
fn tiers() -> [EngineConfig; 3] {
    [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
        warmup(2, 0, None),
    ]
}

/// The `SlowCall` site of each slow-path call has set its instruction's PC when the environment hears of the call, in
/// compiled code and in the interpreter alike; the results are those of an engine whose hooks do not act.
#[test]
fn slow_path_calls_announce_the_pc_of_their_instruction_in_every_tier() {
    for execution in tiers() {
        let (mut jit, hooks) = acting(execution);
        for run in 0..3 {
            let mut env = Slowpoke::new(false, Some(Arc::clone(&hooks)));
            let r = jit.run(ENTRY, &mut env, 1 << 20).unwrap();
            assert_eq!(r.exit, Exit::Trap(TrapId(1)), "{execution:?} run {run}");
            assert_eq!(env.regs, [MMIO, READ, 9], "{execution:?} run {run}");
            let pcs = [ENTRY, ENTRY + 2, ENTRY + 4];
            assert_eq!(env.pcs(), pcs, "{execution:?} run {run}");
        }
        let mut plain = Slowpoke::new(false, None);
        let mut other = engine(execution, testing::no_hooks());
        other.run(ENTRY, &mut plain, 1 << 20).unwrap();
        assert_eq!(plain.regs, [MMIO, READ, 9], "{execution:?} without actions");
    }
}

/// A slow load that asks the run to stop after its instruction: the rest of the instruction (the register write) is
/// done and the run ends there, in every tier; the generated code returns to the interpreter, which finishes the
/// instruction from the program of the block's plan, and the PC of the load is announced.
#[test]
fn a_stopping_slow_load_finishes_its_instruction_in_every_tier() {
    for execution in tiers() {
        let (mut jit, hooks) = acting(execution);
        let mut other = engine(execution, testing::no_hooks());
        for run in 0..3 {
            let mut plain = Slowpoke::new(true, None);
            let r = other.run(ENTRY, &mut plain, 1 << 20).unwrap();
            assert_eq!(
                (r.pc, plain.regs),
                (ENTRY + 2, [MMIO, READ, 0]),
                "{execution:?} without actions, run {run}"
            );
            let mut env = Slowpoke::new(true, Some(Arc::clone(&hooks)));
            let r = jit.run(ENTRY, &mut env, 1 << 20).unwrap();
            assert_eq!(r.pc, ENTRY + 2, "{execution:?} run {run}");
            assert_eq!(env.regs, [MMIO, READ, 0], "{execution:?} run {run}");
            assert_eq!(env.pcs(), [ENTRY], "{execution:?} run {run}");
        }
    }
}

/// The same for a slow helper call, the block's last instruction: its result is written and the block ends in its trap,
/// with acting hooks or without.
#[test]
fn a_stopping_helper_call_finishes_its_instruction_in_every_tier() {
    for execution in tiers() {
        let (mut plain, (mut profiled, _)) =
            (engine(execution, testing::no_hooks()), acting(execution));
        for run in 0..3 {
            for jit in [&mut plain, &mut profiled] {
                let mut env = Slowpoke::new(false, None);
                env.stop_helper = true;
                let r = jit.run(ENTRY, &mut env, 1 << 20).unwrap();
                assert_eq!(
                    (r.exit, env.regs),
                    (Exit::Trap(TrapId(1)), [MMIO, READ, 9]),
                    "{execution:?} run {run}"
                );
            }
        }
    }
}

/// A faulting slow load, store or helper call ends the run with the fault at its instruction, in every tier, with
/// acting hooks or without.
#[test]
fn a_faulting_slow_access_or_helper_call_faults_at_its_instruction_in_every_tier() {
    for execution in tiers() {
        for (which, at) in [(0, ENTRY), (1, ENTRY + 2), (2, ENTRY + 4)] {
            faults_at(execution, which, at);
        }
    }
}

/// Three runs with the faulting call `which` (0 load, 1 store, 2 helper), without and with acting hooks: each faults at
/// `at`.
fn faults_at(execution: EngineConfig, which: usize, at: u32) {
    let (mut plain, (mut profiled, _)) =
        (engine(execution, testing::no_hooks()), acting(execution));
    for (run, jit) in (0..3).flat_map(|run| [(run, false), (run, true)]) {
        let jit = if jit { &mut profiled } else { &mut plain };
        let mut env = Slowpoke::new(false, None);
        env.faulty[which] = true;
        let r = jit.run(ENTRY, &mut env, 1 << 20).unwrap();
        let context = format!("{execution:?} {which} {run}");
        assert_eq!((r.exit, r.pc), (Exit::Fault(FAULT), at), "{context}");
    }
}

/// A tick every time it is read.
fn tick() -> u64 {
    static TICKS: AtomicU64 = AtomicU64::new(0);
    TICKS.fetch_add(1, Ordering::Relaxed) + 1
}

/// Hooks without actions whose workers' clock is `clock`.
struct Clocked(Option<fn() -> u64>);

impl CodeHooks for Clocked {
    fn at(&self, _: Site, _: &mut Actions) {}

    fn installed(&self, _: Unit, _: u32, _: u64) {}

    fn worker_clock(&self) -> Option<fn() -> u64> {
        self.0
    }
}

/// Runs the block four times with background compilation on `workers` threads in lockstep, with the workers' clock
/// `clock`; the worker busy ticks after each run.
fn worker_ticks(clock: Option<fn() -> u64>, workers: u16) -> Vec<u64> {
    let execution = warmup(1, workers, (workers > 0).then_some(1));
    let mut jit = engine(execution, Arc::new(Clocked(clock)));
    let ticks = (0..4)
        .map(|_| {
            jit.run(ENTRY, &mut Slowpoke::new(false, None), 1 << 20)
                .unwrap();
            jit.worker_busy()
        })
        .collect();
    assert!(jit.compile_jobs() > 0);
    ticks
}

/// PROF1-28-lockstep-full (engine side): the workers' time on their jobs is measured with the hooks' clock; the main
/// thread's compilation (no workers) is the `Install` frame's, and hooks without a clock time nothing. The busy time
/// only grows: a profile covers the whole run.
#[test]
fn workers_time_their_jobs_with_the_hooks_clock() {
    let timed = worker_ticks(Some(tick), 1);
    assert!(timed[3] > 0, "{timed:?}");
    assert!(timed.windows(2).all(|w| w[0] <= w[1]), "{timed:?}");
    assert_eq!(worker_ticks(Some(tick), 0), [0; 4]);
    assert_eq!(worker_ticks(None, 1), [0; 4]);
}

/// An engine with the pages after the block's: regions side by side, so that an access at their border crosses into
/// another region.
fn engine_with_neighbors(
    execution: EngineConfig,
) -> (Engine<u32, (), (), [u32; 3]>, Arc<EverySite>) {
    let (mut jit, hooks) = acting(execution);
    for page in 1..3 {
        jit.add_region(ENTRY + page * 0x1000, 0x1000, RegionKind::Ram)
            .unwrap();
    }
    (jit, hooks)
}

/// The slow-path probes (not the frames) of `runs` runs of the block with the address `addr` in its register 0, one
/// list per run.
fn probes_at(execution: EngineConfig, addr: u32, runs: u32) -> Vec<Vec<Slow>> {
    let (mut jit, hooks) = engine_with_neighbors(execution);
    (0..runs)
        .map(|run| {
            let mut env = Slowpoke::new(false, Some(Arc::clone(&hooks)));
            env.regs[0] = addr;
            let r = jit.run(ENTRY, &mut env, 1 << 20).unwrap();
            assert_eq!(r.exit, Exit::Trap(TrapId(1)), "{execution:?} run {run}");
            env.probes
        })
        .collect()
}

/// A load and a store across the border of two regions are done by the engine's slow path itself, which says so
/// (`crossing`, not `code`), after the call and its PC, in every tier; the environment is not asked.
#[test]
fn a_slow_path_that_serves_an_access_itself_says_it_crossed() {
    for execution in tiers() {
        for (run, p) in probes_at(execution, ENTRY + 0x1FFE, 3).iter().enumerate() {
            let served = |store| Slow::Served { store, code: false };
            let expected = [
                Slow::At(SlowCall::Load, ENTRY),
                served(false),
                Slow::At(SlowCall::Store, ENTRY + 2),
                served(true),
                Slow::At(SlowCall::Helper, ENTRY + 4),
            ];
            assert_eq!(p, &expected, "{execution:?} run {run}");
        }
    }
}

/// A store into a page that holds translated code is served by the slow path as `code`; a load from it is fast.
#[test]
fn a_store_into_a_code_page_says_it_hit_code() {
    for execution in tiers() {
        for (run, p) in probes_at(execution, ENTRY + 0x100, 2).iter().enumerate() {
            let expected = [
                Slow::At(SlowCall::Store, ENTRY + 2),
                Slow::Served {
                    store: true,
                    code: true,
                },
                Slow::At(SlowCall::Helper, ENTRY + 4),
            ];
            assert_eq!(p, &expected, "{execution:?} run {run}");
        }
    }
}

/// PROF1-26-region-sites: a slow store that asks the run to stop leaves through an exit block that refunds the
/// skipped instruction's cycle: the exit is an `EarlyExit` site with that cycle (profiling.md "The estimate for
/// generated code"). Without actions the same exit has no action code.
#[test]
fn an_early_exit_is_a_site_with_the_skipped_cycles() {
    let skipped = |stop_store: bool| {
        let (mut jit, hooks) = acting(EngineConfig::compile_first());
        let mut env = Slowpoke::new(false, Some(Arc::clone(&hooks)));
        env.stop_store = stop_store;
        jit.run(ENTRY, &mut env, 1 << 20).unwrap();
        assert_eq!(hooks.count(SiteKind::BlockEntry), 1);
        hooks.count(SiteKind::EarlyExit)
    };
    // Three instructions of one cycle each; the stop skips the last one.
    assert_eq!((skipped(false), skipped(true)), (0, 1));
    let size = |hooks: Arc<dyn CodeHooks>| {
        let mut jit = engine(EngineConfig::compile_first(), hooks);
        let mut env = Slowpoke::new(false, None);
        env.stop_store = true;
        jit.run(ENTRY, &mut env, 1 << 20).unwrap();
        jit.cache_size().code_bytes
    };
    assert!(size(testing::no_hooks()) < size(EverySite::new()));
}
