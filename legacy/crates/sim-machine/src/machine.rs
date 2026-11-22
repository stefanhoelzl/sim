//! [`Machine`]: the core's executor and the [`System`] (core-machine.md "The run loop", machine-description.md "Run").
//! The machine is not generic over the core: its run loop calls the executor once per slice; what needs the core's type
//! is in the executor (`executor.rs`), the decisions and everything else are non-generic code in `system.rs` and
//! `fault.rs`.

use std::any::Any;
use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;

use sim_engine::MappingId;
use sim_periph::access::MasterPort;
use sim_periph::describe::PartId;
use sim_periph::model::{Description, PortIndex};
use sim_periph::{
    CoreInstance, CoreType, Instance, Instant, PortHandle, Resolve, SimDuration, SlotId, Ticks,
};
use sim_types::Probe;
use sim_types::image::ImagePage;

use crate::builder::{Handle, ProbeId};
use crate::error::{BuildError, Exit, MachineError, PinError};
use crate::executor::Executor;
use crate::harness::{IdleCore, IdleExecutor};
use crate::host::MachineHosts;
use crate::input_log::LoggedCall;
use crate::pins::{HostInput, PinObserver, PinTapId};
use crate::probe::Debugger;
use crate::recorder::Translations;
use crate::system::{Cx, StartError, System};
use crate::target::Span;
use crate::warnings::TakenWarnings;
use crate::watch::{Tap, TapHit, TapId};
use crate::{CacheSize, CodeRange, EngineConfig};

mod listing;
mod profiler;
mod replay;
mod snapshot;
mod stop;

pub use listing::{PartInfo, WindowInfo};
pub(crate) use profiler::MachineNames;
pub use profiler::Profiler;
pub use snapshot::Snapshot;
pub use stop::StopHandle;

/// The slot of each `#[model]` part of a built machine with the part's id, in the order of the description:
/// searched by equality, since a part id has no order.
pub(crate) type PartSlots = Vec<(PartId, u32)>;

/// A built machine: the core's executor (the core with its JIT and guest memory), the models in their slots,
/// clock nets, the event queue and the probes. Time advances with [`Machine::run_for`].
pub struct Machine {
    exec: Box<dyn Executor>,
    sys: System,
    /// The absolute end of the last `run_for` (runs end at absolute times: no drift).
    end: Instant,
    /// The names of the slots and of their registers, copied at build.
    names: MachineNames,
    /// The slot of each `#[model]` part by its id, recorded at build: a description handle names its part by the
    /// id ([`Machine::port`]).
    part_slots: PartSlots,
    /// Inputs no wire drives: `(model, port)`.
    unconnected: Vec<(String, &'static str)>,
    /// The engine options the machine was built with (the profile's context).
    config: EngineConfig,
    /// What the profiler reports besides the recorder's counts and frames ([`Machine::profiler`]).
    recording: profiler::Recording,
    /// The request to end a run ([`Machine::stop_handle`]).
    stop: StopHandle,
}

impl fmt::Debug for Machine {
    /// The time, the slot names, the unconnected inputs and the engine options; the executor, the system and the
    /// profiler's windows are type-erased or large.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Machine")
            .field("end", &self.end)
            .field("names", &self.names.slots())
            .field("unconnected", &self.unconnected)
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl Machine {
    /// The machine after its first instant at time zero, its probes attached: recorded from the start on by the
    /// recorder it was built with (a full one's translations are `translations`).
    ///
    /// # Errors
    /// [`BuildError::DerivationCycle`] if the wiring and the reset values close a cycle of derivations.
    pub(crate) fn new(
        exec: Box<dyn Executor>,
        sys: System,
        (names, unconnected, part_slots): (MachineNames, Vec<(String, &'static str)>, PartSlots),
        (config, translations): (EngineConfig, Option<Arc<Translations>>),
    ) -> Result<Self, BuildError> {
        let mut m = Self {
            exec,
            sys,
            end: Instant::ZERO,
            names,
            unconnected,
            part_slots,
            config,
            recording: profiler::Recording::new(translations),
            stop: StopHandle::new(),
        };
        let started = m.with_cx(|sys, cx| {
            sys.start(cx)
                .map(|()| sys.broadcast(cx, sim_types::DebugEvent::Attached))
        });
        let names = |slots: Vec<usize>| {
            slots
                .into_iter()
                .map(|s| m.names.slots()[s].clone())
                .collect()
        };
        match started {
            Ok(()) => Ok(m),
            Err(StartError(slots)) => Err(BuildError::DerivationCycle {
                slots: names(slots),
            }),
        }
    }

    /// Runs `f` on the system with the core and guest memory.
    fn with_cx<R>(&mut self, f: impl FnOnce(&mut System, &mut Cx<'_>) -> R) -> R {
        let (core, debug, mem) = self.exec.parts();
        f(
            &mut self.sys,
            &mut Cx {
                core: Some(core),
                debug: Some(debug),
                mem,
            },
        )
    }

    /// Runs the machine until `d` after the end of the previous run (an absolute end, so splitting a run
    /// into several calls changes nothing), or until another [`Exit`]; time is then at that end (or where
    /// the run stopped, which becomes the next start).
    ///
    /// **Stop (crates/sim-machine/README.md "Stopping a run").** A run is cut into stop granules of
    /// 1 ms of simulated time (the multiples of 1 ms): the run loop looks at the machine's [`StopHandle`] at the
    /// end of each granule, never inside one. A request ends the run there with [`Exit::Stopped`], at the time of
    /// that granule's end, exactly as `run_for` of the time up to it would have ended ([`Exit::TimeReached`]):
    /// the machine is at a quiet point (`snapshot` and `restore` work), the next run goes on from there, and
    /// which granule takes the request depends on the host's timing but the machine's steps do not. A run that
    /// ends within its first granule never looks.
    ///
    /// # Errors
    /// A host-side failure ([`MachineError`]).
    pub fn run_for(&mut self, d: SimDuration) -> Result<Exit, MachineError> {
        self.run_by(d, Executor::slices)
    }

    /// [`Machine::run_for`] of a machine whose executor is the idle executor of the core `K` (a harness's or a core
    /// bench's), whose run never fails: its core runs no code.
    pub(crate) fn run_idle<K: IdleCore>(&mut self, d: SimDuration) -> Exit {
        let Ok(exit) = self.run_by(d, |exec, sys, end| {
            let exec: &mut dyn Any = exec;
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: idle-executor (a harness and a core bench build their machine \
                          with the idle executor of their core)"
            )]
            let idle = (exec.downcast_mut::<IdleExecutor<K>>()).expect("the idle executor of the core");
            Ok::<_, Infallible>(idle.run_to(sys, end))
        });
        exit
    }

    /// The run of [`Machine::run_for`], each slice up to the end of a stop granule by `slices`.
    fn run_by<E>(
        &mut self,
        d: SimDuration,
        mut slices: impl FnMut(&mut dyn Executor, &mut System, Instant) -> Result<Exit, E>,
    ) -> Result<Exit, E> {
        let end = self.end.checked_add(d).unwrap_or(Instant::MAX);
        self.end = end;
        let mut granule = self.sys.now();
        let (exit, at) = loop {
            granule = stop::granule_end(granule, end);
            match slices(&mut *self.exec, &mut self.sys, granule)? {
                Exit::TimeReached if granule == end => break (Exit::TimeReached, end),
                Exit::TimeReached if self.stop.take() => break (Exit::Stopped, granule),
                Exit::TimeReached => {}
                exit => break (exit, self.sys.now()),
            }
        };
        self.sys.sh.state.timing.now = at;
        self.end = at;
        // A stop is no input: the run it ended is the one up to its time (`Machine::replay` reaches it as such).
        self.sys.log.ran(match exit {
            Exit::Stopped => Exit::TimeReached,
            other => other,
        });
        // A selector left stale at the run's last point is computed at its end, so the next run starts under its key.
        self.with_cx(|sys, cx| {
            sys.catch_up_writers(cx, at);
            sys.reselect(cx);
        });
        Ok(exit)
    }

    // ---------------------------------------------------------------- inspection and host input

    /// A handle that ends this machine's running [`Machine::run_for`] from any thread ([`StopHandle`]); all handles
    /// of a machine share one request.
    #[must_use]
    pub fn stop_handle(&self) -> StopHandle {
        self.stop.clone()
    }

    /// The current time.
    #[must_use]
    pub const fn now(&self) -> Instant {
        self.sys.now()
    }

    /// The instant of the next scheduled action of the core and the peripherals (the slots' agenda entries, not
    /// those of the probes and the host pins); `None` when none is scheduled.
    pub(crate) fn next_due(&self) -> Option<Instant> {
        self.sys
            .sh
            .state
            .book
            .agenda
            .earliest_of(self.sys.probe_base)
    }

    /// The CPU position: cycles of the processor clock (the core may be up to one instruction or one
    /// exception entry ahead of [`Machine::now`], never behind it: a core that did not execute up to now, for
    /// example asleep, counts up to the first cycle at or after now, where it acts next).
    #[must_use]
    pub fn cpu_cycles(&self) -> Ticks {
        self.sys.cpu_at_now()
    }

    /// The core in its slot, if it is the core of `C` (the description of a `#[model(core)]` model): the model
    /// ([`CoreInstance::model`]) and its guest registers beside it ([`CoreInstance::registers`]); its serde form
    /// holds both.
    #[must_use]
    pub fn core<C: CoreType>(&self) -> Option<&CoreInstance<C::Model>> {
        self.exec.core_instance().downcast_ref()
    }

    /// The model of `handle` (a handle of this machine's [`Machine::find`]): the `Model` of its `#[model]` part's
    /// description: a read-only inspection seam for tests, until the rewrite of the caches replaces it with the
    /// descriptions' handles and `Harness::inspect`.
    ///
    /// # Panics
    /// If `handle` is not a handle of this machine (its slot holds another model).
    #[doc(hidden)]
    #[must_use]
    pub fn model<D: Description>(&self, handle: Handle<D>) -> &D::Model {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-handle-model (`find` makes a handle only for a slot that holds \
                      the model)"
        )]
        sim_periph::described(self.slot(handle.slot())).expect("a handle of another model")
    }

    /// The part named `name` (its path in the description, for example, `soc.usart1`), if it holds the model of the
    /// `#[model]` part `D` describes: an inspection seam as [`Machine::model`] is.
    #[doc(hidden)]
    #[must_use]
    pub fn find<D: Description>(&self, name: &str) -> Option<Handle<D>> {
        let index = self.names.slots().iter().position(|n| n == name)?;
        let slot = crate::slot_id(index);
        sim_periph::described::<D::Model, _>(self.slot(slot))?;
        Some(Handle::new(slot))
    }

    /// The master port `handle` names in this machine (`x.port(p)` of a description it was built from): the slot of
    /// the handle's part and the port's index.
    ///
    /// `None` for a handle of a part this machine lacks, such as a part of another description. The machine finds the
    /// part by an id the build recorded, so a handle never finds a part of another machine, even after the
    /// description it came from was dropped.
    #[must_use]
    pub fn port<P: PortIndex>(&self, handle: &PortHandle<P>) -> Option<MasterPort> {
        let (_, slot) = (self.part_slots.iter()).find(|(id, _)| *id == handle.part())?;
        Some(MasterPort::from_parts(*slot, handle.port().index()))
    }

    /// The debugger's master port, which every debug access of this machine is issued on (a probe's, and a host's
    /// without one): an inspection seam for the tests, which compare it with `req.master()` of a debug access.
    /// [`Machine::part_of`] gives `None` for it: the debugger is no part.
    #[doc(hidden)]
    #[must_use]
    pub fn debugger_port(&self) -> MasterPort {
        Debugger::PORT
    }

    /// The registered register images of every slot, the core's first, by the slot's name: a read-only
    /// inspection seam for the tests of the register image (sim-periph `Instance::images`).
    #[doc(hidden)]
    #[must_use]
    pub fn registered_images(&self) -> Vec<(&str, &[Arc<[ImagePage]>])> {
        let names = self.names.slots().iter().enumerate();
        names
            .map(|(index, name)| (name.as_str(), self.slot(crate::slot_id(index)).images()))
            .collect()
    }

    /// The number of the register image's entries that read a cell of the model in slot `name` (a read-only
    /// inspection seam for the tests of the register image, sim-periph `Instance::image_entries`); `None` for no
    /// such slot.
    #[doc(hidden)]
    #[must_use]
    pub fn image_entries(&self, name: &str) -> Option<usize> {
        let index = self.names.slots().iter().position(|n| n == name)?;
        let slot = crate::slot_id(index);
        Some(self.slot(slot).image_entries())
    }

    /// The engine's image mapping and slot a word load at `addr` reads, whatever its kind: a read-only inspection
    /// seam for the tests of the register image (sim-engine `GuestMemory::image_at`).
    #[doc(hidden)]
    #[must_use]
    pub fn image_at(&self, addr: u32) -> Option<(MappingId, u16)> {
        self.exec.image_at(addr)
    }

    /// Sets a kind byte of an image mapping between runs ([`Executor::set_word_kind`]).
    #[cfg(test)]
    pub(crate) fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        self.exec.set_word_kind(mapping, slot, kind);
    }

    /// Sets a word of an image mapping between runs ([`Executor::set_image_word`]).
    #[cfg(test)]
    pub(crate) fn set_image_word(&mut self, mapping: MappingId, slot: u16, value: u32) {
        self.exec.set_image_word(mapping, slot, value);
    }

    /// Sets a formula record of an image mapping between runs ([`Executor::set_formula`]).
    #[cfg(test)]
    pub(crate) fn set_formula(
        &mut self,
        mapping: MappingId,
        slot: u16,
        record: &sim_types::image::FormulaRecord,
    ) {
        self.exec.set_formula(mapping, slot, record);
    }

    /// Peripheral slot `s` (from 1), between runs: to decode its part of a snapshot, a core bench's recorders.
    pub(crate) fn peripheral_mut(&mut self, s: usize) -> &mut dyn Instance<MachineHosts> {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-lent (between runs every slot is in its table)"
        )]
        self.sys.sh.slots[s - 1]
            .as_deref_mut()
            .expect("a slot outside every handler")
    }

    /// Slot `s`: the core or a peripheral.
    pub(crate) fn slot(&self, s: SlotId) -> &dyn Instance<MachineHosts> {
        let slot = match (s.index() as usize).checked_sub(1) {
            None => Some(self.exec.core()),
            Some(i) => self.sys.sh.slots[i].as_deref(),
        };
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-lent (between runs every slot is in its table)"
        )]
        slot.expect("a slot outside every handler")
    }

    /// Writes guest memory (RAM or flash) from the host, for example, a loader; `false` if any byte is not memory.
    /// Translated code in the range is invalidated.
    #[must_use]
    pub fn write_memory(&mut self, addr: u32, data: &[u8]) -> bool {
        self.exec.parts().2.write(addr, data)
    }

    /// Reads guest memory; `false` if any byte is not memory. Between runs the deferred writers have caught up to the
    /// end of the last run (machine-description.md "Deferred writers"), so the bytes are what every event up to it made
    /// them.
    #[must_use]
    pub fn read_memory(&self, addr: u32, buf: &mut [u8]) -> bool {
        self.exec.memory().read(addr, buf)
    }

    /// The probe `id` as `P`, if it is one.
    #[must_use]
    pub fn probe<P: Probe>(&self, id: ProbeId) -> Option<&P> {
        let probe: &dyn std::any::Any = &*self.sys.probes[id.0];
        probe.downcast_ref()
    }

    /// Logs a host request for probe `id` (for example, a GDB packet); it is delivered at the next step of a run, in
    /// the order of the log, also while the core is halted.
    pub fn host_request(&mut self, id: ProbeId, bytes: &[u8]) {
        self.sys.host_request(id.0, bytes);
    }

    /// What the JIT's code cache holds now: blocks and host code bytes of the current code generation.
    #[must_use]
    pub fn jit_cache_size(&self) -> CacheSize {
        self.exec.cache_size()
    }

    /// Where the generated code of the live blocks is (host address and size, by guest start PC): what the calibration
    /// of the profiler's estimate maps a host profile with.
    #[doc(hidden)]
    #[must_use]
    pub fn jit_code_ranges(&self) -> Vec<CodeRange> {
        self.exec.code_ranges()
    }

    /// Compile jobs the JIT's background compiler has begun: the work of its compile worker, which the translation
    /// count does not show (a counter; 0 without background compilation).
    #[must_use]
    pub fn jit_compile_jobs(&self) -> u64 {
        self.exec.compile_jobs()
    }

    /// Lockstep: the core cycles the JIT's virtual compile worker still needs, from [`Machine::cpu_cycles`] on,
    /// for the jobs scheduled on it (0: it is idle, or there is no lockstep; execution.md "Lockstep").
    #[must_use]
    pub fn jit_lockstep_backlog(&self) -> u64 {
        self.exec
            .lockstep_idle_at()
            .saturating_sub(self.cpu_cycles().get())
    }

    /// The access `access` through the test core's master port at the current time (a harness's `read` and `write`),
    /// logged as a host call; what it answered, or the access's id while a latency or a stall holds it: the machine
    /// completes or repeats it as it runs ([`Machine::test_hold_ends`], [`Machine::take_test_answer`]).
    pub(crate) fn test_access(
        &mut self,
        access: crate::harness::TestAccess,
    ) -> Result<sim_periph::Response, crate::held::TestId> {
        self.logged_test_access(access, crate::held::Keep::Answer)
    }

    /// The replay of the logged access `access` ([`Machine::test_access`]), made for its effects: the machine keeps
    /// no answer of it once it completes.
    pub(crate) fn replay_test_access(&mut self, access: crate::harness::TestAccess) {
        // The answer is the access's own, and a held one's completion keeps none.
        let _answer = self.logged_test_access(access, crate::held::Keep::Nothing);
    }

    /// The access `access`, logged as a host call, its answer kept for the harness if `keep` says so.
    fn logged_test_access(
        &mut self,
        access: crate::harness::TestAccess,
        keep: crate::held::Keep,
    ) -> Result<sim_periph::Response, crate::held::TestId> {
        self.sys.log.push(self.now(), access);
        self.with_cx(|sys, cx| sys.test_access(cx, access, keep))
    }

    /// `f` on the chains of the interconnects and their parts for an access at `at` (a test seam: the places' reads,
    /// a target's answer).
    #[cfg(test)]
    pub(crate) fn with_chains<R>(
        &mut self,
        at: Instant,
        f: impl FnOnce(&mut crate::path::Chains, &mut crate::path::MachineParts<'_, '_>) -> R,
    ) -> R {
        self.with_cx(|sys, cx| sys.with_chains(cx, at, f))
    }

    /// The access `req` its master port issued at `at`, through the chains of the interconnects (a test seam: a master
    /// port of any part issues on the chains without a master of its own): its reply, on chains no latency pauses.
    #[cfg(test)]
    pub(crate) fn chain_access(
        &mut self,
        req: &sim_periph::access::Request<sim_periph::access::Neutral>,
        at: Instant,
    ) -> sim_periph::model::Reply<u32, sim_periph::BusError> {
        let went = self.with_cx(|sys, cx| sys.chain_access(cx, req, at));
        went.into_reply().unwrap()
    }

    /// When the first of the test core's held accesses completes or repeats; `None` while it waits without a known
    /// instant or no access of the test core is held.
    pub(crate) fn test_hold_ends(&self) -> Option<Instant> {
        self.sys.test_hold_ends()
    }

    /// The answer of the test core's held access `id` once it completed, taken.
    pub(crate) fn take_test_answer(
        &mut self,
        id: crate::held::TestId,
    ) -> Option<sim_periph::Response> {
        self.sys.take_test_answer(id)
    }

    /// The tools' read of `size` bytes at `addr` through the read views of the register window there, at the current
    /// time ([`Instance::peek`]): a harness's `peek`. A lazy lone pin of the part reads its level at that time
    /// (pin.md "Connect pins"): its drive walked as [`Machine::pin_level`] walks it, resolving nothing.
    pub(crate) fn peek(&self, addr: u32, size: sim_periph::Size) -> Option<u32> {
        let (s, offset) = self.sys.window_at(addr, size)?;
        let slot = self.slot(crate::slot_id(s));
        let now = self.now();
        let pins = self.sys.sh.pins.walked((s, slot as &dyn Any), now);
        slot.peek(offset, size, (now, &pins))
    }

    /// The core in slot 0, between runs: a harness's test core, which takes its recorders' histories and counts its
    /// stream sources' items.
    pub(crate) fn core_mut(&mut self) -> &mut dyn Instance<MachineHosts> {
        self.exec.parts().0
    }

    /// The executor, if it is an `E` (the core bench's, `crate::core_bench`), with the system, between runs.
    pub(crate) fn executor_mut<E: Executor>(&mut self) -> Option<(&mut E, &mut System)> {
        let exec: &mut dyn Any = &mut *self.exec;
        exec.downcast_mut().map(|exec| (exec, &mut self.sys))
    }

    /// The executor, if it is an `E`.
    pub(crate) fn executor<E: Executor>(&self) -> Option<&E> {
        let exec: &dyn Any = &*self.exec;
        exec.downcast_ref()
    }

    /// Moves the time to `t` (not before now) without running anything due up to it, as when another slot's work
    /// or the core's run comes first at an instant (a core bench's `jump_to`); the next run starts there.
    pub(crate) fn jump_to(&mut self, t: Instant) {
        let t = self.now().max(t);
        self.sys.sh.state.timing.now = t;
        self.end = t;
    }

    /// Logs the end of a harness's `same_instant` and queues the settling of the instant for the next run.
    pub(crate) fn settle(&mut self) {
        self.sys.log.push(self.now(), crate::harness::Settle);
        self.sys.queue_settle();
    }

    /// Logs the delivery of a harness's source and queues it for the host-input step of the next run.
    pub(crate) fn stimulate(&mut self, source: Box<dyn crate::harness::Source>) {
        self.sys
            .log
            .push(self.now(), crate::harness::Stimulus(source.boxed()));
        self.sys.queue_store(source);
    }

    /// Takes the model warnings raised since the last take: the first ones up to the machine's limit
    /// ([`BuildOptions::warning_limit`](crate::BuildOptions::warning_limit)), in order, and how many came
    /// after them. The log and the count start over.
    pub fn take_warnings(&mut self) -> TakenWarnings {
        self.sys.sh.warnings.take()
    }

    /// The inputs no wire drives (they keep their kind's default), and the master ports no interconnect attaches:
    /// `(model, port)`, each model's inputs before its master ports; a master port without a name of its own (`()`)
    /// is listed by its model's name alone, `(model, "")`, and so is a group of numbered master ports, once if any
    /// of its ports is unattached, as an input group is listed once.
    #[must_use]
    pub fn unconnected(&self) -> &[(String, &'static str)] {
        &self.unconnected
    }

    /// How many overflow wakes of noted inputs the machine ran (a change that found its line's buffer full woke
    /// the receiver inside the producer's commit), a test seam outside the recorder's counts.
    #[doc(hidden)]
    #[must_use]
    pub const fn overflow_wakes(&self) -> u64 {
        self.sys.sh.state.book.overflow_wakes
    }

    // ---------------------------------------------------------------- taps

    /// Registers `tap` (machine-description.md "Taps"): from now on the machine records the accesses it
    /// observes ([`Machine::take_tap_hits`]), as the master issued them with their final response: the machine's Watch,
    /// an observer behind every place and every call of the chains, holds it (memory-access.md "Concepts"; outside
    /// reset and snapshot). The CPU's place index empties and fills no entry while a tap is armed, and the CPU's pages
    /// of guest memory under the tap's bytes (aliases included) turn slow at once for the accesses of its interest. A
    /// deferred writer covering its bytes goes exact at the next step of a run (machine-description.md "Deferred
    /// writers"), and no writer defers into them while it is registered.
    pub fn add_tap(&mut self, tap: Tap) -> TapId {
        let spans = self.sys.spans(&tap.range);
        let id = self.sys.sh.state.watch.add(tap, spans.clone());
        self.watch_changed(&spans);
        self.sys.tap_attached(&spans);
        id
    }

    /// Removes tap `id`; `false` if there is no such tap.
    pub fn remove_tap(&mut self, id: TapId) -> bool {
        let removed = self.sys.sh.state.watch.remove(id);
        removed.map(|spans| self.watch_changed(&spans)).is_some()
    }

    /// Takes the accesses the taps observed so far, in order.
    pub fn take_tap_hits(&mut self) -> Vec<TapHit> {
        self.sys.sh.state.watch.take_hits()
    }

    // ---------------------------------------------------------------- pins

    /// Host pin `pin` (a [`HostPin`](crate::HostPin) of the description, by its name) drives `drive` from `at` on
    /// (pin.md "Decisions (human, implementation of the pin types)"): scheduled at the absolute time `at`, which must
    /// be later than [`Machine::now`], so splitting a run changes nothing; logged ([`Machine::host_inputs`]). Inputs of
    /// one time take effect in call order in that instant's commit phase.
    ///
    /// # Errors
    /// [`PinError::NotHost`], [`PinError::Kind`] (a host pin of another kind), [`PinError::Past`].
    pub fn pin_set_at<K: Resolve>(
        &mut self,
        pin: &str,
        at: Instant,
        drive: K,
    ) -> Result<(), PinError> {
        self.sys.pin_set_at(pin, at, drive)
    }

    /// Host pin `pin` drives `drive` from now on (a host pin of the description, by its name): taken at the next
    /// step of a run, also while the core is halted, and logged ([`Machine::input_log`]); the net resolves in the
    /// instant of that step.
    ///
    /// # Errors
    /// [`PinError::NotHost`], [`PinError::Kind`].
    pub fn pin_set<K: Resolve>(&mut self, pin: &str, drive: K) -> Result<(), PinError> {
        self.sys.pin_set(pin, drive)
    }

    /// The host inputs of kind `K` so far ([`Machine::pin_set_at`]), in call order (those of the log held; a
    /// replay of [`Machine::input_log`] makes them again).
    pub fn host_inputs<K: Resolve>(&self) -> impl Iterator<Item = &HostInput<K>> {
        self.sys.log.entries().iter().filter_map(LoggedCall::call)
    }

    /// The level of the pin net named `name` (an explicit net, a host pin, or the path of a port in the net, for
    /// example `soc.gpioa.pin[3]`), or of the pin port at that path if it is in no net: its own drive, resolved alone
    /// after its last resolution. The read changes nothing: a lazy pin (pin.md "Connect pins") keeps its last
    /// resolution.
    ///
    /// # Errors
    /// [`PinError::Unknown`] (no net and no pin port has the name), [`PinError::Kind`].
    pub fn pin_level<K: Resolve>(&self, name: &str) -> Result<K::Level, PinError> {
        let slot = |s: usize| {
            let s = crate::slot_id(s);
            self.slot(s) as &dyn Any
        };
        self.sys.sh.pins.level::<K>(name, (slot, self.now()))
    }

    /// Adds `tap` to the pin net named `name` (as for [`Machine::pin_level`]), or to the pin port at that path if it is
    /// in no net: from now on it sees each change of the net's level or drives, or of the lone pin's own drive. A pin
    /// port in no net whose input half is polled is lazy while it has no tap (pin.md "Connect pins"): a tap resolves it
    /// at its addition and makes its drive consumed until its last tap goes. A tap on a net makes no output consumed.
    ///
    /// # Errors
    /// [`PinError::Unknown`], [`PinError::Kind`].
    pub fn add_pin_tap<K: Resolve>(
        &mut self,
        name: &str,
        tap: impl PinObserver<K>,
    ) -> Result<PinTapId, PinError> {
        self.sys.sh.pins.check_tap::<K>(name)?;
        let now = self.now();
        self.with_cx(|sys, cx| crate::pins::tapping(&mut sys.host(cx), name, now));
        self.sys.sh.pins.add_tap(name, Box::new(tap))
    }

    /// Pin tap `id`, if it is an `O` (for example, a [`PinRecorder`](crate::PinRecorder)).
    #[must_use]
    pub fn pin_tap<O: Any>(&self, id: PinTapId) -> Option<&O> {
        self.sys.sh.pins.tap(id)
    }

    /// Removes pin tap `id`; `false` if there is no such tap. A pin port in no net left with no tap is lazy again where
    /// its input half is polled.
    pub fn remove_pin_tap(&mut self, id: PinTapId) -> bool {
        let removed = self.sys.sh.pins.remove_tap(id);
        if removed {
            let now = self.now();
            self.with_cx(|sys, cx| crate::pins::untapped(&mut sys.host(cx), now));
        }
        removed
    }

    /// The Watch changed on `spans`: its cell changes, flipping the routes that read it, and the CPU's pages of guest
    /// memory that reach them learn their page view again (machine-description.md "JIT view"): only those pages.
    fn watch_changed(&mut self, spans: &[Span]) {
        self.sys.watch_changed(self.exec.parts().2, spans);
    }
}

#[cfg(test)]
#[path = "machine_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "debugger_tests.rs"]
mod debugger_tests;

#[cfg(test)]
#[path = "core_places_tests.rs"]
mod core_places_tests;

#[cfg(test)]
#[path = "private_part_tests.rs"]
mod private_part_tests;

#[cfg(test)]
#[path = "cpu_access_tests.rs"]
mod cpu_access_tests;

#[cfg(test)]
#[path = "kinds_tests.rs"]
mod kinds_tests;

#[cfg(test)]
#[path = "instant_tests.rs"]
mod instant_tests;

#[cfg(test)]
#[path = "join_tests.rs"]
mod join_tests;

#[cfg(test)]
#[path = "harness/core_tests.rs"]
mod test_core_tests;

#[cfg(test)]
#[path = "machine/listing_tests.rs"]
mod listing_tests;

#[cfg(test)]
#[path = "held_tests.rs"]
mod held_tests;

#[cfg(test)]
#[path = "held_wake_tests.rs"]
mod held_wake_tests;
