//! The machine builder (machine-description.md "Build", "Access path",
//! "Core clock seam", "Model API seams"): the core with its processor clock, memory regions, `#[model]` parts with
//! their register windows (each placement a [`Site`]), the interconnects' lists, the wires and pin nets the
//! description resolved, and probes; `build()` checks the description, turns the lists into the chains, the core's
//! private part among them (machine-description.md "Access path"), and starts the machine.
//! The generic methods only move typed values into type-erased parts; the checks and the assembly are non-generic
//! ([`Parts`]).

pub(crate) mod cycle;

use std::collections::BTreeMap;
use std::fmt;
use std::iter;
use std::marker::PhantomData;
use std::ops::Range;
use std::sync::Arc;

use sim_engine::{CodeHooks, EngineConfig, RegionKind};
use sim_periph::model::{Description, ModelDef, ModelInput, PinDrive, PortIndex, ReactionSource};
use sim_periph::{
    Anchored, Clock, CoreInstance, Cpu, Instance, Instant, PolicyLayer, PortList, Resolve, SlotId,
    instance_of,
};
use sim_types::track::Row;
use sim_types::{Addr, BitSet, Probe};

use crate::cache::{ImageEntries, ImageOff, MappedSite, takes_kinds};
use crate::cells::Rows;
use cycle::cycle;

use crate::cpu_clock::CpuClock;
use crate::error::BuildError;
use crate::executor::{EngineExecutor, Executor};
use crate::grants::Grants;
use crate::host::{Agenda, MachineHosts, Timing};
use crate::interconnect::Paths;
use crate::machine::{Machine, MachineNames, PartSlots};
use crate::path::{self, Chains, Resolved, Stepped, Targeted};
use crate::pins::{ModelPinEnds, PinSet, Pins};
use crate::recorder::{Counts, Recorder};
use crate::system::{Book, PortRule, Routes, Scratch, Shared, State, System, Topology};
use crate::target::Region;
use crate::warnings::{DEFAULT_LIMIT, WarningLog};
use crate::watch::Watch;
use crate::wire::{ClockSink, End, ModelNet};
use sim_periph::describe::{PartId, WireStep};

/// A part in a machine: its slot, typed by the description of its `#[model]` part (a read-only
/// inspection seam for tests, until the rewrite of the caches replaces it with the descriptions' handles and
/// `Harness::inspect`).
#[doc(hidden)]
pub struct Handle<D: Description> {
    slot: SlotId,
    described: PhantomData<fn() -> D>,
}

impl<D: Description> fmt::Debug for Handle<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handle").field("slot", &self.slot).finish()
    }
}

impl<D: Description> Handle<D> {
    /// The handle of the part in `slot`.
    pub(crate) const fn new(slot: SlotId) -> Self {
        Self {
            slot,
            described: PhantomData,
        }
    }

    /// The model's slot (`SlotId` 0 is the core).
    #[must_use]
    pub const fn slot(&self) -> SlotId {
        self.slot
    }
}

impl<D: Description> Clone for Handle<D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<D: Description> Copy for Handle<D> {}

/// A probe plugged into a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProbeId(pub(crate) usize);

/// A memory region: RAM or flash of `size` bytes (a multiple of 4 KiB); in a harness, test memory of any multiple of 4
/// bytes (`HarnessBuilder::at`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    kind: RegionKind,
    size: u32,
}

impl Memory {
    /// Read/write memory of `size` bytes, as [`Memory::ram`] makes it: the name a harness test gives the memory it
    /// places for its transfers, where the harness records every access it serves
    /// ([`Harness::accesses`](crate::Harness::accesses)).
    #[must_use]
    pub const fn new(size: u32) -> Self {
        Self::ram(size)
    }

    /// Read/write memory of `size` bytes: a machine's RAM, or a harness's test memory ([`Memory::new`]).
    #[must_use]
    pub const fn ram(size: u32) -> Self {
        Self {
            kind: RegionKind::Ram,
            size,
        }
    }

    /// Flash: the guest reads and executes it; guest stores fault (the host writes it,
    /// [`Machine::write_memory`]).
    #[must_use]
    pub const fn flash(size: u32) -> Self {
        Self {
            kind: RegionKind::Rom,
            size,
        }
    }

    /// Its size in bytes.
    pub(crate) const fn size(self) -> u32 {
        self.size
    }
}

/// The core's executor, created at build with the JIT options and the recorder's code hooks.
type Launch = Box<dyn FnOnce(EngineConfig, Arc<dyn CodeHooks>) -> Box<dyn Executor>>;

/// Describes a machine: one core, memories, models, wires and probes.
#[derive(Default)]
pub(crate) struct MachineBuilder {
    launch: Option<Launch>,
    /// A `#[model(core)]` core runs in the executor of a core bench, not the JIT's ([`MachineBuilder::bench`]).
    bench: bool,
    parts: Parts,
    /// The slot of each `#[model]` part by its id ([`MachineBuilder::part_slots`]).
    part_slots: PartSlots,
    /// The interconnects' lists ([`MachineBuilder::paths`]).
    paths: Paths,
    /// The targets of the chains that a memory is, by its part ([`MachineBuilder::memory`]).
    memories: Vec<(PartId, Targeted)>,
    /// Per `#[model]` slot, its window as a target of the chains if a placement gives it one, and how a step of its
    /// middleware runs on it, and whether its model is a selector ([`MachineBuilder::model`]).
    models: Vec<(u32, Option<Targeted>, Stepped, bool)>,
    /// The port rule of the core: a `#[model(core)]` core's ([`MachineBuilder::add_model_core`]), or a harness's test
    /// core's ([`MachineBuilder::add_test_core`]).
    port_rule: Option<PortRule>,
    /// The core's private part where the core has registers, which the CPU's accesses on no port of the core reach
    /// ([`Paths::private_part`]).
    private: Option<PrivatePart>,
}

/// The private part of a `#[model(core)]` core with registers: the core's part, its description type, its register
/// window, and the index of its private port ([`private_port`]).
#[derive(Debug)]
struct PrivatePart {
    part: PartId,
    kind: &'static str,
    window: Range<u32>,
    port: usize,
}

/// The index of the private port of the core `M`: the one after its declared ports, so no port of the core has it.
const fn private_port<M: Cpu>() -> usize {
    <M::Port as PortIndex>::COUNT
}

/// The port rule of the core `M` (`Cpu::port_of`), by its ports' indices: an address on no port of the core takes its
/// private port ([`private_port`]).
fn port_rule<M: Cpu>(addr: u32) -> usize {
    M::port_of(addr).map_or(private_port::<M>(), PortIndex::index)
}

/// The port rule of a harness's test core: every address on its first port, `TestPort::P0`, which the debugger takes
/// as the core's (the test core has no private part).
pub(crate) const fn test_port_rule(_: u32) -> usize {
    0
}

impl fmt::Debug for MachineBuilder {
    /// The names of the slots added so far; the rest of the description is type-erased.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MachineBuilder")
            .field("slots", &self.parts.names)
            .finish_non_exhaustive()
    }
}

/// The model name of a test core (`sim_periph::__private::TestCore`), which its slot also lists as.
const TEST_CORE: &str = "TestCore";

impl MachineBuilder {
    /// An empty description.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Adds the `#[model(core)]` core `name` of the description type `kind` (slot 0, its window at [`Cpu::WINDOW`]
    /// if it has registers, run by an [`EngineExecutor`], or by a core bench's idle executor in a bench build,
    /// [`MachineBuilder::bench`]); its processor clock is the clock its input
    /// `processor_clock` holds. Its slot.
    pub(crate) fn add_model_core<M: ModelDef + Cpu + Send>(
        &mut self,
        (name, kind, part): (String, &'static str, PartId),
        core: M,
        processor_clock: ModelInput<M, Anchored<Clock>>,
    ) -> SlotId {
        self.port_rule = Some(port_rule::<M>);
        let core = CoreInstance::of_model(Row::FIRST, core);
        let (base, size) = M::WINDOW;
        let private = M::REGISTERS.map(|_| {
            let accepts = <M::Description as Description>::DEFERRED_WRITES;
            let window = path::window(0, PolicyLayer::of_model::<M>(), accepts);
            (window, path::stepped::<M>(0), M::SELECTOR.is_some())
        });
        let at = PrivatePart {
            part,
            kind,
            window: base..base + size,
            port: private_port::<M>(),
        };
        self.private_part(at, private);
        let window = M::REGISTERS.map(|table| Placed {
            sites: vec![Site { base }],
            size,
            extent: table.extent,
        });
        let before = M::PORTS
            .inputs
            .iter()
            .take(usize::from(processor_clock.input));
        let clock = before.map(|def| def.count).sum::<usize>() + processor_clock.index;
        let none = PortList::new(&[]);
        self.parts.core(
            (name, kind),
            (none, takes_part_in_clock_commit::<M>()),
            (0, clock),
            window,
        );
        if self.bench {
            self.launch = Some(Box::new(move |config, hooks| {
                let core = crate::core_bench::BenchCore::new(core);
                Box::new(crate::harness::IdleExecutor::new(core, config, hooks))
                    as Box<dyn Executor>
            }));
        } else {
            self.launch(core);
        }
        SlotId::from(Row::FIRST)
    }

    /// The core's private part `at` where the core has registers (`private`: its window as a target of the chains, how
    /// a step of its middleware runs on it, and whether its model is a selector); a core without registers has none.
    fn private_part(&mut self, at: PrivatePart, private: Option<(Targeted, Stepped, bool)>) {
        if let Some((window, stepped, selects)) = private {
            self.models.push((0, Some(window), stepped, selects));
            self.private = Some(at);
        }
    }

    /// The `#[model(core)]` core runs in the executor of a core bench (`crate::core_bench`), which runs no code: the
    /// bench calls the core itself.
    pub(crate) const fn bench(&mut self) {
        self.bench = true;
    }

    /// Adds the slot `name` of the test core that records the outputs of a core bench's core
    /// (`sim_periph::__private::TestCore`, outside slot 0); its slot.
    pub(crate) fn add_recorders(&mut self, name: String) -> usize {
        let none = PortList::new(&[]);
        let pending = Pending {
            make: Box::new(|_| Box::new(sim_periph::__private::TestCore::new())),
        };
        self.parts
            .add((name, TEST_CORE), Vec::new(), pending, (none, false, None));
        self.parts.slots.len()
    }

    /// The core's executor: an [`EngineExecutor`] of `core`, made when the machine is built.
    fn launch<C: Cpu + ModelDef>(&mut self, core: CoreInstance<C>) {
        self.launch = Some(Box::new(move |config, hooks| {
            Box::new(EngineExecutor::new(core, config, hooks)) as Box<dyn Executor>
        }));
    }

    /// Adds the test core `name` of a harness (slot 0, `sim_machine::Harness`): no ports, no window, no processor
    /// clock, run by an idle executor ([`crate::harness::TestExecutor`]) whose run loop jumps from one event to the
    /// next.
    pub(crate) fn add_test_core(&mut self, name: String) {
        self.port_rule = Some(test_port_rule);
        self.parts.cores += 1;
        self.parts.names[0] = name;
        self.parts.kinds[0] = TEST_CORE;
        self.launch = Some(Box::new(|config, hooks| {
            let core = crate::harness::HarnessCore::new();
            Box::new(crate::harness::TestExecutor::new(core, config, hooks)) as Box<dyn Executor>
        }));
    }

    /// Adds memory `name` of part `part` at `base`, a target of the chains.
    pub(crate) fn memory(&mut self, (name, part): (&str, PartId), base: Addr, memory: Memory) {
        self.memories
            .push((part, path::memory(base.get(), memory.kind)));
        self.parts.memory(name, base.get(), memory);
    }

    /// The interconnects' lists, which the build turns into the chains.
    pub(crate) fn paths(&mut self, paths: Paths) {
        self.paths = paths;
    }

    /// The slot of each `#[model]` part by its id, which the machine finds a description handle's part by
    /// ([`Machine::port`]).
    pub(crate) fn part_slots(&mut self, slots: PartSlots) {
        self.part_slots = slots;
    }

    /// The inputs of `#[model]` parts that no wire drives (part name, input name) and their master ports that no
    /// interconnect attaches (part name, port name; [`Machine::unconnected`]).
    pub(crate) fn unconnected_inputs(&mut self, open: Vec<(String, &'static str)>) {
        self.parts.open_inputs = open;
    }

    /// Adds the slot `name` of the `#[model]` model `model` of the description type `kind` (its
    /// instance monomorphized with the machine's host family), with its register window where `window` places one
    /// and its output ports, which name its outputs in a profile
    /// ([`ModelDef::OUTPUT_PORTS`]); its slot.
    pub(crate) fn model<M: ModelDef + Send>(
        &mut self,
        (name, kind): (String, &'static str),
        mut model: M,
        window: Option<ModelWindow>,
    ) -> SlotId {
        let slot = crate::slot_id(self.parts.slots.len() + 1);
        self.parts
            .writers
            .extend(model.deferral().is_some().then_some(slot));
        let registers = M::REGISTERS
            .map(|table| (table.descs)(&model))
            .unwrap_or_default()
            .iter()
            .map(|d| d.name)
            .collect();
        let pending = Pending {
            make: Box::new(move |row| instance_of::<M, MachineHosts>(row, model)),
        };
        let window = window.map(|w| Placed {
            sites: w.sites,
            size: w.size,
            extent: w.extent,
        });
        let s = slot.index() as usize;
        let accepts = <M::Description as Description>::DEFERRED_WRITES;
        let policy = PolicyLayer::of_model::<M>();
        let target = (window.as_ref()).map(|_| path::window(s, policy, accepts));
        self.models.push((
            slot.index(),
            target,
            path::stepped::<M>(s),
            M::SELECTOR.is_some(),
        ));
        self.parts.add(
            (name, kind),
            registers,
            pending,
            (M::OUTPUT_PORTS, takes_part_in_clock_commit::<M>(), window),
        );
        slot
    }

    /// Adds the net of a `#[model]` wire from output port `from` (its slot and flat port) to input `to` (its slot
    /// and flat input port) with its delivery step; the description's build checked its drivers.
    pub(crate) fn model_net(&mut self, (from, to): (End, End), step: Box<dyn WireStep>) {
        let net = ModelNet {
            step,
            ends: (from.0, to.0),
            input: to.1,
        };
        self.parts.models.push((from, net));
    }

    /// Wires the clock output `source` (its slot and flat output port) of a `#[model]` part to the clock input
    /// `sink` of a `#[model]` part, on the clock net `source` drives (the description's build checked its drivers).
    pub(crate) fn model_clock(&mut self, source: End, sink: ClockSink) {
        self.parts.clocks.push((source, sink));
    }

    /// A pin port of the `#[model]` part in slot `slot` on a wire of drive `K`: a party's drive step and level
    /// input, or an observer's level input; its node for [`MachineBuilder::pin_join`].
    pub(crate) fn pin_model<K: PinDrive>(&mut self, slot: usize, ends: ModelPinEnds<K>) -> usize {
        self.parts.pins.model_port(slot, ends)
    }

    /// An explicit pin net `name` with the constant contributions `pulls`; its node.
    pub(crate) fn pin_net<K: Resolve>(&mut self, name: &str, pulls: Vec<K>) -> usize {
        self.parts.pins.net(name, pulls)
    }

    /// A host pin `name` of kind `K` (driven through the machine API); its node.
    pub(crate) fn pin_host<K: Resolve>(&mut self, name: &str) -> usize {
        self.parts.pins.host::<K>(name)
    }

    /// Pin nodes `a` and `b` are in one net (at most one explicit net per net, a build error otherwise).
    pub(crate) fn pin_join(&mut self, a: usize, b: usize) {
        self.parts.pins.join(a, b);
    }

    /// Plugs in `probe` (asked in attach order).
    pub(crate) fn boxed_probe(&mut self, probe: Box<dyn Probe>) -> ProbeId {
        self.parts.probes.push(probe);
        ProbeId(self.parts.probes.len() - 1)
    }

    /// The JIT's options (block size, specialization, debug checks).
    pub(crate) fn jit(&mut self, config: EngineConfig) {
        self.parts.jit = config;
    }

    /// How many model warnings the machine keeps until the host takes them ([`Machine::take_warnings`]); the
    /// first `limit` are kept, the later ones are only counted, so a host that never takes them cannot make the
    /// log grow without bound. The default is 10 000; 0 keeps none.
    pub(crate) fn warning_limit(&mut self, limit: usize) {
        self.parts.warning_limit = limit;
    }

    /// What the machine records for its whole life (profiling.md "Choosing the instantiation").
    pub(crate) fn recorder(&mut self, recorder: Recorder) {
        self.parts.recorder = recorder;
    }

    /// The kinds the register image does not serve (an inspection seam of the differential tests).
    pub(crate) fn image_off(&mut self, off: ImageOff) {
        self.parts.image_off = off;
    }

    /// The reference configuration: catch-ups make their beats one by one ([`crate::BuildOptions::per_beat`]).
    pub(crate) fn per_beat(&mut self, per_beat: bool) {
        self.parts.per_beat = per_beat;
    }

    /// Checks the description and starts the machine: every model's first instant at time zero, then the
    /// probes get `Attached`. The core's reset sequence runs at the first step of the first run.
    ///
    /// # Errors
    /// The first problem of the description ([`BuildError`]).
    pub(crate) fn build(mut self) -> Result<Machine, BuildError> {
        if let Some(PrivatePart {
            part,
            kind,
            window,
            port,
        }) = self.private.take()
        {
            let name = &self.parts.names[0];
            self.paths.private_part((part, kind, name), (window, port));
        }
        let (launch, port_rule) =
            (self.launch.zip(self.port_rule)).ok_or(BuildError::MissingCore)?;
        let jit = self.parts.jit;
        let (counts, hooks, translations) = self.parts.recorder.start();
        let mut exec = launch(jit, hooks);
        let (mut sys, names, unconnected) = self.parts.assemble(&mut *exec, (counts, port_rule))?;
        let resolved = resolve(self.part_slots.clone(), self.memories, self.models);
        let (chains, leads) = Chains::new(&self.paths, &resolved)?;
        let regions: Vec<_> = (exec.regions().into_iter())
            .map(|(base, size, _)| (base, size))
            .collect();
        sys.set_chains((chains, resolved.into_parts(leads)), &regions);
        let parts = (names, unconnected, self.part_slots);
        Machine::new(exec, sys, parts, (jit, translations))
    }
}

/// What the chains resolve the parts of the interconnects' lists by: the slot of each `#[model]` part (`slots`),
/// the memories, and per model slot its window and its step part, each by the part of its slot.
fn resolve(
    slots: PartSlots,
    memories: Vec<(PartId, Targeted)>,
    models: Vec<(u32, Option<Targeted>, Stepped, bool)>,
) -> Resolved {
    let by_part = models
        .into_iter()
        .filter_map(|(slot, window, step, selects)| {
            let part = slots.iter().find(|(_, s)| *s == slot);
            part.map(|(p, _)| (*p, window, step, selects))
        });
    let (mut targets, mut steps, mut selectors) = (memories, Vec::new(), Vec::new());
    for (part, window, step, selects) in by_part {
        targets.extend(window.map(|w| (part, w)));
        selectors.extend(selects.then_some(part));
        steps.push((part, step));
    }
    Resolved {
        slots,
        steps,
        targets,
        selectors,
    }
}

/// Whether the slot of a `#[model]` model `M` takes part in the commit of clocks: it has `#[continuous]` methods or
/// `#[on(timeline)]` triggers, which the commit schedules (time.md "Triggers on timelines").
fn takes_part_in_clock_commit<M: ModelDef>() -> bool {
    M::CONTINUOUS != 0 || (M::PORTS.reactions.iter()).any(|r| r.source == ReactionSource::Timeline)
}

/// A placement of a window: its base, the start of an interconnect output that leads to it.
#[derive(Clone, Debug)]
pub(crate) struct Site {
    /// The base address.
    pub base: u32,
}

/// The register window of a `#[model]` part as its description places it: the window, then its aliases, its size,
/// and the end of the model's register list.
#[derive(Debug)]
pub(crate) struct ModelWindow {
    pub(crate) sites: Vec<Site>,
    pub(crate) size: u32,
    pub(crate) extent: u32,
}

/// A window as described.
#[derive(Debug)]
struct Placed {
    /// Its placements: the window, then its aliases.
    sites: Vec<Site>,
    size: u32,
    extent: u32,
}

impl Placed {
    /// The bases of its placements: the window, then its aliases.
    fn bases(&self) -> impl Iterator<Item = u32> + '_ {
        self.sites.iter().map(|s| s.base)
    }
}

/// A slot's model, made an instance once the build's check gave the slot its row ([`Parts::assemble`]).
struct Pending {
    make: Box<dyn FnOnce(Row) -> Box<dyn Instance<MachineHosts>>>,
}

/// The type-erased description.
pub(crate) struct Parts {
    cores: usize,
    names: Vec<String>,
    /// Per slot, the type its part lists as ([`crate::PartInfo::model`]): the description of a `#[model]` part or
    /// core, `TestCore` for a harness's test core and its recorders.
    kinds: Vec<&'static str>,
    /// Per slot, the names of its registers by storage index (slot 0: none).
    registers: Vec<Vec<&'static str>>,
    /// Per slot, its output ports, which name the outputs of a profile (slot 0: the core).
    outputs: Vec<PortList>,
    /// Per slot, whether its model takes part in the commit of clocks: it has `#[continuous]` methods or timelines
    /// (`CONTINUOUS + TIMELINES != 0`, recorded where the type is known; slot 0: the core; timelines.md "One source
    /// per clock").
    in_clock_commit: Vec<bool>,
    slots: Vec<Pending>,
    windows: Vec<(usize, Placed)>,
    /// The memories: each its name and its region.
    regions: Vec<(String, Region)>,
    /// The slots of the deferred writers (models with a `Deferral` field, machine-description.md "Deferred writers").
    writers: Vec<SlotId>,
    /// The nets of `#[model]` wires with the output they leave.
    models: Vec<(End, ModelNet)>,
    /// The pin ports and nets.
    pins: PinSet,
    clocks: Vec<(End, ClockSink)>,
    /// The core's processor clock input.
    cpu_clock: Option<End>,
    probes: Vec<Box<dyn Probe>>,
    jit: EngineConfig,
    /// How many model warnings the machine keeps until the host takes them ([`MachineBuilder::warning_limit`]).
    warning_limit: usize,
    /// What the machine records ([`MachineBuilder::recorder`]).
    recorder: Recorder,
    /// The reference configuration ([`MachineBuilder::per_beat`]).
    per_beat: bool,
    /// The kinds the register image does not serve ([`MachineBuilder::image_off`]).
    image_off: ImageOff,
    /// The inputs of `#[model]` parts that no wire drives and their unattached master ports (part name, input or port
    /// name), in part order.
    open_inputs: Vec<(String, &'static str)>,
}

/// The assembled system, the names of the slots and their registers and the undriven inputs.
type Assembled = (System, MachineNames, Vec<(String, &'static str)>);

/// The routes of every output, by slot and port: its wires, its pin drives, the clock net it drives.
struct Fanout(Routes);

/// Element `i` of `v`, which grows with `fill` to hold it.
fn at<T>(v: &mut Vec<T>, i: usize, fill: impl FnMut() -> T) -> &mut T {
    if v.len() <= i {
        v.resize_with(i + 1, fill);
    }
    &mut v[i]
}

impl Fanout {
    fn new(slots: usize) -> Self {
        let mut routes = Routes::default();
        routes.drivers.resize_with(slots, Vec::new);
        routes.models.resize_with(slots, Vec::new);
        routes.drives.resize_with(slots, Vec::new);
        Self(routes)
    }

    fn driver(&mut self, (slot, port): End, net: usize) {
        *at(&mut self.0.drivers[slot], port, || None) = Some(net);
    }
}

/// The clock nets being assembled: one per driving output.
#[derive(Default)]
struct ClockNets {
    by_source: BTreeMap<End, usize>,
    /// The receivers of each net.
    sinks: Vec<Vec<ClockSink>>,
}

impl ClockNets {
    /// The net the output `end` drives; a new source gets a new net and its route.
    fn drive(&mut self, end: End, fanout: &mut Fanout) -> usize {
        if let Some(&net) = self.by_source.get(&end) {
            return net;
        }
        let net = self.sinks.len();
        self.by_source.insert(end, net);
        self.sinks.push(Vec::new());
        fanout.driver(end, net);
        net
    }
}

impl Default for Parts {
    /// No core yet: slot 0 is reserved for it.
    fn default() -> Self {
        Self {
            cores: 0,
            names: vec![String::new()],
            kinds: vec![""],
            registers: vec![Vec::new()],
            outputs: vec![PortList::new(&[])],
            in_clock_commit: vec![false],
            slots: Vec::new(),
            windows: Vec::new(),
            regions: Vec::new(),
            writers: Vec::new(),
            models: Vec::new(),
            pins: PinSet::default(),
            clocks: Vec::new(),
            cpu_clock: None,
            probes: Vec::new(),
            jit: EngineConfig::default(),
            warning_limit: DEFAULT_LIMIT,
            recorder: Recorder::off(),
            per_beat: false,
            image_off: ImageOff::default(),
            open_inputs: Vec::new(),
        }
    }
}

impl Parts {
    fn memory(&mut self, name: &str, base: u32, memory: Memory) {
        let region = Region {
            base,
            size: memory.size,
            kind: memory.kind,
        };
        self.regions.push((name.to_owned(), region));
    }

    /// The core `name` in slot 0 with its output ports, whether it takes part in the commit of clocks, its processor
    /// clock input and its window (if it has registers).
    fn core(
        &mut self,
        (name, kind): (String, &'static str),
        model: (PortList, bool),
        clock: End,
        window: Option<Placed>,
    ) {
        self.cores += 1;
        self.names[0] = name;
        self.kinds[0] = kind;
        (self.outputs[0], self.in_clock_commit[0]) = model;
        self.cpu_clock = Some(clock);
        self.windows.extend(window.map(|w| (0, w)));
    }

    /// Slot `name` with its output ports, whether its model takes part in the commit of clocks, and its window (if
    /// mapped).
    fn add(
        &mut self,
        (name, kind): (String, &'static str),
        registers: Vec<&'static str>,
        slot: Pending,
        (outputs, in_clock_commit, window): (PortList, bool, Option<Placed>),
    ) {
        let s = self.names.len();
        self.names.push(name);
        self.kinds.push(kind);
        self.registers.push(registers);
        self.outputs.push(outputs);
        self.in_clock_commit.push(in_clock_commit);
        self.slots.push(slot);
        self.windows.extend(window.map(|w| (s, w)));
    }

    /// Checks the description and assembles the system; adds the memory regions to the executor's guest memory;
    /// fixes the consumed outputs of every slot.
    fn assemble(
        mut self,
        exec: &mut dyn Executor,
        (counts, port_rule): (Counts, PortRule),
    ) -> Result<Assembled, BuildError> {
        self.check()?;
        let mut slots = self.instances();
        for (name, r) in &self.regions {
            exec.add_region(r.base, r.size, r.kind)
                .map_err(|e| BuildError::Region(name.clone(), e))?;
        }
        let sites = self.add_images(exec, &slots);
        let mut nets = ClockNets::default();
        let (fanout, pins) = self.wire(&mut nets);
        let n = self.names.len();
        let unconnected = self.unconnected();
        let (core, _, _) = exec.parts();
        let timing = Timing {
            now: Instant::ZERO,
            order: 0,
            cpu: CpuClock::new(self.cpu_clock.unwrap_or_default()),
        };
        let hosts = usize::from(pins.has_hosts());
        let agenda = Agenda::new(n + self.probes.len() + hosts);
        let routes = Routes {
            sinks: nets.sinks,
            ..fanout.0
        };
        let rows = Rows::of(&mut *core, &mut slots);
        let instances = iter::once(core).chain(slots.iter_mut().map(|slot| &mut **slot));
        for (s, instance) in instances.enumerate() {
            instance.consume(&mut |port| routes.consumed(s, port));
        }
        let mut book = Book::new(agenda, n);
        book.cache.counts = counts.clone();
        book.cache.images = ImageEntries::new(sites, self.image_off);
        book.in_clock_commit = BitSet::from_fn(n, |s| self.in_clock_commit[s]);
        let sh = Shared {
            state: State {
                timing,
                book,
                counts,
                grants: Grants::default().with_writers(self.writers),
                watch: Watch::default(),
                scratch: Scratch::new(),
                rows,
            },
            slots: slots.into_iter().map(Some).collect(),
            warnings: WarningLog::new(self.warning_limit),
            pins,
        };
        let topo = Topology::new(port_rule).per_beat(self.per_beat);
        let sys = System::new(topo, sh, (routes, self.probes), self.recorder.kind());
        let names = MachineNames::new((self.names, self.kinds), self.registers, &self.outputs);
        Ok((sys, names, unconnected))
    }

    /// The instances of the slots after the check, each in the row of its slot: slot `i + 1` the row after slot
    /// `i`'s. The check refused more slots than [`Row::LAST`], so the rows from 1 give every slot its own.
    fn instances(&mut self) -> Vec<Box<dyn Instance<MachineHosts>>> {
        let slots = std::mem::take(&mut self.slots);
        (Row::all().skip(1).zip(slots))
            .map(|(row, slot)| (slot.make)(row))
            .collect()
    }

    /// The first problem of the description.
    fn check(&self) -> Result<(), BuildError> {
        if self.cores > 1 {
            return Err(BuildError::DuplicateCore);
        }
        let max = Row::LAST as usize;
        if self.slots.len() > max {
            return Err(BuildError::TooManyPeripherals {
                count: self.slots.len(),
                max,
            });
        }
        self.check_windows()?;
        self.check_overlaps()?;
        self.pins.check()?;
        self.check_cycles()
    }

    /// The clock nets alone form no cycle between slots, a slot wired to itself included: the cycle search of the
    /// start and of the run never cuts a clock net (`crate::cycles`), so this check refuses such a cycle, and that
    /// search checks the other derivations inside an instant, through polled inputs, once the inputs have joined
    /// (model.md "The order of actions in one instant").
    fn check_cycles(&self) -> Result<(), BuildError> {
        let mut next = vec![Vec::new(); self.names.len()];
        for (source, sink) in &self.clocks {
            next[source.0].push(sink.end().0);
        }
        match cycle(&next) {
            Some(cycle) => Err(BuildError::DerivationCycle {
                slots: cycle.into_iter().map(|s| self.names[s].clone()).collect(),
            }),
            None => Ok(()),
        }
    }

    fn check_windows(&self) -> Result<(), BuildError> {
        for (s, w) in &self.windows {
            let name = &self.names[*s];
            if w.size == 0 || w.bases().any(|base| base.checked_add(w.size - 1).is_none()) {
                return Err(BuildError::Placement(name.clone()));
            }
            if w.extent > w.size {
                return Err(BuildError::Extent {
                    name: name.clone(),
                    extent: w.extent,
                    size: w.size,
                });
            }
        }
        Ok(())
    }

    fn check_overlaps(&self) -> Result<(), BuildError> {
        let regions = self
            .regions
            .iter()
            .map(|(name, r)| (name.as_str(), r.base, r.size));
        let windows = self.windows.iter().flat_map(|(s, w)| {
            let name = self.names[*s].as_str();
            w.bases().map(move |base| (name, base, w.size))
        });
        let ranges: Vec<(&str, u32, u64)> = regions
            .chain(windows)
            .map(|(name, base, size)| (name, base, u64::from(base) + u64::from(size)))
            .collect();
        for (i, a) in ranges.iter().enumerate() {
            let overlaps = |b: &&(&str, u32, u64)| u64::from(a.1) < b.2 && u64::from(b.1) < a.2;
            if let Some(b) = ranges[i + 1..].iter().find(overlaps) {
                return Err(BuildError::Overlap {
                    first: a.0.to_owned(),
                    second: b.0.to_owned(),
                    at: a.1.max(b.1),
                });
            }
        }
        Ok(())
    }

    /// The routes of every output (`#[model]` wires, pin drives; a clock output to its clock net), the receivers of
    /// each clock net, and the pin nets.
    fn wire(&mut self, nets: &mut ClockNets) -> (Fanout, Pins) {
        let mut fanout = Fanout::new(self.names.len());
        for ((slot, port), net) in std::mem::take(&mut self.models) {
            at(&mut fanout.0.models[slot], port, Vec::new).push(net);
        }
        let pins = std::mem::take(&mut self.pins).build(&self.names, &mut |(slot, port), drive| {
            at(&mut fanout.0.drives[slot], port, Vec::new).push(drive);
        });
        for (source, sink) in std::mem::take(&mut self.clocks) {
            let net = nets.drive(source, &mut fanout);
            nets.sinks[net].push(sink);
        }
        (fanout, pins)
    }

    /// Maps the image of each peripheral's register block at every site of its window, the window and its
    /// aliases, one mapping each (with kinds of its own). The core's window (slot 0) gets none: every access to it
    /// keeps its call path. Neither does a block whose layout allows no kind on any register (a Default Stub's,
    /// every register `unmodeled`): no word of it could take one. The sites mapped, a deferred writer's marked (its
    /// words get no kind).
    fn add_images(
        &self,
        exec: &mut dyn Executor,
        slots: &[Box<dyn Instance<MachineHosts>>],
    ) -> Vec<MappedSite> {
        let mut sites = Vec::new();
        for (s, w) in &self.windows {
            let Some(instance) = s.checked_sub(1).map(|i| &slots[i]) else {
                continue;
            };
            let image = instance.window_image();
            let Some((image, layout)) = image.filter(|(_, layout)| takes_kinds(layout)) else {
                continue;
            };
            let deferred = (self.writers.iter()).any(|writer| writer.index() as usize == *s);
            for site in &w.sites {
                sites.push(MappedSite {
                    base: site.base,
                    mapping: exec.add_image(site.base, Arc::clone(&image), layout.clone()),
                    layout: layout.clone(),
                    owner: *s,
                    deferred,
                });
            }
        }
        sites
    }

    /// The inputs of `#[model]` parts no wire drives (they keep their reset value) and their master ports no
    /// interconnect attaches: `(part, input or port)`, in slot order.
    fn unconnected(&self) -> Vec<(String, &'static str)> {
        let by_slot = (self.names.iter())
            .flat_map(|slot| (self.open_inputs.iter()).filter(move |(name, _)| name == slot));
        by_slot.cloned().collect()
    }
}
