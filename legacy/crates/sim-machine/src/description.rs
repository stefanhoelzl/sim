//! Machine descriptions (machine-description.md "Concepts", "Describe"): what exists and how it is connected, used
//! once by [`Machine::build`] and dropped afterwards. Components are cheap handles (`Rc` inside), so a composite's
//! constructor creates its parts as locals, wires them and moves them into its fields:
//! - parts: the description of a `#[model]` model, the core (the description of a `#[model(core)]` model, which the
//!   build puts in slot 0 with the executor that runs it), a memory ([`MemoryBlock`]), an interconnect
//!   ([`BusMatrix`], [`Bus`]: its inputs and outputs, the build's lists of [`crate::interconnect`]) and a host pin
//!   ([`HostPin`]);
//! - composites: structs whose fields are components, `#[derive(Composite)]` (their [`Component`] impl visits
//!   the fields in order);
//! - connections: `out.to(input)` between the port handles of `#[model]` parts, `pin.to(&net)` for pin nets,
//!   `matrix.input(cpu.port(..))` for a master port, and `matrix.output(range).to(&part)` for a placement (a
//!   further output is an alias);
//!
//! What a machine is built with besides its description (JIT options, probes, the warning limit) are
//! [`BuildOptions`] ([`Machine::build_with`]).
//!
//! `build` flattens the description depth-first: each part is named by the field path (`soc.usart1`) and gets
//! its slot in field order (the core: slot 0). Every part has exactly one parent, and every component a part is
//! connected with is a part of the description too (build errors); a description is built once. Then it drives
//! the machine builder: the parts, the interconnects' lists,
//! the connections; the builder checks and assembles the machine. Connections hold their far end
//! weakly, so wired parts form no reference cycles and a component dropped instead of moved into a composite
//! shows as unreachable.
use std::any::{TypeId, type_name};
use std::cell::RefCell;
use std::fmt;
use std::ops::Range;
use std::rc::{Rc, Weak};

use sim_engine::{EngineConfig, ImageKind};
use sim_periph::access::MemorySystem;
use sim_types::{Addr, Probe};

use crate::builder::{MachineBuilder, Memory, ModelWindow, ProbeId, Site};
use crate::cache::ImageOff;
use crate::error::BuildError;
use crate::interconnect::{self, Bus, BusMatrix};
use crate::machine::Machine;
use crate::recorder::Recorder;
use crate::warnings::DEFAULT_LIMIT;

mod pins;

pub use pins::{HostPin, PinNet};
mod flatten;
mod test_core;
mod wiring;
pub use test_core::TestPort;
pub(crate) use test_core::{TestCorePart, Wired};

pub use flatten::{Component, Flatten, Register};
use sim_periph::describe;
use sim_periph::model::ModelDef;

/// What a machine is built with besides its description: the JIT options, the probes (asked in attach order)
/// and how many model warnings it keeps.
pub struct BuildOptions {
    jit: EngineConfig,
    probes: Vec<Box<dyn Probe>>,
    warning_limit: usize,
    recorder: Recorder,
    image_off: ImageOff,
    per_beat: bool,
}

impl fmt::Debug for BuildOptions {
    /// The JIT options and the warning limit; the probes are trait objects, only their number shows.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BuildOptions")
            .field("jit", &self.jit)
            .field("probes", &self.probes.len())
            .field("warning_limit", &self.warning_limit)
            .field("recorder", &self.recorder)
            .field("image_off", &self.image_off)
            .field("per_beat", &self.per_beat)
            .finish()
    }
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            jit: EngineConfig::default(),
            probes: Vec::new(),
            warning_limit: DEFAULT_LIMIT,
            recorder: Recorder::off(),
            image_off: ImageOff::default(),
            per_beat: false,
        }
    }
}

impl BuildOptions {
    /// The default options: default JIT options, no probe, 10 000 warnings kept, nothing recorded.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The JIT's options (execution mode, block size, specialization, chaining,
    /// loop regions: [`EngineConfig`]).
    pub fn jit(&mut self, config: EngineConfig) {
        self.jit = config;
    }

    /// Plugs in `probe` after the probes before it (probes are asked in attach order); its id for
    /// [`Machine::probe`].
    pub fn probe(&mut self, probe: impl Probe) -> ProbeId {
        self.probes.push(Box::new(probe));
        ProbeId(self.probes.len() - 1)
    }

    /// How many model warnings the machine keeps until the host takes them ([`Machine::take_warnings`]); the
    /// first `limit` are kept, the later ones are only counted. The default is 10 000; 0 keeps none.
    pub fn warning_limit(&mut self, limit: usize) {
        self.warning_limit = limit;
    }

    /// What the machine records, for its whole life from its build on (profiling.md "Choosing the instantiation"):
    /// [`Recorder::off`] (the default), [`Recorder::counting`] or [`Recorder::full`]. The last call wins.
    pub fn profiler(&mut self, recorder: Recorder) {
        self.recorder = recorder;
    }

    /// Turns the register image off for `kind`: no word gets that kind, so each access it would serve reaches the
    /// model. An inspection seam of the differential tests, which compare a machine with a kind
    /// on against one with it off; it changes no result. Calls add up.
    #[doc(hidden)]
    pub fn image_off(&mut self, kind: ImageKind) {
        self.image_off = self.image_off.with(kind);
    }

    /// Builds in the reference configuration: a deferred writer's catch-ups make
    /// their beats one by one, never in bulk. The default makes them in bulk where the writer can; the firmware
    /// sees both alike.
    pub fn per_beat(&mut self) {
        self.per_beat = true;
    }
}

impl Machine {
    /// [`Machine::build_with`] the default [`BuildOptions`].
    ///
    /// ```
    /// use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
    /// use sim_machine::{BusMatrix, Composite, Machine, Memory, MemoryBlock};
    /// use sim_periph::Freq;
    /// use sim_periph_generic::FixedClock;
    ///
    /// /// A core with its clock, flash and SRAM: the parts are locals, wired, then moved into the fields.
    /// #[derive(Composite)]
    /// struct Chip {
    ///     hclk: FixedClock,
    ///     cpu: CortexM,
    ///     sysbus: BusMatrix,
    ///     flash: MemoryBlock,
    ///     sram: MemoryBlock,
    /// }
    ///
    /// let hclk = FixedClock::builder().freq(Freq::hz(100_000_000).unwrap()).build();
    /// let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    /// let sysbus = BusMatrix::new();
    /// sysbus.input(cpu.port(CorePort::CAhb));
    /// sysbus.input(cpu.port(CorePort::SAhb));
    /// let flash = MemoryBlock::new(Memory::flash(0x4_0000));
    /// let sram = MemoryBlock::new(Memory::ram(0x1_0000));
    /// sysbus.output(0x0800_0000..0x0804_0000).to(&flash);
    /// sysbus.output(0x2000_0000..0x2001_0000).to(&sram);
    /// hclk.clock().to(cpu.processor_clock());
    ///
    /// let machine = Machine::build(&Chip { hclk, cpu, sysbus, flash, sram }).unwrap();
    /// assert!(machine.parts().any(|part| part.name == "hclk"));
    /// ```
    ///
    /// # Errors
    /// The first problem of the description ([`BuildError`]).
    pub fn build<C: Component>(desc: &C) -> Result<Self, BuildError> {
        Self::build_with(desc, BuildOptions::default())
    }

    /// Builds the machine `desc` describes (a core, a chip, a board) with `options`: flattens it, checks it,
    /// creates the instances and starts the machine: every model's first instant at time zero, then the probes
    /// get `Attached`; the core's reset sequence runs at the first step of the first run. A description is
    /// built once: its models move into the machine.
    ///
    /// # Errors
    /// The first problem of the description ([`BuildError`]).
    pub fn build_with<C: Component>(desc: &C, options: BuildOptions) -> Result<Self, BuildError> {
        flatten(desc).and_then(|nodes| Self::build_nodes(&nodes, options, MachineBuilder::new()))
    }

    /// [`Machine::build`] of `desc` whose `#[model(core)]` core runs in the executor of a core bench
    /// (`crate::core_bench`).
    ///
    /// # Errors
    /// As [`Machine::build`].
    pub(crate) fn build_bench<C: Component>(desc: &C) -> Result<Self, BuildError> {
        let mut builder = MachineBuilder::new();
        builder.bench();
        flatten(desc).and_then(|nodes| Self::build_nodes(&nodes, BuildOptions::default(), builder))
    }

    /// Builds the machine of the flattened parts `nodes` with `options` ([`Machine::build_with`]) on `builder`, in
    /// one copy for every description type.
    fn build_nodes(
        nodes: &[NamedNode],
        options: BuildOptions,
        builder: MachineBuilder,
    ) -> Result<Self, BuildError> {
        for (name, node) in nodes {
            node.header().check(name)?;
        }
        let paths = interconnects(nodes)?;
        let mut b = Build { builder, paths };
        b.builder.jit(options.jit);
        b.builder.warning_limit(options.warning_limit);
        b.builder.recorder(options.recorder);
        b.builder.image_off(options.image_off);
        b.builder.per_beat(options.per_beat);
        for probe in options.probes {
            b.builder.boxed_probe(probe);
        }
        for (name, node) in nodes {
            node.add(name, &mut b)?;
        }
        b.builder.part_slots(wiring::part_slots(nodes));
        b.builder
            .unconnected_inputs(wiring::check(nodes, &b.paths)?);
        b.builder.paths(b.paths);
        wiring::nets(nodes, &mut b.builder);
        wiring::pin_joins(nodes, &mut b.builder);
        for (_, node) in nodes {
            node.wire(nodes, &mut b.builder);
        }
        wiring::pin_elements(nodes, &mut b.builder);
        b.builder.build()
    }
}

/// The builder being driven and the interconnects' lists.
struct Build {
    builder: MachineBuilder,
    /// The interconnects' lists; their outputs place the parts they lead to.
    paths: interconnect::Paths,
}

impl Build {
    /// The ranges of the interconnect outputs that lead to the part `part`.
    fn outputs(&self, part: &describe::PartState) -> Vec<Range<u32>> {
        self.paths.placed(part.id()).collect()
    }
}

/// The size of the output `range`: 0 for an empty one.
const fn output_size(range: &Range<u32>) -> u32 {
    range.end.saturating_sub(range.start)
}

/// A part of a description, as `build` handles it (`name`: the name it took).
trait Node {
    /// Its type and connections.
    fn header(&self) -> &Header;
    /// Its inputs in port order, each with its number of ports (a `#[model]` part's; none for the others).
    fn inputs(&self) -> Vec<(&'static str, usize)> {
        Vec::new()
    }
    /// The state of an interconnect part ([`BusMatrix`], [`Bus`]; none for the others).
    fn interconnect(&self) -> Option<&interconnect::State> {
        None
    }
    /// The names of its master ports in port order (a `#[model]` master's, `ModelDef::master_ports`; none for the
    /// others).
    fn master_ports(&self) -> Vec<&'static str> {
        Vec::new()
    }
    /// The slot of a `#[model]` part, once added (the others deliver no `#[model]` wires).
    fn slot(&self) -> Option<usize> {
        None
    }
    /// How a pin port of this `#[model]` part on a wire of drive type `kind` joins the machine's pin nets: `None`
    /// for a part without pins of that drive type.
    fn pin_maker(&self, kind: TypeId) -> Option<PinMaker> {
        let _ = kind;
        None
    }
    /// Adds what it describes to the builder.
    fn add(&self, name: &str, b: &mut Build) -> Result<(), BuildError>;
    /// Wires its outputs (after every part was added).
    fn wire(&self, nodes: &[NamedNode], b: &mut MachineBuilder) {
        let _ = (nodes, b);
    }
}

/// Adds a pin port of a `#[model]` part to the builder's pin nets, by its slot and its ends; its node.
type PinMaker = fn(&mut MachineBuilder, (usize, describe::PinEnds)) -> usize;

/// A part with the name it took.
type NamedNode = (String, Rc<dyn Node>);

/// The parts of `desc` with their names, in slot order: the flattening marks every visited part built.
fn flatten<C: Component>(desc: &C) -> Result<Vec<NamedNode>, BuildError> {
    let mut at = Flatten::default();
    desc.register(&mut at);
    at.finish()
}

/// The lists of the interconnects among `nodes` ([`interconnect::paths`]).
///
/// # Errors
/// As [`interconnect::paths`].
fn interconnects(nodes: &[NamedNode]) -> Result<interconnect::Paths, BuildError> {
    let parts = (nodes.iter())
        .map(|(name, n)| (n.header().state.id(), name.as_str()))
        .collect();
    let all = nodes
        .iter()
        .filter_map(|(name, n)| Some((name.as_str(), n.interconnect()?)));
    interconnect::paths(&interconnect::Graph {
        interconnects: all.collect(),
        parts,
    })
}

/// What every part has: its type, whether a composite has it, whether it was built, and the components it is
/// connected with.
struct Header {
    kind: &'static str,
    /// Whether a composite has it and whether it was built.
    state: Rc<describe::PartState>,
    /// The states of the components it is connected with, each with its type.
    peers: RefCell<Vec<(Weak<describe::PartState>, &'static str)>>,
}

impl Header {
    fn new<T: ?Sized>() -> Self {
        Self::of::<T>(describe::PartState::new())
    }

    /// The header of a part of type `T` whose state is `state`.
    fn of<T: ?Sized>(state: Rc<describe::PartState>) -> Self {
        Self {
            kind: type_name::<T>(),
            state,
            peers: RefCell::new(Vec::new()),
        }
    }

    /// Every component the part `name` is connected with is a part of the description: its peers and the `#[model]`
    /// sources of the wires into it ([`describe::PartState::outside`]).
    fn check(&self, name: &str) -> Result<(), BuildError> {
        let peers = self.peers.borrow();
        let unreached = peers
            .iter()
            .find(|(peer, _)| !peer.upgrade().is_some_and(|p| p.claimed()))
            .map(|(_, part)| *part);
        match unreached.or_else(|| self.state.outside()) {
            Some(part) => Err(BuildError::Unreachable {
                from: name.to_owned(),
                part,
            }),
            None => Ok(()),
        }
    }
}

// ------------------------------------------------------------------------------------------------ models

/// The register window of the `#[model]` part `name` of model `M` whose state is `part`, from the interconnect outputs
/// that lead to it (`None` for a part without one), of the size they give: an output gives a site at its start, of
/// its size. Outputs to a model without registers give no window: the chains' build refuses them
/// ([`BuildError::Unmapped`]).
///
/// # Errors
/// Outputs of different sizes ([`BuildError::Placement`]).
fn model_window<M: ModelDef>(
    b: &Build,
    name: &str,
    part: &Rc<describe::PartState>,
) -> Result<Option<ModelWindow>, BuildError> {
    window_of(b, (name, part), M::REGISTERS.map(|table| table.extent))
}

/// [`model_window`] of a model whose register list ends at `extent` (`None`: a model without registers).
fn window_of(
    b: &Build,
    (name, part): (&str, &Rc<describe::PartState>),
    extent: Option<u32>,
) -> Result<Option<ModelWindow>, BuildError> {
    let outputs = b.outputs(part);
    let (Some(extent), Some(first)) = (extent, outputs.first()) else {
        return Ok(None);
    };
    let size = output_size(first);
    if outputs.iter().any(|r| output_size(r) != size) {
        return Err(BuildError::Placement(name.to_owned()));
    }
    let mut sites: Vec<Site> = Vec::new();
    for range in outputs {
        if !sites.iter().any(|s| s.base == range.start) {
            sites.push(Site { base: range.start });
        }
    }
    Ok(Some(ModelWindow {
        sites,
        size,
        extent,
    }))
}

// ------------------------------------------------------------------------------------------------ memory

/// A memory (RAM or flash) in a description, placed by the interconnect output that leads to it.
pub struct MemoryBlock(Rc<MemoryState>);

struct MemoryState {
    header: Header,
    memory: Memory,
}

impl fmt::Debug for MemoryBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("MemoryBlock").field(&self.0.memory).finish()
    }
}

impl MemoryBlock {
    /// `memory` as a part.
    #[must_use]
    pub fn new(memory: Memory) -> Self {
        Self(Rc::new(MemoryState {
            header: Header::new::<Self>(),
            memory,
        }))
    }

    /// Its part's state (an interconnect's output names it by its id).
    pub(crate) fn part(&self) -> &describe::PartState {
        &self.0.header.state
    }
}

impl Node for MemoryState {
    fn header(&self) -> &Header {
        &self.header
    }

    /// Adds its guest-memory region at the base the interconnect outputs that lead to it give.
    fn add(&self, name: &str, b: &mut Build) -> Result<(), BuildError> {
        let size = self.memory.size();
        let outputs = b.outputs(&self.header.state);
        if let Some(base) = memory_base(name, size, &outputs)? {
            let part = (name, self.header.state.id());
            b.builder.memory(part, Addr::new(base), self.memory);
        }
        Ok(())
    }
}

/// The base of the memory `name` of `size` bytes, from the interconnect `outputs` that lead to it: one address for
/// all (guest memory has no aliases).
///
/// # Errors
/// An output of another size than the memory's ([`BuildError::Placement`]), or two different bases
/// ([`BuildError::MemoryAlias`]).
fn memory_base(name: &str, size: u32, outputs: &[Range<u32>]) -> Result<Option<u32>, BuildError> {
    let mut base = None;
    for range in outputs {
        if output_size(range) != size {
            return Err(BuildError::Placement(name.to_owned()));
        }
        if base.is_some_and(|b| b != range.start) {
            return Err(BuildError::MemoryAlias(name.to_owned()));
        }
        base = Some(range.start);
    }
    Ok(base)
}

impl Component for MemoryBlock {}

impl Register for MemoryBlock {
    fn register(&self, at: &mut Flatten) {
        at.claim(Rc::clone(&self.0));
    }
}

// ------------------------------------------------------------------------------------------------ interconnects

/// An interconnect of a description as a part: its header and its state.
struct InterconnectNode {
    header: Header,
    state: Rc<interconnect::State>,
}

impl InterconnectNode {
    /// The part of the interconnect of type `T` whose state is `state`.
    fn of<T>(state: &Rc<interconnect::State>) -> Rc<Self> {
        Rc::new(Self {
            header: Header::of::<T>(Rc::clone(state.part())),
            state: Rc::clone(state),
        })
    }
}

impl Node for InterconnectNode {
    fn header(&self) -> &Header {
        &self.header
    }

    fn interconnect(&self) -> Option<&interconnect::State> {
        Some(&self.state)
    }

    /// An interconnect adds nothing to the builder.
    fn add(&self, name: &str, b: &mut Build) -> Result<(), BuildError> {
        let _ = (name, b);
        Ok(())
    }
}

impl<M: MemorySystem> Component for BusMatrix<M> {}

impl<M: MemorySystem> Register for BusMatrix<M> {
    fn register(&self, at: &mut Flatten) {
        at.claim(InterconnectNode::of::<Self>(self.state()));
    }
}

impl<M: MemorySystem> Component for Bus<M> {}

impl<M: MemorySystem> Register for Bus<M> {
    fn register(&self, at: &mut Flatten) {
        at.claim(InterconnectNode::of::<Self>(self.state()));
    }
}

#[cfg(test)]
mod tests;
