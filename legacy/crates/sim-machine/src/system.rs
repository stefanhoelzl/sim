//! The non-generic part of the machine (core-machine.md "The run loop", instants.md): the slots, the global event
//! queue, instants (the single pass of each; a reaction to a delivery runs at a sampling edge, one instant later at
//! the earliest), bus accesses of the CPU and the debugger (through the host object, `host.rs`), the CPU position in
//! cycles of the processor clock, and the run-loop decisions ([`System::plan`]). Everything that needs the core's
//! type lives in `machine.rs`; the core takes part here as slot 0 through [`Cx`].

use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;

use crate::cpu_clock::{Cycles, HeldTimes, RunWords};
use sim_engine::PAGE_BITS;
use sim_periph::__private::{Paused, SelectorValue, Went};
use sim_periph::access::{BusError, Kind as AccessDirection, MasterPort, Neutral, NeutralAttrs};
use sim_periph::model::Reply;
use sim_periph::{
    Anchored, Arrival, Attrs, CellId, CellRef, Clock, DebugTransfer, EntryIndex, Fire, Instance,
    Instant, Learn, MasterId, Mmio, Request, Resolve, Response, RouteAccess, Served, SimDuration,
    Size, SlotId, Ticks, Warning, route_walk,
};
use sim_profile::{AccessClass, Component, Counter, Frames, Settled, StackKey, TimerWork};
use sim_types::track::{self, Completion, Read};
use sim_types::{AccessKind, Addr, BitSet, Probe, RunMode};

use crate::cache::{Cache, Flips, PageRun};
use crate::cells::{MachineCell, MachineCells, Rows, readable};

use crate::builder::ProbeId;
use crate::cycles::{self, Lent};
use crate::error::{Exit, PinError};
use crate::grants::Grants;
use crate::harness::TestAccess;
use crate::held::{
    CpuPause, EventsThere, Held, Hold, Holder, Issued, Keep, LogKey, Step, Stopped, TestHold,
    TestId,
};
use crate::host::{
    Agenda, GuestMem, MachineEnv, MachineHost, MachineHosts, MachineRegisterHost, Timing,
    page_bits, slot_in, slot_of,
};
use crate::input_log::{HostPinSet, InputLog, ProbeRequest};
use crate::path::{ChainParts, Chains, Lead, MachineParts, ShortTarget, Targeted};
use crate::pins::{self, HostInput, ModelDrive, Pins};
use crate::probe::Debugger;
use crate::profiling::{
    CountingHooks, NoopHooks, OpenFrames, ProfileHooks, handler_parts, slot_key, timer_handler,
};
use crate::recorder::{Attribution, Counts, Kind};
use crate::route::Key;
use crate::target::{Span, TargetId};
use crate::warnings::WarningLog;
use crate::watch::{Seen, Watch};
use crate::wire::{ClockSink, End, ModelNet};

mod join;
mod restore;

pub(crate) use restore::{Restored, SystemPart};

/// Why the start of a machine fails ([`System::start`]): the static wiring and the reset values close a cycle of
/// derivations through polled inputs (`cycles.rs`), whose slots in wiring order it holds.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct StartError(pub(crate) Vec<usize>);

/// The CPU as bus master (the core's slot, its port 0).
pub(crate) const CPU: MasterId = MasterId::new(0);
/// The attributes of the debugger's accesses (debug access port): the slot of the debugger's master port
/// ([`Debugger::PORT`]), port 0.
pub(crate) const DEBUGGER: Attrs = Attrs {
    debug: true,
    master: MasterId::new(Debugger::SLOT),
    kind: AccessKind::Data,
    ..Attrs::software(true)
};

/// The port rule of the core in slot 0 (`sim_periph::Cpu::port_of`): the index of the master port the core issues an
/// access at an address on, its private port in the core's private part (the port after its declared ones,
/// [`crate::interconnect::Paths::private_part`]).
pub(crate) type PortRule = fn(u32) -> usize;

/// Whether `master` is the CPU: the core's slot, on any of its ports.
pub(crate) const fn is_cpu(master: MasterId) -> bool {
    master.index() == CPU.index()
}

/// What the system needs besides itself for an operation: the core (slot 0; `None` while it is lent for a
/// call of its own, and for an operation that reaches no slot) and guest memory.
pub(crate) struct Cx<'a> {
    pub(crate) core: Option<&'a mut dyn Instance<MachineHosts>>,
    /// The core's guest registers for a debugger's register transfers (core-machine.md "The run loop"): `None` where no
    /// debugger accesses (during a run, while the core is lent for a call of its own).
    pub(crate) debug: Option<&'a mut dyn DebugTransfer<MachineHosts>>,
    pub(crate) mem: &'a mut dyn GuestMem,
}

impl Cx<'_> {
    /// The same core and memory for a shorter time (a core taken out of the copy is back here once it ends).
    #[inline]
    pub(crate) fn reborrow(&mut self) -> Cx<'_> {
        Cx {
            core: self.core.as_deref_mut(),
            debug: self.debug.as_deref_mut(),
            mem: &mut *self.mem,
        }
    }
}

/// A model warning, with the time and slot it was raised at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Warned {
    /// When.
    pub time: Instant,
    /// The model's slot (`SlotId` 0 is the core).
    pub slot: SlotId,
    /// The warning.
    pub warning: Warning,
}

/// A data access of the CPU in a run as its slow path gets it, before any access object exists (mmio.md
/// "The routed path"): where, how wide, the store's data (`None`: a load), the privilege it is made with, what it
/// is made for and the cycle of the run it is made at.
#[derive(Clone, Copy)]
pub(crate) struct CpuAccess {
    pub(crate) addr: u32,
    pub(crate) size: Size,
    pub(crate) data: Option<u32>,
    pub(crate) privileged: bool,
    pub(crate) kind: AccessKind,
    /// Cycles into the run.
    pub(crate) at: u64,
}

impl CpuAccess {
    /// Its key in the CPU's place index.
    #[inline]
    fn key(&self) -> Key {
        Key::new(
            self.addr,
            self.size,
            self.data.is_some(),
            self.privileged,
            self.kind,
        )
    }

    /// Its bus attributes: the CPU's, with its privilege and kind.
    const fn attrs(&self) -> Attrs {
        Attrs {
            debug: false,
            master: CPU,
            kind: self.kind,
            ..Attrs::software(self.privileged)
        }
    }
}

/// The wiring by sending slot and output port (the `#[model]` wires and pin drives, the clock net a clock output
/// drives, timelines.md "One source per clock"), and the receivers of each clock net.
#[derive(Default)]
pub(crate) struct Routes {
    /// The nets of `#[model]` wires, by sending slot and output port.
    pub(crate) models: Vec<Vec<Vec<ModelNet>>>,
    /// The drives of `#[model]` pin parties, by sending slot and output port.
    pub(crate) drives: Vec<Vec<Vec<Box<dyn ModelDrive>>>>,
    pub(crate) drivers: Vec<Vec<Option<usize>>>,
    pub(crate) sinks: Vec<Vec<ClockSink>>,
}

impl Routes {
    /// Whether output `port` of slot `s` is consumed (laziness.md "Consumed outputs"): it has a wire (to an input,
    /// its own included), drives a pin's wire, or drives a clock net. Views (traces, `peek`) are no consumers.
    pub(crate) fn consumed(&self, s: usize, port: usize) -> bool {
        !self.models(s, port).is_empty()
            || !self.drives(s, port).is_empty()
            || self.driver(s, port).is_some()
    }

    /// The `#[model]` nets of output `port` of slot `s`.
    #[inline]
    fn models(&self, s: usize, port: usize) -> &[ModelNet] {
        self.models[s].get(port).map_or(&[], Vec::as_slice)
    }

    /// The `#[model]` pin drives of output `port` of slot `s`.
    #[inline]
    fn drives(&self, s: usize, port: usize) -> &[Box<dyn ModelDrive>] {
        self.drives[s].get(port).map_or(&[], Vec::as_slice)
    }

    /// The clock net output `port` of slot `s` drives, if it is a wired clock output.
    pub(crate) fn driver(&self, s: usize, port: usize) -> Option<usize> {
        self.drivers[s].get(port).copied().flatten()
    }
}

/// The bookkeeping of handlers (booked through `MachineRegisterHost`: `touch` before a handler, `after` one
/// that can have changed its slot).
pub(crate) struct Book {
    pub(crate) agenda: Agenda,
    /// The touched slots (laziness.md "Touched slots"): a handler that can change the slot ran in the current instant
    /// (or in a dropped one, whose pending changes the slot still holds). Walked in slot order on the live set.
    pub(crate) touched: BitSet,
    /// A handler produced output values (since the run started).
    pub(crate) outputs: bool,
    /// A handler that can change the core ran on it since its last `on_event` (an input or a timer of the
    /// core, a debugger access, `start`, a non-pure access of the CPU to its window; not a pure read and not the
    /// machine's own calls of the core): the next plan step calls `on_event` (`Pending` without a stop), and
    /// during a run it ends the block (core-machine.md "The core boundary", "Block end").
    pub(crate) changed: bool,
    /// The time of the last handler (after a run: the instant its effects are delivered at).
    pub(crate) handled_at: Option<Instant>,
    /// The slots whose models have `#[continuous]` methods or timelines (the builder records it per model type;
    /// none until then): only they take part in the commit of clocks ([`System::commit_clocks`]).
    pub(crate) in_clock_commit: BitSet,
    /// The engine cache's shared part: the page view, the per-master view, and the places' marks.
    pub(crate) cache: Cache,
    /// The readers of the machine's own cells: the grants and the Watch.
    pub(crate) cells: MachineCells,
    /// The overflow wakes of noted inputs: a store whose line buffer was full woke its receiver inside the
    /// producer's commit. A count of the machine, read through a hidden seam, out of the recorder's counts.
    pub(crate) overflow_wakes: u64,
}

impl Book {
    /// The bookkeeping of `slots` slots with `agenda`.
    pub(crate) fn new(agenda: Agenda, slots: usize) -> Self {
        Self {
            agenda,
            touched: BitSet::new(slots),
            outputs: false,
            changed: false,
            handled_at: None,
            in_clock_commit: BitSet::new(slots),
            cells: MachineCells::default(),
            cache: Cache::new(),
            overflow_wakes: 0,
        }
    }
}

/// Whether agenda key `key` is due at or before `now` (the instant goes on to fire it).
fn due_by(key: Option<(Instant, u64)>, now: Instant) -> bool {
    key.is_some_and(|(at, _)| at <= now)
}

/// Which agenda entries an instant at `now` fires ([`System::open_instant`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fires {
    /// Every entry due at or before `now`.
    UpToNow,
    /// Only the entries due before `now`: the instant of the core's own work at `now` (its `on_event`, the slow
    /// paths of its run), which comes before the hardware actions due then (instants.md "The order of actions in one
    /// instant"); the run loop's next step fires the rest in the same instant, once the core no longer executes at
    /// `now`.
    BeforeNow,
}

impl Fires {
    /// Whether an entry due at `at` fires in the instant at `now`.
    fn fires(self, at: Instant, now: Instant) -> bool {
        match self {
            Self::UpToNow => at <= now,
            Self::BeforeNow => at < now,
        }
    }
}

/// The bus topology, fixed once built (machine-description.md "Describe", "Access path"): the chains of the
/// interconnects, the core's private part among them, and the core's port rule.
pub(crate) struct Topology {
    /// The reference configuration ([`crate::BuildOptions::per_beat`]): a deferred writer's catch-ups make their
    /// beats one by one, never batched.
    pub(crate) per_beat: bool,
    /// What the chains of the interconnects run on, their targets, and where each master port leads (the build
    /// sets them with the chains, [`System::set_chains`]).
    pub(crate) chains: ChainParts,
    /// The port rule of the core in slot 0: the CPU and the debugger take the places of the port it names for every
    /// access ([`Topology::core_port`]).
    pub(crate) port_rule: PortRule,
}

impl Topology {
    /// The topology of the core whose port rule is `port_rule`, before the build gives it the chains.
    pub(crate) fn new(port_rule: PortRule) -> Self {
        Self {
            per_beat: false,
            chains: ChainParts::default(),
            port_rule,
        }
    }

    /// The core's master port an access of the CPU or the debugger at `addr` takes by the core's port rule: its
    /// private port for an address on no port of the core, the core's private part, whose list leads to
    /// the core's own window. A port no interconnect attaches has no list, so the access answers
    /// [`BusError::Unmapped`].
    pub(crate) fn core_port(&self, addr: u32) -> MasterPort {
        MasterPort::from_parts(CPU.index(), (self.port_rule)(addr))
    }

    /// The same topology in the reference configuration where `per_beat` holds.
    pub(crate) fn per_beat(mut self, per_beat: bool) -> Self {
        self.per_beat = per_beat;
        self
    }
}

/// What a handler's host reaches besides the slots, the warnings and the pins (`MachineRegisterHost` borrows it as
/// one piece while the slots stay separate): the handler-time state, the bookkeeping, the deferral grants and the
/// taps of the machine API (the Observe step of every stack, `watch.rs`).
pub(crate) struct State {
    pub(crate) timing: Timing,
    pub(crate) book: Book,
    /// The recorder's run counters (profiling.md "Choosing the instantiation").
    pub(crate) counts: Counts,
    pub(crate) grants: Grants,
    pub(crate) watch: Watch,
    pub(crate) scratch: Scratch,
    /// The rows of the slots in the dirty buffer (`cells.rs`).
    pub(crate) rows: Rows,
}

/// The buffers of the access path (coding-guidelines.md "Runtime hygiene": no allocation on the run loop and the
/// JIT's slow paths), allocated once at build and reused: each use fills or clears a buffer before it reads it.
pub(crate) struct Scratch {
    /// The bytes of one chunk of a bulk copy (`Bus::copy`), one JIT page.
    pub(crate) copy: Box<[u8; 1 << PAGE_BITS]>,
    /// The chunks of a bulk copy as (source, destination, length) in guest memory.
    pub(crate) chunks: Vec<(u32, u32, u32)>,
    /// The numbers of the pages whose bits a learn of the page view changed (`learn_place_page`, `learn_plain_pages`).
    pub(crate) flipped: Vec<u32>,
    /// The reads a route walk recorded (`route_walk`), and the cells they name (`Rows::close`), listed as the
    /// readers of what it learned.
    pub(crate) walked: Vec<Read>,
    pub(crate) reads: Vec<CellRef>,
    /// The bytes a deferred writer's grant change grants, each with whether it is a destination
    /// (`RegisterHost::defer`).
    pub(crate) granted: Vec<(Span, bool)>,
    /// The hold buffer: the reads of the last register access that answered timed
    /// (`RegisterHost::attempt_reads`), until a master that holds its access takes them.
    pub(crate) attempt: Vec<Read>,
}

impl Scratch {
    /// The buffers of a machine, before any access.
    pub(crate) fn new() -> Self {
        Self {
            copy: Box::new([0; 1 << PAGE_BITS]),
            chunks: Vec::new(),
            flipped: Vec::new(),
            walked: Vec::new(),
            reads: Vec::new(),
            granted: Vec::new(),
            attempt: Vec::new(),
        }
    }

    /// The reads of a timed answer, a target's attempt or a chain step's, replace the hold buffer's: every timed
    /// answer hands its own, so a master that takes a completion takes the reads of its own access, and one that
    /// takes none (a kept bus, a debugger) leaves them for the next timed answer to replace.
    pub(crate) fn hold(&mut self, reads: &[Read]) {
        self.attempt.clear();
        self.attempt.extend_from_slice(reads);
    }
}

/// Everything a handler and its bus-master accesses reach besides the topology, the core and guest memory: the
/// [`State`], the peripheral slots (the path elements among them), the warnings and the pin nets.
pub(crate) struct Shared {
    pub(crate) state: State,
    /// Peripherals; slot `s` is `slots[s - 1]` (slot 0 is the core); `None` while its handler runs.
    pub(crate) slots: Vec<Option<Box<dyn Instance<MachineHosts>>>>,
    pub(crate) warnings: WarningLog,
    /// The pin nets (`pins.rs`).
    pub(crate) pins: Pins,
}

/// A source of the agenda.
enum Source {
    Slot(usize),
    Probe(usize),
    /// The host pins' pending inputs (`pins.rs`).
    Host,
}

/// What the core does as the run loop sees it.
#[derive(Clone, Copy)]
pub(crate) struct CoreState {
    pub(crate) mode: RunMode,
    /// A stop of the last run waits for `on_event`.
    pub(crate) pending: bool,
}

/// The next step of the run loop.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Plan {
    /// The instant at this time (events due).
    Instant(Instant),
    /// `run_for` returns.
    Done(Exit),
    /// `on_event` at the CPU position (the pending stop's event, or `Pending`).
    CoreEvent,
    /// The CPU's hold ended and its position moved to where the hold ends (`held.rs`): the next plan runs the events
    /// before that position first, then the core's `on_event` for the stop of the held access's run.
    Resume,
    /// A JIT run with this budget, ending its blocks before this deadline.
    Run(i64, Instant),
    /// One instruction.
    Step,
    /// The CPU's hold ended at the completion of an access of its stopped instruction (`held.rs`): its paused walk
    /// resumes, and the instruction runs again as one step, before the core's `on_event`.
    Replay(Replay),
    /// The core is halted: the probes' turn.
    Halted,
    /// A host request is waiting for its probe.
    HostInput,
}

/// The replay of the CPU's stopped instruction ([`Plan::Replay`]): the instant `at` its hold ended, where the paused
/// walk resumes and the accesses the replay makes reach their targets, and the CPU position `start` where the
/// instruction first started. After a latency, `at` is its completion, so each access reaches its target where the
/// one before completed; after a stall, the CPU position, as a stalled instruction's repeat in a run
/// ([`System::repeat_at_cpu`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Replay {
    pub(crate) at: Instant,
    pub(crate) start: Ticks,
}

/// The next step of the run loop when the core does not act: the steps of [`Plan`] that need no core.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Idle {
    /// The instant at this time (events due).
    Instant(Instant),
    /// A host call is waiting for its step.
    HostInput,
    /// `run_for` returns.
    Done(Exit),
}

impl From<Idle> for Plan {
    #[inline]
    fn from(idle: Idle) -> Self {
        match idle {
            Idle::Instant(t) => Self::Instant(t),
            Idle::HostInput => Self::HostInput,
            Idle::Done(exit) => Self::Done(exit),
        }
    }
}

/// A host call waiting for the next step of a run.
pub(crate) enum Queued {
    /// A request for probe `p`.
    Request(usize, Vec<u8>),
    /// A host pin was set to take effect now: the step settles the instant (the agenda entry is due).
    Settle,
    /// A harness's source hands a value, a clock or a stream item to an input of a `#[model]` part.
    Store(Box<dyn HostStore>),
    /// A held access of the test core repeats (`held.rs`).
    Repeat(TestHold),
    /// The walk of a held access of the test core, which a step's latency paused, resumes (`held.rs`).
    Resume(TestHold, Paused<Neutral>),
}

/// An attempt of an access of the test core: its first, whose answer the machine keeps if a harness waits for it,
/// or a later one of a held access (its repeat, or the resume of its paused walk).
#[derive(Clone, Copy)]
enum Attempt {
    First(Keep),
    Repeat(TestHold),
}

/// A delivery from the host into an input of a `#[model]` part (a harness's source, testing.md "Ports of the test
/// core"): taken at the host-input step of a run, in the order of the log, as a delivery of a commit at that time.
pub(crate) trait HostStore: Send {
    /// Stores into its input through `host` at `now`.
    fn store(&self, host: &mut MachineHost<'_>, now: Instant);
}

/// A clock an `#[output]` clock handed over at a commit of clocks, with the clock net the output drives.
#[derive(Clone, Copy)]
struct Handed {
    net: usize,
    clock: Anchored<Clock>,
}

/// The machine without its core and JIT.
pub(crate) struct System {
    pub(crate) topo: Topology,
    pub(crate) sh: Shared,
    pub(crate) routes: Routes,
    pub(crate) probes: Vec<Box<dyn Probe>>,
    /// The agenda index of probe 0.
    pub(crate) probe_base: usize,
    /// The agenda index of the host pins' inputs (after the probes; the agenda has it only with host pins).
    host_base: usize,
    /// The host calls waiting for the next step of a run, in call order.
    inbox: VecDeque<Queued>,
    /// The host calls so far ([`crate::input_log`]).
    pub(crate) log: InputLog,
    /// Deferred writers a tap attached between runs watches: they go exact at the next step.
    watched: Vec<usize>,
    scratch: Vec<Warning>,
    /// The CPU position: the cycle of the processor clock where the core is.
    pub(crate) cpu: Ticks,
    /// The CPU position at the start of the current run (the processor clock does not change during a run:
    /// clocks change at the commit of clocks).
    run_start: Ticks,
    /// The chains of the interconnects, reached by [`System::chain_access`], [`System::debug`], and the CPU's accesses
    /// ([`System::access`], the core's own bus); the marks of their places are the cache's
    /// ([`Cache::take_places`]); the build sets both ([`System::set_chains`]).
    chains: Chains,
    /// The deadline of the current run (block-end rule).
    deadline: Instant,
    /// Scratch list of a commit phase: the committed state changes as (slot, output port).
    committed: Vec<(usize, usize)>,
    /// Scratch list of a commit of clocks: the `#[output]` clocks the slots handed over, with their nets.
    handed: Vec<Handed>,
    /// The cycle check of the derivations through polled inputs (`cycles.rs`), its nodes set at the start.
    cycles: cycles::Cycles,
    /// A commit of the current commit phase said a watched output's read set changed.
    reread: bool,
    /// An instant settled at the current time and not ended yet ([`System::open_instant`]).
    open: bool,
    /// The probes were told about the current halt.
    halt_seen: bool,
    /// A probe ended the run with this code.
    probe_exit: Option<i32>,
    /// What holds the masters: their held accesses (`held.rs`).
    pub(crate) held: Held,
    /// What the machine records, for its whole life (`recorder.rs`): which instantiation every slice runs.
    pub(crate) recorder: Kind,
    /// A full recorder's open frames (`profiling.rs`); `None` for the other recorders.
    pub(crate) frames: OpenFrames,
    /// A full recorder's heap tally, open while the system lives.
    _attribution: Option<Attribution>,
}

impl System {
    /// A system of bus topology `topo`, shared state `sh` (with the peripherals), `routes` and `probes`, recording as
    /// `recorder` says (a full recorder's frames start empty, and heap allocations are attributed to them from now on).
    pub(crate) fn new(
        topo: Topology,
        sh: Shared,
        (routes, probes): (Routes, Vec<Box<dyn Probe>>),
        recorder: Kind,
    ) -> Self {
        let full = recorder == Kind::Full;
        let (frames, attribution) = (
            full.then(|| Box::new(Frames::new())),
            full.then(Attribution::open),
        );
        Self {
            probe_base: sh.state.book.touched.len(),
            host_base: sh.state.book.touched.len() + probes.len(),
            topo,
            sh,
            routes,
            probes,
            inbox: VecDeque::new(),
            log: InputLog::default(),
            watched: Vec::new(),
            scratch: Vec::new(),
            cpu: Ticks::ZERO,
            run_start: Ticks::ZERO,
            chains: Chains::default(),
            deadline: Instant::MAX,
            committed: Vec::new(),
            handed: Vec::new(),
            cycles: cycles::Cycles::default(),
            reread: false,
            open: false,
            halt_seen: false,
            probe_exit: None,
            held: Held::default(),
            recorder,
            frames,
            _attribution: attribution,
        }
    }

    /// The current time.
    pub(crate) const fn now(&self) -> Instant {
        self.sh.state.timing.now
    }

    /// The host object with the core and guest memory of `cx`.
    pub(crate) fn host<'h>(&'h mut self, cx: &'h mut Cx<'_>) -> MachineHost<'h> {
        MachineHost {
            topo: &self.topo,
            sh: &mut self.sh,
            cx: cx.reborrow(),
            chains: Some(&mut self.chains),
        }
    }

    /// Runs the timer callback `f` as a handler of slot `s` at `t` (the profiler's frame of the model's timer entry,
    /// which takes the timer that `f` says it ran).
    fn fire<P: ProfileHooks>(
        &mut self,
        cx: &mut Cx<'_>,
        st: (usize, Instant),
        f: impl FnMut(&mut dyn Instance<MachineHosts>, &mut MachineEnv<'_, '_>) -> Fire,
    ) {
        P::open_with(&mut self.frames, || handler_parts(st.0));
        let fire = self.host(cx).handle(st, f);
        P::timer(&mut self.frames, || timer_handler(fire));
        P::close(&mut self.frames);
    }

    /// The first instant at time zero: the page view of guest memory learned ([`System::learn_memory`]), every
    /// model's constructor state (`Instance::start`), and every wired input joined to its source with no reaction
    /// before anything due fires (ports.md "Joining", `system/join.rs`). Once the wired inputs joined, the cycle check
    /// watches the value outputs and pin drives wired to polled inputs (`cycles.rs`).
    ///
    /// # Errors
    /// The slots of a cycle of derivations that the wiring and the reset values close ([`StartError`]).
    pub(crate) fn start(&mut self, cx: &mut Cx<'_>) -> Result<(), StartError> {
        self.learn_memory(&mut *cx.mem);
        pins::mark_lazy(&mut self.host(cx), Instant::ZERO);
        for s in 0..self.sh.state.book.touched.len() {
            self.host(cx)
                .handle((s, Instant::ZERO), |slot, env| slot.start(env));
        }
        self.start_joins(cx);
        self.watch_cycles(cx)?;
        self.instant(cx, Instant::ZERO);
        // Every selector is stale since the build: its first key before the CPU's first access.
        self.reselect(cx);
        Ok(())
    }

    /// The cycle check's nodes from the routes, and its first search, in the reset state after the joins.
    ///
    /// # Errors
    /// The first cycle it finds ([`StartError`]).
    fn watch_cycles(&mut self, cx: &mut Cx<'_>) -> Result<(), StartError> {
        let lent = &mut Lent {
            core: &mut cx.core,
            slots: &mut self.sh.slots,
        };
        self.cycles = cycles::Cycles::watch(&self.routes, &self.sh.pins, lent);
        let (closed, _) = self.cycles.search(&mut self.routes, lent);
        match closed.into_iter().next() {
            Some(cycle) => Err(StartError(cycle.slots)),
            None => Ok(()),
        }
    }

    /// After a restore, whose evaluation of the outputs gave each watched output the read set of the restored state:
    /// the cycle check searches again, so a cut the snapshot's machine held is made again (a new one warns) and one
    /// the restored state no longer needs goes.
    fn recheck_cycles(&mut self, cx: &mut Cx<'_>) {
        let mut routes = std::mem::take(&mut self.routes);
        self.search_cycles(cx, &mut routes);
        self.routes = routes;
    }

    /// A slot the commit phase or the commit of clocks at `now` committed has watched outputs that read other polled
    /// inputs than before: the cycle check searches again (`cycles.rs`). A cycle it finds is a
    /// [`Warning::DerivationCycle`] of the slot whose edge it cut (the start's cycles are the build's error,
    /// [`System::watch_cycles`]). A net the search puts back hands its source's value over once; a drive put back
    /// hands its committed drive once, and its wire resolves at the end of a commit phase (a put back in the commit
    /// of clocks makes the instant go on into one, [`System::commit_clocks`]).
    #[cold]
    #[inline(never)]
    fn search_cycles(&mut self, cx: &mut Cx<'_>, routes: &mut Routes) {
        self.reread = false;
        let lent = &mut Lent {
            core: &mut cx.core,
            slots: &mut self.sh.slots,
        };
        let (closed, back) = self.cycles.search(routes, lent);
        let now = self.sh.state.timing.now;
        for cycle in closed.into_iter().filter(|cycle| cycle.new) {
            let model = slot_of(&mut cx.core, &mut self.sh.slots, cycle.cut).model_name();
            self.sh.warnings.push(Warned {
                time: now,
                slot: crate::slot_id(cycle.cut),
                warning: Warning::DerivationCycle { model },
            });
        }
        for key in back {
            self.put_back(cx, routes, key, now);
        }
    }

    /// The edge `key` the search put back hands its value over once: a net its source's value, a drive (key
    /// [`cycles::DRIVE`]) its committed drive.
    fn put_back(
        &mut self,
        cx: &mut Cx<'_>,
        routes: &Routes,
        (s, port, r, input): cycles::Key,
        now: Instant,
    ) {
        if r == cycles::DRIVE {
            for drive in &routes.drives[s][port] {
                drive.hand(&mut self.host(cx));
            }
            return;
        }
        let nets = routes.models[s][port].iter();
        for net in nets.filter(|net| (net.ends.1, net.input) == (r, input)) {
            net.hand(Arrival::Change, &mut self.host(cx), now);
        }
    }

    // ---------------------------------------------------------------- instants

    /// The instant at `t` (not before the current time): fires what is due, commits its state changes, the commit
    /// of clocks (which may make the instant go on), and ends it; every reaction to a delivery runs at a sampling
    /// edge, one instant later at the earliest (model.md "The order of actions in one instant"). Skipped
    /// (laziness.md "Touched slots") if nothing is due by then and every touched slot is clean (no output values,
    /// warnings or pushed stream items of the instant, no clock work): only the current time advances,
    /// the touched slots count as ended (after pure reads, after handlers that changed nothing the instant
    /// delivers, a run without slow paths).
    pub(crate) fn instant(&mut self, cx: &mut Cx<'_>, t: Instant) {
        self.ended_instant(cx, t, Fires::UpToNow);
    }

    /// [`System::instant`] of the agenda entries `fires` names.
    fn ended_instant(&mut self, cx: &mut Cx<'_>, t: Instant, fires: Fires) {
        // The callers (the start, the probes' turn, a restore, the end of a run) are no time-driven work the profile
        // splits: idle time stays whole; a recorder that counts counts their work.
        match self.recorder {
            Kind::Off => self.open_instant::<NoopHooks>(cx, t, fires),
            Kind::Counting | Kind::Full => self.open_instant::<CountingHooks>(cx, t, fires),
        }
        self.end_open(cx);
    }

    /// [`System::instant`] without its end: the instant stays open (its touched slots keep their buffers) for
    /// the core's `on_event` at the same time to join it (core-machine.md "The run loop": one instant end per
    /// timestamp in the run loop); the next step of the run loop that does not continue it ends it
    /// ([`System::end_open`]). It fires the agenda entries `fires` names.
    pub(crate) fn open_instant<P: ProfileHooks>(
        &mut self,
        cx: &mut Cx<'_>,
        t: Instant,
        fires: Fires,
    ) {
        let now = self.sh.state.timing.now.max(t);
        self.sh.state.timing.now = now;
        let due = self
            .sh
            .state
            .book
            .agenda
            .next()
            .is_some_and(|(at, _)| fires.fires(at, now));
        if !due && self.is_quiet(cx) {
            self.sh.state.book.touched.clear();
            self.open = false;
            return;
        }
        let mut routes = std::mem::take(&mut self.routes);
        self.settle::<P>(cx, &mut routes, (now, fires));
        self.routes = routes;
        self.open = true;
    }

    /// Whether an instant is open ([`System::open_instant`]).
    pub(crate) const fn is_open(&self) -> bool {
        self.open
    }

    /// Ends the open instant ([`System::open_instant`]), if there is one (a dropped instant is not open: its
    /// slots keep their pending changes for the next instant). The selectors its handlers made stale are computed
    /// again, so the CPU's next access runs under the new key's view ([`System::reselect`]).
    pub(crate) fn end_open(&mut self, cx: &mut Cx<'_>) {
        if std::mem::take(&mut self.open) {
            self.end_instant(cx);
            self.reselect(cx);
        }
    }

    /// Whether the instant has nothing to settle or end besides what is due: no slot is touched, or
    /// every touched slot is clean: it has no end work ([`Instance::has_end_work`]: values to deliver, a stream output
    /// to empty, warnings to stamp; the slots of a dropped instant keep their pending changes listed, so they have
    /// some) and, if it takes part in the commit of clocks, no clock work ([`Instance::has_clock_work`]:
    /// `#[output]` clocks to hand over, anchors to commit, triggers to schedule; instants.md "Details and edge
    /// cases"). The test is on the touched slots only, so a run without slow paths
    /// pays nothing.
    #[expect(
        clippy::inline_always,
        reason = "s3_timer callgrind, gate profile: +11 k Ir/iter (+0.6 %) when LLVM keeps it out of \
                  `open_instant` once the settle chain is generic over the hooks (A-profiling-mode 4): about 1000 \
                  calls per 100 timer events"
    )]
    #[inline(always)]
    pub(crate) fn is_quiet(&mut self, cx: &mut Cx<'_>) -> bool {
        let book = &self.sh.state.book;
        if book.touched.is_empty() {
            return true;
        }
        let mut from = 0;
        while let Some(s) = self.sh.state.book.touched.next(from) {
            let clocks = self.sh.state.book.in_clock_commit.contains(s);
            let slot = slot_of(&mut cx.core, &mut self.sh.slots, s);
            if slot.has_end_work() || (clocks && slot.has_clock_work()) {
                return false;
            }
            from = s + 1;
        }
        true
    }

    /// The single pass of the instant at `now` (model.md "The order of actions in one instant"): fires every due
    /// entry, commits the state changes, then the commit of clocks, until nothing is left. No round count bounds it:
    /// a delivery runs no handler (a watched input keeps a change for its sampling, at an edge after the instant;
    /// ports.md "Sampled inputs"), a zero-delay trigger runs at most once per instant, and the clock nets that derive
    /// inside it form no cycle (the build checks, [`crate::BuildError::DerivationCycle`]).
    fn settle<P: ProfileHooks>(
        &mut self,
        cx: &mut Cx<'_>,
        routes: &mut Routes,
        (now, fires): (Instant, Fires),
    ) {
        P::settled(&mut self.frames, || (0, Settled::Instant));
        loop {
            P::settled(&mut self.frames, || (0, Settled::Round));
            let progress = self.fire_next::<P>(cx, now, fires)
                || self.commit_phase::<P>(cx, routes)
                || self.commit_clocks::<P, _>(cx, routes, (Arrival::Change, &mut |_| {}));
            if !progress {
                return;
            }
        }
    }

    /// One commit phase: takes the pending state changes of every touched slot at once (the net change of
    /// the instant) and commits them; then hands the committed values to the inputs (a slot's own included), and
    /// the committed drives to their pin nets, which then resolve over all their drives at once and hand a changed
    /// level to their level inputs, and to their lone pins, which resolve their own drive alone ([`pins::settle`]).
    /// No handler runs: a watched input keeps a change for its sampling (ports.md "Sampled inputs"), so the result
    /// does not depend on the slot order (instants.md). The clock inputs keep their anchored clocks until the commit
    /// of clocks ([`System::commit_clocks`]). Whether it committed or a pin net or a lone pin handed a level.
    fn commit_phase<P: ProfileHooks>(&mut self, cx: &mut Cx<'_>, routes: &mut Routes) -> bool {
        let mut committed = std::mem::take(&mut self.committed);
        let mut from = 0;
        while let Some(s) = self.sh.state.book.touched.next(from) {
            let slot = slot_of(&mut cx.core, &mut self.sh.slots, s);
            committed.extend(slot.changes().iter().map(|signal| (s, signal.port())));
            self.reread |= slot.commit(&mut Flips {
                cache: &mut self.sh.state.book.cache,
                mem: &mut *cx.mem,
            });
            from = s + 1;
        }
        if self.reread {
            self.search_cycles(cx, routes);
        }
        let now = self.sh.state.timing.now;
        for &(s, port) in &committed {
            P::settled(&mut self.frames, || {
                let port = slot_key(port);
                (slot_key(s), Settled::Commit { port })
            });
            for net in routes.models(s, port) {
                P::counter(&self.sh.state.counts, Counter::Deliveries, 1);
                net.hand(Arrival::Change, &mut self.host(cx), now);
            }
            for drive in routes.drives(s, port) {
                P::counter(&self.sh.state.counts, Counter::Deliveries, 1);
                drive.hand(&mut self.host(cx));
            }
        }
        let any = !committed.is_empty();
        P::counter(&self.sh.state.counts, Counter::Commits, u64::from(any));
        committed.clear();
        self.committed = committed;
        let levels = self.sh.pins.is_dirty() && {
            let delivered = pins::settle(&mut self.host(cx), now, Arrival::Change);
            P::counter(&self.sh.state.counts, Counter::Deliveries, delivered);
            delivered > 0
        };
        any || levels
    }

    /// The commit of clocks of the instant (no due trigger or commit phase is left; timelines.md "One source per
    /// clock"): every touched slot with `#[continuous]` methods or timelines commits its anchors, the net change since
    /// its last commit, schedules its triggers, and hands over its changed consumed `#[output]` clocks, which the
    /// machine delivers to their consumers ([`System::deliver_clocks`]) as `arrival` says (a join at the start), each
    /// input that took a clock to `took`; a commit that changed the read set of a watched output has the cycle check
    /// search first ([`System::search_cycles`]), so a cut it makes holds before the clocks travel. Whether the instant
    /// goes on: a renewed agenda entry is due now, a consumer took a clock (it is touched: its own clocks derived from
    /// it are handed over in the instant), or a drive the search put back dirtied its wire, which resolves at the end
    /// of the next commit phase (the pins resolve only there, over all their parties' drives at once).
    fn commit_clocks<P: ProfileHooks, F: FnMut(End)>(
        &mut self,
        cx: &mut Cx<'_>,
        routes: &mut Routes,
        (arrival, took): (Arrival, &mut F),
    ) -> bool {
        let book = &self.sh.state.book;
        if !book.in_clock_commit.intersects(&book.touched) {
            return false;
        }
        let mut handed = std::mem::take(&mut self.handed);
        let due = self.commit_producers(cx, routes, &mut handed);
        let put_back = self.reread && {
            self.search_cycles(cx, routes);
            self.sh.pins.is_dirty()
        };
        let goes_on = self.deliver_clocks::<P, F>(cx, (&*routes, arrival), (&handed, took)) || due;
        handed.clear();
        self.handed = handed;
        goes_on || put_back
    }

    /// The producers' part of [`System::commit_clocks`]: every touched slot that takes part commits, its handed
    /// `#[output]` clocks go to `handed` with the clock nets of `routes` they drive; a slot whose commit moved a
    /// trigger or changed a clock gets its agenda entry renewed, and one that changed a watched read set marks the
    /// search (`reread`). Whether a renewed entry is due now.
    fn commit_producers(
        &mut self,
        cx: &mut Cx<'_>,
        routes: &Routes,
        handed: &mut Vec<Handed>,
    ) -> bool {
        let now = self.sh.state.timing.now;
        let book = &mut self.sh.state.book;
        let mut due = false;
        for s in book
            .touched
            .iter()
            .filter(|&s| book.in_clock_commit.contains(s))
        {
            let slot = slot_of(&mut cx.core, &mut self.sh.slots, s);
            let flips = &mut Flips {
                cache: &mut book.cache,
                mem: &mut *cx.mem,
            };
            let hand = &mut |port, clock| {
                #[expect(
                    clippy::expect_used,
                    reason = "invariant-not-enforced: handed-clock-net (an instance hands over only its consumed \
                              clock outputs, and a consumed clock output drives a clock net)"
                )]
                let net = routes.driver(s, port).expect("a handed clock's net");
                handed.push(Handed { net, clock });
            };
            let commit = slot.commit_clocks(hand, flips);
            self.reread |= commit.reread;
            if commit.moved {
                // A timeline output refreshed by the commit may list a change for the next commit phase.
                due |= !slot.changes().is_empty();
                let key = slot.next_timer();
                book.agenda.set(s, key);
                due |= due_by(key, now);
            }
        }
        due
    }

    /// The consumers' part of [`System::commit_clocks`] (timelines.md "One source per clock"): each handed
    /// `#[output]` clock goes to every clock input its net reaches, as a framework write of the input's cell (the
    /// consumer is touched, and its matches in cycles of the clock move), the core's processor clock to the run
    /// loop's cycle times as well ([`crate::cpu_clock::CpuClock::deliver`]). An input that holds the clock already
    /// (an unchanged anchored clock) takes no delivery; each one that took it goes to `took`. Whether a consumer took
    /// a clock.
    fn deliver_clocks<P: ProfileHooks, F: FnMut(End)>(
        &mut self,
        cx: &mut Cx<'_>,
        (routes, arrival): (&Routes, Arrival),
        (handed, took): (&[Handed], &mut F),
    ) -> bool {
        let mut any = false;
        for &handed in handed {
            let sinks = &routes.sinks[handed.net];
            any |= self.deliver_net::<P, F>(cx, sinks, (handed.clock, arrival), took);
        }
        any
    }

    /// Clock `clock` goes to every input `sinks` of a net, as `arrival` says, each input that took it to `took`;
    /// whether one took it.
    fn deliver_net<P: ProfileHooks, F: FnMut(End)>(
        &mut self,
        cx: &mut Cx<'_>,
        sinks: &[ClockSink],
        (clock, arrival): (Anchored<Clock>, Arrival),
        took: &mut F,
    ) -> bool {
        let now = self.sh.state.timing.now;
        let mut any = false;
        for sink in sinks {
            if sink.end() == self.sh.state.timing.cpu.input {
                self.sh.state.timing.cpu.deliver(clock);
            }
            let stored = sink.store(&clock, arrival, &mut self.host(cx), now);
            // An input that holds the clock already took no delivery.
            P::counter(
                &self.sh.state.counts,
                Counter::Deliveries,
                u64::from(stored),
            );
            if stored {
                took(sink.end());
            }
            any |= stored;
        }
        any
    }

    /// Fires the earliest source due at `now` that `fires` names; whether one was due.
    fn fire_next<P: ProfileHooks>(&mut self, cx: &mut Cx<'_>, now: Instant, fires: Fires) -> bool {
        let Some((_, i)) = self
            .sh
            .state
            .book
            .agenda
            .next()
            .filter(|&(at, _)| fires.fires(at, now))
        else {
            return false;
        };
        P::counter(&self.sh.state.counts, Counter::Timers, 1);
        P::open_at(
            &mut self.frames,
            Component::Timers,
            0,
            TimerWork::Fire.extra(),
        );
        match self.source(i) {
            Source::Slot(s) => {
                // The agenda entry of a slot is its `next_timer()` as of its last booking: the next match of a
                // trigger lives only in the slot's queue, so a due entry has its match due there.
                self.fire::<P>(cx, (s, now), |slot, env| slot.fire_timer(env));
            }
            Source::Probe(p) => {
                self.sh.state.book.agenda.set(i, None);
                let action = self.probe_event(cx, p, sim_types::DebugEvent::Wake);
                self.note(action);
            }
            Source::Host => {
                self.sh.pins.fire_hosts(now);
                self.sh.state.book.agenda.set(i, self.sh.pins.host_key());
            }
        }
        P::close(&mut self.frames);
        true
    }

    fn source(&self, i: usize) -> Source {
        if i < self.probe_base {
            Source::Slot(i)
        } else if i < self.host_base {
            Source::Probe(i - self.probe_base)
        } else {
            Source::Host
        }
    }

    /// Ends the instant: warnings, buffers of every touched slot; the instant is clean again.
    fn end_instant(&mut self, cx: &mut Cx<'_>) {
        let now = self.sh.state.timing.now;
        let mut from = 0;
        while let Some(s) = self.sh.state.book.touched.next(from) {
            from = s + 1;
            let slot = slot_of(&mut cx.core, &mut self.sh.slots, s);
            slot.take_warnings(&mut self.scratch);
            slot.end_instant(&mut Flips {
                cache: &mut self.sh.state.book.cache,
                mem: &mut *cx.mem,
            });
            if self.scratch.is_empty() {
                continue;
            }
            let slot = crate::slot_id(s);
            let warned = self.scratch.drain(..).map(|warning| Warned {
                time: now,
                slot,
                warning,
            });
            self.sh.warnings.extend(warned);
        }
        self.sh.state.book.touched.clear();
    }

    // ---------------------------------------------------------------- bus

    /// A bus access by the CPU, made for `req.attrs.kind` (a direct access, a fetch, the core's own sequences): it
    /// takes the places of the port the core's port rule names, its private port's for the core's private part,
    /// through the system's chains ([`MachineHost::cpu_issued`]; the generic path of a run takes
    /// [`System::run_access`] instead).
    ///
    /// # Errors
    /// The answer of the port's chain or the default slave's; [`BusError::Unmapped`] on a port no interconnect
    /// attaches.
    pub(crate) fn access(&mut self, cx: &mut Cx<'_>, req: &Request) -> Response {
        let on = self.topo.core_port(req.addr());
        let Self {
            topo, sh, chains, ..
        } = self;
        let mut host = MachineHost {
            topo,
            sh,
            cx: cx.reborrow(),
            chains: None,
        };
        host.cpu_issued(chains, on, req)
    }

    /// A data access of the CPU in a run, made for `access.kind` (mmio.md "The routed path"): its key is looked up in
    /// the CPU's place index first, before any access object exists ([`System::place_hit`]), which holds the places
    /// of the core's ports and of its private part; otherwise it takes the generic path ([`System::generic_access`]),
    /// where it walks its port's chain or is served by a place, and a place's third access arms its entry. The
    /// response and whether the block ends after it, by the rule of its path (core-machine.md "Block end").
    ///
    /// # Errors
    /// As [`System::access`].
    #[expect(
        clippy::inline_always,
        reason = "S2-const callgrind, gate profile: +40 host instructions per MMIO access with `#[inline]` (LLVM \
                  keeps it out of the CPU's slow path, a frame of its own; mmio.md#decisions)"
    )]
    #[inline(always)]
    pub(crate) fn cpu_access<P: ProfileHooks>(
        &mut self,
        cx: &mut Cx<'_>,
        access: CpuAccess,
    ) -> (Response, bool) {
        let key = access.key();
        let now = self.access_time(access.at);
        let hit = self.place_hit::<P>(cx, (access, now), key);
        hit.unwrap_or_else(|| self.generic_access::<P>(cx, (access, now)))
    }

    /// The CPU's access `access` at `now` of key `key` through the place index of the chains
    /// ([`Chains::shortcut`]): the one call of the window's model ([`route_hit`]), then a due try of the
    /// word's image kind from the place, the selectors the call made stale computed again ([`System::reselect`]), and
    /// the routed block-end rule. `None`: the index has no live place for the key, or the call doesn't serve (a
    /// deferred writer's slot).
    #[expect(
        clippy::inline_always,
        reason = "the routed path's hit, inlined into `cpu_access` (measured, SP4-ROUTE)"
    )]
    #[inline(always)]
    fn place_hit<P: ProfileHooks>(
        &mut self,
        cx: &mut Cx<'_>,
        (access, now): (CpuAccess, Instant),
        key: Key,
    ) -> Option<(Response, bool)> {
        let Self {
            topo,
            sh,
            chains,
            frames,
            ..
        } = self;
        // No tap test: a tap's arming empties the index, and no entry fills while one is armed
        // ([`System::tap_attached`], [`crate::path::learn_shortcut`]), so a tapped access always takes the full path,
        // behind which the Watch sees it.
        (sh.state.book.cache).take_places(|marked| chains.drop_marked(marked));
        let (place, target) = chains.shortcut(key.place_key())?;
        // Decided before the call, so that only the flag lives across it: a place of the core's private part ends the
        // block by the core's rule.
        let core = target.slot == 0;
        let served = route_hit::<P>(topo, sh, cx, (frames, target), (access, now))?;
        let images = &mut sh.state.book.cache.images;
        let due = (target.image).is_some_and(|id| images.kinds(id) == 0 && images.due(id));
        // The place is read only for a due try.
        let viewed = due && {
            let at = (target.on, *place);
            self.place_try(cx, at, (access, now))
        };
        // Counted only for an access the index served: one it hands to the full path counts there.
        self.chains.count_hit();
        // The call may have written a cell a selector read: its key follows before the next access, as at the end of a
        // full-path access ([`access_chains_on`]).
        if self.sh.state.book.cache.has_stale_selectors() {
            self.reselect_stale(cx, now);
        }
        let ends = self.ends_after(served, core);
        Some((served.value, ends || viewed))
    }

    /// The due try of the image kind of the word of `access` at `now`, a hit of the place index on the list of the
    /// CPU's master port `on` whose entry names the place `place`, as the full path tries it from the place that
    /// holds the access ([`crate::path::learn_place_kind`]); whether a view it made expires by the run's deadline.
    #[cold]
    #[inline(never)]
    fn place_try(
        &mut self,
        cx: &mut Cx<'_>,
        (on, place): (MasterPort, sim_periph::__private::PlaceId),
        (access, now): (CpuAccess, Instant),
    ) -> bool {
        let earliest = self.sh.state.book.cache.images.earliest();
        let req = Request::new(access.addr, access.size, access.data, now, access.attrs());
        let neutral = Issued::of(on, &req).neutral();
        let Self {
            topo, sh, chains, ..
        } = self;
        let mut host = MachineHost {
            topo,
            sh,
            cx: cx.reborrow(),
            chains: None,
        };
        let of = (&*chains, crate::path::PlaceOf::Id(place));
        crate::path::learn_place_kind(&mut host, of, on, (&neutral, now));
        self.viewed_by_deadline(earliest)
    }

    /// Whether the block ends after the routed access `served` (to the core's window if `core`): iff it was not pure
    /// and either reached the core's own window (a non-pure handler of the core ran) or a handler made something due
    /// before the run's deadline ([`Agenda::wake`]).
    #[inline]
    fn ends_after(&mut self, served: Served, core: bool) -> bool {
        served.handled
            && if core {
                // A non-pure handler of the core ran: booked as on the generic path (`MachineHost::run`), so the
                // next plan gives the core its `on_event`.
                self.sh.state.book.changed = true;
                true
            } else {
                self.sh.state.book.agenda.wake() < self.deadline
            }
    }

    /// A CPU access at `now` on the generic path ([`System::run_access`]), then the generic block-end rule
    /// ([`System::ends_block`]): it takes the places of the port the core's port rule names, its private port's for
    /// the core's private part, which teach the page view and the place index.
    #[cold]
    #[inline(never)]
    fn generic_access<P: ProfileHooks>(
        &mut self,
        cx: &mut Cx<'_>,
        (access, now): (CpuAccess, Instant),
    ) -> (Response, bool) {
        let req = Request::new(access.addr, access.size, access.data, now, access.attrs());
        P::count(&mut self.frames, Component::Access, || {
            let class = generic_class(&self.topo, &self.sh, &req);
            StackKey::access_extra(req.data.is_some(), class)
        });
        // The core's port rule, once per access.
        let on = self.topo.core_port(access.addr);
        // One plain frame with the register key where the access resolves to a register (profiling.md "MMIO and
        // slow-path reasons"); the layers of the path are not split.
        P::open_with(&mut self.frames, || {
            cpu_register_of(&self.topo, &req).map_or((Component::Mmio, 0, 0), |(slot, access)| {
                (
                    Component::Mmio,
                    slot_key(slot),
                    register_extra(&access, req.data.is_some()),
                )
            })
        });
        let admitted = P::admitted(&self.sh.state.counts);
        let earliest = self.sh.state.book.cache.images.earliest();
        let r = self.run_access(cx, (&req, on), access.at);
        let admitted = P::admitted(&self.sh.state.counts) - admitted;
        P::close_counted(&mut self.frames, admitted);
        (r, self.ends_block() || self.viewed_by_deadline(earliest))
    }

    /// Whether the access that found the earliest expiry of the register image's timed views at `before` made a view
    /// that expires by the run's deadline: a place's ([`crate::path::learn_place_kind`]), so the next run's budget
    /// ends at its expiry ([`System::plan_core`]). A view made with a later
    /// expiry than `before` leaves the earliest as it was: the run's budget already ends at the first cycle at or after
    /// `before`, so every access of the run comes before that view expires. An older view that caps the budget ends no
    /// block. Where the access clears the earliest view and another still expires by the deadline, the earliest
    /// changes and the block ends though no view was made: that costs only the block end, as the next run's budget
    /// ends at that view's expiry anyway.
    fn viewed_by_deadline(&self, before: Option<Instant>) -> bool {
        let after = self.sh.state.book.cache.images.earliest();
        after != before && after.is_some_and(|at| at <= self.deadline)
    }

    /// The data access `req` of the CPU in a run, `at` cycles into it: [`System::access`], but a step's latency pauses
    /// the access's walk ([`MachineHost::cpu_run_issued`]); the CPU keeps the walk in its stopped instruction
    /// (`held.rs`), and the access answers the timed marker of the latency's end, which stops the instruction. `on` is
    /// the port the core's port rule names for `req` ([`Topology::core_port`]).
    fn run_access(
        &mut self,
        cx: &mut Cx<'_>,
        (req, on): (&Request, MasterPort),
        at: u64,
    ) -> Response {
        let Self {
            topo, sh, chains, ..
        } = self;
        let mut host = MachineHost {
            topo,
            sh,
            cx: cx.reborrow(),
            chains: None,
        };
        let pause = match host.cpu_run_issued(chains, on, req) {
            Ok(response) => return response,
            Err(pause) => pause,
        };
        let end = pause.walk.at();
        self.stop(at).paused = Some(pause);
        Err(track::put_timed(Ok(0), Completion::At(end)))
    }

    /// The CPU's stopped instruction (`held.rs`), stopped now if it wasn't: it starts `at` cycles into the run.
    fn stop(&mut self, at: u64) -> &mut Stopped {
        let start = Ticks::new(self.run_start.get().saturating_add(at));
        (self.held.stopped).get_or_insert(Stopped {
            start,
            paused: None,
        })
    }

    /// The CPU's access `key`, `at` cycles into the run, answered `answer` with `completion` (it holds the CPU,
    /// [`System::hold_cpu`]): one that waits out a latency stops its instruction, and a target's answer goes into the
    /// log (a paused walk's at its resume, [`System::resume_cpu`]). A stall changes no stop: a stopped instruction
    /// stays stopped, its log's answers kept for the next replay, and any other runs again after the core's
    /// `on_event`.
    pub(crate) fn stop_access(
        &mut self,
        (key, answer): (LogKey, Response),
        completion: Completion,
        at: u64,
    ) {
        match completion {
            Completion::At(_) => {
                if self.stop(at).paused.is_none() {
                    self.held.log.made(key, answer);
                }
            }
            Completion::Repeat(_) => {}
        }
    }

    /// The access `access` of the replay of the CPU's stopped instruction that the log doesn't answer: on the generic
    /// path at the completion's instant `at`, where the access before it completed.
    pub(crate) fn replay_access<P: ProfileHooks>(
        &mut self,
        cx: &mut Cx<'_>,
        access: CpuAccess,
        at: Instant,
    ) -> (Response, bool) {
        self.generic_access::<P>(cx, (access, at))
    }

    /// At the completion of an access of the CPU's stopped instruction, before its replay `due`: the time is the
    /// completion's, and the walk a step's latency paused, if one did, resumes. Its answer goes into the log, and the
    /// taps see the access; a timed answer or another pause holds the CPU again, a stall repeats the access in the
    /// next replay. Whether the instruction runs now: no hold.
    pub(crate) fn resume_cpu(&mut self, cx: &mut Cx<'_>, due: Replay) -> bool {
        self.sh.state.timing.now = self.sh.state.timing.now.max(due.at);
        let Some(CpuPause { walk, issued }) =
            (self.held.stopped.as_mut()).and_then(|stopped| stopped.paused.take())
        else {
            return true;
        };
        let now = self.now();
        let went = self.with_chains(cx, now, |chains, parts| chains.resume(parts, walk));
        let reply = match went.into_reply() {
            Ok(reply) => reply,
            Err(walk) => {
                let end = walk.at();
                self.held.stopped = Some(Stopped {
                    start: due.start,
                    paused: Some(CpuPause { walk, issued }),
                });
                self.hold_cpu(Completion::At(end), now, cx);
                return false;
            }
        };
        let mut timing = None;
        let answer = sim_periph::__private::answer_reply(reply, &mut timing);
        tap_chained(
            &self.topo,
            &mut self.sh,
            (issued.on, &issued.request()),
            answer,
        );
        if !matches!(timing, Some(Completion::Repeat(_))) {
            self.held.log.made(issued.key(), answer);
        }
        let Some(completion) = timing else {
            return true;
        };
        self.hold_cpu(completion, now, cx);
        false
    }

    /// After the replay step of the CPU's stopped instruction that started at the CPU position `before`, the
    /// instruction first started at `start`: unless an access held the CPU again, the instruction completed (or
    /// faulted, retiring nothing), the CPU is at the later of its own end, its cycles counted from `start`, and
    /// `before`, the first cycle at or after the last completion, and its log goes.
    pub(crate) fn replay_ended(&mut self, start: Ticks, before: Ticks) {
        if self.held.cpu.is_some() {
            return;
        }
        let cycles = self.cpu.get().saturating_sub(before.get());
        self.cpu = Ticks::new(start.get().saturating_add(cycles).max(before.get()));
        self.held.stopped = None;
        self.held.log.clear();
    }

    /// The page view of every JIT page of guest memory (memory-access.md "Three views of the one cache"), at the start
    /// and when the engine cache is switched: the pages of a memory output that a port of the CPU reaches through a
    /// list with no step start fast where the memory's framework steps pass ([`learn_plain_pages`]); every other page
    /// starts slow, and only the places of the CPU's accesses teach it ([`learn_place_page`]), which a walk of a whole
    /// page can't. The pages whose state flipped get their machine bits in `mem`.
    pub(crate) fn learn_memory(&mut self, mem: &mut dyn GuestMem) {
        learn_plain_pages(&self.topo, &mut self.sh, mem);
    }

    /// Whether the CPU reaches guest memory with all `len` bytes at `addr`.
    pub(crate) fn is_memory(&self, addr: u32, len: u32) -> bool {
        self.memory_range(addr, len).is_some()
    }

    /// The addresses of the guest memory the CPU reaches with all `len` bytes at `addr`, if it does: the JIT page of
    /// the bytes where a place made it fast for loads ([`learn_place_page`]), and for bytes running into the next page,
    /// both pages where both are fast for loads and hold the same memory, so its host bytes continue across the
    /// border (jit-memory.md "Constant addresses": such a load is in the index of both pages).
    pub(crate) fn memory_range(&self, addr: u32, len: u32) -> Option<Range<u64>> {
        let page = addr >> PAGE_BITS;
        // Bytes past the last address wrap to page 0, never a page after the one of `addr`.
        let last = addr.wrapping_add(len - 1) >> PAGE_BITS;
        let fast = |page: u32| self.sh.state.book.cache.loads_fast_in_view(page);
        // Only memory pages are fast for loads, so two fast pages hold one memory where they lead to one target.
        let continued = || fast(last) && self.target_of(addr) == self.target_of(last << PAGE_BITS);
        let pages: u64 = if last == page {
            1
        } else if last == page + 1 && continued() {
            2
        } else {
            return None;
        };
        let first = u64::from(page) << PAGE_BITS;
        fast(page).then(|| first..first + (pages << PAGE_BITS))
    }

    /// The target (its index among the chains' targets, one per memory or window) the output of the CPU's master port
    /// at `addr` leads to, if one does.
    fn target_of(&self, addr: u32) -> Option<usize> {
        let leads = &self.topo.chains.leads;
        (leads.lead_of(self.topo.core_port(addr), addr)).map(|lead| lead.target)
    }

    /// The bytes the addresses `range` of the system bus reach (as the CPU sees them), through the outputs of the
    /// core's ports ([`chained_spans`]).
    pub(crate) fn spans(&self, range: &Range<u32>) -> Vec<Span> {
        chained_spans(&self.topo, range)
    }

    /// The one funnel of a slot change at run time (a restore replaces the slots; the chains are fixed at build): the
    /// engine cache forgets what it learned (memory-access.md "Restore": the cache is no snapshot state), every kind
    /// of the image entries included (`mem` gets the kind bytes), and every JIT page of guest memory learns its page
    /// view again, `mem` getting the bits that changed. Every place of the chains goes too: places aren't snapshot
    /// state, and a place whose walk read no cell has no flip that drops it ([`Chains::clear`]). Every selector is
    /// stale, for the restore to compute again ([`System::reselect`]).
    pub(crate) fn tables_changed(&mut self, mem: &mut dyn GuestMem) {
        self.sh.state.book.cache.clear_kinds(mem);
        self.sh.state.book.cache.clear();
        self.chains.clear();
        for id in 0..self.chains.owners() {
            self.sh.state.book.cache.stale_selector(id);
        }
        self.learn_memory(mem);
    }

    /// The Watch changed on the bytes `spans` (a tap was added or removed there): its machine cell changes, so the
    /// per-master entries that read it are flipped (no page lists the cell), and the CPU's JIT pages of guest memory
    /// that reach the bytes (aliases included) become slow at once for the accesses a tap of the CPU there wants, and
    /// keep their page view for the others; a page a tap no longer wants stays slow until a place of the CPU's next
    /// access there teaches it again ([`learn_place_page`]).
    pub(crate) fn watch_changed(&mut self, mem: &mut dyn GuestMem, spans: &[Span]) {
        let State { book, watch, .. } = &mut self.sh.state;
        let Book { cache, cells, .. } = book;
        cells.set(MachineCell::Watch, &mut Flips { cache, mem });
        for page in chained_pages(&self.topo, spans) {
            tapped_page(cache, watch, page, mem);
        }
    }

    /// The end of a run at `at`: every deferred writer catches up to it (machine-description.md "Deferred
    /// writers"), so guest memory and the models are what every event up to `at` made them
    /// (`Machine::read_memory`, `Machine::model`). A catch-up runs the writer's model code, which touches its slot,
    /// after the run ended its last instant (every executor ends the open instant before its run ends); an instant
    /// at `at` ends those touches, as the instant of the last beat: it fires only the entries due before `at` (the
    /// run left none, so an action due at `at` keeps its place), and a writer that changed nothing an instant
    /// delivers counts as ended ([`System::open_instant`]), so the machine is at a quiet point and a snapshot can be
    /// taken. A run whose writers touched nothing (none caught up) needs no instant.
    pub(crate) fn catch_up_writers(&mut self, cx: &mut Cx<'_>, at: Instant) {
        let mut from = 0;
        while let Some(s) = self.sh.state.grants.next_writer(from) {
            self.host(cx).catch_up(s, at);
            from = s + 1;
        }
        if !self.sh.state.book.touched.is_empty() {
            self.ended_instant(cx, at, Fires::BeforeNow);
        }
    }

    // ---------------------------------------------------------------- CPU position and runs

    /// The processor clock as the run loop reads it, `None` before its first delivery (stopped).
    #[inline]
    pub(crate) fn cpu_clock(&self) -> Option<Cycles<'_>> {
        self.sh.state.timing.cpu_clock().map(Cycles)
    }

    /// The instant cycle `ticks` of the processor clock starts (saturating beyond representable time; only
    /// asked while the clock runs).
    pub(crate) fn time_of(&self, ticks: Ticks) -> Instant {
        (self.cpu_clock().and_then(|clock| clock.time_of(ticks))).unwrap_or(Instant::MAX)
    }

    /// The time of the CPU position.
    pub(crate) fn cpu_time(&self) -> Instant {
        self.sh
            .state
            .timing
            .cached_cpu_time(self.cpu)
            .unwrap_or_else(|| self.time_of(self.cpu))
    }

    /// The time of the CPU position, from cycle times valid for the processor clock's current anchored clock and for
    /// the CPU position (made anew where they are not: after a clock change, or where the position is beyond
    /// their reach); `None` while the clock is off or the arithmetic does not reach (then
    /// [`System::time_of`] decides).
    #[expect(
        clippy::inline_always,
        reason = "S3-timer callgrind, gate profile: with `#[inline]` LLVM keeps it out of `plan_core` and `begin_run`, \
                  +1.5 % host instructions (a call per CPU-time lookup, about 20 per timer event; A-lazy-timers L1a)"
    )]
    #[inline(always)]
    fn cpu_time_cached(&mut self) -> Option<Instant> {
        if let Some(t) = self.sh.state.timing.cached_cpu_time(self.cpu) {
            return Some(t);
        }
        self.sh.state.timing.renew_cpu_times(self.cpu);
        self.sh.state.timing.cached_cpu_time(self.cpu)
    }

    /// The CPU position caught up to the current time: at least the first cycle at or after it while the
    /// processor clock runs (where a core that did not execute since acts next).
    pub(crate) fn cpu_at_now(&self) -> Ticks {
        let now = (self.cpu_clock()).and_then(|clock| clock.next_cycle(self.sh.state.timing.now));
        self.cpu.max(now.unwrap_or(Ticks::ZERO))
    }

    /// Moves the CPU position up to the current time (after the core did not execute) and returns its time.
    /// A position whose cycle starts at or after the current time is already caught up (the first cycle at or
    /// after the time is at most that one): no search for it.
    #[inline]
    pub(crate) fn sync_cpu(&mut self) -> Instant {
        if let Some(t) = self.cpu_time_cached()
            && t >= self.sh.state.timing.now
        {
            return t;
        }
        self.cpu = self.cpu_at_now();
        self.cpu_time_cached()
            .unwrap_or_else(|| self.time_of(self.cpu))
    }

    /// Adds `cycles` to the CPU position.
    pub(crate) fn advance_cpu(&mut self, cycles: u64) {
        self.cpu = Ticks::new(self.cpu.get().saturating_add(cycles));
    }

    /// A JIT run of `budget` cycles starts at the CPU position, its blocks end before `deadline`. Its run clock makes
    /// the cycle times anew where they do not reach the run (`Timing::start_run`), so they hold the CPU position's
    /// time too.
    pub(crate) fn begin_run(&mut self, deadline: Instant, budget: u64) {
        self.run_start = self.cpu;
        self.sh.state.timing.start_run(self.cpu, budget);
        self.deadline = deadline;
        self.sh.state.book.outputs = false;
        self.sh.state.book.agenda.begin_run();
        self.sh.state.book.handled_at = None;
    }

    /// The words of the engine's run times the run of `budget` cycles that [`System::begin_run`] started writes, to
    /// an engine that holds the cycle times `held` ([`HeldTimes::run_words`]).
    #[inline]
    pub(crate) fn run_words(&self, held: &mut HeldTimes, budget: u64) -> RunWords {
        held.run_words(&self.sh.state.timing.cpu, budget)
    }

    /// The time of an access `at` cycles into the current run: from the run's clock (made by `begin_run`)
    /// without checks up to its bound, otherwise from the processor clock (the same instant).
    #[inline]
    pub(crate) fn access_time(&self, at: u64) -> Instant {
        match self.sh.state.timing.cpu.run_time_at(at) {
            Some(t) => t,
            None => self.access_time_slow(at),
        }
    }

    /// [`System::access_time`] beyond the run clock's bound or without one: from the processor clock.
    #[cold]
    #[inline(never)]
    fn access_time_slow(&self, at: u64) -> Instant {
        self.time_of(Ticks::new(self.run_start.get().saturating_add(at)))
    }

    /// The block-end rule after a slow path (core-machine.md "The run loop" step 3): a handler produced outputs, a
    /// non-pure handler of the core ran (`Book::changed`; a run starts with it clear), or something is now due
    /// before the run's deadline.
    pub(crate) fn ends_block(&mut self) -> bool {
        self.sh.state.book.changed || self.due_before_deadline()
    }

    /// The outputs and agenda parts of the block-end rule: a handler produced outputs, or something is due before
    /// the run's deadline.
    fn due_before_deadline(&mut self) -> bool {
        let deadline = self.deadline;
        self.sh.state.book.outputs
            || self
                .sh
                .state
                .book
                .agenda
                .next()
                .is_some_and(|(t, _)| t < deadline)
    }

    /// After a run: the instant of its slow-path handlers, at the time of the last one; the events due then fire
    /// after them ([`Fires::BeforeNow`]), in the run loop's next step.
    pub(crate) fn end_run<P: ProfileHooks>(&mut self, cx: &mut Cx<'_>) {
        let t = self
            .sh
            .state
            .book
            .handled_at
            .take()
            .unwrap_or(self.sh.state.timing.now);
        self.open_instant::<P>(cx, t, Fires::BeforeNow);
    }

    /// The next step of the run loop up to `end` (core-machine.md "The run loop"). Before the core acts at its position
    /// B, every event before B is processed (at B too if it does not execute: an executing core makes its accesses at
    /// B before the events at B, instants.md "The order of actions in one instant"); the core executes only before
    /// `end`, and at `end` too if an event is due then (its accesses at `end` come first); its `on_event` comes at B up
    /// to `end` (in the instant at B, which it joins); events are processed up to `end`, so every split of a run into
    /// `run_for` calls does the same steps in the same order and ends the same instants.
    ///
    /// `cx`'s memory gets the kind bytes of the views of the register image that end before the core acts
    /// ([`Timed`]), and a hold that ends there unlists from every slot, the core in `cx` included
    /// ([`System::unlist`]).
    #[expect(
        clippy::inline_always,
        reason = "s3_dma callgrind, gate profile: with `#[inline]` LLVM keeps the plan out of the run loop, and \
                  passing the memory through it costs 13 Ir per plan (21.8 k Ir/iter)"
    )]
    #[inline(always)]
    pub(crate) fn plan(&mut self, core: CoreState, end: Instant, cx: &mut Cx<'_>) -> Plan {
        if let Some(earliest) = self.sh.state.book.cache.images.earliest() {
            return self.plan_timed(core, end, Timed { earliest }, cx);
        }
        self.plan_with(core, end, Untimed, cx)
    }

    /// What the host asks before any step: a probe's exit, or host calls waiting for their step.
    #[inline]
    fn waiting(&mut self) -> Option<Idle> {
        if let Some(code) = self.probe_exit.take() {
            return Some(Idle::Done(Exit::ProbeExit(code)));
        }
        (!self.inbox.is_empty() || !self.watched.is_empty()).then_some(Idle::HostInput)
    }

    /// The plan of a machine whose core never acts (a harness's test core, run mode always off) up to `end`: what
    /// [`System::plan`] gives for a core that is off.
    pub(crate) fn plan_idle(&mut self, end: Instant, cx: &mut Cx<'_>) -> Idle {
        if let Some(waiting) = self.waiting() {
            return waiting;
        }
        self.halt_seen = false;
        let next = self.sh.state.book.agenda.next().map(|(t, _)| t);
        if !self.held.test.is_empty() {
            self.wake_tests();
        }
        match self.held.first_test() {
            Some(first) => self.plan_test_hold(first, (next, end), cx),
            None => idle(next, end, false),
        }
    }

    /// [`System::plan_idle`] while the test core's accesses are held, the one at `first` the first to end
    /// (`Held::first_test`), with the next event `next`: the events up to the instant its hold ends first (a harness
    /// access comes after the instant's hardware changes); there the access completes, its answer kept for the
    /// harness, or it repeats or its paused walk resumes at the host-input step. After a completion the other held
    /// accesses plan again, so each ends at its own instant in the same run. The listing of the hold that ends goes
    /// from every slot, the core in `cx` included ([`System::unlist`]).
    fn plan_test_hold(
        &mut self,
        first: usize,
        (next, end): (Option<Instant>, Instant),
        cx: &mut Cx<'_>,
    ) -> Idle {
        let due = next.filter(|&t| t <= end);
        let t = match self.held.test[first]
            .hold
            .step(due, end, EventsThere::Before)
        {
            Step::Instant(d) => return Idle::Instant(d),
            Step::Done => return Idle::Done(Exit::TimeReached),
            Step::Wait => return idle(next, end, false),
            Step::Ends(t) => t,
        };
        self.sh.state.timing.now = self.sh.state.timing.now.max(t);
        let test = self.held.test.swap_remove(first);
        self.unlist(Holder::Test(test.id), cx);
        if test.hold.repeats() {
            self.inbox.push_back(Queued::Repeat(TestHold {
                repeated: Some(t),
                ..test
            }));
            return Idle::HostInput;
        }
        if let Some(paused) = self.held.take_paused(test.id) {
            self.inbox.push_back(Queued::Resume(test, paused));
            return Idle::HostInput;
        }
        self.held.answered(&test, test.answer);
        self.plan_idle(end, cx)
    }

    /// The held stalls of the test core whose listing a flip woke repeat now.
    #[cold]
    #[inline(never)]
    fn wake_tests(&mut self) {
        let now = self.now();
        for i in 0..self.held.test.len() {
            let test = self.held.test[i];
            if test.hold.repeats() && self.woken(Holder::Test(test.id)) {
                self.held.test[i].hold = Hold::woken(now);
            }
        }
    }

    /// Lists the reads in the hold buffer (the last timed attempt's, `RegisterHost::attempt_reads`) as readers
    /// for `holder`'s listing ([`crate::held::ListingId::entry`]), as a walk's reads are listed ([`register_walk`]),
    /// `cx`'s memory getting the kind bytes; the buffer is emptied. A read of a reserved cell of the machine's own (a
    /// reply's value), which no cell holds, is skipped, as `register_walk` skips it. Allocates nothing once the
    /// listing's read list is warm.
    ///
    /// # Panics
    /// If the attempt read any other cell outside its model's row (a cell without a place, a model's own read of the
    /// instant, a cell of another row or of the machine): no change of it could wake the hold
    /// (`attempt-placed-reads`).
    pub(crate) fn list_attempt(&mut self, holder: Holder, cx: &mut Cx<'_>) {
        let listing = self.held.listing(holder);
        let start = listing.reads.len();
        let state = &mut self.sh.state;
        state.rows.close(&state.scratch.attempt, &mut listing.reads);
        state.scratch.attempt.clear();
        // The reads listed before are placed, so the retain keeps them.
        (listing.reads).retain(|r| r.slot != SlotId::MACHINE || !track::reserved(r.cell.index()));
        let reads = &listing.reads[start..];
        let placed = |r: &CellRef| r.slot != SlotId::MACHINE && r.cell != CellId::NONE;
        // invariant-not-enforced: attempt-placed-reads a stalling model's register methods read only placed cells
        // of their own row, and the time through a timeline's value
        assert!(
            reads.iter().all(placed),
            "a held access whose attempt read only placed cells of its own row: {reads:?}"
        );
        register_walk(&mut self.sh, cx, reads, listing.id.entry());
    }

    /// Lists `reads` for `holder`'s listing ([`System::list_attempt`]).
    pub(crate) fn list(&mut self, holder: Holder, reads: &[CellRef], cx: &mut Cx<'_>) {
        let listing = self.held.listing(holder);
        listing.reads.extend_from_slice(reads);
        register_walk(&mut self.sh, cx, reads, listing.id.entry());
    }

    /// Ends `holder`'s listing: the table of every slot forgets its entry, the core in `cx` included (a listing's walk
    /// lists on each slot whose cell it read, the core's too, [`register_walk`], and a table that doesn't list it
    /// changes nothing), its bit is free again, and a wake mark of it goes, so no stale listing stays behind (the
    /// reader sets are bounded by the held masters).
    pub(crate) fn unlist(&mut self, holder: Holder, cx: &mut Cx<'_>) {
        let Some(id) = self.held.end_listing(holder) else {
            return;
        };
        let entry = id.entry();
        // Between handlers, every slot is in its table, the core in `cx`.
        for s in 0..=self.sh.slots.len() {
            slot_of(&mut cx.core, &mut self.sh.slots, s).forget_entry(entry);
        }
        // The mark of the ended hold goes, whether a flip set it or not.
        let _ = self.sh.state.book.cache.take_woken(id);
    }

    /// Whether a flip woke `holder`'s listing since its last plan; the mark goes.
    fn woken(&mut self, holder: Holder) -> bool {
        let id = self.held.listing_id(holder);
        id.is_some_and(|id| self.sh.state.book.cache.take_woken(id))
    }

    /// [`System::plan`] while a view of the register image is timed. Out of line: a timed view is rare.
    #[cold]
    #[inline(never)]
    fn plan_timed(&mut self, core: CoreState, end: Instant, views: Timed, cx: &mut Cx<'_>) -> Plan {
        self.plan_with(core, end, views, cx)
    }

    /// [`System::plan`], the views of the register image ending through `views`.
    fn plan_with<V: Views>(
        &mut self,
        core: CoreState,
        end: Instant,
        views: V,
        cx: &mut Cx<'_>,
    ) -> Plan {
        if let Some(waiting) = self.waiting() {
            return waiting.into();
        }
        self.halt_seen &= core.mode == RunMode::Halted;
        let next = self.sh.state.book.agenda.next().map(|(t, _)| t);
        let on = self.cpu_clock().is_some_and(Cycles::runs);
        match core.mode {
            RunMode::Halted => Plan::Halted,
            RunMode::Off => idle(next, end, false).into(),
            mode if !on => idle(next, end, mode == RunMode::LockedUp).into(),
            _ => self.plan_core(core, (next, end), views, cx),
        }
    }

    /// The core's step at its position `b` (core-machine.md "The run loop"): once the events before `b` are processed
    /// (an executing core makes its accesses at `b` before the events at `b`, instants.md "The order of actions in one
    /// instant"; a core that does not execute has none, so the events at `b` come first), one `on_event` if a stop of
    /// the last run waits for it or a handler ran on the core since its last call (`Book::changed`, which the call
    /// clears: one call for both), then a run or a step if it executes. A run's budget ends at the first cycle after
    /// the next event, so the core makes its accesses at that event's instant before the event; with no event up to
    /// `end`, at the first cycle at or after `end`.
    fn plan_core<V: Views>(
        &mut self,
        core: CoreState,
        (next, end): (Option<Instant>, Instant),
        mut views: V,
        cx: &mut Cx<'_>,
    ) -> Plan {
        let b = self.sync_cpu();
        views.expire(self, &mut *cx.mem, b, core.mode);
        let executing = matches!(core.mode, RunMode::Running | RunMode::Stepping);
        let changed = std::mem::take(&mut self.sh.state.book.changed);
        let acts = core.pending || changed;
        let due = next.filter(|&t| t <= end);
        // A held access leaves a stop of its run, so the hold is tested only where a stop waits. The hold orders the
        // events before its end itself, whatever the CPU position, so it comes before the events and the end of the run
        // that the position would put first: a stopped instruction's replay at a completion inside the instruction's
        // own cycles comes before the events after that completion (`held.rs`).
        match due {
            Some(t) if t < b || t == b && !executing => {
                self.sh.state.book.changed = changed;
                if acts && let Some(hold) = self.held.cpu {
                    return self.plan_hold(hold, (next, due), end, cx);
                }
                return Plan::Instant(t);
            }
            // The core's `on_event` at `end` joins the instant at `end` (the whole run would not end it before), and
            // the core makes its accesses at `end` before an event due then.
            _ if b > end || b == end && !acts && due.is_none() => {
                self.sh.state.book.changed = changed;
                if acts && let Some(hold) = self.held.cpu {
                    return self.plan_hold(hold, (next, due), end, cx);
                }
                return Plan::Done(Exit::TimeReached);
            }
            _ if acts => {
                return match self.held.cpu {
                    Some(hold) => {
                        self.sh.state.book.changed = changed;
                        self.plan_hold(hold, (next, due), end, cx)
                    }
                    None => Plan::CoreEvent,
                };
            }
            _ if !executing => return idle(next, end, core.mode == RunMode::LockedUp).into(),
            _ => {}
        }
        let deadline = next.map_or(end, |t| t.min(end));
        let after = due.map_or(end, |t| t.checked_add(SimDuration::from_ps(1)).unwrap_or(t));
        let target =
            (self.cpu_clock().and_then(|clock| clock.next_cycle(after))).unwrap_or(Ticks::MAX);
        let target = views.target(self, target);
        let budget = target.get().saturating_sub(self.cpu.get());
        match core.mode {
            RunMode::Stepping => Plan::Step,
            _ => Plan::Run(i64::try_from(budget).unwrap_or(i64::MAX), deadline),
        }
    }

    /// The plan while the CPU is held by `hold` (`held.rs`), with the next event `next` and the next one up to `end`
    /// `due`: the events before the hold ends first, the end of the run if that comes first; where the hold ends,
    /// the CPU position moves to the first cycle at or after it, on the processor clock as it is then (it runs: the
    /// plan of a core whose clock is off idles first), and the core resumes, or the replay of its stopped instruction
    /// runs there ([`Plan::Replay`]); the hold's listing ends. Without a known end, the core waits. A stall whose
    /// listing a flip woke repeats now, with a known end or without. The ended listing goes from every slot, the
    /// core in `cx` included ([`System::unlist`]).
    #[cold]
    #[inline(never)]
    fn plan_hold(
        &mut self,
        hold: Hold,
        (next, due): (Option<Instant>, Option<Instant>),
        end: Instant,
        cx: &mut Cx<'_>,
    ) -> Plan {
        let hold = if hold.repeats() && self.woken(Holder::Cpu) {
            let woken = Hold::woken(self.now());
            self.held.cpu = Some(woken);
            woken
        } else {
            hold
        };
        let t = match self.repeat_at_cpu(hold).step(due, end, EventsThere::After) {
            Step::Instant(d) => return Plan::Instant(d),
            Step::Done => return Plan::Done(Exit::TimeReached),
            Step::Wait => return idle(next, end, false).into(),
            Step::Ends(t) => t,
        };
        let k = (self.cpu_clock().and_then(|clock| clock.next_cycle(t))).unwrap_or(Ticks::MAX);
        self.cpu = self.cpu.max(k);
        self.held.cpu = None;
        self.unlist(Holder::Cpu, cx);
        if hold.repeats() {
            self.held.repeated = hold.ends();
        }
        match &self.held.stopped {
            Some(stopped) => Plan::Replay(Replay {
                at: t,
                start: stopped.start,
            }),
            None => Plan::Resume,
        }
    }

    /// The hold `hold` as the plan steps it: a stall of the stopped instruction repeats in its replay at the CPU
    /// position, as a stalled instruction's repeat in a run does (at the first CPU cycle at or after the stall's end,
    /// not before the position the attempt left the CPU at), so the events before it come first; every other hold as
    /// it is.
    fn repeat_at_cpu(&self, hold: Hold) -> Hold {
        match hold.ends() {
            Some(t) if hold.repeats() && self.held.stopped.is_some() => {
                let k =
                    (self.cpu_clock().and_then(|clock| clock.next_cycle(t))).unwrap_or(Ticks::MAX);
                Hold::woken(self.time_of(self.cpu.max(k)))
            }
            _ => hold,
        }
    }

    /// The CPU's access at `now` answered with `completion` (`held.rs`): it holds the CPU (the access stopped its
    /// instruction, so the run ends at it). A stall's attempt reads join the CPU's listing
    /// ([`System::list_attempt`], `cx`'s memory getting the kind bytes).
    pub(crate) fn hold_cpu(&mut self, completion: Completion, now: Instant, cx: &mut Cx<'_>) {
        self.held.cpu = Some(Hold::new(completion, now, self.held.repeated));
        if let Completion::Repeat(_) = completion {
            self.list_attempt(Holder::Cpu, cx);
        }
    }

    /// The end `target` of a run, or the first cycle at or after the earliest expiry of a view if that comes first:
    /// every access a view serves lies before its expiry.
    #[inline]
    fn view_target(&self, target: Ticks) -> Ticks {
        let at = self.sh.state.book.cache.images.earliest();
        at.map_or(target, |at| self.timed_target(at, target))
    }

    /// [`System::view_target`] while a view is timed, its earliest expiry `at`.
    #[cold]
    #[inline(never)]
    fn timed_target(&self, at: Instant, target: Ticks) -> Ticks {
        let expiry = self.cpu_clock().and_then(|clock| clock.next_cycle(at));
        expiry.map_or(target, |e| e.min(target))
    }

    // ---------------------------------------------------------------- probes

    /// Calls probe `p` with `ev` (its accesses run handlers at the current time; their instant is the
    /// caller's).
    fn probe_event(
        &mut self,
        cx: &mut Cx<'_>,
        p: usize,
        ev: sim_types::DebugEvent<'_>,
    ) -> sim_types::ProbeAction {
        let mut probes = std::mem::take(&mut self.probes);
        let action = probes[p].on_event(ev, &mut crate::probe::DebugPort::new(self, cx, p));
        self.probes = probes;
        action
    }

    /// An `Exit` action ends the run at the next step.
    fn note(&mut self, action: sim_types::ProbeAction) {
        if let sim_types::ProbeAction::Exit(code) = action {
            self.probe_exit = Some(code);
        }
    }

    /// `Attached` / `Halted`: to the probes in attach order until one does not pass; then the instant of
    /// their accesses.
    pub(crate) fn broadcast(&mut self, cx: &mut Cx<'_>, ev: sim_types::DebugEvent<'_>) {
        for p in 0..self.probes.len() {
            let action = self.probe_event(cx, p, ev);
            self.note(action);
            if action != sim_types::ProbeAction::Pass {
                break;
            }
        }
        let now = self.sh.state.timing.now;
        self.instant(cx, now);
    }

    /// The core is halted: the probes get `Halted` once per halt; afterwards (nothing resumed the core, no
    /// host input) the run ends with time frozen.
    pub(crate) fn halted(&mut self, cx: &mut Cx<'_>) -> Option<Exit> {
        if std::mem::replace(&mut self.halt_seen, true) {
            return Some(Exit::Halted);
        }
        self.broadcast(cx, sim_types::DebugEvent::Halted);
        None
    }

    /// Logs a host request for probe `p` (delivered at the next step, in the order of the log).
    pub(crate) fn host_request(&mut self, p: usize, bytes: &[u8]) {
        let request = ProbeRequest {
            probe: ProbeId(p),
            bytes: bytes.to_vec(),
        };
        self.log.push(self.now(), request);
        self.inbox.push_back(Queued::Request(p, bytes.to_vec()));
    }

    /// Queues `store` (a harness's source) for the next step of a run, after the host calls before it; the caller logs
    /// it.
    pub(crate) fn queue_store(&mut self, store: Box<dyn HostStore>) {
        self.inbox.push_back(Queued::Store(store));
    }

    /// The access `access` through its master port of the test core at the current time (`sim_machine::Harness`;
    /// testing.md "The harness machine"): the open instant ends first, as at a host-input step, then the access goes
    /// through the chains of the harness's interconnect ([`System::chain_access`]), then, if `settle`,
    /// the instant of its effects (else a later settle of the instant takes them). What it answered, or the id of
    /// an access held by its latency or a stall ([`System::held_test_access`]), whose answer the machine keeps for
    /// the harness if `keep` says so.
    pub(crate) fn test_access(
        &mut self,
        cx: &mut Cx<'_>,
        access: TestAccess,
        keep: Keep,
    ) -> Result<Response, TestId> {
        self.end_open(cx);
        let now = self.now();
        let answer = self.held_test_access(cx, access, Attempt::First(keep));
        if access.settle {
            self.instant(cx, now);
        }
        answer
    }

    /// The `attempt` of the test core's access `access` now: its answer, or the access's id for an answer with a
    /// completion or a walk a step's latency paused, which holds the access until it completes, repeats, or resumes
    /// (`held.rs`).
    fn held_test_access(
        &mut self,
        cx: &mut Cx<'_>,
        access: TestAccess,
        attempt: Attempt,
    ) -> Result<Response, TestId> {
        let now = self.now();
        let went = self.chain_access(cx, &access.request(), now);
        self.test_went(cx, (access, attempt), went)
    }

    /// Where the `attempt` of the test core's access `access` `went` now: its answer, or the access's id, held as
    /// [`System::held_test_access`] says. A paused walk holds the access until the latency's end, where it resumes
    /// ([`Held::take_paused`]); until then it has no answer, and its hold keeps 0, as a stall's does.
    fn test_went(
        &mut self,
        cx: &mut Cx<'_>,
        (access, attempt): (TestAccess, Attempt),
        went: Went<Neutral>,
    ) -> Result<Response, TestId> {
        let now = self.now();
        let (completion, answer, paused) = match went.into_reply() {
            Ok(reply) => {
                let mut timing = None;
                let answer = sim_periph::__private::answer_reply(reply, &mut timing);
                let req = access.request();
                let old = as_issued(&req, now);
                tap_chained(&self.topo, &mut self.sh, (req.master(), &old), answer);
                let Some(completion) = timing else {
                    return Ok(answer);
                };
                (completion, answer, None)
            }
            Err(paused) => (Completion::At(paused.at()), Ok(0), Some(paused)),
        };
        let (id, repeated, keep) = match attempt {
            Attempt::First(keep) => (self.held.test_id(), None, keep),
            Attempt::Repeat(test) => (test.id, test.repeated, test.keep),
        };
        self.held.test.push(TestHold {
            id,
            access,
            hold: Hold::new(completion, now, repeated),
            answer,
            repeated,
            keep,
        });
        if let Some(paused) = paused {
            self.held.paused.push((id, paused));
        }
        if let Completion::Repeat(_) = completion {
            self.list_attempt(Holder::Test(id), cx);
        }
        Err(id)
    }

    /// The repeat of the test core's held access `test` (`held.rs`): a held repeat holds it again, and the answer
    /// of one that answers waits for the harness.
    fn repeat_test(&mut self, cx: &mut Cx<'_>, test: TestHold) {
        if let Ok(answer) = self.held_test_access(cx, test.access, Attempt::Repeat(test)) {
            self.held.answered(&test, answer);
        }
    }

    /// The resume of the walk `paused` of the test core's held access `test` at the latency's end (`held.rs`): the
    /// rest of the path runs now; a timed answer or another pause holds the access again, a stall repeats the whole
    /// access, and the answer of one that answers waits for the harness.
    fn resume_test(&mut self, cx: &mut Cx<'_>, test: TestHold, paused: Paused<Neutral>) {
        let now = self.now();
        let went = self.with_chains(cx, now, |chains, parts| chains.resume(parts, paused));
        if let Ok(answer) = self.test_went(cx, (test.access, Attempt::Repeat(test)), went) {
            self.held.answered(&test, answer);
        }
    }

    /// The answer of the test core's held access `id` once it completed, taken; `None` while it is held.
    pub(crate) fn take_test_answer(&mut self, id: TestId) -> Option<Response> {
        let answered = &mut self.held.answered;
        let at = answered.iter().position(|&(done, _)| done == id)?;
        Some(answered.swap_remove(at).1)
    }

    /// The instant the first of the test core's held accesses completes or repeats; `None` while it waits without
    /// a known instant or nothing holds one.
    pub(crate) fn test_hold_ends(&self) -> Option<Instant> {
        let first = self.held.first_test()?;
        self.held.test[first].hold.ends()
    }

    /// The register window an access of `size` at `addr` of the CPU reaches through the output of the port the core's
    /// port rule names, as its slot and the offset in it; `None` for memory, where nothing is placed, and for bytes
    /// past the output's end.
    pub(crate) fn window_at(&self, addr: u32, size: Size) -> Option<(usize, u32)> {
        let on = self.topo.core_port(addr);
        let lead = self.topo.chains.leads.lead_of(on, addr)?;
        let (start, len) = lead.output;
        let end = u64::from(addr) + u64::from(size.bytes());
        let inside = end <= u64::from(start) + u64::from(len);
        match self.topo.chains.target(lead.target) {
            Targeted::Window { window, .. } if inside => {
                Some((window.slot, addr.wrapping_sub(lead.base)))
            }
            Targeted::Window { .. } | Targeted::Memory { .. } => None,
        }
    }

    /// The chains of the interconnects, a read-only inspection seam for the tests of their places.
    #[cfg(test)]
    pub(crate) const fn chains(&self) -> &Chains {
        &self.chains
    }

    /// Computes the selectors a flip made stale again ([`reselect`]), at a point where the CPU's view may switch (the
    /// start, the end of an open instant, the end of a run, a restore), and hands the CPU's new view to the engine
    /// ([`hand_over`]): the CPU runs under the key the next access would compute. One test while none is stale.
    #[inline]
    pub(crate) fn reselect(&mut self, cx: &mut Cx<'_>) {
        if self.sh.state.book.cache.has_stale_selectors() {
            self.reselect_stale(cx, self.sh.state.timing.now);
        }
    }

    /// [`System::reselect`] with a stale selector, at the point's instant `now`. Out of line: it is rare, and inline it
    /// weighs on `end_open` and on a hit of the place index ([`System::place_hit`]).
    #[cold]
    #[inline(never)]
    fn reselect_stale(&mut self, cx: &mut Cx<'_>, now: Instant) {
        self.with_chains(cx, now, |chains, parts| {
            reselect(chains, parts);
            let MachineHost { sh, cx, .. } = &mut *parts.host;
            hand_over(chains, &mut sh.state.book.cache, &mut *cx.mem);
        });
    }

    /// The views of the cache follow the changes of the engine's views a run handed over, which the engine made at the
    /// run's end ([`Cache::follow`]). One test while none waits.
    #[inline]
    pub(crate) fn follow_views(&mut self, mem: &mut dyn GuestMem) {
        let cache = &mut self.sh.state.book.cache;
        if cache.has_changes() {
            cache.follow(mem);
        }
    }

    /// The access `req` its master port issued at `at`, the master's instant, through the chains of the
    /// interconnects: each step a handler of its slot, each target answered by the host (the test core's accesses,
    /// [`System::test_access`]).
    pub(crate) fn chain_access(
        &mut self,
        cx: &mut Cx<'_>,
        req: &sim_periph::access::Request<Neutral>,
        at: Instant,
    ) -> Went<Neutral> {
        self.with_chains(cx, at, |chains, parts| access_chains(chains, parts, req))
    }

    /// The chains of the interconnects `chains`, which the build made, with what their steps run on and their
    /// targets, `parts`: the marks of their places get a slot for each slot of their place stores, and the page view
    /// has the whole JIT pages of every memory region of `regions` (the engine's, as base and size), which only the
    /// places of the CPU's accesses make fast ([`System::learn_memory`]). Every part a step is on is a stale selector
    /// until its first computation finds whether it is one ([`System::reselect`]).
    pub(crate) fn set_chains(
        &mut self,
        (chains, parts): (Chains, ChainParts),
        regions: &[(u32, u32)],
    ) {
        let cache = &mut self.sh.state.book.cache;
        cache.place_slots(chains.slots());
        for id in 0..chains.owners() {
            cache.stale_selector(id);
        }
        self.chains = chains;
        self.topo.chains = parts;
        cache.chained(regions);
    }

    /// `f` on the chains of the interconnects and their parts for an access at `at`.
    pub(crate) fn with_chains<R>(
        &mut self,
        cx: &mut Cx<'_>,
        at: Instant,
        f: impl FnOnce(&mut Chains, &mut MachineParts<'_, '_>) -> R,
    ) -> R {
        let Self {
            topo, sh, chains, ..
        } = self;
        let mut host = MachineHost {
            topo,
            sh,
            cx: cx.reborrow(),
            chains: None,
        };
        let mut parts = MachineParts {
            host: &mut host,
            parts: &topo.chains,
            now: at,
        };
        f(chains, &mut parts)
    }

    /// Queues the settling of the current instant for the next step of a run (the end of a harness's
    /// `same_instant`): the host-input step ends with the instant of every access and delivery before it.
    pub(crate) fn queue_settle(&mut self) {
        self.inbox.push_back(Queued::Settle);
    }

    /// A tap attached on `spans`: the deferred writers covering one of their bytes go exact at the next step of
    /// a run, so the tap sees their beats at their instants, in order (machine-description.md "Deferred writers",
    /// "Taps").
    pub(crate) fn tap_attached(&mut self, spans: &[Span]) {
        self.chains.tap_armed();
        self.watched.extend(self.sh.state.grants.writers_on(spans));
    }

    /// The deferred writers a new tap watches go exact (a handler each), every host request goes to its probe in
    /// order, then the instant of their effects.
    pub(crate) fn host_input(&mut self, cx: &mut Cx<'_>) {
        let now = self.sh.state.timing.now;
        for s in std::mem::take(&mut self.watched) {
            self.host(cx).exact_catch_up((s, now));
        }
        while let Some(queued) = self.inbox.pop_front() {
            match queued {
                Queued::Request(p, bytes) => {
                    let action =
                        self.probe_event(cx, p, sim_types::DebugEvent::HostRequest(&bytes));
                    self.note(action);
                }
                Queued::Store(store) => store.store(&mut self.host(cx), now),
                Queued::Repeat(test) => self.repeat_test(cx, test),
                Queued::Resume(test, paused) => self.resume_test(cx, test, paused),
                Queued::Settle => {}
            }
        }
        let now = self.sh.state.timing.now;
        self.instant(cx, now);
    }

    /// Probe `p` asks for a wakeup at `t`.
    pub(crate) fn wake_at(&mut self, p: usize, t: Instant) {
        let order = self.sh.state.timing.order;
        self.sh.state.timing.order += 1;
        self.sh.state.book.agenda.set(
            self.probe_base + p,
            Some((t, sim_periph::after_triggers(order))),
        );
    }

    /// Host pin `pin` drives `drive` from `at` on (later than now; [`Pins::set_at`]); its agenda entry follows.
    pub(crate) fn pin_set_at<K: Resolve>(
        &mut self,
        pin: &str,
        at: Instant,
        drive: K,
    ) -> Result<(), PinError> {
        let (now, seq) = (self.now(), self.log.position());
        let key = self.sh.pins.set_at(pin, (at, now), (seq, drive.clone()))?;
        self.sh.state.book.agenda.set(self.host_base, key);
        let input = HostInput {
            time: at,
            pin: pin.to_owned(),
            drive,
        };
        self.log.push(now, input);
        Ok(())
    }

    /// Host pin `pin` drives `drive` from now on: due at the current time, taken at the next step of a run (a
    /// host-input step, so also while the core is halted).
    pub(crate) fn pin_set<K: Resolve>(&mut self, pin: &str, drive: K) -> Result<(), PinError> {
        let (now, seq) = (self.now(), self.log.position());
        let key = self.sh.pins.set_now(pin, now, (seq, drive.clone()))?;
        self.sh.state.book.agenda.set(self.host_base, key);
        let set = HostPinSet {
            pin: pin.to_owned(),
            drive,
        };
        self.log.push(now, set);
        self.inbox.push_back(Queued::Settle);
        Ok(())
    }

    /// A debugger access at the current time, then the register transfers it requested of a halted core
    /// (core-machine.md "Registers in place", debug.md "Run control": complete before the debugger's next access).
    ///
    /// The access is a call of every step of the chain of the core's port for the address ([`Topology::core_port`],
    /// its private port's for the core's private part), each time, issued on the debugger's port: unlike a walk, it
    /// keeps no place in the port's table, and no place serves it, so a step that decides on `req.master()` answers
    /// the debugger its own ([`System::debug_on`]). The core's private part never refuses it, as it carries the debug
    /// attribute.
    ///
    /// # Errors
    /// The address of an access nothing answered or the target refused.
    #[expect(
        clippy::map_err_ignore,
        reason = "a MemFault names the address; the bus error's cause is not a debugger-visible fact"
    )]
    pub(crate) fn debug(
        &mut self,
        cx: &mut Cx<'_>,
        (addr, size): (u32, Size),
        value: Option<u32>,
    ) -> Result<u32, sim_types::MemFault> {
        let on = self.topo.core_port(addr);
        let r = self.debug_on(cx, on, (addr, size, value));
        if cx.core.is_some()
            && let Some(debug) = cx.debug.take()
        {
            // A handler of the core (slot 0) at the access time if it is halted: the transfer's changes are booked.
            let at = (0, self.sh.state.timing.now);
            (self.host(cx)).run(at, &mut |core, env| debug.after_debug_access(core, env));
            cx.debug = Some(debug);
        }
        r.map_err(|_| sim_types::MemFault {
            addr: Addr::new(addr),
        })
    }

    /// The debug access `(addr, size, value)` (a write of `value`) on the list of the core's master port `on`, issued
    /// on the debugger's port with the debug attribute: a call of every step of the chain, with no place kept or
    /// served ([`Chains::access`]), which the taps see behind it. `DV4-debug-immediate`: it completes at once, as its
    /// attempt answered; a step's latency adds none (the call it paused goes on at once), and a stall holds nothing.
    fn debug_on(
        &mut self,
        cx: &mut Cx<'_>,
        on: MasterPort,
        (addr, size, value): (u32, Size, Option<u32>),
    ) -> Response {
        let req = sim_periph::access::Request::new(
            AccessKind::Data,
            addr,
            size,
            value,
            NeutralAttrs::DEBUG,
        )
        .issued_by(Debugger::PORT);
        let now = self.now();
        let walked = self.with_chains(cx, now, |chains, parts| {
            walk_through(chains, parts, (on, &req))
        });
        let answer = sim_periph::__private::answer_reply(walked.reply, &mut None);
        let old = Request::new(addr, size, value, now, DEBUGGER);
        tap_chained(&self.topo, &mut self.sh, (on, &old), answer);
        answer
    }
}

/// The `extra` of the profile key of an access through `route`, a write if `write`: its register.
fn register_extra(access: &RouteAccess, write: bool) -> u16 {
    let index = slot_key(access.at.index());
    StackKey::register_extra(index, write)
}

/// The register the CPU access `req` reaches in a window and the window's slot: in the target of the list of the port
/// the core's port rule names, its private port's for the core's private part, by the window's register decode alone,
/// whatever the middleware in front of it answers ([`Topology::core_port`]).
fn cpu_register_of(topo: &Topology, req: &Request) -> Option<(u32, RouteAccess)> {
    let on = topo.core_port(req.addr());
    let lead = topo.chains.leads.lead_of(on, req.addr())?;
    let Targeted::Window { window, policy, .. } = topo.chains.target(lead.target) else {
        return None;
    };
    let offset = req.addr().wrapping_sub(lead.base);
    let at = policy.route(offset, req.size())?;
    let slot = crate::slot_id(window.slot).index();
    Some((slot, RouteAccess { offset, at }))
}

/// The CPU's access `access` at `now` through the resolved target `target` of an entry of the place index ([`routed`]) inside its MMIO frame, booked
/// once if served ([`book_routed`]); what it served.
#[expect(
    clippy::inline_always,
    reason = "P4 callgrind, gate profile: the routed path of `System::cpu_access` and of its store-kind path, inlined \
              into each as before the split"
)]
#[inline(always)]
fn route_hit<P: ProfileHooks>(
    topo: &Topology,
    sh: &mut Shared,
    cx: &mut Cx<'_>,
    (frames, target): (&mut OpenFrames, &ShortTarget),
    (access, now): (CpuAccess, Instant),
) -> Option<Served> {
    let write = access.data.is_some();
    P::open_with(frames, || {
        let (slot, extra) = (slot_key(target.slot), register_extra(&target.access, write));
        (Component::Mmio, slot, extra)
    });
    let served = routed::<P>(topo, sh, cx, (frames, target), (access, now));
    // The accesses are counted by the model frame (admitted ones) alone, so a register has one count.
    P::close_counted(frames, 0);
    book_routed::<P>(frames, write, served.is_some());
    served
}

/// Books a slow access that the place index served (`served`): once, by the path that serves it, as a window's (profiling.md
/// "MMIO and slow-path reasons"). A hit whose call falls through (nothing served) is booked on the generic path.
#[inline]
fn book_routed<P: ProfileHooks>(frames: &mut OpenFrames, write: bool, served: bool) {
    if served {
        P::count(frames, Component::Access, || {
            StackKey::access_extra(write, AccessClass::Mmio)
        });
    }
}

/// Why the CPU access `req` on the generic path is on the slow path (profiling.md "MMIO and slow-path reasons"): the
/// queries of the target of the list of the port the core's port rule names ([`chained_class`]).
fn generic_class(topo: &Topology, sh: &Shared, req: &Request) -> AccessClass {
    chained_class(topo, sh, (topo.core_port(req.addr()), req))
}

/// Why the CPU access `req` on the list of its core's master port `on` is on the slow path ([`generic_class`]): the
/// target of the output that holds its address, a window, none (the default slave's), or a memory, read-only for a
/// store, else what the memory's span answers ([`memory_class`]).
fn chained_class(topo: &Topology, sh: &Shared, (on, req): (MasterPort, &Request)) -> AccessClass {
    let Some(lead) = topo.chains.leads.lead_of(on, req.addr()) else {
        return AccessClass::Unmapped;
    };
    let Targeted::Memory { base, writable } = topo.chains.target(lead.target) else {
        return AccessClass::Mmio;
    };
    let store = req.data.is_some();
    if store && !writable {
        return AccessClass::Readonly;
    }
    let offset = u64::from(req.addr().wrapping_sub(lead.base));
    let span = Span {
        target: TargetId::Memory(base),
        offsets: offset..offset + u64::from(req.size().bytes()),
    };
    memory_class(sh, store, &span)
}

/// Why a CPU access to the memory bytes `span` (a store if `store`) is on the slow path: a tap that wants it, another
/// master's deferred writer, else another element of the memory stack.
fn memory_class(sh: &Shared, store: bool, span: &Span) -> AccessClass {
    let learn = &mut Learn::new();
    if sh.state.watch.answer(CPU, store, span, learn) {
        AccessClass::Tap
    } else if sh.state.grants.pending(CPU, span, learn) {
        AccessClass::Grant
    } else {
        AccessClass::Stack
    }
}

/// A CPU access at `now` through the resolved target `target` of an entry of the place index (mmio.md "The routed
/// path"): the target's slot borrowed in place from the table or, for the core's window, from `cx` (split borrow of
/// the system's parts, nothing taken out), one dynamic call with the slot's register host, which books the handler.
/// `None` (nothing done) where the call is not to be made: the slot a deferred writer (its catch-up masters the bus).
/// A slot out of the table (its handler runs) is never the target's: no CPU slow path meets one (`slot-lent`).
#[expect(
    clippy::inline_always,
    reason = "S2-const callgrind: with `#[inline]` LLVM keeps the routed path out of `cpu_access` \
              once it matches the entry's target, +36 host instructions per MMIO access (a frame of its own)"
)]
#[inline(always)]
fn routed<P: ProfileHooks>(
    topo: &Topology,
    sh: &mut Shared,
    cx: &mut Cx<'_>,
    (frames, target): (&mut OpenFrames, &ShortTarget),
    (access, now): (CpuAccess, Instant),
) -> Option<Served> {
    let (slot, route_access) = (target.slot, target.access);
    let s = slot as usize;
    if sh.state.grants.defers(s) {
        return None;
    }
    before_read(topo, sh, cx, (&access, s, now));
    let Shared { state, slots, .. } = sh;
    let instance = slot_of(&mut cx.core, slots, s);
    let admitted = P::admitted(&state.counts);
    // The access counts as an MMIO access, as behind an open gate on the generic path.
    P::counter(&state.counts, Counter::Mmio, 1);
    let mut host = MachineRegisterHost {
        state,
        topo,
        mem: &mut *cx.mem,
        slot: s,
    };
    let mmio = Mmio {
        offset: route_access.offset,
        size: access.size,
        now,
        attrs: access.attrs(),
    };
    let write = access.data.is_some();
    P::open_with(frames, || {
        let extra = register_extra(&route_access, write);
        (Component::Model, slot_key(slot), extra)
    });
    let served = match access.data {
        None => instance.routed_read(&route_access, mmio, &mut host),
        Some(v) => instance.routed_write(&route_access, mmio, v, &mut host),
    };
    P::close_counted(frames, P::admitted(&state.counts) - admitted);
    Some(served)
}

/// Before the CPU access `access` of slot `s` at `now` through the place index: for a read of a slot with lazy lone pins,
/// those with a stale drive resolved ([`resolve_lazy`]). One copy for every profile of [`routed`].
#[inline]
fn before_read(
    topo: &Topology,
    sh: &mut Shared,
    cx: &mut Cx<'_>,
    (access, s, now): (&CpuAccess, usize, Instant),
) {
    if access.data.is_none() && sh.pins.has_lazy(s) {
        resolve_lazy(topo, sh, cx, (s, now));
    }
}

/// Before a register read of slot `s` at `now`: its lazy lone pins with a stale drive resolved
/// ([`pins::resolve_lazy`]); out of line, as a slot without lazy pins never comes here.
#[inline(never)]
fn resolve_lazy(topo: &Topology, sh: &mut Shared, cx: &mut Cx<'_>, (s, now): (usize, Instant)) {
    let mut host = MachineHost {
        topo,
        sh,
        cx: cx.reborrow(),
        chains: None,
    };
    pins::resolve_lazy(&mut host, s, now);
}

/// The page view the place that served the CPU's access `req` on the list of its core's master port `on` teaches
/// (memory-access.md "Three views of the one cache"): the place the
/// access kept or was served from ([`Chains::holding`]). The JIT page of the access becomes fast in the access's
/// direction where the place serves every access of the whole page alike at a memory's bytes at the same guest address
/// ([`Place::forward_shift`](sim_periph::__private::Place::forward_shift): with no expiry, so its serve-time check
/// never needs to run), a store's memory is writable, and the framework steps of the memory pass ([`memory_walk`]): no
/// deferred writer other than the CPU covers a byte of the page, and no tap wants the access there. The cells the
/// place's walk read and the grants then list the page, so a change of one makes it slow at once; a page lists no read
/// of the Watch's cell (a tap's change makes the pages it wants slow at once, `System::watch_changed`), nor of a cell the selectors on the port's paths read
/// ([`Chains::unselected`]). A fetch's place teaches nothing, and a page fast in the direction already learns nothing
/// again. A place teaches only while the cache's view is the one of the CPU's table key its place is in: after a
/// selector's switch inside a run, the views follow at the run's end ([`System::follow_views`]).
pub(crate) fn learn_place_page(
    host: &mut MachineHost<'_>,
    chains: &Chains,
    on: MasterPort,
    req: &sim_periph::access::Request<Neutral>,
) {
    let store = match req.kind() {
        AccessDirection::Read => false,
        AccessDirection::Write => true,
        AccessDirection::Fetch => return,
    };
    if host.sh.state.book.cache.view() != chains.cpu_view() {
        return;
    }
    let (topo, addr) = (host.topo, req.addr());
    let Some(lead) = topo.chains.leads.lead_of(on, addr) else {
        return;
    };
    let Targeted::Memory { base, writable } = topo.chains.target(lead.target) else {
        return;
    };
    let page = addr >> PAGE_BITS;
    if store && !writable {
        return;
    }
    let Some(run) = host.sh.state.book.cache.slow_run(page, store) else {
        return;
    };
    let Some(place) = chains.holding(on, req) else {
        return;
    };
    let first = u64::from(page) << PAGE_BITS;
    let range = place.range();
    let whole = range.start <= first && first + (1 << PAGE_BITS) <= range.end;
    // Guest memory has no alias: the output's offset 0 is the memory's own guest address (`lead.base`), so the
    // place reaches each byte at its guest address where its forward moves the address by nothing.
    if !whole || place.forward_shift() != Some(0) {
        return;
    }
    let offset = u64::from((page << PAGE_BITS).wrapping_sub(lead.base));
    let span = Span {
        target: TargetId::Memory(base),
        offsets: offset..offset + (1 << PAGE_BITS),
    };
    let reads = place.reads();
    let unselect = |reads: &mut Vec<CellRef>| chains.unselected(on, addr, reads);
    let mut flipped = std::mem::take(&mut host.sh.state.scratch.flipped);
    flipped.clear();
    // The page view has no page fast for stores alone (`PageBits`): a store's place leaves the engine's page slow
    // until a load's place teaches the loads. A list without a step reaches the memory alike in both directions, so a
    // store's place there teaches the loads first, and the page turns fast at once.
    if store && lead.plain && !host.sh.state.book.cache.is_fast(page, false) {
        learn_page_direction(
            host.sh,
            &mut host.cx,
            (run, false),
            (&span, reads, unselect),
            &mut flipped,
        );
    }
    learn_page_direction(
        host.sh,
        &mut host.cx,
        (run, store),
        (&span, reads, unselect),
        &mut flipped,
    );
    page_bits(&host.sh.state.book.cache, &mut *host.cx.mem, &flipped);
    host.sh.state.scratch.flipped = flipped;
}

/// The JIT pages of `run` become fast for stores if `store`, else for loads, where the framework steps of the memory's
/// bytes `span` pass ([`learn_place_page`]); the cells the place's walk read (`place`) and those the steps read, less
/// those `unselect` strips (the cells the selectors on the place's list read, [`Chains::unselected`]), then list the
/// run's pages as one reader ([`PageRun::entries`]). The pages whose bits changed go to `flipped`. The one walk counts
/// one page learn (`Counter::CachePageLearns`), whatever it answers and whatever the run's length.
fn learn_page_direction(
    sh: &mut Shared,
    cx: &mut Cx<'_>,
    (run, store): (PageRun, bool),
    (span, place, unselect): (&Span, &[Read], impl Fn(&mut Vec<CellRef>)),
    flipped: &mut Vec<u32>,
) -> bool {
    let mut walked = std::mem::take(&mut sh.state.scratch.walked);
    let mut reads = std::mem::take(&mut sh.state.scratch.reads);
    walked.clear();
    let mut learn = Learn::new();
    let (grants, watch) = (&sh.state.grants, &sh.state.watch);
    let free = route_walk(&mut walked, || {
        memory_walk(grants, watch, (CPU, store), span, &mut learn)
    });
    sh.state
        .book
        .cache
        .counts
        .count(Counter::CachePageLearns, 1);
    walked.extend_from_slice(place);
    reads.clear();
    sh.state.rows.close(&walked, &mut reads);
    unselect(&mut reads);
    sh.state.scratch.walked = walked;
    let watch = MachineCell::Watch.cell_ref();
    reads.retain(|&read| read != watch);
    if free {
        for page in run.pages() {
            sh.state.book.cache.learned_place_page(page, store, flipped);
        }
        for entry in run.entries() {
            register_walk(sh, cx, &reads, entry);
        }
    }
    sh.state.scratch.reads = reads;
    free
}

/// The page view at its start and after a restore, when no place
/// holds (memory-access.md "Three views of the one cache"): every page slow ([`Cache::all_slow`]), except the whole
/// JIT pages of each memory output that the core's port rule gives to a port of the CPU whose list has no step. Such a
/// list serves every access of the page alike at the memory's bytes at the same guest address, as a place there does
/// ([`learn_place_page`]), so each of its pages is fast for loads, and for stores where the memory is writable, where
/// the memory's framework steps pass. `mem` gets the bits of the pages that changed once, so a page fast before and
/// after a restore never turns slow in between. Such a page is alike in every view of the CPU's table key: a view
/// that becomes current, a fresh one or a parked one, takes it from the view before ([`Cache::plain_run`]).
fn learn_plain_pages(topo: &Topology, sh: &mut Shared, mem: &mut dyn GuestMem) {
    let mut flipped = std::mem::take(&mut sh.state.scratch.flipped);
    flipped.clear();
    sh.state.book.cache.all_slow(&mut flipped);
    for (port, lead) in topo.chains.leads.outputs_of_slot(CPU.index()) {
        let Targeted::Memory { base, writable } = topo.chains.target(lead.target) else {
            continue;
        };
        let (start, size) = lead.output;
        let Some(pages) = whole_pages(start, size).filter(|_| lead.plain) else {
            continue;
        };
        let ours = |page: u32| topo.core_port(page << PAGE_BITS) == port;
        let mut at = pages.start;
        while at < pages.end {
            let (first, mine) = (at, ours(at));
            while at < pages.end && ours(at) == mine {
                at += 1;
            }
            if mine {
                learn_plain_pages_in(
                    sh,
                    mem,
                    (first..at, (base, lead.base)),
                    writable,
                    &mut flipped,
                );
            }
        }
    }
    // A page that all pages slowed and a run taught again is in the list twice: the engine gets its bits once.
    flipped.sort_unstable();
    flipped.dedup();
    page_bits(&sh.state.book.cache, mem, &flipped);
    sh.state.scratch.flipped = flipped;
}

/// The pages numbered `pages` of the memory `memory`, the pair of its index among the memories and the guest address
/// of its offset 0, on a list with no step ([`learn_plain_pages`]), each run of them in one placement of the page
/// view ([`learn_plain_run`]).
fn learn_plain_pages_in(
    sh: &mut Shared,
    mem: &mut dyn GuestMem,
    (pages, memory): (Range<u32>, (u32, u32)),
    writable: bool,
    flipped: &mut Vec<u32>,
) {
    let mut k = 0;
    while let Some(placement) = sh.state.book.cache.placement(k) {
        let run = placement.within(pages.clone());
        if !run.is_empty() {
            sh.state.book.cache.plain_run(run);
            learn_plain_run(sh, mem, ((run, memory), writable), flipped);
        }
        k += 1;
    }
}

/// The pages of `run` of the memory `memory` (its index and the guest address of its offset 0), on a list with no step
/// ([`learn_plain_pages`]): fast for loads, and for stores if `writable`, where the memory's framework steps pass. One
/// walk per direction over the whole run, then one per page where the run's doesn't pass (a deferred writer's grant
/// or a tap on part of it); the pages whose bits changed go to `flipped`.
fn learn_plain_run(
    sh: &mut Shared,
    mem: &mut dyn GuestMem,
    ((run, memory), writable): ((PageRun, (u32, u32)), bool),
    flipped: &mut Vec<u32>,
) {
    learn_plain_direction(sh, mem, (run, false), memory, flipped);
    if writable {
        learn_plain_direction(sh, mem, (run, true), memory, flipped);
    }
}

/// [`learn_plain_run`] in one direction, stores if `store`: one walk over the whole run, then one per page where the
/// run's doesn't pass.
fn learn_plain_direction(
    sh: &mut Shared,
    mem: &mut dyn GuestMem,
    (run, store): (PageRun, bool),
    (base, zero): (u32, u32),
    flipped: &mut Vec<u32>,
) {
    let span = |run: PageRun| {
        let offset = |page: u32| u64::from((page << PAGE_BITS).wrapping_sub(zero));
        Span {
            target: TargetId::Memory(base),
            offsets: offset(run.start())..offset(run.end() - 1) + (1 << PAGE_BITS),
        }
    };
    // A list with no step has no selector: no cell to strip. Its walk reads the machine's own cells only (the grants
    // and the Watch, [`memory_walk`]), so no slot's table lists the run, the core's neither.
    let none = |_: &mut Vec<CellRef>| {};
    let cx = &mut Cx {
        core: None,
        debug: None,
        mem,
    };
    if learn_page_direction(sh, cx, (run, store), (&span(run), &[], none), flipped)
        || run.len() == 1
    {
        return;
    }
    let mut rest = run;
    while !rest.is_empty() {
        let (one, more) = rest.split_at(rest.start() + 1);
        learn_page_direction(sh, cx, (one, store), (&span(one), &[], none), flipped);
        rest = more;
    }
}

/// The bytes the addresses `range` reach through the outputs of the core's master ports, where the core's port rule
/// gives the addresses to the output's port ([`Topology::core_port`]): per output that `range` meets, the bytes of
/// its target at each run of addresses the rule gives the output's port, so an output across a boundary of the rule
/// (`0x2000_0000`) has its bytes on each side apart.
fn chained_spans(topo: &Topology, range: &Range<u32>) -> Vec<Span> {
    let mut spans = Vec::new();
    for (port, lead) in topo.chains.leads.outputs_of_slot(CPU.index()) {
        let (start, size) = lead.output;
        let lo = u64::from(range.start.max(start));
        let hi = u64::from(range.end).min(u64::from(start) + u64::from(size));
        let (target, base) = (topo.chains.target(lead.target).id(), u64::from(lead.base));
        let mut span = |from: u64, to: u64| {
            let offsets = from - base..to - base;
            spans.push(Span { target, offsets });
        };
        // The rule gives whole JIT pages to a port: the core's regions start at multiples of 1 MiB at the least.
        let (mut at, mut from) = (lo, None);
        while at < hi {
            let ours = u32::try_from(at).is_ok_and(|a| topo.core_port(a) == port);
            match (ours, from) {
                (true, None) => from = Some(at),
                (false, Some(first)) => {
                    span(first, at);
                    from = None;
                }
                (true, Some(_)) | (false, None) => {}
            }
            at = (((at >> PAGE_BITS) + 1) << PAGE_BITS).min(hi);
        }
        if let Some(first) = from {
            span(first, hi);
        }
    }
    spans
}

/// The page view of the JIT page `page`, which holds the memory bytes `span`, after a tap change there on a core whose
/// ports an interconnect attaches: slow for every access where a tap of the CPU wants its loads, slow for its stores
/// where one wants only its stores, and as it was otherwise.
fn tapped_page(
    cache: &mut Cache,
    watch: &Watch,
    (page, span): (u32, Span),
    mem: &mut dyn GuestMem,
) {
    let wants = |store| watch.answer(CPU, store, &span, &mut Learn::new());
    if wants(false) {
        cache.slow_at(page, mem);
    } else if wants(true) {
        cache.slow_stores_at(page, mem);
    }
}

/// The JIT pages of the addresses through which the outputs of the core's master ports reach the memory bytes of
/// `spans`, in order, each once with the bytes of its memory it holds: the pages of the page view a tap there touches
/// (a window has none).
fn chained_pages(topo: &Topology, spans: &[Span]) -> Vec<(u32, Span)> {
    let mut pages = BTreeMap::new();
    let memory = |(_, lead): &(MasterPort, Lead)| {
        matches!(topo.chains.target(lead.target), Targeted::Memory { .. })
    };
    for (_, lead) in topo
        .chains
        .leads
        .outputs_of_slot(CPU.index())
        .filter(memory)
    {
        let (target, base) = (topo.chains.target(lead.target).id(), u64::from(lead.base));
        // A memory's output is all of its bytes and no more (guest memory has no alias, and an output of another
        // size is a build error), so each of its spans lies inside the output.
        for s in spans.iter().filter(|s| s.target == target) {
            let (lo, hi) = (base + s.offsets.start, base + s.offsets.end);
            for page in (lo >> PAGE_BITS)..=(hi.saturating_sub(1) >> PAGE_BITS) {
                let first = (page << PAGE_BITS).saturating_sub(base);
                let offsets = first..first + (1 << PAGE_BITS);
                pages.insert(page, Span { target, offsets });
            }
        }
    }
    let numbered = |(page, span)| u32::try_from(page).ok().map(|page| (page, span));
    pages.into_iter().filter_map(numbered).collect()
}

/// Lists cache entry `entry` as a reader of every cell `reads` names (the walk that made it read them): in the
/// machine's own cells, or in the cell table of the cell's slot, the core's (slot 0, in `cx`) among them: a step, a
/// selector, or an access rule of the core's window reads the core's cells as a model's reads its own. A read of a
/// reserved cell of the machine's table (a step's read of a request's attributes or of a reply,
/// [`track::reserved`]) names no cell, so it lists nothing. Each slot a read names is in its table: its code ran in
/// the walk that just ended (`slot-lent`, [`slot_of`]).
///
/// A reader that comes to a field cell whose stores the register image serves inline ends that store kind: the
/// instance hands the entry over at once (`cx`'s memory gets the kind byte), so no generated code stores the word
/// inline while the new reader reads it.
pub(crate) fn register_walk(
    sh: &mut Shared,
    cx: &mut Cx<'_>,
    reads: &[CellRef],
    entry: EntryIndex,
) {
    let named =
        |cell: &&CellRef| cell.slot != SlotId::MACHINE || !track::reserved(cell.cell.index());
    for &cell in reads.iter().filter(named) {
        if cell.slot == SlotId::MACHINE {
            sh.state.book.cells.register_entry(cell.cell.index(), entry);
        } else {
            let instance = slot_of(&mut cx.core, &mut sh.slots, cell.slot.index() as usize);
            instance.register_entry(cell.cell, entry);
            let cache = &mut sh.state.book.cache;
            let mem = &mut *cx.mem;
            instance.hand_flips(&mut Flips { cache, mem });
        }
    }
}

/// `req` through the chains of the interconnects `chains`, on their parts `parts` (memory-access.md "Places and
/// `within`"). The places a flip marked stale since the last access go first; a mark of a place that went drops
/// nothing. A place the access
/// keeps is listed as the reader of every cell its walk read ([`register_walk`]), so a change of one marks it; a
/// place that read a cell that can list no reader goes at once.
pub(crate) fn access_chains(
    chains: &mut Chains,
    parts: &mut MachineParts<'_, '_>,
    req: &sim_periph::access::Request<Neutral>,
) -> Went<Neutral> {
    access_chains_on(chains, parts, req.master(), req)
}

/// [`access_chains`] of `req` on the list and in the table of the master port `on`, whichever port issued it
/// ([`Chains::access`]). At its end the selectors whose cells the access wrote are computed again ([`reselect`]): the
/// swap takes effect for the next access after the selector's write. A kept place lists none of the cells the port's
/// selectors read
/// ([`Chains::unselected`]). What changed in the engine's views (the view of the CPU's table key, the views a CPU
/// port's lost key evicted) goes to the engine at once ([`hand_over`]).
pub(crate) fn access_chains_on(
    chains: &mut Chains,
    parts: &mut MachineParts<'_, '_>,
    on: MasterPort,
    req: &sim_periph::access::Request<Neutral>,
) -> Went<Neutral> {
    (parts.host.sh.state.book.cache).take_places(|marked| chains.drop_marked(marked));
    let at = parts.now;
    let (reply, kept) = chains.access(parts, on, (req, at));
    let kept = kept.map(|(id, walked)| {
        let sh = &mut *parts.host.sh;
        let mut reads = std::mem::take(&mut sh.state.scratch.reads);
        reads.clear();
        sh.state.rows.close(walked, &mut reads);
        (id, reads)
    });
    if let Some((id, mut reads)) = kept {
        chains.unselected(on, req.addr(), &mut reads);
        let MachineHost { sh, cx, .. } = &mut *parts.host;
        let listed = readable(&reads);
        if listed {
            register_walk(sh, cx, &reads, EntryIndex::Place(id));
        }
        sh.state.scratch.reads = reads;
        if !listed {
            chains.drop_place(id);
        }
    }
    // The places that went in the access leave the index now, so the CPU's hit needs no test of them.
    chains.settle();
    reselect(chains, parts);
    let MachineHost { sh, cx, .. } = &mut *parts.host;
    hand_over(chains, &mut sh.state.book.cache, &mut *cx.mem);
    reply
}

/// Hands the engine of `mem` what changed in its views ([`Chains::hand_over`]), and the views of `cache` follow at
/// once where the engine made the change at once (between runs); during a run they follow at its end
/// ([`System::follow_views`]).
pub(crate) fn hand_over(chains: &mut Chains, cache: &mut Cache, mem: &mut dyn GuestMem) {
    if chains.hand_over(cache, mem) && !mem.defers_views() {
        cache.follow(mem);
    }
}

/// Computes the selectors a flip made stale again (memory-access.md "Selectors", [`Chains::reselect`]), each on its
/// owner's instance: its reads list it as their reader (`EntryIndex::Selector`), and one whose reads can't list it
/// is computed again at the next point. One test while none is stale. The engine gets the CPU's new view at the
/// next hand-over ([`hand_over`]).
#[inline]
pub(crate) fn reselect(chains: &mut Chains, parts: &mut MachineParts<'_, '_>) {
    if parts.host.sh.state.book.cache.has_stale_selectors() {
        reselect_stale(chains, parts);
    }
}

/// [`reselect`] with a stale selector. Out of line: it is rare.
#[cold]
#[inline(never)]
fn reselect_stale(chains: &mut Chains, parts: &mut MachineParts<'_, '_>) {
    (parts.host.sh.state.book.cache).take_selectors(|id| chains.stale(id));
    chains.reselect(|id, part, value, cells| select_on(parts, id, (part, value), cells));
}

/// The selector `id` of the model of the step part `part` into `value`, its reads into `cells` ([`reselect`]):
/// whether its value changed. A model without a selector lists no reader, so it is never stale again. A selector
/// whose reads list no reader, or that read a timeline (its walk has an expiry), stays stale for every point. An
/// owner whose slot is out of the table (a chain access its own handler issues) can't compute its selector now: the
/// selector stays stale for the next point, and its key as it was.
fn select_on(
    parts: &mut MachineParts<'_, '_>,
    id: u32,
    (part, value): (usize, &mut Option<Box<dyn SelectorValue>>),
    cells: &mut Vec<CellRef>,
) -> bool {
    let (slot, now) = (parts.parts.step_slot(part), parts.now);
    let MachineHost { sh, cx, .. } = &mut *parts.host;
    let Some(instance) = slot_in(cx.core.as_deref(), &sh.slots, slot) else {
        sh.state.book.cache.stale_selector(id);
        return false;
    };
    let mut walked = std::mem::take(&mut sh.state.scratch.walked);
    walked.clear();
    // At the point's instant, as an entry runs: a timeline's value is the one there.
    let select = || track::at(now, track::order(), || instance.select(value));
    let (changed, _, expiry) = track::walk_wrote(track::Table::Machine, &mut walked, select);
    if changed.is_some() {
        cells.clear();
        sh.state.rows.close(&walked, cells);
        let listed = readable(cells);
        if listed {
            register_walk(sh, cx, cells, EntryIndex::Selector(id));
        }
        // A key that read a timeline expires with no flip: like one whose reads list no reader, it is computed again
        // at every point.
        if !listed || expiry.instant().is_some() {
            sh.state.book.cache.stale_selector(id);
        }
    }
    sh.state.scratch.walked = walked;
    changed == Some(true)
}

/// An access a master's walk took to its end at once ([`walk_through`]).
pub(crate) struct Walked {
    /// The reply at the chain's end.
    pub(crate) reply: Reply<u32, BusError>,
    /// When the latencies of the steps the access passed end, the latest of them ([`Completion::At`], `None` in it
    /// for a latency that never ends: a clock that stops before its edge); `None` where none paused it.
    pub(crate) paused: Option<Completion>,
}

impl Walked {
    /// The completion of the access whose reply completes by `timing`: the later of its reply's and its latencies'
    /// ends ([`Completion::join`]: a stall repeats the whole access, whatever paused it).
    pub(crate) fn completion(&self, timing: Option<Completion>) -> Option<Completion> {
        let joined = timing
            .zip(self.paused)
            .map(|(reply, paused)| reply.join(paused));
        joined.or(timing).or(self.paused)
    }
}

/// `req` on the list of the master port `on` ([`access_chains_on`]), to its end at once: a walk that a step's latency
/// pauses goes on at once ([`Chains::resume`]), so the steps behind the latency and the target answer now. The
/// latency's end is the master's to take: the debugger's completes at once (`DV4-debug-immediate`), a kept `bus`'s too
/// (`DV4-kept-bus-timing`), and so do the CPU's fetch (`DV4-fetch-latency-dropped`) and the core's own sequences
/// (`DV4-core-sequences`); a data access of a run pauses instead ([`MachineHost::cpu_run_issued`]).
pub(crate) fn walk_through(
    chains: &mut Chains,
    parts: &mut MachineParts<'_, '_>,
    (on, req): (MasterPort, &sim_periph::access::Request<Neutral>),
) -> Walked {
    let mut went = access_chains_on(chains, parts, on, req);
    let mut paused = None;
    let reply = loop {
        match went.into_reply() {
            Ok(reply) => break reply,
            Err(pause) => {
                let end = Completion::At(pause.at());
                paused = Some(paused.map_or(end, |before: Completion| before.join(end)));
                went = chains.resume(parts, pause);
            }
        }
    };
    Walked { reply, paused }
}

/// The Watch behind the place or the call of an access on the list of the master port `on` (memory-access.md
/// "Concepts"): the taps see `old`, the access as its master issued it, with its final answer `response`, at the
/// bytes the port's decode reaches (its output's target, at the address's offset there). An address the decode
/// doesn't hold reaches no bytes.
pub(crate) fn tap_chained(
    topo: &Topology,
    sh: &mut Shared,
    (on, old): (MasterPort, &Request),
    response: Response,
) {
    if !sh.state.watch.armed() {
        return;
    }
    if let Some(lead) = topo.chains.leads.lead_of(on, old.addr()) {
        sh.state.watch.observe(&Seen {
            target: topo.chains.target(lead.target).id(),
            offset: old.addr().wrapping_sub(lead.base),
            request: old,
            response,
        });
    }
}

/// The access `req` at `at` as the taps see it: on the old access types, with the master that issued it.
fn as_issued(req: &sim_periph::access::Request<Neutral>, at: Instant) -> Request {
    let data = (req.kind() == AccessDirection::Write).then_some(req.data());
    let attrs = Attrs::from_neutral(*req.attrs(), req.master().into());
    Request::new(req.addr(), req.size(), data, at, attrs)
}

/// How a plan ends the views of the register image before the core acts ([`System::plan`]).
trait Views {
    /// Before the core acts at its position `b` in `mode`: the views whose expiry is at or before `b` end, and a
    /// step, which may access later than `b`, ends every timed view first ([`views_end`]). A view without an
    /// expiry holds until a cell it read changes.
    fn expire(&mut self, sys: &mut System, mem: &mut dyn GuestMem, b: Instant, mode: RunMode);
    /// The end `target` of a run, or an earlier one where a view expires first ([`System::view_target`]).
    fn target(&self, sys: &System, target: Ticks) -> Ticks;
}

/// No view is timed: nothing ends, and no view shortens a run.
struct Untimed;

impl Views for Untimed {
    #[inline]
    fn expire(&mut self, _: &mut System, _: &mut dyn GuestMem, _: Instant, _: RunMode) {}

    #[inline]
    fn target(&self, _: &System, target: Ticks) -> Ticks {
        target
    }
}

/// A view is timed, the earliest expiry `earliest`: the views end into the guest memory, which gets their kind
/// bytes.
struct Timed {
    earliest: Instant,
}

impl Views for Timed {
    #[inline]
    fn expire(&mut self, sys: &mut System, mem: &mut dyn GuestMem, b: Instant, mode: RunMode) {
        let at = views_end(b, mode);
        if self.earliest <= at {
            sys.sh.state.book.cache.expire_views(at, mem);
        }
    }

    #[inline]
    fn target(&self, sys: &System, target: Ticks) -> Ticks {
        sys.view_target(target)
    }
}

/// The instant up to which the views of the register image end before the core acts at its position `b` in `mode`:
/// `b`, and for a step every timed view (a step may access later than `b`).
fn views_end(b: Instant, mode: RunMode) -> Instant {
    if mode == RunMode::Stepping {
        Instant::MAX
    } else {
        b
    }
}

/// The framework steps of a memory stack as a walk learns them for an access of `master` (a store if `store`) to
/// the bytes `at` (memory-access.md "The walk"): its Reconcile step (pending where a deferred writer other than
/// `master` covers one of them, [`Grants::pending`]) and the Watch, its outermost Observe step ([`Watch::answer`]);
/// what they depend on and hold for goes into `learn`. Whether both pass (the writer's own walk of a grant).
pub(crate) fn memory_walk(
    grants: &Grants,
    watch: &Watch,
    (master, store): (MasterId, bool),
    at: &Span,
    learn: &mut Learn,
) -> bool {
    let pending = grants.pending(master, at, learn);
    let watched = watch.answer(master, store, at, learn);
    !pending && !watched
}

/// The JIT page numbers of the pages wholly in the `size` bytes at `base`; `None` if there is none.
pub(crate) fn whole_pages(base: u32, size: u32) -> Option<Range<u32>> {
    let first = base.div_ceil(1 << PAGE_BITS);
    // The page of the end, `(base + size) >> PAGE_BITS` without leaving 32 bits: the pages of each, and a carry.
    let within = (1 << PAGE_BITS) - 1;
    let end = (base >> PAGE_BITS)
        + (size >> PAGE_BITS)
        + (((base & within) + (size & within)) >> PAGE_BITS);
    let pages = first..end;
    (!pages.is_empty()).then_some(pages)
}

/// The core does not act (off, its clock off, or sleeping without a wakeup): time jumps to the next event.
fn idle(next: Option<Instant>, end: Instant, locked: bool) -> Idle {
    match next {
        Some(t) if t <= end => Idle::Instant(t),
        None if locked => Idle::Done(Exit::Lockup),
        _ => Idle::Done(Exit::TimeReached),
    }
}
