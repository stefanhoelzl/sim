//! The inputs of a `#[model]` model's instance (ports.md "Inputs"): what a wire hands a [`Sampled`] or a [`Polled`]
//! input, the change a sampled input keeps until its sampling, and the reaction the sampling runs.
//!
//! A sampled input's field holds only the delivered value. The value kept for its sampling lives in the model's
//! typed store of kept inputs ([`ModelDef::Inputs`]): one [`Kept`] slot per sampled input, built with the instance
//! and never again, so a delivery, a sampling, and a reaction allocate nothing and call no `dyn` method.
//!
//! ```text
//!  wire ──► ModelInput (typed accessor) ──► KeptPort<V> ── sampling ──► Sampled<V> ──► #[on] reaction
//!                                           in M::Inputs   (a visit)     the field     (Kept::change)
//! ```

use std::fmt::{self, Debug};
use std::num::NonZeroU32;

use serde::Serialize;
use serde::de::DeserializeOwned;
use sim_types::Instant;

use crate::model::{
    Dispatch, Each, GuardKind, InputKind, InputValue, ModelDef, PortIndex, ReactionCall,
    ReactionDef, ReactionInputs, ReactionSource, Sampleable, Sampled, Stream,
};
use crate::state::{self, StateError};
use crate::{Anchored, Bus, Change, Clock, SimDuration, State, Timeline};

/// Where a wire hands its value: input `input` of the port table of `M`, port `index` of it, and the field of that
/// port (the description's input handle carries it; generated code only).
#[doc(hidden)]
pub struct ModelInput<M: ModelDef, V> {
    /// The input's index in [`crate::model::PortTable::inputs`].
    pub input: u16,
    /// The port of the input (0 for a single port).
    pub index: usize,
    /// The port's field.
    pub field: InputField<M, V>,
}

impl<M: ModelDef, V> Debug for ModelInput<M, V> {
    /// The input and its port; the field is generated code.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelInput")
            .field("input", &self.input)
            .field("index", &self.index)
            .field("field", &self.field)
            .finish()
    }
}

impl<M: ModelDef, V> Clone for ModelInput<M, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M: ModelDef, V> Copy for ModelInput<M, V> {}

/// The typed accessor of a sampled port of `M` that carries `V`: for the port at an index of its input, its kept
/// change in the model's store and its field.
#[doc(hidden)]
pub type SampledField<M, V> = for<'a> fn(
    &'a mut <M as ModelDef>::Inputs,
    &'a mut M,
    usize,
) -> (&'a mut KeptPort<V>, &'a mut State<V>);

/// The typed accessor of a noted input of `M` that carries `V`: its store in the model, one line per port.
#[doc(hidden)]
pub type NotedField<M, V> = fn(&mut M) -> &mut crate::model::noted::NotedLines<V>;

/// The field of an input port of `M` that carries `V`.
#[doc(hidden)]
pub enum InputField<M: ModelDef, V> {
    /// A sampled input's kept change and field.
    Sampled(SampledField<M, V>),
    /// A polled input's field: the cell of its [`Polled`] port, which holds the source's value.
    Polled(fn(&mut M, usize) -> &mut State<V>),
    /// A noted input's store: one line per port of the input, the line the port's index.
    Noted(NotedField<M, V>),
}

impl<M: ModelDef, V> Debug for InputField<M, V> {
    /// The form of the input; the accessor is generated code.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Sampled(_) => "Sampled",
            Self::Polled(_) => "Polled",
            Self::Noted(_) => "Noted",
        })
    }
}

impl<M: ModelDef, V> Clone for InputField<M, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M: ModelDef, V> Copy for InputField<M, V> {}

/// The ports of one sampled input of a model: a [`Sampled`] field, or an [`Each`] group of them (generated code
/// only).
#[doc(hidden)]
pub trait SampledGroup {
    /// The index of a port: `()` for a single port.
    type Index: PortIndex;
    /// The value type of the ports' `Sampled<T>`.
    type Param: Sampleable<Held = Self::Value>;
    /// The value the ports carry and their fields hold ([`Sampleable::Held`]).
    type Value: InputValue + Serialize + DeserializeOwned;
    /// The port at `index`.
    fn port(&mut self, index: Self::Index) -> &mut Sampled<Self::Param>;
}

impl<T: Sampleable<Held: InputValue + Serialize + DeserializeOwned>> SampledGroup for Sampled<T> {
    type Index = ();
    type Param = T;
    type Value = T::Held;

    fn port(&mut self, (): ()) -> &mut Self {
        self
    }
}

impl<I: PortIndex, T: Sampleable<Held: InputValue + Serialize + DeserializeOwned>> SampledGroup
    for Each<I, Sampled<T>>
{
    type Index = I;
    type Param = T;
    type Value = T::Held;

    fn port(&mut self, index: I) -> &mut Sampled<T> {
        &mut self[index]
    }
}

/// The kept change of one sampled port of type `V` (generated code names the type in its accessors only).
#[doc(hidden)]
pub struct KeptPort<V> {
    /// The source's value since its last change, while a sampling waits.
    pending: Option<V>,
    /// The waiting sampling is the delivery of a join: it runs no reaction.
    joining: bool,
    /// The change of the last sampling.
    change: Change<V>,
}

impl<V> Debug for KeptPort<V> {
    /// Whether a sampling waits, and whether it is a join's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeptPort")
            .field("waits", &self.pending.is_some())
            .field("joining", &self.joining)
            .finish_non_exhaustive()
    }
}

impl<V: InputValue> KeptPort<V> {
    /// A port with nothing kept, its last change from and to `unconnected`.
    fn new(unconnected: V) -> Self {
        Self {
            pending: None,
            joining: false,
            change: Change::new(unconnected, unconnected),
        }
    }
}

impl<V: InputValue> KeptPort<V> {
    /// The source changed to `value` while the port delivers `delivered`: kept for the sampling. Whether a sampling
    /// is asked for: none if one waits already (it takes the value), or if nothing changed.
    fn keep(&mut self, delivered: V, value: V) -> bool {
        if self.pending.is_some() {
            self.pending = Some(value);
            return false;
        }
        let changed = delivered != value;
        if changed {
            self.pending = Some(value);
        }
        changed
    }

    /// The port joins its source's value `value` (ports.md "Joining"): `field` delivers it at once, and the next
    /// sampling delivers the source's value then, with no reaction. Whether the field changed.
    fn join(&mut self, field: &mut State<V>, value: V) -> bool {
        self.pending = Some(value);
        self.joining = true;
        take(field, value)
    }

    /// The port joins its source again (a reset of its model): the source's current value, the kept one if a
    /// sampling waits, else the delivered one, is joined as at [`KeptPort::join`]. Whether the field changed.
    fn rejoin(&mut self, field: &mut State<V>) -> bool {
        let value = self.pending.unwrap_or(**field);
        self.join(field, value)
    }

    /// The port leaves the watch set (its guard turned false): `field` takes the kept value, if one waits, as the
    /// source's current value, and nothing waits any more. Whether the field changed.
    fn leave(&mut self, field: &mut State<V>) -> bool {
        self.joining = false;
        self.pending.take().is_some_and(|value| take(field, value))
    }

    /// The sampling: `field` takes the kept value, if one waits. Whether the field changed, and whether its
    /// reaction runs: the field changed, and the sampling is no join's.
    fn latch(&mut self, field: &mut State<V>) -> (bool, bool) {
        let joining = std::mem::take(&mut self.joining);
        let from = **field;
        match self.pending.take() {
            Some(value) if value != from => {
                **field = value;
                self.change = Change::new(from, value);
                (true, !joining)
            }
            // Nothing waits, or a pulse between two samplings: no change.
            _ => (false, false),
        }
    }
}

/// `field` takes `value`, written only if it differs, so a reader of the field stays green when it doesn't. Whether
/// it changed.
fn take<V: InputValue>(field: &mut State<V>, value: V) -> bool {
    let changed = **field != value;
    if changed {
        **field = value;
    }
    changed
}

/// A port of group `G` with its kept change.
type PortOf<G> = (
    <G as SampledGroup>::Index,
    KeptPort<<G as SampledGroup>::Value>,
);

/// The kept changes of the ports of one sampled input `G`, one per port by type, built once with the instance
/// (a slot of [`ModelDef::Inputs`]; generated code only).
#[doc(hidden)]
pub struct Kept<G: SampledGroup> {
    ports: Box<[PortOf<G>]>,
}

impl<G: SampledGroup> Default for Kept<G> {
    /// Every port of `G` by type, nothing kept.
    fn default() -> Self {
        let indices = (0..G::Index::COUNT).filter_map(G::Index::from_index);
        Self {
            ports: (indices.map(|index| (index, KeptPort::new(G::Param::unconnected())))).collect(),
        }
    }
}

impl<G: SampledGroup> Debug for Kept<G> {
    /// Each port by its index.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ports = self.ports.iter().map(|(index, port)| (index, port));
        f.debug_map().entries(ports).finish()
    }
}

impl<G: SampledGroup> Kept<G> {
    /// The kept change of port `port` (its position in the input) with its field in `group`: what a sampled port's
    /// accessor returns.
    pub fn at<'a>(
        &'a mut self,
        port: usize,
        group: &'a mut G,
    ) -> (&'a mut KeptPort<G::Value>, &'a mut State<G::Value>) {
        let (index, kept) = &mut self.ports[port];
        (kept, group.port(*index).cell())
    }

    /// The change the last sampling of port `port` delivered: a reaction's [`Change`].
    #[must_use]
    pub fn change(&self, port: usize) -> &Change<G::Value> {
        &self.ports[port].1.change
    }

    /// The index of port `port` in its group: a reaction's port.
    #[must_use]
    pub fn index(&self, port: usize) -> G::Index {
        self.ports[port].0
    }

    /// Appends the state of every port in the snapshot format, in port order: the kept value, the join, and the
    /// change of the last sampling (a reaction of its instant still to run reads it).
    pub(crate) fn save(&self, out: &mut Vec<u8>) {
        for (_, port) in &self.ports {
            let change = (port.change.from(), port.change.to());
            out.extend_from_slice(&state::encode(&(port.pending, port.joining, change)));
        }
    }

    /// Reads the state of every port from the front of `bytes`, in port order, and takes it if `write`.
    pub(crate) fn load(&mut self, bytes: &mut &[u8], write: bool) -> Result<(), StateError> {
        type Saved<V> = (Option<V>, bool, (V, V));
        for (_, port) in &mut self.ports {
            let ((pending, joining, (from, to)), rest) = state::take::<Saved<G::Value>>(bytes)?;
            *bytes = rest;
            if write {
                (port.pending, port.joining) = (pending, joining);
                port.change = Change::new(from, to);
            }
        }
        Ok(())
    }
}

/// The bounds of a stream's item that a sampled input keeps: it copies, and it has a snapshot form.
#[doc(hidden)]
pub trait StreamItem: Clone + Serialize + DeserializeOwned + Send + 'static {}

impl<T: Clone + Serialize + DeserializeOwned + Send + 'static> StreamItem for T {}

/// The typed accessors of a sampled stream input of `M` with items `T`: its kept items in the model's store, and its
/// field. Two accessors, so the kept items take the items of a source that is a field of the same model while the
/// model is only read, and no code moves the source's cell.
#[doc(hidden)]
pub type StreamField<M, T> = (
    fn(&mut <M as ModelDef>::Inputs) -> &mut KeptStream<T>,
    fn(&mut M) -> &mut Sampled<Stream<T>>,
);

/// The typed accessor of a noted stream input of `M` with items `T`: its store in the model (a requester's
/// acknowledges, until the handshake rebuild replaces noted inputs).
#[doc(hidden)]
pub type NotedStreamField<M, T> = fn(&mut M) -> &mut crate::model::noted::NotedStream<T>;

/// The field of a stream input of `M` with items `T`.
#[doc(hidden)]
pub enum StreamInput<M: ModelDef, T> {
    /// A sampled stream's kept items and field.
    Sampled(StreamField<M, T>),
    /// A noted stream's store: each item a noted occurrence.
    Noted(NotedStreamField<M, T>),
}

impl<M: ModelDef, T> Clone for StreamInput<M, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M: ModelDef, T> Copy for StreamInput<M, T> {}

impl<M: ModelDef, T> Debug for StreamInput<M, T> {
    /// The form of the input; the accessor is generated code.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Sampled(_) => "Sampled",
            Self::Noted(_) => "Noted",
        })
    }
}

/// Where a source stream hands its items: input `input` of the port table of `M` (a [`Sampled`] or a noted stream)
/// and its field (the description's input handle carries it; generated code only).
#[doc(hidden)]
pub struct ModelStream<M: ModelDef, T> {
    /// The input's index in [`crate::model::PortTable::inputs`].
    pub input: u16,
    /// The input's field.
    pub field: StreamInput<M, T>,
}

impl<M: ModelDef, T> Debug for ModelStream<M, T> {
    /// The input; the field is generated code.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelStream")
            .field("input", &self.input)
            .finish_non_exhaustive()
    }
}

impl<M: ModelDef, T> Clone for ModelStream<M, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M: ModelDef, T> Copy for ModelStream<M, T> {}

/// The items of a sampled stream input (ports.md "Streams"): those its source appended since its last sampling,
/// kept for the next one, and those the last sampling delivered (a slot of [`ModelDef::Inputs`]; generated code
/// only). Both lists keep their capacity, so a stream in steady state allocates nothing.
#[doc(hidden)]
pub struct KeptStream<T> {
    /// How many items of the source the input has taken: delivered, kept, or only counted.
    taken: u64,
    /// The items since the last sampling, while a sampling waits.
    pending: Vec<T>,
    /// The items the last sampling delivered.
    delivered: Vec<T>,
}

impl<T> Default for KeptStream<T> {
    /// Nothing taken.
    fn default() -> Self {
        Self {
            taken: 0,
            pending: Vec::new(),
            delivered: Vec::new(),
        }
    }
}

impl<T> Debug for KeptStream<T> {
    /// The counts of taken, kept, and delivered items.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeptStream")
            .field("taken", &self.taken)
            .field("pending", &self.pending.len())
            .field("delivered", &self.delivered.len())
            .finish()
    }
}

/// What a stream input did with its source's items ([`KeptStream::keep`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Took {
    /// Items are kept, and none waited: the sampling is asked for.
    Asked,
    /// Items are kept for the sampling that waits, or nothing came.
    Kept,
    /// The input doesn't watch: its field is to count the items.
    Counted,
}

impl<T: StreamItem> KeptStream<T> {
    /// The items the last sampling delivered: a reaction's items.
    #[must_use]
    pub fn items(&self) -> &[T] {
        &self.delivered
    }

    /// The source holds `stream`: an input that watches (`watch`) keeps the items it has not taken; one that doesn't
    /// (its guard is false, its sampling clock stands) keeps none, and its field is to count them.
    fn keep(&mut self, stream: &Stream<T>, watch: bool) -> Took {
        let fresh = stream.since(self.taken);
        self.taken = stream.count();
        if !watch {
            self.pending.clear();
            return Took::Counted;
        }
        let asked = self.pending.is_empty() && !fresh.is_empty();
        self.pending.extend_from_slice(fresh);
        if asked { Took::Asked } else { Took::Kept }
    }

    /// The input joins its source, which has held `count` items (ports.md "Joining"): it counts every item,
    /// delivers none of them, and keeps nothing.
    fn join(&mut self, count: u64, field: &mut Sampled<Stream<T>>) {
        self.taken = count;
        self.rejoin(field);
    }

    /// The input joins its source again (a reset of its model): every item it has taken counts, none is delivered,
    /// and nothing is kept.
    fn rejoin(&mut self, field: &mut Sampled<Stream<T>>) {
        self.pending.clear();
        self.delivered.clear();
        count(field, self.taken);
    }

    /// The input leaves the watch set (its guard turned false): the kept items are counted, not delivered.
    fn leave(&mut self, field: &mut Sampled<Stream<T>>) {
        self.pending.clear();
        count(field, self.taken);
    }

    /// The sampling: the kept items are delivered and `field` counts them. Whether the reaction runs: items came.
    fn latch(&mut self, field: &mut Sampled<Stream<T>>) -> bool {
        self.delivered.clear();
        std::mem::swap(&mut self.pending, &mut self.delivered);
        let fresh = !self.delivered.is_empty();
        if fresh {
            count(field, self.taken);
        }
        fresh
    }

    /// Appends the taken count, the kept items, and the items the last sampling delivered (a reaction of its instant
    /// still to run reads them) in the snapshot format.
    pub(crate) fn save(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&state::encode(&(
            self.taken,
            &self.pending,
            &self.delivered,
        )));
    }

    /// Reads the taken count and the kept and delivered items from the front of `bytes`, and takes them if `write`.
    pub(crate) fn load(&mut self, bytes: &mut &[u8], write: bool) -> Result<(), StateError> {
        let ((taken, pending, delivered), rest) = state::take::<(u64, Vec<T>, Vec<T>)>(bytes)?;
        *bytes = rest;
        if write {
            self.taken = taken;
            self.pending.clear();
            self.pending.extend(pending);
            self.delivered.clear();
            self.delivered.extend(delivered);
        }
        Ok(())
    }
}

/// The stream field `field` counts `taken` items. Whether that changed it (only then is the cell written).
fn count<T: StreamItem>(field: &mut Sampled<Stream<T>>, taken: u64) -> bool {
    let changed = field.count() != taken;
    if changed {
        field.cell().taken(taken);
    }
    changed
}

/// The typed store of a model's kept inputs ([`ModelDef::Inputs`]): one [`Kept`] slot per sampled input, `()` for a
/// model without one (generated code only).
#[doc(hidden)]
pub trait InputStore<M>: Default + Send {
    /// Visits the slot of each sampled input with its index in the port table and its field in `model`, in table
    /// order.
    fn visit<V: KeptVisitor>(&mut self, model: &mut M, visitor: &mut V);
    /// Reads the slot of each sampled input in the order of [`InputStore::visit`].
    fn read<V: KeptReader>(&self, reader: &mut V);
}

/// A model without sampled inputs keeps nothing.
impl<M> InputStore<M> for () {
    fn visit<V: KeptVisitor>(&mut self, _: &mut M, _: &mut V) {}

    fn read<V: KeptReader>(&self, _: &mut V) {}
}

/// A visit of a model's kept inputs ([`InputStore::visit`]).
#[doc(hidden)]
pub trait KeptVisitor {
    /// Visits the slot `kept` of input `input` (its index in the port table) with the input's field `group`.
    fn slot<G: SampledGroup>(&mut self, input: usize, kept: &mut Kept<G>, group: &mut G);
    /// Visits the slot `kept` of stream input `input` with the input's field `field`.
    fn stream<T: StreamItem>(
        &mut self,
        input: usize,
        kept: &mut KeptStream<T>,
        field: &mut Sampled<Stream<T>>,
    );
}

/// A read-only visit of a model's kept inputs ([`InputStore::read`]).
#[doc(hidden)]
pub trait KeptReader {
    /// Reads the slot `kept`.
    fn slot<G: SampledGroup>(&mut self, kept: &Kept<G>);
    /// Reads the slot `kept` of a stream input.
    fn stream<T: StreamItem>(&mut self, kept: &KeptStream<T>);
}

/// The sampling clock of an input of `M`: a clock the model holds, `None` for the root clock.
type SamplingClock<M> = Option<fn(&M) -> Anchored<Clock>>;

/// What a sampled port's [`Inputs::keep`] did.
pub(super) enum Keep {
    /// The value is kept, and the sampling of this flat port is asked for.
    Asked(usize),
    /// Nothing is asked: a sampling waits already, nothing changed, or an unwatched port took the value in its field
    /// (`true` if that changed it).
    Taken(bool),
}

/// A port whose guard changed ([`Inputs::reguard`]).
#[derive(Clone, Copy)]
pub(super) enum Rewatched {
    /// It joined, with the sampling that delivers its source's value (`None` while its clock is stopped).
    Joined(Option<(Instant, Option<u64>)>),
    /// It left the watch set: its sampling in flight is dropped.
    Left,
}

/// Port `port` of input `input` joins (`watch`) or leaves the watch set.
struct Rewatch {
    input: usize,
    port: usize,
    watch: bool,
    /// Whether a clock port's field changed (the samplings on it move).
    moved: bool,
}

impl KeptVisitor for Rewatch {
    fn slot<G: SampledGroup>(&mut self, input: usize, kept: &mut Kept<G>, group: &mut G) {
        if input == self.input {
            let (kept, field) = kept.at(self.port, group);
            let changed = if self.watch {
                let value = **field;
                kept.join(field, value)
            } else {
                kept.leave(field)
            };
            self.moved = G::Value::CLOCK & changed;
        }
    }

    /// A stream that joins has counted every item while it didn't watch; one that leaves counts its kept items.
    fn stream<T: StreamItem>(
        &mut self,
        input: usize,
        kept: &mut KeptStream<T>,
        field: &mut Sampled<Stream<T>>,
    ) {
        if input == self.input && !self.watch {
            kept.leave(field);
        }
    }
}

/// The sampling of port `port` of input `input`: the port latches. `fresh`: whether its reaction runs.
struct Latch {
    input: usize,
    port: usize,
    fresh: bool,
    /// Whether a clock port's field changed (the samplings on it move).
    moved: bool,
}

impl KeptVisitor for Latch {
    fn slot<G: SampledGroup>(&mut self, input: usize, kept: &mut Kept<G>, group: &mut G) {
        if input == self.input {
            let (kept, field) = kept.at(self.port, group);
            let changed;
            (changed, self.fresh) = kept.latch(field);
            self.moved = G::Value::CLOCK & changed;
        }
    }

    fn stream<T: StreamItem>(
        &mut self,
        input: usize,
        kept: &mut KeptStream<T>,
        field: &mut Sampled<Stream<T>>,
    ) {
        if input == self.input {
            self.fresh = kept.latch(field);
        }
    }
}

/// The ports a reset rejoins: of each input that doesn't survive it (`survives` of its index is false), its watched
/// ports (`watched` by flat port, from `first`).
struct RejoinPorts<'a> {
    first: &'a [usize],
    watched: &'a [bool],
    survives: &'a dyn Fn(usize) -> bool,
}

impl RejoinPorts<'_> {
    /// The first flat port of input `input` with the positions of its ports that rejoin.
    fn of(&self, input: usize) -> (usize, impl Iterator<Item = usize> + use<'_>) {
        let first = self.first[input];
        let count = if (self.survives)(input) {
            0
        } else {
            self.first[input + 1] - first
        };
        let watched = &self.watched[first..first + count];
        (first, (0..count).filter(move |&port| watched[port]))
    }

    /// Whether input `input` rejoins.
    fn rejoins(&self, input: usize) -> bool {
        !(self.survives)(input)
    }
}

/// A reset: each port of `ports` joins its source again; `rejoined` gets, per flat port, whether its join asks for a
/// sampling (a value port) or only drops the sampling in flight (a stream).
struct Rejoin<'a> {
    ports: RejoinPorts<'a>,
    rejoined: &'a mut [Option<bool>],
    /// Whether a clock port's field changed (the samplings on it move).
    moved: bool,
}

impl KeptVisitor for Rejoin<'_> {
    fn slot<G: SampledGroup>(&mut self, input: usize, kept: &mut Kept<G>, group: &mut G) {
        let (first, ports) = self.ports.of(input);
        for port in ports {
            let (kept, field) = kept.at(port, group);
            let changed = kept.rejoin(field);
            self.moved |= G::Value::CLOCK & changed;
            self.rejoined[first + port] = Some(true);
        }
    }

    /// A stream input rejoins whether or not it watches: it counts its items and delivers none.
    fn stream<T: StreamItem>(
        &mut self,
        input: usize,
        kept: &mut KeptStream<T>,
        field: &mut Sampled<Stream<T>>,
    ) {
        if self.ports.rejoins(input) {
            kept.rejoin(field);
            self.rejoined[self.ports.first[input]] = Some(false);
        }
    }
}

/// The inputs of an instance of `M`: the first flat port of each input of its port table, the model's store of kept
/// changes, and the watch of each port (the timer queue keeps the latch of an instant's samplings with their
/// entries).
pub(super) struct Inputs<M: ModelDef> {
    /// The first flat port of each input, then the number of flat ports.
    first: Box<[usize]>,
    store: M::Inputs,
    /// Per flat port, whether it is watched: false while the `when` guard of each reaction to its input, guards
    /// that name no `change`, is false.
    watched: Box<[bool]>,
    /// Per flat port, what the last reset's rejoin did to it ([`Inputs::rejoin`]) until the instance takes it: `true`
    /// a join that asks for a sampling, `false` a stream that only drops its sampling in flight.
    rejoined: Box<[Option<bool>]>,
    /// Whether a clock input's field changed since [`Inputs::take_clock_moved`]: the samplings on it move.
    clock_moved: bool,
}

impl<M: ModelDef> Inputs<M> {
    /// The inputs of `M`'s port table, nothing kept.
    pub(super) fn new() -> Self {
        let mut first = Vec::with_capacity(M::PORTS.inputs.len() + 1);
        let mut next = 0;
        for input in M::PORTS.inputs {
            first.push(next);
            next += input.count;
        }
        first.push(next);
        Self {
            first: first.into(),
            store: M::Inputs::default(),
            watched: vec![true; next].into(),
            rejoined: vec![None; next].into(),
            clock_moved: false,
        }
    }

    /// The flat port of `port`.
    pub(super) fn flat<V>(&self, port: ModelInput<M, V>) -> usize {
        self.first[usize::from(port.input)] + port.index
    }

    /// The first flat port of input `input`.
    pub(super) fn first_of(&self, input: usize) -> usize {
        self.first[input]
    }

    /// Whether flat port `flat` is a port of a noted input with a wake clock.
    pub(super) fn wakes(&self, flat: usize) -> bool {
        matches!(
            M::PORTS.inputs[self.input_of(flat).0].kind,
            InputKind::Noted { wake: Some(_), .. }
        )
    }

    /// Whether flat port `flat` is a port of a polled input.
    pub(super) fn is_polled(&self, flat: usize) -> bool {
        matches!(
            M::PORTS.inputs[self.input_of(flat).0].kind,
            InputKind::Polled
        )
    }

    /// The input of flat port `flat`, and the port's position in it.
    fn input_of(&self, flat: usize) -> (usize, usize) {
        let input = self.first.partition_point(|&first| first <= flat) - 1;
        (input, flat - self.first[input])
    }

    /// Sampled port `port` (`field`) of `model` takes its source's change to `value`: kept for its sampling. The
    /// flat port of the sampling it asks for; an unwatched port takes the value in its field at once.
    pub(super) fn keep<V: InputValue>(
        &mut self,
        port: ModelInput<M, V>,
        field: SampledField<M, V>,
        (model, value): (&mut M, V),
    ) -> Keep {
        let flat = self.flat(port);
        let (kept, sampled) = field(&mut self.store, model, port.index);
        if !self.watched[flat] {
            let changed = take(sampled, value);
            self.clock_moved |= V::CLOCK & changed;
            return Keep::Taken(changed);
        }
        let delivered = **sampled;
        if kept.keep(delivered, value) {
            Keep::Asked(flat)
        } else {
            Keep::Taken(false)
        }
    }

    /// Sampled port `port` (`field`) of `model` joins its source's value `value` (ports.md "Joining"): the value is
    /// delivered at once, and the port's next sampling, which the join asks for, delivers the source's value then
    /// with no reaction at `now`. The flat port with its join, `None` for an unwatched port, which takes the value in
    /// its field only.
    pub(super) fn join<V: InputValue>(
        &mut self,
        port: ModelInput<M, V>,
        field: SampledField<M, V>,
        (model, value, now): (&mut M, V, Instant),
    ) -> Option<(usize, Rewatched)> {
        let flat = self.flat(port);
        let (kept, sampled) = field(&mut self.store, model, port.index);
        let changed = if self.watched[flat] {
            kept.join(sampled, value)
        } else {
            take(sampled, value)
        };
        self.clock_moved |= V::CLOCK & changed;
        if !self.watched[flat] {
            return None;
        }
        Some((flat, Rewatched::Joined(self.sampling(flat, model, now))))
    }

    /// Stream input `input` of `model` takes the items its source `items` holds at `now`: a watched input whose
    /// sampling clock runs keeps those it has not taken for its sampling; any other counts them in its field (items
    /// while it doesn't watch are lost to it). The flat port of the sampling it asks for.
    pub(super) fn keep_items<T: StreamItem>(
        &mut self,
        (input, (kept, field)): (u16, StreamField<M, T>),
        (model, items, now): (&mut M, super::Items<'_, M, T>, Instant),
    ) -> Keep {
        let flat = self.first[usize::from(input)];
        let watch = self.watched[flat] && self.sampling(flat, model, now).is_some();
        let kept = kept(&mut self.store);
        match kept.keep(items.source(model), watch) {
            Took::Asked => Keep::Asked(flat),
            Took::Kept => Keep::Taken(false),
            Took::Counted => Keep::Taken(count(field(model), kept.taken)),
        }
    }

    /// Stream input `input` of `model` joins its source's items `items` (the build, a reset): it counts every item
    /// and delivers none; a sampling in flight goes. The flat port.
    pub(super) fn join_items<T: StreamItem>(
        &mut self,
        (input, (kept, field)): (u16, StreamField<M, T>),
        (model, items): (&mut M, super::Items<'_, M, T>),
    ) -> usize {
        let count = items.source(model).count();
        kept(&mut self.store).join(count, field(model));
        self.first[usize::from(input)]
    }

    /// A reset of the kind with index `kind` of `model` (ports.md "Joining"): each sampled input whose
    /// [`crate::model::InputDef::survives`] doesn't list the kind joins its source again: a watched port delivers
    /// its source's current value at once, and the sampling its join asks for delivers the source's value then with
    /// no reaction; a stream input counts every item and delivers none. An unwatched port holds its source's value
    /// already. The instance takes what each port needs with [`Inputs::take_rejoined`].
    pub(super) fn rejoin(&mut self, kind: usize, model: &mut M) {
        let survives = |input: usize| M::PORTS.inputs[input].survives.contains(&kind);
        let mut rejoin = Rejoin {
            ports: RejoinPorts {
                first: &self.first,
                watched: &self.watched,
                survives: &survives,
            },
            rejoined: &mut self.rejoined,
            moved: false,
        };
        self.store.visit(model, &mut rejoin);
        self.clock_moved |= rejoin.moved;
    }

    /// What the last [`Inputs::rejoin`] did to flat port `flat` of `model` at `now`, taken: a join with the sampling it
    /// asks for, or for a stream the drop of its sampling in flight only ([`Rewatched::Left`]); `None` for a port it
    /// didn't rejoin.
    pub(super) fn take_rejoined(
        &mut self,
        flat: usize,
        model: &M,
        now: Instant,
    ) -> Option<(usize, Rewatched)> {
        let join = self.rejoined[flat].take()?;
        let rewatched = if join {
            Rewatched::Joined(self.sampling(flat, model, now))
        } else {
            Rewatched::Left
        };
        Some((flat, rewatched))
    }

    /// A polled clock input's field changed: the samplings on it move.
    pub(super) const fn clock_changed(&mut self) {
        self.clock_moved = true;
    }

    /// Whether a clock input's field changed since the last call (the samplings on it move), taken.
    pub(super) const fn take_clock_moved(&mut self) -> bool {
        std::mem::replace(&mut self.clock_moved, false)
    }

    /// The number of flat input ports.
    pub(super) fn flats(&self) -> usize {
        self.rejoined.len()
    }

    /// The sampling of flat port `flat`: the port latches, its field takes the kept value. Whether its reactions run
    /// (the latch changed the field, and the sampling is no join's).
    pub(super) fn latch(&mut self, flat: usize, model: &mut M) -> bool {
        let (input, port) = self.input_of(flat);
        let mut latch = Latch {
            input,
            port,
            fresh: false,
            moved: false,
        };
        self.store.visit(model, &mut latch);
        self.clock_moved |= latch.moved;
        latch.fresh
    }

    /// Runs reaction `reaction` (among those of its input in source order) to flat port `flat`, if its input has
    /// one, with the change its sampling delivered at `now`, where its guard passes.
    pub(super) fn react<'a>(
        &'a self,
        (flat, reaction, now): (usize, usize, Instant),
        model: &mut M,
        (fx, bus): (&mut crate::model::Effects<'_>, &'a mut dyn Bus),
    ) {
        let (input, port) = self.input_of(flat);
        let reaction = reactions_to::<M>(input).nth(reaction);
        if let Some(reaction) = reaction {
            let mut call = Call::<M> {
                view: View {
                    inputs: &self.store,
                    port,
                },
                bus,
                due: now,
            };
            let dispatch = Dispatch {
                which: reaction.which,
                call: &mut call,
            };
            if model.passes(&dispatch) {
                model.react(dispatch, fx);
            }
        }
    }

    /// Runs `#[on(timeline)]` reaction `which` of `model`: its timeline changed at `due`, its entry's instant, at or
    /// before the handler's. Its `when` guard decided its entry ([`ModelDef::trigger`]); it reacts to no port.
    pub(super) fn trigger<'a>(
        &'a self,
        (which, due): (M::Reaction, Instant),
        model: &mut M,
        (fx, bus): (&mut crate::model::Effects<'_>, &'a mut dyn Bus),
    ) {
        let mut call = Call::<M> {
            view: View {
                inputs: &self.store,
                port: 0,
            },
            bus,
            due,
        };
        model.react(
            Dispatch {
                which,
                call: &mut call,
            },
            fx,
        );
    }

    /// Evaluates the guards that name no `change` ([`GuardKind::Guard`]) on `model` at `now`, of the inputs whose
    /// every reaction has one: a port one of whose guards turned true joins its source's value, which its field
    /// holds, and one whose guards all turned false leaves the watch set; `rewatched` gets each such port.
    pub(super) fn reguard(
        &mut self,
        model: &mut M,
        now: Instant,
        mut rewatched: impl FnMut(usize, Rewatched),
    ) {
        for input in guarded_inputs::<M>() {
            for port in 0..self.first[input + 1] - self.first[input] {
                self.reguard_port((input, port), (model, now), &mut rewatched);
            }
        }
    }

    /// After a restore of `model`: each port watched as its guards say on the restored cells (the snapshot holds
    /// what a watch change did to the kept changes, not the watch).
    pub(super) fn restored(&mut self, model: &M) {
        for input in guarded_inputs::<M>() {
            for port in 0..self.first[input + 1] - self.first[input] {
                self.watched[self.first[input] + port] = self.watches(input, port, model);
            }
        }
    }

    /// Whether port `port` of input `input`, whose every reaction has a guard that names no `change`, is watched on
    /// `model`: the guard of one of its reactions passes.
    fn watches(&self, input: usize, port: usize, model: &M) -> bool {
        reactions_to::<M>(input).any(|r| self.passes(r.which, port, model))
    }

    /// Whether the guard of reaction `which` passes for port `port` of its input on `model`.
    fn passes(&self, which: M::Reaction, port: usize, model: &M) -> bool {
        let mut call = View::<M> {
            inputs: &self.store,
            port,
        };
        model.passes(&Dispatch {
            which,
            call: &mut call,
        })
    }

    /// The guards for port `port` of input `input` evaluated on `model` at `now`: if its watch changed, the port
    /// joins or leaves, and `rewatched` gets it.
    fn reguard_port(
        &mut self,
        (input, port): (usize, usize),
        (model, now): (&mut M, Instant),
        rewatched: &mut impl FnMut(usize, Rewatched),
    ) {
        let flat = self.first[input] + port;
        let watch = self.watches(input, port, model);
        if watch != self.watched[flat] {
            self.watched[flat] = watch;
            let mut visit = Rewatch {
                input,
                port,
                watch,
                moved: false,
            };
            self.store.visit(model, &mut visit);
            self.clock_moved |= visit.moved;
            let change = if watch {
                Rewatched::Joined(self.sampling(flat, model, now))
            } else {
                Rewatched::Left
            };
            rewatched(flat, change);
        }
    }

    /// The sampling of flat port `flat` of a change at `now`: its instant, with its edge on the sampling clock (none
    /// on the root clock); `None` while the sampling clock is stopped.
    pub(super) fn sampling(
        &self,
        flat: usize,
        model: &M,
        now: Instant,
    ) -> Option<(Instant, Option<u64>)> {
        let sampled = self.sampled(flat);
        sampled
            .and_then(|(clock, edges)| sampling_after(clock.map(|clock| clock(model)), edges, now))
    }

    /// The instant of edge `edge` of the sampling clock of flat port `flat` as `model` holds it now; `None` while it
    /// is stopped (a port on the root clock never asks: its samplings carry no edge).
    pub(super) fn edge(&self, flat: usize, model: &M, edge: u64) -> Option<Instant> {
        let clock = self.sampled(flat).and_then(|(clock, _)| clock);
        clock.and_then(|clock| edge_of(&clock(model), edge))
    }

    /// Whether flat port `flat` samples on a clock (`Some(true)`: a sampled input on a clock, or a noted one with a
    /// wake clock) or on the root clock (`Some(false)`); `None` for a port that never samples and for no port.
    pub(super) fn on_clock(&self, flat: usize) -> Option<bool> {
        let port = self.first.last().is_some_and(|&ports| flat < ports);
        let sampled = port.then(|| self.sampled(flat)).flatten();
        sampled.map(|(clock, _)| clock.is_some())
    }

    /// The sampling clock (`None`: the root clock) and the edge of flat port `flat`, the first edge of the wake clock
    /// for a noted input with one; `None` for a polled port or a noted one without a wake clock.
    fn sampled(&self, flat: usize) -> Option<(SamplingClock<M>, NonZeroU32)> {
        match M::PORTS.inputs[self.input_of(flat).0].kind {
            InputKind::Sampled { clock, edges } => Some((clock, edges)),
            InputKind::Noted {
                wake: Some(clock), ..
            } => Some((Some(clock), NonZeroU32::MIN)),
            InputKind::Polled | InputKind::Noted { wake: None, .. } => None,
        }
    }

    /// Reads the kept changes of every sampled input with `reader`, in table order.
    pub(super) fn read<R: KeptReader>(&self, reader: &mut R) {
        self.store.read(reader);
    }

    /// Visits the kept changes of every sampled input of `model` with `visitor`, in table order.
    pub(super) fn visit<V: KeptVisitor>(&mut self, model: &mut M, visitor: &mut V) {
        self.store.visit(model, visitor);
    }

    /// The place of the field of every sampled value port of `model`, with its flat port: the start's joins order by
    /// their cells.
    pub(super) fn sampled_places(
        &mut self,
        model: &mut M,
    ) -> Vec<(sim_types::track::Place, usize)> {
        let mut places = Places {
            first: &self.first,
            out: Vec::new(),
        };
        self.store.visit(model, &mut places);
        places.out
    }
}

/// The places of the sampled value ports' fields ([`Inputs::sampled_places`]).
struct Places<'a> {
    first: &'a [usize],
    out: Vec<(sim_types::track::Place, usize)>,
}

impl KeptVisitor for Places<'_> {
    fn slot<G: SampledGroup>(&mut self, input: usize, kept: &mut Kept<G>, group: &mut G) {
        for port in 0..kept.ports.len() {
            let (_, field) = kept.at(port, group);
            self.out
                .push((*field.place_mut(), self.first[input] + port));
        }
    }

    fn stream<T: StreamItem>(
        &mut self,
        _: usize,
        _: &mut KeptStream<T>,
        _: &mut Sampled<Stream<T>>,
    ) {
    }
}

/// The reactions of `M` to input `input`, in source order.
fn reactions_to<M: ModelDef>(input: usize) -> impl Iterator<Item = &'static ReactionDef<M>> {
    (M::PORTS.reactions.iter()).filter(move |r| r.reacts_to(input))
}

/// The inputs of `M` whose every reaction has a guard that names no `change` ([`GuardKind::Guard`]): only such an
/// input leaves the watch set, while all its guards are false; a reaction without one watches its input always.
fn guarded_inputs<M: ModelDef>() -> impl Iterator<Item = usize> {
    let reactions = M::PORTS.reactions.iter().enumerate();
    reactions.filter_map(|(place, r)| match r.source {
        // Each input once, at its first reaction.
        ReactionSource::Input(input) if r.guard == GuardKind::Guard => {
            let input = usize::from(input);
            let first = (M::PORTS.reactions.iter()).position(|r| r.reacts_to(input));
            let all = reactions_to::<M>(input).all(|r| r.guard == GuardKind::Guard);
            (first == Some(place) && all).then_some(input)
        }
        ReactionSource::Input(_) | ReactionSource::Timeline => None,
    })
}

/// Per input of `M`, the places of its `#[on]` methods among the model's reactions in source order (model.md "The
/// order of actions in one instant"), with its count of ports: the places of each port's sampling entries in an
/// instant, one per reaction. An input without a reaction has one entry per port, after every reaction, in port
/// order.
pub(super) fn positions<M: ModelDef>() -> Vec<(Vec<crate::timer::Place>, usize)> {
    let inputs = M::PORTS.inputs.iter().enumerate();
    let positions = inputs.map(|(input, def)| {
        let reactions = M::PORTS.reactions.iter().enumerate();
        let reacts = reactions.filter(|(_, r)| r.reacts_to(input));
        let mut places: Vec<_> = reacts.map(|(p, _)| crate::timer::place(p)).collect();
        if places.is_empty() {
            places.push(crate::timer::AFTER_REACTIONS);
        }
        (places, def.count)
    });
    positions.collect()
}

/// Per `#[on(timeline)]` trigger of `M` (its reactions with [`ReactionSource::Timeline`], in source order), its
/// place among the model's reactions: the place of its entry in an instant.
pub(super) fn trigger_positions<M: ModelDef>() -> Vec<crate::timer::Place> {
    let reactions = M::PORTS.reactions.iter().enumerate();
    let timelines = reactions.filter(|(_, r)| r.source == ReactionSource::Timeline);
    timelines.map(|(p, _)| crate::timer::place(p)).collect()
}

/// Whether a reaction of `M` to an input has a `when` guard that names no `change` ([`GuardKind::Guard`]): only
/// then does [`Inputs::reguard`] find work. The guard of an `#[on(timeline)]` trigger is no such guard: its
/// trigger's own entry decides it.
pub(super) const fn guarded<M: ModelDef>() -> bool {
    let reactions = M::PORTS.reactions;
    let (mut i, mut guarded) = (0, false);
    while i < reactions.len() {
        let r = &reactions[i];
        guarded |=
            matches!(r.source, ReactionSource::Input(_)) && matches!(r.guard, GuardKind::Guard);
        i += 1;
    }
    guarded
}

/// The number of `#[on(timeline)]` triggers of `M` ([`trigger_positions`]).
pub(super) const fn triggers<M: ModelDef>() -> usize {
    let reactions = M::PORTS.reactions;
    let (mut i, mut count) = (0, 0);
    while i < reactions.len() {
        if matches!(reactions[i].source, ReactionSource::Timeline) {
            count += 1;
        }
        i += 1;
    }
    count
}

/// The `#[on(timeline)]` reactions of `M` in source order.
fn timelines<M: ModelDef>() -> impl Iterator<Item = &'static ReactionDef<M>> {
    (M::PORTS.reactions.iter()).filter(|r| r.source == ReactionSource::Timeline)
}

/// The reaction of `#[on(timeline)]` trigger `index` of `M`; `None` past the last.
pub(super) fn trigger_of<M: ModelDef>(index: usize) -> Option<M::Reaction> {
    timelines::<M>().nth(index).map(|r| r.which)
}

/// The sampling of a change at `now` on `clock` (the root clock if `None`) at its `edges`-th edge after the change:
/// its instant with the edge number, `None` while the clock is stopped. The instant comes from the clock's anchored
/// edges, never from a converted count.
fn sampling_after(
    clock: Option<Anchored<Clock>>,
    edges: NonZeroU32,
    now: Instant,
) -> Option<(Instant, Option<u64>)> {
    let Some(clock) = clock else {
        let at = now.checked_add(SimDuration::from_ps(u64::from(edges.get())));
        return at.map(|at| (at, None));
    };
    let edge = (clock.value_at(now)).saturating_add(u64::from(edges.get()));
    edge_of(&clock, edge).map(|at| (at, Some(edge)))
}

/// Polled port `field`, port `index` of `model`, takes its source's value `value`. Whether it changed.
pub(super) fn poll<M, V: InputValue>(
    field: fn(&mut M, usize) -> &mut State<V>,
    index: usize,
    (model, value): (&mut M, V),
) -> bool {
    take(field(model, index), value)
}

/// What a reaction of a `#[model]` model is handed: the model's kept inputs, the port in its input, the bus, which
/// only a bus master's reaction takes, and the instant its change came at.
struct Call<'a, M: ModelDef> {
    view: View<'a, M>,
    bus: &'a mut dyn Bus,
    due: Instant,
}

impl<M: ModelDef> ReactionInputs<M> for Call<'_, M> {
    fn inputs(&self) -> &M::Inputs {
        self.view.inputs()
    }

    fn port(&self) -> usize {
        self.view.port()
    }
}

/// What a guard of a `#[model]` model reads: the model's kept inputs and the port in its input.
struct View<'a, M: ModelDef> {
    inputs: &'a M::Inputs,
    port: usize,
}

impl<M: ModelDef> ReactionInputs<M> for View<'_, M> {
    fn inputs(&self) -> &M::Inputs {
        self.inputs
    }

    fn port(&self) -> usize {
        self.port
    }
}

impl<M: ModelDef> ReactionCall<M> for Call<'_, M> {
    fn bus(&mut self) -> &mut dyn Bus {
        &mut *self.bus
    }

    fn due(&self) -> Instant {
        self.due
    }
}

/// The instant of edge `edge` of `clock`, `None` if it never comes (a stopped clock: its restart moves it).
fn edge_of(clock: &Anchored<Clock>, edge: u64) -> Option<Instant> {
    let at = clock.edge_instant(edge).ok()?;
    (clock.runs() && at != Instant::MAX).then_some(at)
}

#[cfg(test)]
#[path = "inputs_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "stream_tests.rs"]
mod stream_tests;

#[cfg(test)]
#[path = "order_tests.rs"]
mod order_tests;
