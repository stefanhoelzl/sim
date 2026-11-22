//! The model module's runtime side (model.md): the traits a `#[model]` module's generated code implements, the
//! description ([`Description`]) for the machine's build and the model ([`ModelDef`]) for its instance.

pub(crate) mod cells;
mod effects;
#[doc(hidden)]
pub mod noted;
mod ports;

use std::fmt::Debug;
use std::num::NonZeroU32;
use std::rc::Rc;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::describe::{PartState, PinEnds};
#[doc(hidden)]
pub use crate::instance::{
    InputField, InputStore, Kept, KeptPort, KeptReader, KeptStream, KeptVisitor, ModelInput,
    ModelOutput, ModelStream, ModelStreamOutput, NotedField, NotedStreamField, OutputSlot,
    SampledField, SampledGroup, StreamField, StreamInput, StreamItem,
};
use crate::regs::RegisterBlock;
use crate::time::anchors::{AnchorCommit, AnchorSlots};
#[doc(hidden)]
pub use crate::timer::Watch;
use crate::{
    Anchored, Bus, CatchUpRequest, Cells, Clock, Deferral, Instant, MappedMemory, PortList, Stamp,
    State, Timeline,
};
pub(crate) use effects::step_instant;
pub use effects::{Effects, Reply};
pub(crate) use ports::peek_value;
pub use ports::{
    Ack, Connector, Countable, Each, Finite, Handshake, Pin, Pollable, Polled, PortIndex,
    PortNumber, PortOutOfRange, PortValue, Requester, Sampleable, Sampled, Stream, Wired,
};
#[doc(hidden)]
pub use ports::{InputValue, KindVisitor, NotedHandshake, PinDrive, PinKinds};

/// The ports of a model ([`ModelDef::PORTS`]): its inputs in declaration order and its `#[on]` reactions to them
/// (generated code only).
#[doc(hidden)]
pub struct PortTable<M: ModelDef> {
    /// The inputs, in declaration order; an input group ([`Each`]) is one entry.
    pub inputs: &'static [InputDef<M>],
    /// The value outputs, in source order; a port array ([`Each`]) is one entry.
    pub outputs: &'static [OutputDef<M>],
    /// The stream outputs, in declaration order; a group of streams (the acknowledges of an `Each<I, Handshake<R>>`)
    /// is one entry.
    pub streams: &'static [StreamDef<M>],
    /// The reactions to inputs, in source order.
    pub reactions: &'static [ReactionDef<M>],
}

impl<M: ModelDef> Debug for PortTable<M> {
    /// The names of the inputs; the rest is generated code.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names = self.inputs.iter().map(|input| input.name);
        f.debug_list().entries(names).finish()
    }
}

impl<M: ModelDef> PortTable<M> {
    /// No ports.
    pub const EMPTY: Self = Self {
        inputs: &[],
        outputs: &[],
        streams: &[],
        reactions: &[],
    };
}

/// A value output of a model's port table (ports.md "Value outputs"): a `pub fn` of `Model`, which the framework
/// memoizes as a view and evaluates through [`ModelDef::output`].
#[doc(hidden)]
#[derive(Debug)]
pub struct OutputDef<M: ModelDef> {
    /// The output's method name.
    pub name: &'static str,
    /// The output, as [`ModelDef::output`] takes it.
    pub which: M::Output,
    /// The ports of the output by type: 1, or the [`PortIndex::COUNT`] of a port array.
    pub count: usize,
}

/// A stream output of a model's port table (ports.md "Stream outputs"): a `pub` field of type [`Stream`], which
/// an action appends to, or the acknowledge streams of an `Each<I, Handshake<R>>`, one port per index of `I`
/// ([`NotedHandshake`]). The framework hands each port's stream to its receivers at the commit and then releases
/// the items they took ([`Stream::release`]).
#[doc(hidden)]
#[derive(Debug)]
pub struct StreamDef<M> {
    /// The field's name.
    pub name: &'static str,
    /// The ports of the output: 1, or the [`PortIndex::COUNT`] of a group.
    pub ports: usize,
    /// The place of port `index`'s stream ([`Stream::place`]): the framework watches that cell for the port's
    /// pushes, whatever the order in which the model's visit places its cells.
    pub place: fn(&M, usize) -> sim_types::track::Place,
    /// How many items the stream of port `index` ever held ([`Stream::count`]).
    pub count: fn(&M, usize) -> u64,
    /// Releases the items of port `index`'s stream before the count given ([`Stream::release`]).
    pub release: fn(&mut M, usize, u64),
}

/// The bounds of a value a value output hands its receivers: a wired value the instance holds.
#[doc(hidden)]
pub trait OutputItem: Wired + Send + 'static {}

impl<T: Wired + Send + 'static> OutputItem for T {}

/// Where [`ModelDef::output`] hands the value of a value output: the value itself, or a timeline whose value at
/// the evaluation's instant is the value and whose next change the framework delivers without calling the model
/// (generated code only).
#[doc(hidden)]
pub trait OutputSink {
    /// The output's value, held in the output's slot `slot` of the model's [`ModelDef::Outputs`].
    fn put<V: OutputItem>(&mut self, slot: &mut OutputSlot<V>, value: V);
    /// The output's timeline, held in `slot`: its value at the instant of the evaluation, and its next change.
    fn put_timeline<T: Timeline<Value: OutputItem>>(
        &mut self,
        slot: &mut OutputSlot<T::Value>,
        timeline: T,
    );
}

/// An input of a model's port table: its name, how many ports it has by type, and how it takes its source's value.
#[doc(hidden)]
#[derive(Debug)]
pub struct InputDef<M> {
    /// The input's field name.
    pub name: &'static str,
    /// The ports of the input by type: 1, or the [`PortIndex::COUNT`] of a group.
    pub count: usize,
    /// How the input takes its source's value.
    pub kind: InputKind<M>,
    /// The reset kinds the input keeps its delivered value across, by their index in [`ResetKind::ALL`]
    /// (`#[survives(kind, ..)]` on the port): a reset of one of them doesn't rejoin it to its source.
    pub survives: &'static [usize],
}

/// How an input takes its source's value (ports.md "Inputs").
#[doc(hidden)]
#[derive(Debug)]
pub enum InputKind<M> {
    /// A [`Sampled`] input: a change is kept and delivered at the `edges`-th edge of `clock` after it (the root
    /// clock, one edge per picosecond, without one).
    Sampled {
        /// The sampling clock, `None` for the root clock.
        clock: Option<fn(&M) -> Anchored<Clock>>,
        /// Which edge after the change delivers it.
        edges: NonZeroU32,
    },
    /// A [`Polled`] input: it takes its source's value at the source's commit, with no reaction.
    Polled,
    /// A noted input, until the rebuild of the DMA handshake (ports.md "Decisions"): the commit stores each change
    /// with its instant in the model's [`noted::NotedLines`] with no reaction, and the model's noted reaction (`drain`)
    /// takes the changes first in its next entry, or at once in the producer's commit when a line's buffer is full.
    Noted {
        /// The clock whose next edge after a first change wakes the model (`#[sampled(clock)]`), `None` for no wake:
        /// the model takes the changes at its next entry.
        wake: Option<fn(&M) -> Anchored<Clock>>,
        /// Whether the input's store holds changes not taken yet ([`noted::NotedLines::is_noted`]).
        noted: fn(&M) -> bool,
        /// The model's noted reaction: it takes the store's changes (each one by [`noted::NotedLines::pop`]).
        drain: fn(&mut M, &mut Effects<'_>),
        /// The store joins its source again at a reset at the instant given, unless the input survives the reset's
        /// kind ([`noted::NotedLines::rejoin`], [`noted::NotedStream::rejoin`]).
        rejoin: fn(&mut M, Instant),
    },
}

/// A reaction of a model (an `#[on(..)]` method): to an input, or to a timeline of the model's own.
#[doc(hidden)]
#[derive(Debug)]
pub struct ReactionDef<M: ModelDef> {
    /// What it reacts to.
    pub source: ReactionSource,
    /// The reaction.
    pub which: M::Reaction,
    /// The reaction's `when` guard ([`ModelDef::passes`]).
    pub guard: GuardKind,
}

/// What a reaction reacts to ([`ReactionDef::source`]).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReactionSource {
    /// An input: its index in [`PortTable::inputs`] (`#[on(input)]`).
    Input(u16),
    /// A timeline of the model's own (`#[on(timeline)]`): the next change of the timeline its method returns.
    Timeline,
}

impl<M: ModelDef> ReactionDef<M> {
    /// Whether it reacts to input `input` (its index in [`PortTable::inputs`]).
    #[must_use]
    pub fn reacts_to(&self, input: usize) -> bool {
        matches!(self.source, ReactionSource::Input(i) if usize::from(i) == input)
    }
}

/// The `when` guard of an `#[on(input)]` reaction (ports.md "Watch guards and filters").
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardKind {
    /// No guard: the input is always watched.
    None,
    /// A guard that names no `change`: while it is false the input is unwatched (nothing is sampled, the field
    /// reads the source's current value), and it joins when the guard turns true.
    Guard,
    /// A guard that names `change` (a filter): the input stays watched, and a sampled change runs the reaction only
    /// where the filter passes it.
    Filter,
}

/// A part's description (model.md "The description").
///
/// The value a board author builds with `X::builder()` (or
/// `X::default()`), places, wires, and moves into a composite. `#[model]` implements it for the module's
/// description type.
pub trait Description: Sized + 'static {
    /// The model the description creates.
    type Model: ModelDef<Description = Self>;
    /// The description's parameters (the builder's settings).
    type Params;
    /// The drive types of its pin pairs, a list `(K, (L, ()))` (generated code only).
    #[doc(hidden)]
    type Drives: PinKinds;
    /// The model's name, for messages.
    const NAME: &'static str;
    /// Whether the part's window accepts deferred writes: a deferred writer's grant may cover its bytes; true only
    /// for the framework's routed test memory. Every `#[model]` description has `false`: a model's window is never
    /// granted, so a deferred writer's beats into it are exact events.
    #[doc(hidden)]
    const DEFERRED_WRITES: bool = false;
    /// The state the part shares with its port handles.
    fn part(&self) -> &Rc<PartState>;
    /// The description's parameters.
    fn params(&self) -> &Self::Params;
    /// A model with its cells at their reset values; the runtime joins its inputs.
    fn create(&self) -> Self::Model;
    /// The end of the model's register list ([`MappedMemory::extent`] of its [`ModelDef::REGISTERS`]), `None` for a
    /// model without registers.
    fn extent(&self) -> Option<u32> {
        Self::Model::REGISTERS.map(|table| table.extent)
    }
    /// Hands the description to `visitor` by the kind of its part: a model (the default), or a core
    /// (`#[model(core)]`) with its processor clock input.
    #[doc(hidden)]
    fn visit_part<V: PartVisitor<Self>>(visitor: V) -> V::Out {
        visitor.model()
    }
    /// The ends of every pin element of the model (each pin pair, and each element of a pin array), in port order:
    /// the build makes each one a pin port, which resolves its own drive while no net joins it (ports.md "Guarantees").
    /// The default has none: a hand-written description (generated code lists them).
    #[doc(hidden)]
    #[must_use]
    fn pin_ends() -> Vec<PinEnds> {
        Vec::new()
    }
}

/// What the build does with a description by the kind of its part ([`Description::visit_part`]): a model, or a core,
/// with the model's processor clock input, which the machine's run loop counts its cycles on (generated code and the
/// framework only).
#[doc(hidden)]
pub trait PartVisitor<D: Description> {
    /// What the visit gives.
    type Out;
    /// Visits the description of a model.
    fn model(self) -> Self::Out;
    /// Visits the description of a core whose processor clock is its input `processor_clock`.
    fn core(self, processor_clock: ModelInput<D::Model, Anchored<Clock>>) -> Self::Out
    where
        D::Model: crate::Cpu + Send;
}

/// The reset kinds of a model (model.md "Reset"): `#[derive(ResetKind)]` on a fieldless enum of at most 64 kinds,
/// `()` for a model with one kind.
pub trait ResetKind: Copy + Eq + Ord + Debug + 'static {
    /// Every kind, in index order.
    const ALL: &'static [Self];
    /// The kind's index in [`ResetKind::ALL`], below 64.
    fn index(self) -> usize;
}

/// The one reset kind of a model without `#[derive(ResetKind)]`.
impl ResetKind for () {
    const ALL: &'static [Self] = &[()];

    fn index(self) -> usize {
        0
    }
}

/// The resets a model's actions requested (`self.reset(kind)`) and the framework has not taken yet, one bit per kind
/// by [`ResetKind::index`]: the hidden field that `#[model]` generates ([`ModelDef::reset_request`]).
///
/// The generated reset writes the cells and restarts the anchors itself, in the action, so the action may load a
/// value after it; right after the action the framework takes the request and joins the inputs again (ports.md
/// "Joining"). Two requests in one action join every input that does not survive both kinds.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResetRequest {
    kinds: u64,
}

impl ResetRequest {
    /// Requests a reset of kind `kind`.
    pub fn request<K: ResetKind>(&mut self, kind: K) {
        self.kinds |= 1 << kind.index();
    }

    /// The requested kinds, taken: the request is empty after.
    pub(crate) fn take(&mut self) -> Self {
        std::mem::take(self)
    }

    /// Whether no reset is requested.
    pub(crate) const fn is_empty(self) -> bool {
        self.kinds == 0
    }

    /// The index of each requested kind, in index order.
    pub(crate) fn kinds(self) -> impl Iterator<Item = usize> {
        let mut kinds = self.kinds;
        std::iter::from_fn(move || {
            let index = (kinds != 0).then(|| kinds.trailing_zeros())?;
            kinds &= kinds - 1;
            usize::try_from(index).ok()
        })
    }
}

/// The framework's view of a `#[model]` model: what its instance runs (generated code only implements it).
#[doc(hidden)]
pub trait ModelDef: Sized + 'static {
    /// The model's description.
    type Description: Description<Model = Self>;
    /// The model's reset kinds.
    type Reset: ResetKind;
    /// The model's reactions (one per `#[on]` method, source order).
    type Reaction: Copy + Eq + Debug;
    /// The model's value outputs (one per `pub fn` output).
    type Output: Copy + Eq;
    /// The typed store of the changes the model's sampled inputs keep for their samplings: one [`Kept`] slot per
    /// sampled input of [`ModelDef::PORTS`], `()` for a model without one. The instance builds it once.
    type Inputs: InputStore<Self>;
    /// The typed store of the values of the model's value outputs: one [`OutputSlot`] per output of
    /// [`PortTable::outputs`], each with its output's count of ports, `()` for a model without one. The instance builds
    /// it once, by its `Default`.
    type Outputs: Default + Send;

    /// Runs the action of reaction `call.which` (an `#[on]` method) with what `call` hands it, its effects to `fx`.
    /// The default runs nothing: a model without reactions (`#[model]` implements it for every model).
    fn react<C: ReactionCall<Self>>(
        &mut self,
        call: Dispatch<'_, Self::Reaction, C>,
        fx: &mut Effects<'_>,
    ) {
        let _ = (call, fx);
    }

    /// Whether the `when` guard of reaction `call.which` passes, for the port and the change `call` hands it
    /// ([`ReactionDef::guard`]). The default passes everything (`#[model]` implements it for a model with guards).
    fn passes<C: ReactionInputs<Self>>(&self, call: &Dispatch<'_, Self::Reaction, C>) -> bool {
        let _ = call;
        true
    }

    /// The model's ports. The default has none (`#[model]` emits the table of a model with ports).
    const PORTS: PortTable<Self> = PortTable::EMPTY;

    /// The model's output ports in the order of their flat ports: the value outputs, then the stream outputs
    /// ([`ModelDef::PORTS`]), then the clock outputs ([`ModelDef::CLOCK_OUTPUTS`]). They name the outputs of a
    /// profile (profiling.md "Models, timers, and reconcile"). The default has none (`#[model]` emits the list of a
    /// model with outputs).
    const OUTPUT_PORTS: PortList = PortList::new(&[]);

    /// Hands the value of port `index` of value output `which` ([`PortTable::outputs`]) to `sink` with the output's
    /// slot in `outputs`: the call of its `pub fn`. The default hands nothing: a model without value outputs
    /// (`#[model]` implements it for a model with one).
    fn output<S: OutputSink>(
        &self,
        which: Self::Output,
        index: usize,
        outputs: &mut Self::Outputs,
        sink: &mut S,
    ) {
        let _ = (which, index, outputs, sink);
    }

    /// The timeline of `#[on(timeline)]` reaction `which` ([`ReactionSource::Timeline`]) evaluated at `at`
    /// ([`Watch::of`]; [`Watch::seek`] or [`Watch::filtered`] for a guard that filters each change), `None` while its
    /// `when` guard is false: a view, which reads cells and changes nothing. The framework schedules the reaction at
    /// the timeline's next change and runs it there through
    /// [`ModelDef::react`]. The default watches nothing: a model without such a reaction (`#[model]` implements it
    /// for a model with one).
    fn trigger(&self, which: Self::Reaction, at: Instant) -> Option<Watch> {
        let _ = (which, at);
        None
    }

    /// The model's bus registers, `None` without registers (kept until targets are placed through the address
    /// spaces).
    const REGISTERS: Option<MappedMemory<Self>>;

    /// The model's access rules (`#[access(..)]`, model.md "Access rules"), `None` without one: of an access to the
    /// register of the index with the attributes, the bits the rules hide, or the error of the first rule that
    /// refuses; `None` for a register no rule covers. A chain's walk runs them in front of the window's fields
    /// ([`crate::Instance::rules`]). The default has none (`#[model]` emits the rules of a model with one).
    const RULES: Option<crate::regs::methods::Rules<Self>> = None;

    /// The model's selector (`impl Selector for Model`, memory-access.md "Selectors"), `None` without one: its value
    /// into the kept value, and whether it changed ([`crate::__private::select`]). The machine computes it through
    /// [`crate::Instance::select`]. The default has none (`#[model]` wires the selector of a model with one).
    const SELECTOR: Option<crate::__private::Select<Self>> = None;

    /// Writes every cell not marked to survive `kind` to its reset value through the tracked path (what
    /// `self.reset(kind)` writes). Only the model's own `self.reset(kind)` calls it, so the default writes nothing: a
    /// model that never resets itself (`#[model]` implements it for every model).
    fn reset_cells(&mut self, kind: Self::Reset) {
        let _ = kind;
    }

    /// Restarts the anchor of each `#[continuous]` method not marked to survive `kind`
    /// ([`crate::__private::restart_anchor`] on its slot): it is anchored afresh at its next read, a counter at 0 and
    /// a clock's phase from that instant. `self.reset(kind)` calls it after [`ModelDef::reset_cells`]. The
    /// default restarts nothing: a model without `#[continuous]` methods (`#[model]` implements it for a model with
    /// one).
    fn restart_anchors(&mut self, kind: Self::Reset) {
        let _ = kind;
    }

    /// The cell of the wire's resolution in the pin pair whose input half is port `index` of input `input`
    /// ([`Pin::resolved`](crate::Pin::resolved)), `None` for an input that is no pin pair's half: where a pin's
    /// wire writes its resolution beside the level. The default has none: a model without pin pairs (`#[model]`
    /// implements it for a model with one).
    fn pin_resolved(&mut self, input: u16, index: usize) -> Option<&mut State<crate::Resolved>> {
        let _ = (input, index);
        None
    }

    /// The wire's resolution in the pin pair whose input half is port `index` of input `input`, as its cell holds it
    /// ([`ModelDef::pin_resolved`]), `None` for an input that is no pin pair's half: the last resolution a pin in no
    /// net resolves its own drive after (ports.md "Guarantees"). The default has none, as [`ModelDef::pin_resolved`]'s.
    fn pin_level(&self, input: u16, index: usize) -> Option<crate::Resolved> {
        let _ = (input, index);
        None
    }

    /// The key of the polled pin pair whose input half is port `index` of input `input` while it is lazy, to set
    /// ([`Pin::is_lazy`](crate::Pin::is_lazy)), `None` for an input that is no polled pin pair's half: the machine
    /// marks a polled pin in no net and without a tap (ports.md "Guarantees"), and a peek gives its walked resolution
    /// under the key. The default has none.
    fn pin_lazy(&mut self, input: u16, index: usize) -> Option<&mut Option<u32>> {
        let _ = (input, index);
        None
    }

    /// Resolves each lazy pin's own drive at the current instant
    /// ([`Pin::resolve_alone`](crate::Pin::resolve_alone)): `self.reset()` calls it before it resets the cells, so
    /// the drive before the reset is the pin's last resolution (ports.md "Guarantees"). The default resolves nothing:
    /// a model without polled pin pairs.
    fn resolve_lone_pins(&mut self) {}

    /// The resets the model's actions requested (its hidden field, [`ResetRequest`]): after each action the
    /// framework takes them and joins the inputs again. The default requests none: a model that never resets
    /// (`#[model]` implements it for every model).
    fn reset_request(&mut self) -> Option<&mut ResetRequest> {
        None
    }

    /// Visits every cell of the model in declaration order, then its register fields.
    fn visit_cells<V: ModelCellVisitor>(&mut self, visitor: &mut V);

    /// Reads every cell of the model in the order of [`ModelDef::visit_cells`]: the snapshot's visit.
    fn save_cells<V: CellReader>(&self, reader: &mut V);

    /// The slots of the model's `#[continuous]` methods (`()` without one): a field of the model, which
    /// [`ModelDef::visit_cells`] and [`ModelDef::save_cells`] visit after its cells ([`ModelCellVisitor::anchors`]), so
    /// the tracking places them and the snapshot holds their carried parts.
    type Anchors: AnchorSlots;
    /// The number of the model's `#[continuous]` methods, indexed in method order. The default is none.
    const CONTINUOUS: usize = 0;
    /// The commit of an instant: each `#[continuous]` method whose memo is red evaluated once, then the carried
    /// part of each stored where it changed. The default commits nothing: a model without `#[continuous]` methods
    /// (`#[model]` implements it for every model).
    fn commit_anchors(&mut self, commit: &mut AnchorCommit<'_>) {
        let _ = commit;
    }
    /// The clock output port of each `#[continuous]` method in method order (a `pub` one), `None` for a method
    /// that is no output. The output ports are one space: the flat ports of the value outputs, then the stream
    /// outputs ([`PortTable`]), then the clock outputs. The default is none.
    const CLOCK_OUTPUTS: &'static [Option<usize>] = &[];
    /// The anchored clock of `#[continuous]` clock output `index`, `None` for any other index. The default has
    /// none: a model without clock outputs.
    fn continuous_clock(&self, index: usize) -> Option<Anchored<Clock>> {
        let _ = index;
        None
    }
    /// Visits every clock input with its input port index, in index order. The default visits none: a model
    /// without clock inputs (`#[model]` implements it for every model).
    fn visit_clocks(&self, visit: impl FnMut(usize, &Anchored<Clock>)) {
        let _ = visit;
    }

    /// Whether the model masters the bus (an action takes the hidden `bus` parameter, which GPDMA and the test
    /// masters keep until their rewrite on transfer masters).
    const BUS_MASTER: bool = false;
    /// The names of the model's master ports in port order ([`MasterPorts`](crate::middleware::MasterPorts)), so the
    /// machine build knows each, attached or not: a port without a name of its own (`()`, a numbered port) has `""`.
    /// The default has none: a model that is no master (`#[model]` implements it for a model with `MasterPorts`).
    #[doc(hidden)]
    #[must_use]
    fn master_ports() -> Vec<&'static str> {
        Vec::new()
    }
    /// The model's [`Deferral`] field, `None` for a model that is no deferred writer (GPDMA's `#[catch_up]`): the
    /// field [`ModelDef::visit_cells`] and [`ModelDef::save_cells`] visit in its place
    /// ([`ModelCellVisitor::deferral`]), which the instance has its owner decide after a handler that wrote it and at a
    /// relink. The default is `None`.
    fn deferral(&mut self) -> Option<&mut Deferral> {
        None
    }
    /// Runs the `#[catch_up]` method of a deferred writer with `req` (nothing for any other model). The default
    /// runs nothing: a model that is no deferred writer ([`ModelDef::deferral`] `None`).
    fn on_catch_up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {
        let _ = (req, bus);
    }
}

/// A reaction the framework runs ([`ModelDef::react`]): which one, and what its call hands it.
#[doc(hidden)]
#[derive(Debug)]
pub struct Dispatch<'a, R, C> {
    /// The reaction.
    pub which: R,
    /// What the framework hands it.
    pub call: &'a mut C,
}

/// What the framework hands a reaction: the model's kept inputs with the port it reacts to, and the hidden
/// bus.
///
/// A generated reaction to input `x` reads its change as `call.inputs().x.change(call.port())`, its port in a group
/// as `call.inputs().x.index(call.port())` ([`Kept::change`], [`Kept::index`]), and the items of a stream input as
/// `call.inputs().x.items()` ([`KeptStream::items`]), typed by the input's slot. A generated trigger reads its change,
/// and checks its filter, at `call.due()`.
#[doc(hidden)]
pub trait ReactionCall<M: ModelDef>: ReactionInputs<M> {
    /// The hidden `bus` parameter of a reaction (GPDMA's and the test masters', until their rewrite on transfer
    /// masters): only a reaction that names it calls it, and naming it makes the model a bus master
    /// ([`ModelDef::BUS_MASTER`]).
    fn bus(&mut self) -> &mut dyn Bus;

    /// The instant the reaction's change came at: a trigger's entry's due instant, before the handler's own where
    /// the entry runs late; the handler's instant for a reaction to an input.
    fn due(&self) -> Instant;
}

/// What a reaction's `when` guard reads of its call ([`ModelDef::passes`]), and what a reaction reads besides the
/// bus ([`ReactionCall`]).
#[doc(hidden)]
pub trait ReactionInputs<M: ModelDef> {
    /// The model's kept inputs: the reacting input's slot holds the change its sampling delivered.
    fn inputs(&self) -> &M::Inputs;
    /// The position of the reacting port in its input (0 for a single port).
    fn port(&self) -> usize;
}

/// A visit of a model's cells ([`ModelDef::visit_cells`]): the framework's placement, snapshot, and restore visit
/// them in one order (generated code only calls it).
///
/// The bound of [`ModelCellVisitor::cell`] is the rule of model.md "Cells": a cell's value is `PartialEq` (a change at
/// the commit), `Clone`, and serializable (the snapshot). `State` meets none of them, so a cell inside a cell's
/// value (`State<Vec<State<u8>>>`) doesn't compile: every cell has a place.
#[doc(hidden)]
pub trait ModelCellVisitor {
    /// Visits the cell `cell`.
    fn cell<T: PartialEq + Clone + Serialize + DeserializeOwned>(&mut self, cell: &mut State<T>);
    /// Visits the cell of the sampled input `input`; the placement's visit also gives the input its identity, the
    /// id of that cell ([`Countable`]).
    fn sampled<T: Sampleable<Held: PartialEq + Clone + Serialize + DeserializeOwned>>(
        &mut self,
        input: &mut Sampled<T>,
    ) {
        self.cell(input.cell());
    }
    /// Visits the array cell `cell`, which the framework serializes itself for any `N` (serde covers up to 32).
    fn array<T: PartialEq + Clone + Serialize + DeserializeOwned, const N: usize>(
        &mut self,
        cell: &mut State<[T; N]>,
    );
    /// Visits the stamp `stamp`.
    fn stamp(&mut self, stamp: &mut Stamp);
    /// Visits the noted store `store` of a noted input (its note count is a cell; the snapshot holds it whole).
    fn noted<T: PartialEq + Clone + Serialize + DeserializeOwned>(
        &mut self,
        store: &mut noted::NotedLines<T>,
    );
    /// Visits the stream output `stream` (a `Stream<T>` field): one cell, which a push writes; the snapshot holds its
    /// count and its retained items whole.
    fn stream<T: StreamItem>(&mut self, stream: &mut Stream<T>);
    /// Visits the register fields of `block`.
    fn fields<B: RegisterBlock + Cells + Serialize + DeserializeOwned>(&mut self, block: &mut B);
    /// Visits the slots of the model's `#[continuous]` methods ([`ModelDef::Anchors`]): two cells per method, the
    /// carried part of its last committed result and the load or restart queued in the instant, of which the
    /// snapshot holds the carried part.
    fn anchors<A: AnchorSlots>(&mut self, slots: &mut A);
    /// Visits the [`Deferral`] field of a deferred writer ([`ModelDef::deferral`]): one framework cell, its ranges
    /// with their grants, which the snapshot holds (deferral.rs).
    fn deferral(&mut self, deferral: &mut Deferral);
}

/// The read-only visit of a model's cells ([`ModelDef::save_cells`]): the snapshot's, which takes the machine by
/// `&self`. It reads the cells in the order of the [`ModelCellVisitor`] visit, so a restore reads what a save wrote
/// (generated code only calls it).
#[doc(hidden)]
pub trait CellReader {
    /// Reads the cell `cell`.
    fn cell<T: PartialEq + Clone + Serialize + DeserializeOwned>(&mut self, cell: &State<T>);
    /// Reads the array cell `cell`, which the framework serializes itself for any `N` (serde covers up to 32).
    fn array<T: PartialEq + Clone + Serialize + DeserializeOwned, const N: usize>(
        &mut self,
        cell: &State<[T; N]>,
    );
    /// Reads the stamp `stamp`.
    fn stamp(&mut self, stamp: &Stamp);
    /// Reads the noted store `store` of a noted input.
    fn noted<T: PartialEq + Clone + Serialize + DeserializeOwned>(
        &mut self,
        store: &noted::NotedLines<T>,
    );
    /// Reads the stream output `stream`.
    fn stream<T: StreamItem>(&mut self, stream: &Stream<T>);
    /// Reads the register fields of `block`.
    fn fields<B: RegisterBlock + Cells + Serialize + DeserializeOwned>(&mut self, block: &B);
    /// Reads the slots of the model's `#[continuous]` methods ([`ModelDef::Anchors`]).
    fn anchors<A: AnchorSlots>(&mut self, slots: &A);
    /// Reads the [`Deferral`] field of a deferred writer.
    fn deferral(&mut self, deferral: &Deferral);
}
