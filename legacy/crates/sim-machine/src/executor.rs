//! Executors (machine-description.md "Run"): the machine is not generic over the core; it holds its core as a
//! [`Executor`] and calls it once per stop granule of a run (one `dyn` call). [`EngineExecutor`] is the executor of
//! a [`Cpu`], written once and monomorphized per core type: its slice runs the JIT on the core's registers in
//! place, with static calls of `C::on_event` and the core's helpers; slow paths into the machine are `dyn` (the
//! non-generic [`System`], `fault.rs`).

use std::sync::Arc;

use sim_engine::{
    Access, BusCx, CacheSize, CodeHooks, CodeRange, ConstTarget, Engine, EngineConfig,
    EngineMemory, EngineProbe, Env, Exit as EngineExit, MapError, MappingId, RegionKind, RunResult,
};
use sim_isa::InstructionSet;
use sim_profile::{Component, Root};
use sim_types::image::{ImagePage, MappedLayout};
use std::any::Any;
use std::marker::PhantomData;

use serde::{Deserialize, Serialize};
use sim_periph::model::ModelDef;
use sim_periph::state::{self, StateError};
use sim_periph::{
    Attrs, CheckedCore, ConfigOf, CoreInstance, CoreSnapshot, Cpu, DebugTransfer, EntryOf,
    HelperCall, Instance, Instant, Request, Response, RunEnd,
};
use sim_types::{AccessKind, BusFault, CoreBus, CoreEvent, Size};

use crate::cpu_clock::{HeldTimes, RunWords};
use crate::error::{Exit, MachineError};
use crate::fault::{Fault, Stop, stop_of};
use crate::held::LogKey;
use crate::host::{CoreAccesses, GuestMem, MachineHosts, kept_timing};
use crate::profiling::{CountingHooks, NoopHooks, ProfileHooks, RecordingHooks, key, plan_key};
use crate::recorder::Kind;
use crate::system::{CPU, CoreState, CpuAccess, Cx, Fires, Plan, Replay, System};

/// What runs guest code: every slice of the run loop up to an end per call, plus what the machine reaches of it
/// between slices (the core in its slot, guest memory, the JIT's counters).
pub(crate) trait Executor: Any + Send {
    /// Slices of the run loop until one ends the run before `end` or reaches it. The instantiation is the
    /// recorder's, fixed for the machine's life (profiling.md "Choosing the instantiation").
    ///
    /// # Errors
    /// A host-side failure ([`MachineError`]).
    fn slices(&mut self, sys: &mut System, end: Instant) -> Result<Exit, MachineError>;
    /// One step of the run loop up to the run's `end`, without profiling; `Some` ends the run (tests that look between
    /// slices).
    ///
    /// # Errors
    /// A host-side failure ([`MachineError`]).
    #[cfg(test)]
    fn slice(&mut self, sys: &mut System, end: Instant) -> Result<Option<Exit>, MachineError>;
    /// The core in its slot, its guest registers for a debugger's register transfers, and guest memory, for the
    /// system between slices.
    fn parts(
        &mut self,
    ) -> (
        &mut dyn Instance<MachineHosts>,
        &mut dyn DebugTransfer<MachineHosts>,
        &mut dyn GuestMem,
    );

    /// The core in its slot (slot 0).
    fn core(&self) -> &dyn Instance<MachineHosts>;
    /// The core with its guest registers (its [`CoreInstance`]), for the typed view of the machine's owner.
    fn core_instance(&self) -> &dyn Any;
    /// Guest memory.
    fn memory(&self) -> &dyn GuestMem;
    /// Adds a memory region (at build).
    ///
    /// # Errors
    /// The region does not fit guest memory ([`MapError`]).
    fn add_region(&mut self, base: u32, size: u32, kind: RegionKind) -> Result<(), MapError>;
    /// Maps a register block's image at a window site (at build, `Engine::add_image`).
    fn add_image(&mut self, base: u32, image: Arc<[ImagePage]>, layout: MappedLayout) -> MappingId;
    /// The image mapping and slot a word load at `addr` reads (an inspection seam, `GuestMemory::image_at`).
    fn image_at(&self, addr: u32) -> Option<(MappingId, u16)>;
    /// Sets a kind byte of an image mapping between runs (tests that serve an access from the image before the
    /// machine sets kinds itself).
    #[cfg(test)]
    fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8);
    /// Sets a word of an image mapping between runs, through guest memory as the machine sees it (`GuestMem`).
    #[cfg(test)]
    fn set_image_word(&mut self, mapping: MappingId, slot: u16, value: u32);
    /// Sets a formula record of an image mapping between runs, through guest memory as the machine sees it
    /// (`GuestMem`).
    #[cfg(test)]
    fn set_formula(
        &mut self,
        mapping: MappingId,
        slot: u16,
        record: &sim_types::image::FormulaRecord,
    );
    /// What the JIT's code cache holds now.
    fn cache_size(&self) -> CacheSize;
    /// The host memory the JIT holds, by use.
    fn memory_use(&self) -> EngineMemory;
    /// Where the generated code of the live blocks is.
    fn code_ranges(&self) -> Vec<CodeRange>;
    /// Compile jobs the JIT's background compiler has begun (a counter).
    fn compile_jobs(&self) -> u64;
    /// Lockstep: the core cycle from which the JIT's virtual compile worker is idle (0 without lockstep).
    fn lockstep_idle_at(&self) -> u64;
    /// The guest memory regions as `(base, size, kind)`, in the order they were added.
    fn regions(&self) -> Vec<(u32, u32, RegionKind)>;
    /// The core's part of a snapshot, at a snapshot point: the core with its guest registers, guest memory, the
    /// last run's pending stop.
    fn save(&self) -> Vec<u8>;
    /// The core part `bytes` hold ([`Executor::save`] of an executor of the same core and regions), for
    /// [`Executor::restore`]; decoding changes nothing.
    ///
    /// # Errors
    /// [`StateError`] if the bytes do not read back as such a part.
    fn decode(&mut self, bytes: &[u8]) -> Result<Box<dyn Any + Send>, StateError>;
    /// Restore in place at `now` of the part [`Executor::decode`] gave: the core and its registers, guest memory
    /// and the pending stop take it; the JIT's code cache and its code page flags are flushed (core-machine.md
    /// "Translation inputs") and the core's breakpoints are handed to the JIT again.
    fn restore(&mut self, part: Box<dyn Any + Send>, now: Instant);
    /// The host ticks the JIT's compile workers spent on their jobs (profiling.md "Time the workers are busy").
    fn worker_busy(&self) -> u64;
}

/// The JIT of core `C`.
type CoreJit<C> = Engine<Fault, ConfigOf<C>, EntryOf<C>, <C as sim_types::CoreModel>::Registers>;

/// The executor of core `C`: the core in its slot (slot 0) with its JIT, which owns guest memory.
pub(crate) struct EngineExecutor<C: Cpu + ModelDef> {
    core: CoreInstance<C>,
    jit: CoreJit<C>,
    /// The version of the processor clock's cycle times the JIT's run times hold.
    held: HeldTimes,
    /// The last run's stop at its program counter with its stop cycles, for `on_event` with its event once the
    /// events up to the CPU position are processed (snapshot state: the stop, not the event, so the core's trap
    /// type needs no serde).
    pending: Option<(Stop, u32, u64)>,
    /// The breakpoint addresses the JIT's blocks were compiled against, in the core's order ([`Cpu::breakpoints`]).
    breakpoints: Vec<u32>,
    /// The core's Debug-state exits ([`Cpu::debug_restarts`]) after which an instruction ran: a run starting
    /// at a newer count resumes from Debug state (debug.md "Run control").
    restarts: u32,
}

impl<C: Cpu + ModelDef> EngineExecutor<C> {
    /// `core` with a JIT of options `config` and the recorder's code `hooks`, and no guest memory yet.
    pub(crate) fn new(
        core: CoreInstance<C>,
        config: EngineConfig,
        hooks: Arc<dyn CodeHooks>,
    ) -> Self {
        let jit = Engine::with_exit_targets(C::LAYOUT.clone(), config, hooks, C::is_exit_target);
        let restarts = core.model().debug_restarts();
        Self {
            core,
            jit,
            held: HeldTimes::default(),
            pending: None,
            breakpoints: Vec::new(),
            restarts,
        }
    }

    /// Runs `f` on the system with the core and the JIT's memory.
    fn with_cx<R>(&mut self, sys: &mut System, f: impl FnOnce(&mut System, &mut Cx<'_>) -> R) -> R {
        let (core, debug, mem) = self.parts();
        f(
            sys,
            &mut Cx {
                core: Some(core),
                debug: Some(debug),
                mem,
            },
        )
    }

    /// `on_event` with the pending stop's event (or `Pending`) at the CPU position; its cycles advance the
    /// CPU.
    fn core_event<P: ProfileHooks>(&mut self, sys: &mut System) {
        let ev = self
            .pending
            .take()
            .map_or(CoreEvent::Pending, |(stop, pc, cycles)| {
                self.event_of(stop, pc, cycles).0
            });
        let t = sys.cpu_time();
        // The open instant is joined at its own time and ended before a later one.
        if sys.is_open() && t != sys.now() {
            self.with_cx(sys, System::end_open);
        }
        let root = Root::Pc(C::pc(self.core.registers()));
        P::event_begin(&mut sys.frames, || self.core.model().active_set());
        P::open(&mut sys.frames, key(root, Component::Nvic));
        let cycles = core_call(
            &mut self.core,
            sys,
            &mut self.jit,
            t,
            |core, fx, regs, bus| core.on_event(fx, regs, ev, bus),
        );
        let root = P::event_end(&mut sys.frames, root, || {
            (self.core.model().active_set(), C::pc(self.core.registers()))
        });
        P::close(&mut sys.frames);
        sys.advance_cpu(cycles.get());
        P::root(&mut sys.frames, root);
        P::open(&mut sys.frames, key(root, Component::Reconcile));
        self.with_cx(sys, |sys, cx| {
            sys.open_instant::<P>(cx, t, Fires::BeforeNow);
        });
        P::close(&mut sys.frames);
        self.sync_breakpoints();
    }

    /// A JIT run with `budget` (`None`: one instruction) whose blocks end before `deadline`, its CPU accesses made as
    /// `making` says.
    fn execute<P: ProfileHooks, M: Making>(
        &mut self,
        sys: &mut System,
        budget: Option<i64>,
        deadline: Instant,
        making: M,
    ) -> Result<(), MachineError> {
        // A step's one instruction counts as a budget of 0 (its cycles are within the run clock's overrun).
        let cycles = budget.and_then(|b| u64::try_from(b).ok()).unwrap_or(0);
        sys.begin_run(deadline, cycles);
        // The run times of counter formulas (mmio.md "Register image"); none for a step, whose one instruction may
        // access past its budget, so its formula loads are calls. The cycle times only when they changed.
        match budget.map_or(RunWords::Start(None), |_| {
            sys.run_words(&mut self.held, cycles)
        }) {
            RunWords::Start(n0) => self.jit.set_run_start(n0),
            RunWords::All(words) => self.jit.set_run_times(Some(words)),
        }
        // Lockstep's clock is the core's cycles, sleep included (execution.md "Lockstep").
        self.jit.set_guest_time(sys.cpu.get());
        let pc = C::pc(self.core.registers());
        P::open(&mut sys.frames, key(Root::Pc(pc), Component::Jit));
        P::root(&mut sys.frames, Root::Pc(pc));
        let restarts = self.core.model().debug_restarts();
        let mut env = RunEnv::<C, P, M> {
            core: &mut self.core,
            sys: &mut *sys,
            resumed: restarts != self.restarts,
            making,
            probe: PhantomData,
        };
        let result = match budget {
            Some(budget) => self.jit.run(pc, &mut env, budget),
            None => self.jit.step(pc, &mut env),
        };
        // The run frame counts no calls: the entries of the blocks it ran are the code hooks' counts, which the
        // profiler adds to this frame's key when it collects (profiling.md "Code hooks").
        P::close_counted(&mut sys.frames, 0);
        // A run the JIT refused ran nothing and ended where it started: it has no run hook, so where the core's
        // instructions resume stays for the run that tries again (core-machine.md "The core boundary").
        let r = result.map_err(MachineError::from)?;
        // The resumed instruction ran once the run consumed cycles (a run may end before its first block).
        if r.cycles > 0 {
            self.restarts = restarts;
        }
        self.after_run::<P>(sys, r)
    }

    /// The replay `replay` of the CPU's stopped instruction (`held.rs`), before the core's `on_event`: at the
    /// completion's instant the paused walk resumes, and where its access answered, the instruction runs again as one
    /// step whose accesses the log answers; where it completes, the CPU ends at the later of its own end from its
    /// first start and its replay's start. Where the resumed walk pauses again or its answer holds the CPU, the
    /// instruction doesn't run: the step ends with the instant of the resume at the completion, the CPU held.
    #[cold]
    #[inline(never)]
    fn replay<P: ProfileHooks>(
        &mut self,
        sys: &mut System,
        replay: Replay,
    ) -> Result<(), MachineError> {
        if !self.with_cx(sys, |sys, cx| sys.resume_cpu(cx, replay)) {
            self.with_cx(sys, System::end_run::<P>);
            return Ok(());
        }
        let before = sys.cpu;
        sys.held.log.rewind();
        let ran = self.execute::<P, Replayed>(sys, None, Instant::MAX, Replayed(replay.at));
        sys.replay_ended(replay.start, before);
        ran
    }

    /// After a run the JIT ran: the core's run hook, then [`EngineExecutor::finish`]. The executor reads the run's
    /// stop first: a translate error leaves no stop for `on_event`, so the hook gets [`RunEnd::Retry`] and the core's
    /// instructions resume at the run's end (core-machine.md "The core boundary").
    #[expect(
        clippy::inline_always,
        reason = "the run's end that `execute` inlined before it was split out, so a test can feed it a run result; \
                  `finish` states the measured cost of a call here"
    )]
    #[inline(always)]
    fn after_run<P: ProfileHooks>(
        &mut self,
        sys: &mut System,
        r: RunResult<Fault>,
    ) -> Result<(), MachineError> {
        // The run ends at its last cycle's end, the time of an access that many cycles into it (the CPU position moves
        // only in `finish`).
        let cycles = self.retired_cycles(&r);
        // The engine made the switches and evictions of its views the run handed over as the run ended.
        sys.follow_views(&mut self.jit);
        let ended = sys.access_time(r.cycles);
        let ran = (r.pc, r.cycles, r.stop_cycles);
        let stop = stop_of(r.exit, r.pc);
        let end = match stop {
            Ok(_) => RunEnd::Stopped,
            Err(_) => RunEnd::Retry,
        };
        run_ended(&mut self.core, sys, &mut self.jit, (ended, cycles, end));
        self.finish::<P>(sys, stop, ran)
    }

    /// The cycles of `result` that belong to retired instructions: all but those of the instruction the run
    /// stopped at if that did not complete. A fault does not retire its instruction, nor does a trap the core
    /// resumes at that instruction (a trap that resumes past it, like `SVC`, does), nor a branch to an exit
    /// target (a pended exception return advances nothing; the core retires the cycles of one it takes as a plain
    /// branch, `CoreEvent::IndirectBranch`) [DDI0553 rB.z §E2.1.407 p.2082-2083].
    fn retired_cycles(&self, result: &RunResult<Fault>) -> u64 {
        let completed = match result.exit {
            EngineExit::Trap(id) => {
                let trap = self.core.model().instruction_set().trap(id);
                C::trap_resume(trap, result.pc) != result.pc
            }
            EngineExit::Fault(_) | EngineExit::IndirectBranch => false,
            _ => true,
        };
        if completed {
            result.cycles
        } else {
            result.cycles - result.stop_cycles
        }
    }

    /// After a run: the CPU position, the event for `on_event`, the instant of the run's slow paths.
    #[expect(
        clippy::inline_always,
        reason = "s3_timer callgrind, gate profile: +19.5 k host instructions per 1 ms slice (with \
                  `sync_breakpoints`) when the two instantiations of `execute` (profiling.md \"Choosing the \
                  instantiation\") call it instead of \
                  inlining it as their one caller did (A-profiling-mode 2a)"
    )]
    #[inline(always)]
    fn finish<P: ProfileHooks>(
        &mut self,
        sys: &mut System,
        stop: Result<Stop, MachineError>,
        (at, cycles, stop_cycles): (u32, u64, u64),
    ) -> Result<(), MachineError> {
        sys.advance_cpu(cycles);
        stop.map(|stop| {
            let (_, pc) = self.event_of(stop, at, stop_cycles);
            C::set_pc(self.core.registers_mut(), pc);
            self.pending = Some((stop, at, stop_cycles));
            // The instant of the run's slow paths is rooted at the last of them (profiling.md "Roots").
            P::open_at(&mut sys.frames, Component::Reconcile, 0, 0);
            self.with_cx(sys, System::end_run::<P>);
            P::close(&mut sys.frames);
        })
    }

    /// The event `on_event` gets for a run's `stop` at `pc` (every stop: `Ran` for a used-up budget, a single
    /// step or a requested exit, core-machine.md "The run loop" step 4), and the program counter `CoreEvent` documents
    /// for it (the run's end sets it). A stalled instruction stays at its `pc` and gets `Ran` once its hold ends
    /// ([`Plan::Resume`]): the core may take an exception before it runs the instruction again.
    fn event_of(&self, stop: Stop, pc: u32, stop_cycles: u64) -> (CoreEvent<C::Trap>, u32) {
        match stop {
            Stop::Budget | Stop::Stepped | Stop::Requested | Stop::Held => (CoreEvent::Ran, pc),
            Stop::Trap(id) => {
                let trap = self.core.model().instruction_set().trap(id);
                (CoreEvent::Trap(trap), C::trap_resume(trap, pc))
            }
            Stop::Wait(kind) => {
                let (wait, next) = C::wait_exit(kind, pc);
                (CoreEvent::Wait(wait), next)
            }
            Stop::Indirect => (
                CoreEvent::IndirectBranch {
                    target: pc,
                    stop_cycles,
                },
                pc,
            ),
            Stop::Breakpoint => (CoreEvent::Breakpoint(pc), pc),
            Stop::Bus(fault) => (CoreEvent::BusFault(fault), pc),
        }
    }

    /// The instant at `t` (time-driven work: rooted at `guest:(time)`, profiling.md "Roots").
    fn instant<P: ProfileHooks>(&mut self, sys: &mut System, t: Instant) {
        P::root(&mut sys.frames, Root::Time);
        P::open(&mut sys.frames, key(Root::Time, Component::Reconcile));
        self.with_cx(sys, |sys, cx| sys.open_instant::<P>(cx, t, Fires::UpToNow));
        P::close(&mut sys.frames);
    }

    /// A wait with nothing to run (a halted core, host input), rooted at `idle` (profiling.md "Roots"): `f` on the
    /// system.
    fn idle<P: ProfileHooks, R>(
        &mut self,
        sys: &mut System,
        f: impl FnOnce(&mut System, &mut Cx<'_>) -> R,
    ) -> R {
        P::root(&mut sys.frames, Root::Idle);
        P::open(&mut sys.frames, key(Root::Idle, Component::Reconcile));
        let r = self.with_cx(sys, f);
        P::close(&mut sys.frames);
        r
    }

    /// [`Executor::slices`] in the instantiation `P`.
    fn slices_with<P: ProfileHooks>(
        &mut self,
        sys: &mut System,
        end: Instant,
    ) -> Result<Exit, MachineError> {
        loop {
            if let Some(exit) = self.slice_with::<P>(sys, end)? {
                return Ok(exit);
            }
        }
    }

    /// One slice in the instantiation `P`.
    fn slice_with<P: ProfileHooks>(
        &mut self,
        sys: &mut System,
        end: Instant,
    ) -> Result<Option<Exit>, MachineError> {
        let state = CoreState {
            mode: self.core.model().run_mode(),
            pending: self.pending.is_some(),
        };
        // The plan of the run loop is time-driven work (profiling.md "Roots").
        P::root(&mut sys.frames, Root::Time);
        P::open(&mut sys.frames, plan_key());
        let plan = self.with_cx(sys, |sys, cx| sys.plan(state, end, cx));
        P::close(&mut sys.frames);
        // One instant end per timestamp (core-machine.md "The run loop"): the core's `on_event` at the time of the open
        // instant joins it (`core_event` checks the time), and so do the events due at that time that the instant of an
        // `on_event` left for after the core's accesses (`Fires::BeforeNow`); every other step ends it first.
        let joins = match plan {
            Plan::CoreEvent => true,
            Plan::Instant(t) => t == sys.now(),
            _ => false,
        };
        if sys.is_open() && !joins {
            self.with_cx(sys, System::end_open);
        }
        let step = match plan {
            Plan::Instant(t) => {
                self.instant::<P>(sys, t);
                Ok(())
            }
            Plan::Done(exit) => return Ok(Some(exit)),
            Plan::CoreEvent => {
                self.core_event::<P>(sys);
                Ok(())
            }
            Plan::Resume => Ok(()),
            Plan::Run(budget, deadline) => {
                self.execute::<P, Fresh>(sys, Some(budget), deadline, Fresh)
            }
            Plan::Step => self.execute::<P, Fresh>(sys, None, Instant::MAX, Fresh),
            Plan::Replay(replay) => self.replay::<P>(sys, replay),
            Plan::Halted => return Ok(self.idle::<P, _>(sys, System::halted)),
            Plan::HostInput => {
                self.idle::<P, _>(sys, System::host_input);
                Ok(())
            }
        };
        step.map(|()| None)
    }

    /// Re-reads the core's breakpoints ([`Cpu::breakpoints`]) and compares them with the addresses the JIT's blocks
    /// were compiled against; only on a difference it hands the JIT the addresses that changed. It runs after each
    /// `on_event` and after a restore: every change of the core's breakpoint registers (a write into its window by
    /// any master, a reset) changes slot 0, after which the core gets its `on_event` before the next run.
    fn sync_breakpoints(&mut self) {
        if !self
            .core
            .model()
            .breakpoints()
            .eq(self.breakpoints.iter().copied())
        {
            self.hand_breakpoints();
        }
    }

    /// Hands the JIT the breakpoints that differ between the compiled set and the core's: each address gone is
    /// cleared, each new one set (each invalidates the blocks around it); the compiled set then takes the core's in
    /// place (at most the configured comparators, so its capacity holds after the first change).
    fn hand_breakpoints(&mut self) {
        let model = self.core.model();
        for &a in &self.breakpoints {
            if !model.breakpoints().any(|b| b == a) {
                self.jit.set_breakpoint(a, false);
            }
        }
        for a in model.breakpoints() {
            if !self.breakpoints.contains(&a) {
                self.jit.set_breakpoint(a, true);
            }
        }
        self.breakpoints.clear();
        self.breakpoints.extend(model.breakpoints());
    }
}

/// The core's part of a machine snapshot ([`Executor::save`]): the core with its guest registers, the bytes of
/// every guest memory region (in the order they were added), the last run's pending stop and the Debug-state exits
/// after which an instruction ran.
/// The core is written as its [`CoreInstance`] (`C` = `&CoreInstance`) and read back as a [`CoreSnapshot`]: both
/// have the same serde form.
#[derive(Serialize, Deserialize)]
struct CorePart<C> {
    core: C,
    memory: Vec<Vec<u8>>,
    pending: Option<(Stop, u32, u64)>,
    restarts: u32,
}

impl<C: Cpu + ModelDef> Executor for EngineExecutor<C> {
    /// The instantiation is the recorder's (profiling.md "Choosing the instantiation"): one branch per call on a
    /// variant fixed for the machine's life.
    fn slices(&mut self, sys: &mut System, end: Instant) -> Result<Exit, MachineError> {
        match sys.recorder {
            Kind::Off => self.slices_with::<NoopHooks>(sys, end),
            Kind::Counting => self.slices_with::<CountingHooks>(sys, end),
            Kind::Full => self.slices_with::<RecordingHooks>(sys, end),
        }
    }

    #[cfg(test)]
    fn slice(&mut self, sys: &mut System, end: Instant) -> Result<Option<Exit>, MachineError> {
        self.slice_with::<NoopHooks>(sys, end)
    }

    fn parts(
        &mut self,
    ) -> (
        &mut dyn Instance<MachineHosts>,
        &mut dyn DebugTransfer<MachineHosts>,
        &mut dyn GuestMem,
    ) {
        let (core, debug) = self.core.lend();
        (core, debug, &mut self.jit)
    }

    fn core(&self) -> &dyn Instance<MachineHosts> {
        self.core.instance()
    }

    fn core_instance(&self) -> &dyn Any {
        &self.core
    }

    fn memory(&self) -> &dyn GuestMem {
        &self.jit
    }

    fn add_region(&mut self, base: u32, size: u32, kind: RegionKind) -> Result<(), MapError> {
        self.jit.add_region(base, size, kind)
    }

    fn add_image(&mut self, base: u32, image: Arc<[ImagePage]>, layout: MappedLayout) -> MappingId {
        self.jit.add_image(base, image, layout)
    }

    fn image_at(&self, addr: u32) -> Option<(MappingId, u16)> {
        self.jit.memory().image_at(addr)
    }

    #[cfg(test)]
    fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        self.jit.set_word_kind(mapping, slot, kind);
    }

    #[cfg(test)]
    fn set_image_word(&mut self, mapping: MappingId, slot: u16, value: u32) {
        GuestMem::set_image_word(&mut self.jit, mapping, slot, value);
    }

    #[cfg(test)]
    fn set_formula(
        &mut self,
        mapping: MappingId,
        slot: u16,
        record: &sim_types::image::FormulaRecord,
    ) {
        GuestMem::set_formula(&mut self.jit, mapping, slot, record);
    }

    fn cache_size(&self) -> CacheSize {
        self.jit.cache_size()
    }

    fn memory_use(&self) -> EngineMemory {
        self.jit.memory_use()
    }

    fn code_ranges(&self) -> Vec<CodeRange> {
        self.jit.code_ranges()
    }

    fn compile_jobs(&self) -> u64 {
        self.jit.compile_jobs()
    }

    fn lockstep_idle_at(&self) -> u64 {
        self.jit.lockstep_idle_at()
    }

    fn regions(&self) -> Vec<(u32, u32, RegionKind)> {
        self.jit.memory().regions().collect()
    }

    fn save(&self) -> Vec<u8> {
        let memory: Vec<Vec<u8>> = self
            .jit
            .memory()
            .host_regions()
            .map(|r| r.bytes())
            .collect();
        state::encode(&CorePart {
            core: &self.core,
            memory,
            pending: self.pending,
            restarts: self.restarts,
        })
    }

    fn decode(&mut self, bytes: &[u8]) -> Result<Box<dyn Any + Send>, StateError> {
        let part: CorePart<CoreSnapshot<C>> = state::decode(bytes)?;
        let sizes: Vec<usize> = self.jit.memory().regions().map(|r| r.1 as usize).collect();
        let saved: Vec<usize> = part.memory.iter().map(Vec::len).collect();
        if saved != sizes {
            return Err(StateError {
                what: "guest memory",
                reason: format!("regions of {saved:?} bytes, the machine's have {sizes:?}"),
            });
        }
        let core = self.core.check(&part.core)?;
        let (memory, pending, restarts) = (part.memory, part.pending, part.restarts);
        Ok(Box::new(CorePart {
            core,
            memory,
            pending,
            restarts,
        }))
    }

    fn restore(&mut self, part: Box<dyn Any + Send>, now: Instant) {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: snapshot-part-own (the machine restores the part this executor decoded)"
        )]
        let part = part
            .downcast::<CorePart<CheckedCore<C>>>()
            .expect("a part of this executor");
        let CorePart {
            core,
            memory,
            pending,
            restarts,
        } = *part;
        self.core.restore_state(core, now);
        self.jit.restore_regions(memory);
        self.pending = pending;
        self.restarts = restarts;
        self.sync_breakpoints();
    }

    fn worker_busy(&self) -> u64 {
        self.jit.worker_busy()
    }
}

/// Runs `f` on the core lent at `t` with its effects (a warning joins the warnings of the instant at `t`), its guest
/// registers (`on_event`, a helper call), and the machine's bus as its bus (the chains by the core's port rule; the core is out of the
/// slot table meanwhile, so an access into its own window is refused). The core is lent with the bus host of slot 0 at
/// `t`: lending touches it, and the end of the call collects its effects and books them, as for every handler (mmio.md
/// "Concepts"; `Book::changed` stays as it is: the machine's own call).
fn core_call<C: Cpu + ModelDef, R>(
    core: &mut CoreInstance<C>,
    sys: &mut System,
    mem: &mut dyn GuestMem,
    t: Instant,
    f: impl FnOnce(
        &mut C,
        &mut sim_periph::model::Effects<'_>,
        &mut C::Registers,
        &mut dyn CoreBus,
    ) -> R,
) -> R {
    let mut cx = Cx {
        core: None,
        debug: None,
        mem,
    };
    sys.host(&mut cx).with_env((0, t), |env| {
        core.with_core(env, |core, fx, regs, bus| {
            f(core, fx, regs, &mut CoreAccesses { bus, now: t })
        })
    })
}

/// Runs the core's run hook at `t` (`Cpu::run_ended`) for a run that ended after `cycles` cycles, as `end` says,
/// with the bus host of slot 0: the hook runs in an operation of the core's instance without lending it, and what
/// it wrote that the framework acts on is booked as after a handler.
fn run_ended<C: Cpu + ModelDef>(
    core: &mut CoreInstance<C>,
    sys: &mut System,
    mem: &mut dyn GuestMem,
    (t, cycles, end): (Instant, u64, RunEnd),
) {
    let mut cx = Cx {
        core: None,
        debug: None,
        mem,
    };
    sys.host(&mut cx)
        .with_env((0, t), |env| core.run_ended(cycles, end, env));
}

/// How a run makes the CPU's accesses: a run of the core's own ([`Fresh`]), or the replay of its stopped instruction
/// ([`Replayed`], `held.rs`).
trait Making: Copy {
    /// The CPU access `access` of `env`'s run, writing `data`, at `cx`.
    fn access<C: Cpu + ModelDef, P: ProfileHooks>(
        env: &mut RunEnv<'_, C, P, Self>,
        access: Access,
        data: Option<u32>,
        cx: &mut BusCx<'_>,
    ) -> Result<u32, Fault>;
    /// The CPU access `cpu` on the system's path, and whether the block ends after it.
    fn path<P: ProfileHooks>(
        self,
        sys: &mut System,
        cx: &mut Cx<'_>,
        cpu: CpuAccess,
    ) -> (Response, bool);
    /// The instant of an access `at` cycles into the run.
    fn now(self, sys: &System, at: u64) -> Instant;
}

/// A run of the core's own: every access is made at its exact time, and none is logged.
#[derive(Clone, Copy)]
struct Fresh;

impl Making for Fresh {
    #[expect(
        clippy::inline_always,
        reason = "the run's access path as it was before the replay: `RunEnv::access` and `System::cpu_access` are \
                  `#[inline(always)]` by their measured costs, and this call stands between them"
    )]
    #[inline(always)]
    fn access<C: Cpu + ModelDef, P: ProfileHooks>(
        env: &mut RunEnv<'_, C, P, Self>,
        access: Access,
        data: Option<u32>,
        cx: &mut BusCx<'_>,
    ) -> Result<u32, Fault> {
        env.make(access, data, cx)
    }

    #[expect(
        clippy::inline_always,
        reason = "the run's access path as it was before the replay: `RunEnv::access` and `System::cpu_access` are \
                  `#[inline(always)]` by their measured costs, and this call stands between them (a closure here \
                  cost +2.9 % on `s2_const_mmio`, callgrind, gate profile)"
    )]
    #[inline(always)]
    fn path<P: ProfileHooks>(
        self,
        sys: &mut System,
        cx: &mut Cx<'_>,
        cpu: CpuAccess,
    ) -> (Response, bool) {
        sys.cpu_access::<P>(cx, cpu)
    }

    fn now(self, sys: &System, at: u64) -> Instant {
        sys.access_time(at)
    }
}

/// The replay of the CPU's stopped instruction: the log answers the accesses it has, the others are made on the
/// generic path at the replay's instant ([`Replay`]) and logged.
#[derive(Clone, Copy)]
struct Replayed(Instant);

impl Making for Replayed {
    fn access<C: Cpu + ModelDef, P: ProfileHooks>(
        env: &mut RunEnv<'_, C, P, Self>,
        access: Access,
        data: Option<u32>,
        cx: &mut BusCx<'_>,
    ) -> Result<u32, Fault> {
        let key = LogKey {
            addr: access.addr.get(),
            kind: access.kind,
        };
        if let Some(served) = env.sys.held.log.serve(key) {
            return to_core(served, key);
        }
        let answer = env.make(access, data, cx);
        if let Ok(value) = answer {
            env.sys.held.log.made(key, Ok(value));
        }
        answer
    }

    fn path<P: ProfileHooks>(
        self,
        sys: &mut System,
        cx: &mut Cx<'_>,
        cpu: CpuAccess,
    ) -> (Response, bool) {
        sys.replay_access::<P>(cx, cpu, self.0)
    }

    fn now(self, _: &System, _: u64) -> Instant {
        self.0
    }
}

/// The JIT's environment for one run: the core (registers in place) and the system, profiled if `P` is, its CPU
/// accesses made as `M` says.
struct RunEnv<'a, C: Cpu + ModelDef, P: ProfileHooks, M: Making> {
    core: &'a mut CoreInstance<C>,
    sys: &'a mut System,
    /// The run resumes from Debug state ([`Env::resumed_from_debug`]).
    resumed: bool,
    making: M,
    probe: PhantomData<P>,
}

impl<C: Cpu + ModelDef, P: ProfileHooks, M: Making> RunEnv<'_, C, P, M> {
    /// A CPU access as `M` makes it: at its exact time, or in a replay the log's answer where it has one.
    #[expect(
        clippy::inline_always,
        reason = "S2-const callgrind, gate profile: +54 host instructions per MMIO access with `#[inline]` (LLVM \
                  keeps it out of `read`/`write`; mmio.md#decisions)"
    )]
    #[inline(always)]
    fn access(
        &mut self,
        access: Access,
        data: Option<u32>,
        cx: &mut BusCx<'_>,
    ) -> Result<u32, Fault> {
        M::access(self, access, data, cx)
    }

    /// A CPU access with the core's privilege (unprivileged for `LDRT`-like accesses) on the system's path of `M`
    /// ([`Making::path`]), then the block-end rule of its path.
    #[expect(
        clippy::inline_always,
        reason = "the run's access path as it was before the replay, inlined into `RunEnv::access` (its measured \
                  cost)"
    )]
    #[inline(always)]
    fn make(
        &mut self,
        access: Access,
        data: Option<u32>,
        cx: &mut BusCx<'_>,
    ) -> Result<u32, Fault> {
        let cpu = CpuAccess {
            addr: access.addr.get(),
            size: access.size,
            data,
            privileged: self.core.model().privileged(self.core.registers()) && !access.unprivileged,
            kind: access.kind,
            at: cx.at(),
        };
        let core = self.core.instance_mut();
        let mut sys_cx = Cx {
            core: Some(core),
            debug: None,
            mem: &mut *cx,
        };
        let (r, ends) = self.making.path::<P>(self.sys, &mut sys_cx, cpu);
        if ends {
            cx.request_exit();
        }
        let key = LogKey {
            addr: access.addr.get(),
            kind: access.kind,
        };
        match r {
            Ok(v) => Ok(v),
            Err(_) => not_ok(
                self.sys,
                (r, key),
                cx,
                self.core.instance_mut(),
                self.making,
            ),
        }
    }
}

/// The answer `answer` of the CPU's access `key` to the core: its value, or a bus fault for an error.
#[expect(
    clippy::map_err_ignore,
    reason = "the core's Fault::Bus names the address and kind of its own access; the bus error's cause adds \
              nothing it can carry"
)]
fn to_core(answer: Response, key: LogKey) -> Result<u32, Fault> {
    answer.map_err(|_| {
        Fault::Bus(BusFault {
            addr: sim_types::Addr::new(key.addr),
            kind: key.kind.into(),
        })
    })
}

/// The CPU's access `key` that did not answer a value at once, `response`, made as `making` says: a bus fault for an
/// error; a timed answer (`held.rs`) holds the CPU in `sys` and stops the instruction, which does not retire
/// ([`Fault::Held`]): an access that waits out a latency stops it for its replay at the completion, a stall for its
/// repeat, its attempt's reads listed in the tables of their slots, the core's (`core`) among them. Out of line,
/// with only what it needs, so the access's path keeps no more alive than its bus fault did.
#[cold]
#[inline(never)]
fn not_ok<M: Making>(
    sys: &mut System,
    (response, key): (Response, LogKey),
    cx: &mut BusCx<'_>,
    core: &mut dyn Instance<MachineHosts>,
    making: M,
) -> Result<u32, Fault> {
    let (answer, timing) = sim_periph::__private::completion(response);
    let Some(completion) = timing else {
        return to_core(answer, key);
    };
    let now = making.now(sys, cx.at());
    let mut sys_cx = Cx {
        core: Some(core),
        debug: None,
        mem: &mut *cx,
    };
    sys.hold_cpu(completion, now, &mut sys_cx);
    sys.stop_access((key, answer), completion, cx.at());
    cx.request_exit();
    Err(Fault::Held)
}

impl<C: Cpu + ModelDef, P: ProfileHooks, M: Making> Env for RunEnv<'_, C, P, M> {
    type Fault = Fault;
    type State = C::Registers;
    type Config = ConfigOf<C>;
    type Entry = EntryOf<C>;

    #[inline]
    fn probe(&mut self, probe: EngineProbe<'_>) {
        let sys = &mut *self.sys;
        P::engine(
            &mut sys.frames,
            &sys.sh.state.counts,
            &sys.sh.state.book.cache.images,
            probe,
        );
    }

    fn registers(&mut self) -> &mut C::Registers {
        self.core.registers_mut()
    }

    fn config(&self) -> ConfigOf<C> {
        self.core.model().translation_config(self.core.registers())
    }

    fn entry(&self) -> EntryOf<C> {
        self.core.model().entry_state(self.core.registers())
    }

    fn resumed_from_debug(&self) -> bool {
        self.resumed
    }

    /// Fetches read guest memory, except on pages the machine must see (a tap there): those go through the machine
    /// ([`fetch_through`]). A deferred writer going exact at such a fetch uncovers its pages, which requests an exit:
    /// the run ends before the block (`BusCx::set_page_bits`), and the next plan sees the writer's timer. Only guest
    /// memory a port of the CPU reaches is fetched: a memory only an interconnect output places has a region the CPU doesn't
    /// reach, so a fetch there fails. Every page is one the machine
    /// must see until a place of a load there taught its page view, so a fetch takes its port's list by the port rule
    /// until then (`System::memory_range`). The check runs as the block is translated, never as it runs, and looks
    /// the table up only when a fetch leaves the memory of the last one.
    fn translate(
        &mut self,
        cx: &mut BusCx<'_>,
        start: sim_ir::BlockStart<EntryOf<C>>,
        config: ConfigOf<C>,
        max_instrs: u32,
    ) -> Result<sim_ir::Translation, Fault> {
        let model = self.core.model();
        let (sys, privileged) = (&mut *self.sys, model.privileged(self.core.registers()));
        let mut reached = 0..0;
        let mut fetch = |a: u32| {
            if cx.memory().machine_sees(a, 2, false) {
                return fetch_through(sys, cx, a, privileged);
            }
            if u64::from(a) < reached.start || u64::from(a) + 2 > reached.end {
                reached = sys.memory_range(a, 2)?;
            }
            let mut b = [0; 2];
            cx.memory().read(a, &mut b).then_some(u16::from_le_bytes(b))
        };
        let isa = model.instruction_set();
        isa.translate(&mut fetch, start, config, max_instrs)
            .map_err(Fault::from)
    }

    #[expect(
        clippy::inline_always,
        reason = "S2-const callgrind, gate profile: with `write` -38 host instructions per MMIO access (the slow \
                  path's handler and the routed path in one frame; mmio.md#decisions)"
    )]
    #[inline(always)]
    fn read(&mut self, access: Access, cx: &mut BusCx<'_>) -> Result<u32, Fault> {
        self.access(access, None, cx)
    }

    #[expect(clippy::inline_always, reason = "as `read`")]
    #[inline(always)]
    fn write(&mut self, access: Access, value: u32, cx: &mut BusCx<'_>) -> Result<(), Fault> {
        self.access(access, Some(value), cx).map(|_| ())
    }

    fn helper(
        &mut self,
        id: sim_ir::HelperId,
        args: &[u64],
        cx: &mut BusCx<'_>,
    ) -> Result<u64, Fault> {
        let isa = self.core.model().instruction_set();
        let (helper, due) = (isa.helper(id), isa.helper_may_make_work_due(id, args));
        let t = self.sys.access_time(cx.at());
        P::open_at(&mut self.sys.frames, Component::Helper, 0, id.0);
        let r = core_call(
            &mut *self.core,
            &mut *self.sys,
            &mut *cx,
            t,
            |core, fx, regs, bus| core.helper(fx, regs, HelperCall { id: helper, args }, bus),
        );
        P::close(&mut self.sys.frames);
        if due {
            cx.request_exit();
        }
        r.map_err(Fault::Trap)
    }

    /// Constant addresses in guest memory get baked host addresses (jit-memory.md "Constant addresses"; the machine
    /// bits of their pages decide, and changing them invalidates those blocks); everything else uses the page table.
    fn resolve(&self, access: Access, _: bool) -> ConstTarget<Fault> {
        if self.sys.is_memory(access.addr.get(), access.size.bytes()) {
            ConstTarget::Memory
        } else {
            ConstTarget::Bus
        }
    }
}

/// An instruction fetch of a translation from a page the machine must see (machine-description.md "Deferred
/// writers"): a halfword read of the CPU made for [`AccessKind::Fetch`] at the block's time, so taps observe it and
/// path elements answer it, the steps of the list of the port the
/// core's port rule names; the core is not lent (a fetch from its own window is refused). Kept off the fetch path of
/// every other page.
#[cold]
#[inline(never)]
fn fetch_through(
    sys: &mut System,
    mem: &mut BusCx<'_>,
    addr: u32,
    privileged: bool,
) -> Option<u16> {
    let req = Request::new(
        addr,
        Size::Half,
        None,
        sys.access_time(mem.at()),
        Attrs {
            debug: false,
            master: CPU,
            kind: AccessKind::Fetch,
            ..Attrs::software(privileged)
        },
    );
    let mut cx = Cx {
        core: None,
        debug: None,
        mem,
    };
    // `DV4-fetch-latency-dropped`: the translation reads the code at once, so the fetch takes its timed answer and
    // drops its latency; a stall, whose attempt has no code, fails the fetch (`DV4-kept-bus-timing`'s rule).
    let word = kept_timing(sys.access(&mut cx, &req)).ok();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the halfword lanes of the bus word"
    )]
    word.map(|w| w as u16)
}

#[cfg(test)]
#[path = "boundary_tests.rs"]
mod tests;
