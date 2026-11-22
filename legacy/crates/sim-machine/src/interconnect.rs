//! Interconnects (memory-access.md "Interconnects"): [`BusMatrix`] and [`Bus`] connect master ports to targets.
//!
//! A description gives an interconnect its inputs, master ports or other interconnects (`matrix.input(..)`, with
//! `.with(middleware)` on that input's path only), and its outputs, an address range that leads to a target or to
//! another interconnect (`matrix.output(range)`, with `.with(middleware)` in front of the target, `.to(target)`,
//! `.clocked_by(clock)`, and `.from([inputs])`, the inputs that reach it). The build walks the graph from every
//! master port into one middleware list per pair of master port and target ([`paths`]): an address no output
//! decodes, or that the input doesn't reach, gets the default slave's error answer.
//!
//! ```text
//!  master port ─► input [.with] ─► interconnect ─┬─► output [.with] ─► target
//!                                                └─► output [.with] ─► interconnect ─► output ─► target
//!                                                                     (its input from the first, [.with])
//!
//!  the build: per master port, the decoded ranges, each with its list (the steps in path order, the target, its
//!  base); lists of equal steps, target, and base are one list
//! ```
//!
//! An interconnect's outputs are in absolute addresses; a nested interconnect decodes only the addresses inside the
//! output that leads to it. An access from an upstream interconnect enters a nested one through the input that names
//! the upstream (`apb1.input(&matrix)`), if one does: its `.with` applies, and the outputs that list it in `.from`
//! reach the access; an output with `.from` that doesn't list it doesn't.

use std::any::type_name;
use std::cell::RefCell;
use std::fmt;
use std::marker::PhantomData;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use sim_periph::__private::{Middleware, Step as WalkStep, middleware};
use sim_periph::access::{BusError, MemorySystem, Neutral, NeutralAttrs};
use sim_periph::describe::{PartId, PartState, ResponseStep};
use sim_periph::middleware::MemoryAccessMiddlewareMut;
use sim_periph::model::{Description, PortIndex};
use sim_periph::{Clock, MiddlewareHandle, OutputHandle, PortHandle};

use crate::description::MemoryBlock;
use crate::error::BuildError;

/// A bus matrix: an interconnect whose inputs reach its outputs in parallel (RM0456 r7 §2.1).
///
/// ```
/// use sim_machine::{Bus, BusMatrix};
///
/// let matrix = BusMatrix::new();
/// let apb1 = Bus::new();
/// matrix.output(0x4000_0000..0x4001_0000).to(&apb1);
/// ```
pub struct BusMatrix<M: MemorySystem = Neutral> {
    state: Rc<State>,
    _m: PhantomData<fn() -> M>,
}

/// A shared bus, such as an AHB-to-APB bridge's: an interconnect like [`BusMatrix`], typically nested behind one of
/// its outputs.
///
/// ```
/// use sim_machine::Bus;
///
/// let apb1 = Bus::new();
/// let _timer = apb1.output(0x4000_1000..0x4000_1400);
/// ```
pub struct Bus<M: MemorySystem = Neutral> {
    state: Rc<State>,
    _m: PhantomData<fn() -> M>,
}

impl BusMatrix<Neutral> {
    /// A bus matrix without inputs and outputs.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: State::new(),
            _m: PhantomData,
        }
    }
}

impl Bus<Neutral> {
    /// A bus without inputs and outputs.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: State::new(),
            _m: PhantomData,
        }
    }
}

impl Default for BusMatrix<Neutral> {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for Bus<Neutral> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M: MemorySystem> BusMatrix<M> {
    /// The input from `source`: a master port (`cpu.port(CorePort::SAhb)`) or another interconnect.
    pub fn input<S: BusInputSource>(&self, source: S) -> BusInput<'_> {
        self.state.input(source.source())
    }

    /// The input from the master port `index` of the part `part` that a description `D` describes, named by its
    /// index (a harness attaches the ports of each part it places without their port type).
    pub(crate) fn input_port<D: Description>(
        &self,
        part: &PartState,
        index: usize,
    ) -> BusInput<'_> {
        let part = Ref::of::<D>(part);
        self.state.input(Source::Port(MasterRef { part, index }))
    }

    /// The output over `range`: `.with` puts middleware in front of its target, `.to` names the target.
    ///
    /// The range ends at or below `0xFFFF_FFFF`, exclusive, so no output covers the last byte of the address space.
    pub fn output(&self, range: Range<u32>) -> BusOutput<'_> {
        BusOutput::new(&self.state, range)
    }

    /// Its state (the build's).
    pub(crate) const fn state(&self) -> &Rc<State> {
        &self.state
    }
}

impl<M: MemorySystem> Bus<M> {
    /// The input from `source`: a master port or another interconnect ([`BusMatrix::input`]).
    pub fn input<S: BusInputSource>(&self, source: S) -> BusInput<'_> {
        self.state.input(source.source())
    }

    /// The output over `range` ([`BusMatrix::output`]), which ends at or below `0xFFFF_FFFF`, exclusive.
    pub fn output(&self, range: Range<u32>) -> BusOutput<'_> {
        BusOutput::new(&self.state, range)
    }

    /// Its state (the build's).
    pub(crate) const fn state(&self) -> &Rc<State> {
        &self.state
    }
}

impl<M: MemorySystem> fmt::Debug for BusMatrix<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.state.show(f, "BusMatrix")
    }
}

impl<M: MemorySystem> fmt::Debug for Bus<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.state.show(f, "Bus")
    }
}

/// An input of an interconnect: `.with` puts middleware on its path, and an output's `.from` lists it.
#[derive(Clone, Copy)]
pub struct BusInput<'a> {
    state: &'a State,
    index: usize,
}

impl BusInput<'_> {
    /// Puts the middleware at `position` on this input's path, behind the middleware put on it before.
    #[expect(
        clippy::return_self_not_must_use,
        reason = "the input is attached either way; a description keeps it only for an output's `.from`"
    )]
    pub fn with<D, M>(self, position: MiddlewareHandle<D, M>) -> Self
    where
        D: Description,
        D::Model: MemoryAccessMiddlewareMut<M>,
        M: MemorySystem<Attrs = NeutralAttrs, Error = BusError> + 'static,
    {
        self.state.inputs.borrow_mut()[self.index]
            .with
            .push(Step::of(position));
        self
    }
}

impl fmt::Debug for BusInput<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BusInput")
            .field("index", &self.index)
            .finish()
    }
}

/// An output of an interconnect before its target: `.with` puts middleware in front of the target, `.to` names it.
#[must_use = "an output leads nowhere until `.to` names its target"]
pub struct BusOutput<'a> {
    state: &'a State,
    range: Range<u32>,
    with: Vec<Step>,
}

impl<'a> BusOutput<'a> {
    const fn new(state: &'a State, range: Range<u32>) -> Self {
        Self {
            state,
            range,
            with: Vec::new(),
        }
    }

    /// Puts the middleware at `position` in front of the target, behind the middleware put there before.
    pub fn with<D, M>(mut self, position: MiddlewareHandle<D, M>) -> Self
    where
        D: Description,
        D::Model: MemoryAccessMiddlewareMut<M>,
        M: MemorySystem<Attrs = NeutralAttrs, Error = BusError> + 'static,
    {
        self.with.push(Step::of(position));
        self
    }

    /// Leads the output to `target`: the register window of a `#[model]` part, a [`MemoryBlock`], or another
    /// interconnect. A target at two outputs is an alias.
    pub fn to<T: BusTarget>(self, target: &T) -> BusOutputTo<'a> {
        let mut outputs = self.state.outputs.borrow_mut();
        outputs.push(OutputDef {
            range: self.range,
            with: self.with,
            to: target.to(),
            clock: None,
            from: None,
        });
        BusOutputTo {
            state: self.state,
            index: outputs.len() - 1,
        }
    }
}

impl fmt::Debug for BusOutput<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BusOutput")
            .field("range", &self.range)
            .finish_non_exhaustive()
    }
}

/// An output of an interconnect with its target: `.clocked_by` names the target's bus clock, `.from` the inputs that
/// reach it.
pub struct BusOutputTo<'a> {
    state: &'a State,
    index: usize,
}

impl<'a> BusOutputTo<'a> {
    /// Names `clock` the target's bus clock. An output without one takes the clock of the output that leads to its
    /// interconnect, and at the top, the clock of the issuing master.
    #[expect(
        clippy::return_self_not_must_use,
        clippy::must_use_candidate,
        reason = "the output is described either way; a description discards the result of its last call"
    )]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the description names the clock as its other connections do, by the handle's value \
                  (`.clocked_by(rcc.hclk())`)"
    )]
    pub fn clocked_by<D: Description>(self, clock: OutputHandle<D, Clock>) -> Self {
        self.state.outputs.borrow_mut()[self.index].clock = Some(Ref::of::<D>(clock.part()));
        self
    }

    /// Only `inputs`, inputs of this interconnect, reach the output; an output without `.from` is reached from every
    /// input.
    #[expect(
        clippy::return_self_not_must_use,
        reason = "the output is described either way; a description discards the result of its last call"
    )]
    pub fn from(self, inputs: impl IntoIterator<Item = BusInput<'a>>) -> Self {
        let from = inputs.into_iter().map(|i| Reach {
            index: i.index,
            own: std::ptr::eq(i.state, self.state),
        });
        self.state.outputs.borrow_mut()[self.index].from = Some(from.collect());
        self
    }
}

impl fmt::Debug for BusOutputTo<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BusOutputTo")
            .field("index", &self.index)
            .finish()
    }
}

mod sealed {
    /// What an input comes from (sealed: master ports and interconnects).
    pub trait BusInputSource {
        /// The source.
        fn source(self) -> super::Source;
    }

    /// What an output leads to (sealed: descriptions, memories, and interconnects).
    pub trait BusTarget {
        /// The target.
        fn to(&self) -> super::To;
    }
}

/// What [`BusMatrix::input`] takes: a master port (`x.port(p)`) or another interconnect (`&apb1`).
///
/// It is sealed: the framework implements it.
pub trait BusInputSource: sealed::BusInputSource {}

/// What [`BusOutput::to`] takes: the description of a `#[model]` part, a [`MemoryBlock`], or another interconnect.
///
/// It is sealed: the framework implements it.
pub trait BusTarget: sealed::BusTarget {}

impl<P: PortIndex> sealed::BusInputSource for PortHandle<P> {
    fn source(self) -> Source {
        Source::Port(MasterRef {
            part: Ref {
                id: self.part(),
                kind: self.kind(),
            },
            index: self.port().index(),
        })
    }
}

impl<P: PortIndex> BusInputSource for PortHandle<P> {}

impl<M: MemorySystem> sealed::BusInputSource for &BusMatrix<M> {
    fn source(self) -> Source {
        Source::Interconnect(Ref::of::<BusMatrix<M>>(&self.state.part))
    }
}

impl<M: MemorySystem> BusInputSource for &BusMatrix<M> {}

impl<M: MemorySystem> sealed::BusInputSource for &Bus<M> {
    fn source(self) -> Source {
        Source::Interconnect(Ref::of::<Bus<M>>(&self.state.part))
    }
}

impl<M: MemorySystem> BusInputSource for &Bus<M> {}

impl<D: Description> sealed::BusTarget for D {
    fn to(&self) -> To {
        To::Part(Ref::of::<D>(self.part()))
    }
}

impl<D: Description> BusTarget for D {}

impl sealed::BusTarget for MemoryBlock {
    fn to(&self) -> To {
        To::Part(Ref::of::<Self>(self.part()))
    }
}

impl BusTarget for MemoryBlock {}

impl<M: MemorySystem> sealed::BusTarget for BusMatrix<M> {
    fn to(&self) -> To {
        To::Interconnect(Ref::of::<Self>(&self.state.part))
    }
}

impl<M: MemorySystem> BusTarget for BusMatrix<M> {}

impl<M: MemorySystem> sealed::BusTarget for Bus<M> {
    fn to(&self) -> To {
        To::Interconnect(Ref::of::<Self>(&self.state.part))
    }
}

impl<M: MemorySystem> BusTarget for Bus<M> {}

/// A part an interconnect names: its id and its type (for the build's error).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ref {
    id: PartId,
    kind: &'static str,
}

impl Ref {
    /// The part of type `T` whose state is `part`.
    fn of<T: ?Sized>(part: &PartState) -> Self {
        Self {
            id: part.id(),
            kind: type_name::<T>(),
        }
    }

    /// The part's id.
    pub(crate) const fn id(self) -> PartId {
        self.id
    }
}

/// A master port an input names: its part and the port's index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MasterRef {
    part: Ref,
    index: usize,
}

impl MasterRef {
    /// The id of the master's part.
    pub(crate) const fn part(self) -> PartId {
        self.part.id
    }

    /// The port's index in the master's ports.
    pub(crate) const fn index(self) -> usize {
        self.index
    }
}

/// What an input comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A master port.
    Port(MasterRef),
    /// An interconnect upstream.
    Interconnect(Ref),
}

/// What an output leads to.
#[derive(Clone, Copy, Debug)]
pub enum To {
    /// The register window of a `#[model]` part, or a memory.
    Part(Ref),
    /// Another interconnect.
    Interconnect(Ref),
}

/// One middleware at its position on a path, with whether it writes a response step and its steps as the walk runs
/// them: equal steps are the same model at the same position.
#[derive(Clone)]
pub(crate) struct Step {
    part: Ref,
    position: usize,
    response: ResponseStep,
    middleware: Arc<dyn Middleware<Neutral>>,
}

impl Step {
    /// The step `handle` names; it takes the handle as the description passes it, by value (`.with(icache.code())`).
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the description names a position by the handle's value, as its other connections do"
    )]
    fn of<D, M>(handle: MiddlewareHandle<D, M>) -> Self
    where
        D: Description,
        D::Model: MemoryAccessMiddlewareMut<M>,
        M: MemorySystem<Attrs = NeutralAttrs, Error = BusError> + 'static,
    {
        Self {
            part: Ref {
                id: handle.part(),
                kind: type_name::<D>(),
            },
            position: handle.position().index(),
            response: handle.response(),
            middleware: middleware::<D::Model, M, Neutral>(handle.position()),
        }
    }

    /// The step on the model of part `part` (the walk's part index).
    pub(crate) fn on(&self, part: usize) -> WalkStep<Neutral> {
        WalkStep::new(part, self.response, Arc::clone(&self.middleware))
    }

    /// The id of its part.
    pub(crate) const fn part(&self) -> PartId {
        self.part.id
    }
}

impl PartialEq for Step {
    fn eq(&self, other: &Self) -> bool {
        (self.part, self.position) == (other.part, other.position)
    }
}

impl Eq for Step {}

impl fmt::Debug for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Step")
            .field("part", &self.part)
            .field("position", &self.position)
            .field("response", &self.response)
            .finish_non_exhaustive()
    }
}

/// An input: its source and the middleware on its path.
struct InputDef {
    source: Source,
    with: Vec<Step>,
}

/// An input an output's `.from` lists: its index, and whether it is an input of the output's own interconnect.
struct Reach {
    index: usize,
    own: bool,
}

/// An output: its range, the middleware in front of its target, the target, its bus clock, and its reach (`None`:
/// every input).
struct OutputDef {
    range: Range<u32>,
    with: Vec<Step>,
    to: To,
    clock: Option<Ref>,
    from: Option<Vec<Reach>>,
}

/// What an interconnect of a description holds until the build: its part's state, its inputs and its outputs.
pub(crate) struct State {
    part: Rc<PartState>,
    inputs: RefCell<Vec<InputDef>>,
    outputs: RefCell<Vec<OutputDef>>,
}

impl State {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            part: PartState::new(),
            inputs: RefCell::new(Vec::new()),
            outputs: RefCell::new(Vec::new()),
        })
    }

    /// Its part's state.
    pub(crate) const fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn id(&self) -> PartId {
        self.part.id()
    }

    fn input(&self, source: Source) -> BusInput<'_> {
        let mut inputs = self.inputs.borrow_mut();
        inputs.push(InputDef {
            source,
            with: Vec::new(),
        });
        BusInput {
            state: self,
            index: inputs.len() - 1,
        }
    }

    fn show(&self, f: &mut fmt::Formatter<'_>, name: &str) -> fmt::Result {
        f.debug_struct(name)
            .field("inputs", &self.inputs.borrow().len())
            .field("outputs", &self.outputs.borrow().len())
            .finish()
    }
}

/// The middleware list of a pair of master port and target: the steps in path order, the target, and the address
/// of the target's offset 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct List {
    steps: Vec<Step>,
    target: Ref,
    /// The target part's name.
    name: String,
    base: u32,
}

impl List {
    /// The steps in path order.
    pub(crate) fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The target.
    pub(crate) const fn target(&self) -> Ref {
        self.target
    }

    /// The target part's name.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// The address of the target's offset 0.
    pub(crate) const fn base(&self) -> u32 {
        self.base
    }
}

/// The ranges a master port decodes, each with the index of its list.
pub(crate) type Decode = Vec<(Range<u32>, usize)>;

/// The built interconnects: the lists, per master port its decode, the master ports an input names, and the range of
/// every output that leads to a part.
#[derive(Debug, Default)]
pub(crate) struct Paths {
    lists: Vec<List>,
    ports: Vec<(MasterRef, Decode)>,
    attached: Vec<MasterRef>,
    placed: Vec<(PartId, Range<u32>)>,
}

impl Paths {
    /// The ranges of the outputs that lead to the part `part`, in the order of the interconnects and their outputs:
    /// the places the outputs give it, whether a master port reaches them or not.
    pub(crate) fn placed(&self, part: PartId) -> impl Iterator<Item = Range<u32>> + '_ {
        let own = self.placed.iter().filter(move |(p, _)| *p == part);
        own.map(|(_, range)| range.clone())
    }

    /// Whether an input of an interconnect names the master port `index` of the part `part`.
    pub(crate) fn attached(&self, part: PartId, index: usize) -> bool {
        (self.attached.iter()).any(|p| p.part.id == part && p.index == index)
    }

    /// The lists, in the order the decodes name them.
    pub(crate) fn lists(&self) -> &[List] {
        &self.lists
    }

    /// Each master port an input names, and the core's private port ([`Paths::private_part`]), with the ranges it
    /// decodes, sorted by address.
    pub(crate) fn ports(&self) -> &[(MasterRef, Decode)] {
        &self.ports
    }

    /// The core's private part: the core `core` (its part, its type, and its name) answers the accesses of its
    /// private port, the port `port` after its declared ones, in `window` at its own register window, with no step;
    /// the accesses of the CPU and the debugger at an address on no port of the core (the internal PPB) take it. No
    /// interconnect names the port, so it isn't attached: only the core's port rule gives it those addresses.
    pub(crate) fn private_part(
        &mut self,
        (core, kind, name): (PartId, &'static str, &str),
        (window, port): (Range<u32>, usize),
    ) {
        let target = Ref { id: core, kind };
        let list = self.intern(List {
            steps: Vec::new(),
            target,
            name: name.to_owned(),
            base: window.start,
        });
        let port = MasterRef {
            part: target,
            index: port,
        };
        self.decode(port).push((window, list));
    }

    /// The index of `list`, shared with an equal list of another port: equal steps, target, and base.
    fn intern(&mut self, list: List) -> usize {
        if let Some(i) = self.lists.iter().position(|l| *l == list) {
            return i;
        }
        self.lists.push(list);
        self.lists.len() - 1
    }

    /// The decode of master port `port`, empty at first.
    fn decode(&mut self, port: MasterRef) -> &mut Decode {
        let found = self.ports.iter().position(|(p, _)| *p == port);
        let at = found.unwrap_or_else(|| {
            self.ports.push((port, Vec::new()));
            self.ports.len() - 1
        });
        &mut self.ports[at].1
    }
}

/// The interconnects of a description, each with its name, and the ids of all its parts, each with its name.
pub(crate) struct Graph<'a> {
    pub(crate) interconnects: Vec<(&'a str, &'a State)>,
    pub(crate) parts: Vec<(PartId, &'a str)>,
}

/// Where an output leads, resolved: a target with its part's name, or the place of the next interconnect in the
/// graph's list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lead<'a> {
    Target(Ref, &'a str),
    Next(usize),
}

impl<'a> Graph<'a> {
    /// The name of the part `r` names, if it is a part of the description.
    fn name(&self, r: Ref) -> Option<&'a str> {
        let part = self.parts.iter().find(|(id, _)| *id == r.id);
        part.map(|(_, name)| *name)
    }

    /// Every part the interconnect `name` names is a part of the description; where each of its outputs leads.
    fn leads(&self, name: &str, state: &State) -> Result<Vec<Lead<'a>>, BuildError> {
        let unreachable = |r: Ref| BuildError::Unreachable {
            from: name.to_owned(),
            part: r.kind,
        };
        let inputs = state.inputs.borrow();
        let outputs = state.outputs.borrow();
        let ports = inputs.iter().map(|i| match i.source {
            Source::Port(port) => port.part,
            Source::Interconnect(upstream) => upstream,
        });
        let steps =
            (inputs.iter().flat_map(|i| &i.with)).chain(outputs.iter().flat_map(|o| &o.with));
        let mut refs = ports
            .chain(steps.map(|s| s.part))
            .chain(outputs.iter().filter_map(|o| o.clock));
        if let Some(r) = refs.find(|&r| self.name(r).is_none()) {
            return Err(unreachable(r));
        }
        let lead = |o: &OutputDef| match o.to {
            To::Part(r) => (self.name(r).map(|n| Lead::Target(r, n))).ok_or_else(|| unreachable(r)),
            To::Interconnect(r) => (self.interconnects.iter())
                .position(|(_, s)| s.id() == r.id)
                .map(Lead::Next)
                .ok_or_else(|| unreachable(r)),
        };
        outputs.iter().map(lead).collect()
    }

    /// The inputs of the interconnect `name` come from different sources, its outputs don't overlap, and each lists
    /// only its own interconnect's inputs.
    fn check_ends(name: &str, state: &State) -> Result<(), BuildError> {
        let inputs = state.inputs.borrow();
        let mut sources = inputs.iter().enumerate();
        if sources.any(|(i, a)| inputs[i + 1..].iter().any(|b| b.source == a.source)) {
            return Err(BuildError::DuplicateInput(name.to_owned()));
        }
        let outputs = state.outputs.borrow();
        let mut from = outputs.iter().flat_map(|o| o.from.iter().flatten());
        if from.any(|f| !f.own) {
            return Err(BuildError::ForeignInput(name.to_owned()));
        }
        let ranges: Vec<_> = outputs.iter().map(|o| o.range.clone()).collect();
        overlap(&ranges).map_or(Ok(()), |(a, b)| Err(BuildError::OutputOverlap(a, b)))
    }
}

/// The first two of `ranges` that share addresses, if any.
fn overlap(ranges: &[Range<u32>]) -> Option<(Range<u32>, Range<u32>)> {
    ranges.iter().enumerate().find_map(|(i, a)| {
        let mut rest = ranges[i + 1..].iter();
        rest.find(|b| a.start < b.end && b.start < a.end)
            .map(|b| (a.clone(), b.clone()))
    })
}

/// A walk from one master port through the interconnects: the graph with the leads of each interconnect's
/// outputs, the port, the interconnects on the way (a cycle is a build error), and the lists so far.
struct Walk<'g, 'p> {
    graph: &'g Graph<'g>,
    leads: &'g [Vec<Lead<'g>>],
    port: MasterRef,
    on: Vec<usize>,
    paths: &'p mut Paths,
}

/// Where a walk enters an interconnect: the input it arrives through (`None`: no input names its source), the
/// middleware so far, and the addresses the output that leads there decodes (`None`: all).
struct Entry {
    arrival: Option<usize>,
    steps: Vec<Step>,
    window: Option<Range<u32>>,
}

impl Walk<'_, '_> {
    /// Walks the outputs that `entry` reaches of the interconnect at `at` in the graph's list.
    fn walk(&mut self, at: usize, entry: &Entry) -> Result<(), BuildError> {
        let state = self.graph.interconnects[at].1;
        let outputs = state.outputs.borrow();
        for (out, lead) in outputs.iter().zip(&self.leads[at]) {
            let reached = (out.from.as_ref())
                .is_none_or(|from| from.iter().any(|f| Some(f.index) == entry.arrival));
            let range = within(&out.range, entry.window.as_ref());
            let Some(range) = range.filter(|_| reached) else {
                continue;
            };
            let mut steps = entry.steps.clone();
            steps.extend(out.with.iter().cloned());
            match *lead {
                Lead::Target(target, name) => {
                    let base = out.range.start;
                    let list = self.paths.intern(List {
                        steps,
                        target,
                        name: name.to_owned(),
                        base,
                    });
                    self.paths.decode(self.port).push((range, list));
                }
                Lead::Next(next) => self.enter((at, next), steps, range)?,
            }
        }
        Ok(())
    }

    /// Enters the interconnect at `next` from the one at `from` with the middleware `steps` over `window`.
    fn enter(
        &mut self,
        (from, next): (usize, usize),
        mut steps: Vec<Step>,
        window: Range<u32>,
    ) -> Result<(), BuildError> {
        let (name, state) = self.graph.interconnects[next];
        if self.on.contains(&next) {
            return Err(BuildError::InterconnectCycle(name.to_owned()));
        }
        let upstream = self.graph.interconnects[from].1.id();
        let inputs = state.inputs.borrow();
        let arrival = (inputs.iter())
            .position(|i| matches!(i.source, Source::Interconnect(r) if r.id == upstream));
        steps.extend(arrival.iter().flat_map(|&a| inputs[a].with.iter().cloned()));
        drop(inputs);
        self.on.push(next);
        let entry = Entry {
            arrival,
            steps,
            window: Some(window),
        };
        self.walk(next, &entry)?;
        self.on.pop();
        Ok(())
    }
}

/// The part of `range` inside `window` (`None`: all of it), if any.
fn within(range: &Range<u32>, window: Option<&Range<u32>>) -> Option<Range<u32>> {
    let (start, end) = window.map_or((range.start, range.end), |w| {
        (range.start.max(w.start), range.end.min(w.end))
    });
    (start < end).then_some(start..end)
}

/// The range of every output of the interconnects of `graph` that leads to a part, with the part, by the outputs'
/// `leads`.
fn placed(graph: &Graph<'_>, leads: &[Vec<Lead<'_>>]) -> Vec<(PartId, Range<u32>)> {
    let mut placed = Vec::new();
    for (&(_, state), leads) in graph.interconnects.iter().zip(leads) {
        let outputs = state.outputs.borrow();
        let to_parts = outputs
            .iter()
            .zip(leads)
            .filter_map(|(o, lead)| match lead {
                Lead::Target(r, _) => Some((r.id, o.range.clone())),
                Lead::Next(_) => None,
            });
        placed.extend(to_parts);
    }
    placed
}

/// The lists of the interconnects of `graph`: from every master port an input names, one list per target it
/// reaches, equal lists shared (memory-access.md "Interconnects").
///
/// # Errors
/// A part an interconnect names outside the description ([`BuildError::Unreachable`]), overlapping outputs of one
/// interconnect or of the interconnects one master port reaches ([`BuildError::OutputOverlap`]), an output that lists
/// an input of another interconnect ([`BuildError::ForeignInput`]), two inputs of one interconnect from one source
/// ([`BuildError::DuplicateInput`]), an input from an interconnect no output of which leads to it
/// ([`BuildError::OrphanInput`]), or interconnects that lead to each other in a cycle
/// ([`BuildError::InterconnectCycle`]).
pub(crate) fn paths(graph: &Graph<'_>) -> Result<Paths, BuildError> {
    let mut leads = Vec::new();
    for &(name, state) in &graph.interconnects {
        leads.push(graph.leads(name, state)?);
        Graph::check_ends(name, state)?;
    }
    for (at, &(name, state)) in graph.interconnects.iter().enumerate() {
        let inputs = state.inputs.borrow();
        let mut upstreams = inputs.iter().filter_map(|i| match i.source {
            Source::Interconnect(upstream) => Some(upstream.id),
            Source::Port(_) => None,
        });
        let led = |id: PartId| {
            let from = graph.interconnects.iter().position(|(_, s)| s.id() == id);
            from.is_some_and(|u| leads[u].contains(&Lead::Next(at)))
        };
        if upstreams.any(|id| !led(id)) {
            return Err(BuildError::OrphanInput(name.to_owned()));
        }
    }
    let mut paths = Paths {
        placed: placed(graph, &leads),
        ..Paths::default()
    };
    for (at, &(_, state)) in graph.interconnects.iter().enumerate() {
        for (index, input) in state.inputs.borrow().iter().enumerate() {
            let Source::Port(port) = input.source else {
                continue;
            };
            paths.attached.push(port);
            let entry = Entry {
                arrival: Some(index),
                steps: input.with.clone(),
                window: None,
            };
            let on = vec![at];
            let paths = &mut paths;
            Walk {
                graph,
                leads: &leads,
                port,
                on,
                paths,
            }
            .walk(at, &entry)?;
        }
    }
    for (_, decode) in &mut paths.ports {
        decode.sort_by_key(|(r, _)| r.start);
        let ranges: Vec<_> = decode.iter().map(|(r, _)| r.clone()).collect();
        if let Some((a, b)) = overlap(&ranges) {
            return Err(BuildError::OutputOverlap(a, b));
        }
    }
    Ok(paths)
}

#[cfg(test)]
#[path = "interconnect/tests.rs"]
mod tests;
