//! The port types of a model module (ports.md "Ports at a glance"): the bounds of wired values, numbered and
//! indexed port groups ([`Each`], [`PortIndex`], [`PortNumber`]), streams ([`Stream`]), connectors
//! ([`Connector`], [`Ack`]), and the finite value types a watch filter searches ([`Finite`]).

use std::fmt::Debug;
use std::ops::{Deref, Index, IndexMut};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sim_types::Level;

use sim_types::track::{self, Place};

use crate::time::Counted;
use crate::track::CellId;
use crate::{Anchored, Clock, Resolved, State};

/// The bounds of a value a port carries (ports.md "Value outputs"): it compares and copies.
pub trait Wired: Clone + PartialEq {}

impl<T: Clone + PartialEq> Wired for T {}

/// The bounds of a value a sampled input holds: a wired value with a default (an unconnected input's) and a snapshot
/// form.
pub trait PortValue: Wired + Default + Serialize + DeserializeOwned {}

impl<T: Wired + Default + Serialize + DeserializeOwned> PortValue for T {}

/// A sampled input (ports.md "Sampled inputs"): `*self.x` reads the last delivered value.
///
/// A change of its source is kept by the instance, not by the field, and delivered at the input's sampling; the
/// field is a cell, so what reads it goes red at the delivery. A clock input (`Sampled<Clock>`) holds the anchored
/// clock, stopped until its first delivery; a change is a change of the clock's form, never a cycle.
///
/// Beside the cell, no cell: the input's identity, the id the visit of the model's cells gave its cell
/// ([`CellId::NONE`] before the first visit), which a counting clock of the input keeps ([`Countable`]).
pub struct Sampled<T: Sampleable> {
    value: State<T::Held>,
    id: CellId,
}

impl<T: Sampleable<Held: Debug>> Debug for Sampled<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sampled")
            .field("value", &self.value)
            .finish_non_exhaustive()
    }
}

/// An unconnected input reads [`Sampleable::unconnected`].
impl<T: Sampleable> Default for Sampled<T> {
    fn default() -> Self {
        Self {
            value: State::new(T::unconnected()),
            id: CellId::NONE,
        }
    }
}

impl<T: Sampleable> Sampled<T> {
    /// The cell of the delivered value, for the framework's delivery (generated code only).
    #[doc(hidden)]
    pub const fn cell(&mut self) -> &mut State<T::Held> {
        &mut self.value
    }

    /// The cell of the delivered value, for the visit that gives it the id `id`: the input takes `id` as its
    /// identity.
    pub(crate) const fn identified(&mut self, id: CellId) -> &mut State<T::Held> {
        self.id = id;
        &mut self.value
    }

    /// The cell of the delivered value, for the framework's read-only visit (generated code only).
    #[doc(hidden)]
    pub const fn cell_ref(&self) -> &State<T::Held> {
        &self.value
    }
}

/// `*self.x` is the last delivered value.
impl<T: Sampleable> Deref for Sampled<T> {
    type Target = T::Held;

    fn deref(&self) -> &T::Held {
        &self.value
    }
}

/// A value type a [`Sampled`] input carries: what its field holds, and what an unconnected input reads. Implemented
/// for every [`PortValue`] that copies, for [`Clock`], and for [`Stream`]; sealed.
pub trait Sampleable: sealed::Sampleable {
    /// What `*self.x` reads: the value itself, the anchored clock of a clock input, or the stream.
    type Held;
    /// What an unconnected input reads (generated code and the framework only).
    #[doc(hidden)]
    fn unconnected() -> Self::Held;
}

impl<T: PortValue + Copy + Send + 'static> sealed::Sampleable for T {}

/// A value holds itself; an unconnected input reads the default.
impl<T: PortValue + Copy + Send + 'static> Sampleable for T {
    type Held = T;

    fn unconnected() -> T {
        T::default()
    }
}

impl sealed::Sampleable for Clock {}

/// A clock input holds its source's anchored clock; an unconnected one is stopped.
impl Sampleable for Clock {
    type Held = Anchored<Clock>;

    fn unconnected() -> Anchored<Clock> {
        Anchored::stopped()
    }
}

impl<T> sealed::Sampleable for Stream<T> {}

/// A stream input holds the source's stream as it counted it; an unconnected one is empty.
impl<T> Sampleable for Stream<T> {
    type Held = Self;

    fn unconnected() -> Self {
        Self::default()
    }
}

/// An input a counting clock counts ([`Clock::counting`]): a sampled input of a [`Finite`] value, whose changes it
/// counts, or a sampled stream, whose items it counts, every one. Sealed.
pub trait Countable: sealed::Countable {
    /// What the predicate sees of one change: a [`crate::Change`] of the value, or `Change<()>` for a stream's
    /// item, which the clock doesn't ask: one edge per item.
    type Change;
    /// The counting clock of the input as this evaluation reads it, a read of the input's cell (the framework
    /// only; a model writes [`Clock::counting`]).
    #[doc(hidden)]
    fn counting_clock(&self, predicate: fn(Self::Change) -> bool) -> Clock;
}

impl<T: Finite + PortValue + Send> sealed::Countable for Sampled<T> {}

/// The input's identity, the value's bit, and the bits of the values whose change into it passes.
impl<T: Finite + PortValue + Send> Countable for Sampled<T> {
    type Change = crate::Change<T>;

    fn counting_clock(&self, predicate: fn(crate::Change<T>) -> bool) -> Clock {
        let to = **self;
        let passes = (T::ALL.iter())
            .filter(|&&from| from != to && predicate(crate::Change::new(from, to)))
            .fold(0, |mask, &from| mask | from.bit());
        Clock::of_counted(Counted::Value {
            input: self.id.index(),
            value: to.bit(),
            passes,
        })
    }
}

impl<T> sealed::Countable for Sampled<Stream<T>> {}

/// The input's identity and the stream's count: every item is an edge, and the predicate isn't asked.
impl<T> Countable for Sampled<Stream<T>> {
    type Change = crate::Change<()>;

    fn counting_clock(&self, _: fn(crate::Change<()>) -> bool) -> Clock {
        Clock::of_counted(Counted::Items {
            input: self.id.index(),
            seen: self.count(),
        })
    }
}

/// A polled input (ports.md "Polled inputs"): `*self.x` reads its source's value in the instant, with no reaction
/// and no watch.
///
/// The framework writes the source's committed value into the field's cell at the source's commit, so a view over
/// it goes red then and reads the new value in the same instant. A clock input (`Polled<Clock>`) reads its
/// source's anchored clock.
#[derive(Debug)]
pub struct Polled<T: Pollable> {
    value: State<T::Source>,
}

/// An unconnected input reads [`Pollable::unconnected`].
impl<T: Pollable> Default for Polled<T> {
    fn default() -> Self {
        Self::new(T::unconnected())
    }
}

impl<T: Pollable> Polled<T> {
    /// An input that reads `source` until its source's first delivery.
    pub(crate) fn new(source: T::Source) -> Self {
        Self {
            value: State::new(source),
        }
    }

    /// The cell of the source's value, for the framework's visit of the model's cells (generated code only).
    #[doc(hidden)]
    pub const fn cell(&mut self) -> &mut State<T::Source> {
        &mut self.value
    }

    /// The cell of the source's value, for the framework's read-only visit (generated code only).
    #[doc(hidden)]
    pub const fn cell_ref(&self) -> &State<T::Source> {
        &self.value
    }
}

/// `*self.x` is the source's value.
impl<T: Pollable> Deref for Polled<T> {
    type Target = T::Source;

    fn deref(&self) -> &T::Source {
        &self.value
    }
}

/// A value type a [`Polled`] input reads: what its field holds of the source, and what an unconnected input reads.
/// Implemented for every [`PortValue`] that copies and for [`Clock`]; sealed.
pub trait Pollable: sealed::Pollable + 'static {
    /// What `*self.x` reads: the value itself, or the anchored clock of a clock input.
    type Source: InputValue;
    /// What an unconnected input reads (generated code and the framework only).
    #[doc(hidden)]
    fn unconnected() -> Self::Source;
}

impl<T: PortValue + Copy + Send + 'static> sealed::Pollable for T {}

impl sealed::Pollable for Clock {}

/// A value reads itself; an unconnected input reads the default.
impl<T: PortValue + Copy + Send + 'static> Pollable for T {
    type Source = T;

    fn unconnected() -> T {
        T::default()
    }
}

/// A clock input reads its source's anchored clock; an unconnected one is stopped.
impl Pollable for Clock {
    type Source = Anchored<Clock>;

    fn unconnected() -> Anchored<Clock> {
        Anchored::stopped()
    }
}

/// The bounds of a value a wire hands an input of the `#[model]` form: a sampled value its reaction gets as a
/// [`crate::Change`], or what a polled input holds (generated code only).
#[doc(hidden)]
pub trait InputValue: Wired + Copy + Send + 'static {
    /// Whether the value is a clock: a change of it moves the samplings on it (ports.md "Sampled inputs").
    const CLOCK: bool;
}

impl<T: PortValue + Copy + Send + 'static> InputValue for T {
    const CLOCK: bool = false;
}

impl InputValue for Anchored<Clock> {
    const CLOCK: bool = true;
}

/// The index of a port group ([`Each`]): a fieldless enum with `#[derive(PortIndex)]`, a [`PortNumber`] range, or
/// `()` for a single port.
pub trait PortIndex: Copy + Eq + Ord + Debug + Send + Sync + 'static {
    /// How many ports the group has by type.
    const COUNT: usize;
    /// The position of the port in the group, below [`PortIndex::COUNT`].
    fn index(self) -> usize;
    /// The port at `index`, `None` at or past [`PortIndex::COUNT`].
    fn from_index(index: usize) -> Option<Self>;
    /// The port's name: the variant's for an enum; a numbered port and a single port have none (`""`), their
    /// handle names them.
    fn name(self) -> &'static str;
    /// What a port handle takes to name a port of the group: the number of a numbered port, the variant of a named
    /// one, `()` for a single port (generated handles only).
    #[doc(hidden)]
    type Key;
    /// The index a port handle carries for `key`: the port's position, or one at or past [`PortIndex::COUNT`] for
    /// a number outside the group, which the machine build refuses (generated handles only).
    #[doc(hidden)]
    fn key_index(key: Self::Key) -> usize;
    /// The index a port handle carries for `key` with the number as the author wrote it, which the machine build
    /// names when it refuses the port (generated handles only): the index itself, except for a numbered port.
    #[doc(hidden)]
    fn key_at(key: Self::Key) -> crate::describe::PortAt {
        crate::describe::PortAt::index(Self::key_index(key))
    }
}

/// A single port.
impl PortIndex for () {
    const COUNT: usize = 1;
    type Key = ();

    fn key_index((): ()) -> usize {
        0
    }

    fn index(self) -> usize {
        0
    }

    fn from_index(index: usize) -> Option<Self> {
        (index == 0).then_some(())
    }

    fn name(self) -> &'static str {
        ""
    }
}

/// A port number in `FIRST..=LAST` (ports.md "Port groups").
///
/// The channels of a DMA controller, the lines of an interrupt controller. A wire to a number outside the range is a
/// build error.
///
/// ```
/// use sim_periph::model::{PortIndex, PortNumber};
///
/// type Line = PortNumber<1, 8>;
/// let line = Line::try_from(3).unwrap();
/// assert_eq!((line.number(), line.index(), Line::COUNT), (3, 2, 8));
/// assert!(Line::try_from(9).is_err());
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct PortNumber<const FIRST: usize, const LAST: usize>(usize);

impl<const FIRST: usize, const LAST: usize> PortNumber<FIRST, LAST> {
    /// The port's number.
    #[must_use]
    pub const fn number(self) -> usize {
        self.0
    }
}

impl<const FIRST: usize, const LAST: usize> From<PortNumber<FIRST, LAST>> for usize {
    fn from(port: PortNumber<FIRST, LAST>) -> Self {
        port.number()
    }
}

impl<const FIRST: usize, const LAST: usize> TryFrom<usize> for PortNumber<FIRST, LAST> {
    type Error = PortOutOfRange;

    /// The port `number`, if it lies in `FIRST..=LAST`.
    fn try_from(number: usize) -> Result<Self, PortOutOfRange> {
        if (FIRST..=LAST).contains(&number) {
            Ok(Self(number))
        } else {
            Err(PortOutOfRange {
                number,
                first: FIRST,
                last: LAST,
            })
        }
    }
}

/// A port number as the index of a register or field array: element `n` is port number `FIRST + n`, the position
/// mapping of [`PortIndex::index`]. The generated code passes only the positions of an array indexed by the range, so
/// the number lies in `FIRST..=LAST`.
impl<const FIRST: usize, const LAST: usize> crate::model::cells::ElementIndex
    for PortNumber<FIRST, LAST>
{
    fn element(self) -> usize {
        self.index()
    }

    fn from_element(n: usize) -> Self {
        Self(FIRST + n)
    }
}

impl<const FIRST: usize, const LAST: usize> PortIndex for PortNumber<FIRST, LAST> {
    const COUNT: usize = (LAST + 1).saturating_sub(FIRST);
    type Key = usize;

    /// A number below `FIRST` gives `usize::MAX`, one past `LAST` its distance from `FIRST`: both outside the group
    /// (a group whose `COUNT` compiles ends below `usize::MAX`).
    fn key_index(number: usize) -> usize {
        number.checked_sub(FIRST).unwrap_or(usize::MAX)
    }

    /// The number as written beside its index.
    fn key_at(number: usize) -> crate::describe::PortAt {
        crate::describe::PortAt::numbered(Self::key_index(number), number)
    }

    fn index(self) -> usize {
        self.number() - FIRST
    }

    fn from_index(index: usize) -> Option<Self> {
        let number = FIRST.checked_add(index)?;
        Self::try_from(number).ok()
    }

    fn name(self) -> &'static str {
        ""
    }
}

/// A port number outside its range ([`PortNumber`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("port number {number} is outside {first}..={last}")]
pub struct PortOutOfRange {
    /// The number asked for.
    pub number: usize,
    /// The first number of the range.
    pub first: usize,
    /// The last number of the range.
    pub last: usize,
}

/// A group of ports of one kind, one per index of `I` (ports.md "Port groups"): `self.irq[line]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Each<I: PortIndex, T> {
    items: Box<[T]>,
    index: std::marker::PhantomData<fn() -> I>,
}

impl<I: PortIndex, T> Each<I, T> {
    /// The group with the port `make` gives for each index, in index order (the framework builds a model's groups).
    #[doc(hidden)]
    pub fn from_fn(mut make: impl FnMut(I) -> T) -> Self {
        let items = (0..I::COUNT).filter_map(I::from_index).map(&mut make);
        Self {
            items: items.collect(),
            index: std::marker::PhantomData,
        }
    }

    /// The port at position `index` in index order (a polled group's entry, which the machine build gives an index
    /// inside the group; generated code only).
    #[doc(hidden)]
    pub fn port_mut(&mut self, index: usize) -> &mut T {
        &mut self.items[index]
    }

    /// The ports with their indices, in index order.
    pub fn iter(&self) -> impl Iterator<Item = (I, &T)> {
        (0..I::COUNT)
            .filter_map(I::from_index)
            .zip(self.items.iter())
    }
}

/// Every element at its default: a port group of a model as created.
impl<I: PortIndex, T: Default> Default for Each<I, T> {
    fn default() -> Self {
        Self::from_fn(|_| T::default())
    }
}

impl<I: PortIndex, T> Index<I> for Each<I, T> {
    type Output = T;

    /// The port of `index` (every index of `I` has one: the group has [`PortIndex::COUNT`] ports).
    fn index(&self, index: I) -> &T {
        &self.items[index.index()]
    }
}

impl<I: PortIndex, T> IndexMut<I> for Each<I, T> {
    fn index_mut(&mut self, index: I) -> &mut T {
        &mut self.items[index.index()]
    }
}

/// A stream of items an action appends (ports.md "Streams"): the framework keeps an item until every watched
/// receiver has sampled it; an unwatched or polled receiver sees the count.
///
/// A source field is a tracked cell: the framework places it with the model's cells, so a view that reads
/// [`Stream::count`] goes red at the next [`Stream::push`]. A stream inside another cell (the delivered value of a
/// `Sampled<Stream<T>>`) has no place of its own; its cell is tracked.
#[derive(Debug, Serialize, Deserialize)]
pub struct Stream<T> {
    /// How many items were ever appended.
    count: u64,
    /// The count of the first retained item.
    first: u64,
    /// The items from `first` on, in order.
    retained: Vec<T>,
    /// The place of a source field's cell (none in a copy, in the snapshot, or inside another cell).
    #[serde(skip, default = "unplaced")]
    place: Place,
}

/// No place: a stream the framework hasn't placed.
const fn unplaced() -> Place {
    Place::NONE
}

impl<T> Default for Stream<T> {
    fn default() -> Self {
        Self {
            count: 0,
            first: 0,
            retained: Vec::new(),
            place: Place::NONE,
        }
    }
}

/// A copy has the items and counts, not the place.
impl<T: Clone> Clone for Stream<T> {
    fn clone(&self) -> Self {
        Self {
            count: self.count,
            first: self.first,
            retained: self.retained.clone(),
            place: Place::NONE,
        }
    }
}

/// Two streams are equal when their counts and retained items are; the place is no part of the value.
impl<T: PartialEq> PartialEq for Stream<T> {
    fn eq(&self, other: &Self) -> bool {
        (self.count, self.first) == (other.count, other.first) && self.retained == other.retained
    }
}

impl<T: Eq> Eq for Stream<T> {}

impl<T> Stream<T> {
    /// Takes its place as a stream output: one cell, which the framework watches for pushes once the port table names
    /// it ([`super::StreamDef::place`], [`crate::track::Logged::take_pushed`]).
    pub(crate) fn visit_output(&mut self, v: &mut crate::CellVisitor<'_>) {
        v.cell(&mut self.place);
    }

    /// The place of the stream's cell, which the port table names for the stream's port (generated code only).
    #[doc(hidden)]
    #[must_use]
    pub const fn place(&self) -> Place {
        self.place
    }

    /// Appends `item`: a write of the stream's cell.
    pub fn push(&mut self, item: T) {
        track::write(self.place);
        self.count += 1;
        self.retained.push(item);
    }

    /// How many items were ever appended: a read of the stream's cell, which a view records.
    #[must_use]
    pub fn count(&self) -> u64 {
        track::read_with(|| self.place);
        self.count
    }

    /// The items a receiver that has seen `seen` items has not seen yet, in order (those still retained).
    #[doc(hidden)]
    #[must_use]
    pub fn since(&self, seen: u64) -> &[T] {
        let skip = usize::try_from(seen.saturating_sub(self.first)).unwrap_or(usize::MAX);
        self.retained.get(skip..).unwrap_or(&[])
    }

    /// Takes the count and the retained items of `saved` (a restore), keeping the list's capacity.
    pub(crate) fn restore(&mut self, saved: Self) {
        self.count = saved.count;
        self.first = saved.first;
        self.retained.clear();
        self.retained.extend(saved.retained);
    }

    /// A receiver's field: `count` items taken, none retained (the list keeps its capacity).
    pub(crate) fn taken(&mut self, count: u64) {
        self.count = count;
        self.first = count;
        self.retained.clear();
    }

    /// A stream of one item, `item`, after `seen` items that are no longer retained: what a harness's stream source
    /// hands a receiver that has seen `seen` items.
    #[doc(hidden)]
    #[must_use]
    pub fn after(seen: u64, item: T) -> Self {
        let mut stream = Self::default();
        stream.taken(seen);
        stream.push(item);
        stream
    }

    /// Every watched receiver has seen `seen` items: the ones before are dropped (the list keeps its capacity).
    #[doc(hidden)]
    pub fn release(&mut self, seen: u64) {
        let drop = usize::try_from(seen.saturating_sub(self.first)).unwrap_or(usize::MAX);
        let drop = drop.min(self.retained.len());
        self.retained.drain(..drop);
        self.first += drop as u64;
    }
}

/// A connector (ports.md "Connectors"): an input half and an output half that wire to the mirror connector's in one
/// `.to`.
pub trait Connector {
    /// The input half.
    type In;
    /// The output half.
    type Out;
    /// The connector it joins with.
    type Mirror: Connector;
}

/// An acknowledge of a DMA handshake: `last` on the last beat of the transfer (ports.md "The DMA handshake").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Ack {
    /// The acknowledge of the transfer's last beat.
    pub last: bool,
}

/// The requesting end of a DMA handshake (ports.md "The DMA handshake"): the request `R` out, the acknowledges in.
///
/// The output half is the model's `pub fn` of the field's name. The input half takes the acknowledges as noted
/// occurrences until the rebuild of the DMA handshake, which the requester reads through the field:
/// `self.dma.acks()`.
#[derive(Debug, Default)]
pub struct Requester<R> {
    acks: super::noted::NotedStream<Ack>,
    request: std::marker::PhantomData<fn() -> R>,
}

impl<R> Requester<R> {
    /// The input half, for the framework's delivery and visit (generated code only).
    #[doc(hidden)]
    pub const fn acks_mut(&mut self) -> &mut super::noted::NotedStream<Ack> {
        &mut self.acks
    }
}

/// `self.dma` reads the acknowledges.
impl<R> Deref for Requester<R> {
    type Target = super::noted::NotedStream<Ack>;

    fn deref(&self) -> &Self::Target {
        &self.acks
    }
}

impl<R: PortValue + Copy + Send + 'static> Connector for Requester<R> {
    type In = super::noted::NotedStream<Ack>;
    type Out = R;
    type Mirror = Handshake<R>;
}

/// The serving end of a DMA handshake (ports.md "The DMA handshake"), one per request line: the request `R` in,
/// sampled; the acknowledges out, a stream the DMA appends to itself ([`Handshake::ack`]).
#[derive(Default)]
pub struct Handshake<R: Sampleable> {
    req: Sampled<R>,
    acks: Stream<Ack>,
}

impl<R: Sampleable<Held: Debug>> Debug for Handshake<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (f.debug_struct("Handshake"))
            .field("req", &self.req)
            .field("acks", &self.acks)
            .finish()
    }
}

impl<R: Sampleable> Handshake<R> {
    /// The DMA acknowledges a beat: `ack` goes to the acknowledge stream, which the wire hands the requester.
    pub fn ack(&mut self, ack: Ack) {
        self.acks.push(ack);
    }

    /// The input half, for the framework's delivery and visit (generated code only).
    #[doc(hidden)]
    pub const fn req_mut(&mut self) -> &mut Sampled<R> {
        &mut self.req
    }

    /// The output half, the acknowledge stream: where a wire takes it (generated code only).
    #[doc(hidden)]
    #[must_use]
    pub const fn acks(&self) -> &Stream<Ack> {
        &self.acks
    }

    /// Every watched receiver of the acknowledges has seen `seen` of them ([`Stream::release`]; generated code
    /// only).
    #[doc(hidden)]
    pub fn release(&mut self, seen: u64) {
        self.acks.release(seen);
    }
}

impl<R: Sampleable<Held: PartialEq + Clone + Serialize + DeserializeOwned>> Handshake<R> {
    /// Visits the request, a sampled input that takes the id of its cell as its identity, and the acknowledge
    /// stream, for the framework's visit of the model's cells (generated code only).
    #[doc(hidden)]
    pub fn visit<V: super::ModelCellVisitor>(&mut self, v: &mut V) {
        v.sampled(&mut self.req);
        v.stream(&mut self.acks);
    }

    /// Reads the request's cell and the acknowledge stream, for the framework's read-only visit (generated code
    /// only).
    #[doc(hidden)]
    pub fn read<V: super::CellReader>(&self, v: &mut V) {
        v.cell(self.req.cell_ref());
        v.stream(&self.acks);
    }
}

/// `**self.req[n]` reads the last sampled request (`*self.req[n]` is its [`Sampled`] field).
impl<R: Sampleable> Deref for Handshake<R> {
    type Target = Sampled<R>;

    fn deref(&self) -> &Sampled<R> {
        &self.req
    }
}

impl<R: PortValue + Copy + Send + 'static> Connector for Handshake<R> {
    type In = Sampled<R>;
    type Out = Stream<Ack>;
    type Mirror = Requester<R>;
}

/// The runtime form of a DMA's request group, `Each<I, Handshake<R>>`, polled and noted until the rebuild of the DMA
/// handshake: the request lines in a noted store, one line per index of `I`, which a commit notes with the change's
/// instant and no reaction and whose `#[sampled(clock)]` wakes the DMA at that clock's next edge; and the
/// acknowledge stream of each line, the output half, which the DMA appends to itself. The DMA reads a line's request
/// through [`NotedHandshake::request`] and its noted reaction takes the changes from the store (generated code
/// only).
#[doc(hidden)]
#[derive(Debug)]
pub struct NotedHandshake<I: PortIndex, R> {
    req: super::noted::NotedLines<R>,
    acks: Each<I, Stream<Ack>>,
}

impl<I: PortIndex, R: Clone + PartialEq + Default> Default for NotedHandshake<I, R> {
    /// Every line at `R`'s default, nothing noted, no acknowledge.
    fn default() -> Self {
        Self {
            req: super::noted::NotedLines::new(I::COUNT, &R::default()),
            acks: Each::default(),
        }
    }
}

impl<I: PortIndex, R: Clone + PartialEq + Default> NotedHandshake<I, R> {
    /// The request of `line` as its source last changed it (a read of the store: a view over it goes red at a note).
    #[must_use]
    pub fn request(&self, line: I) -> R {
        self.req.at(line.index()).clone()
    }
}

impl<I: PortIndex, R> NotedHandshake<I, R> {
    /// The DMA acknowledges a beat of `line`: `ack` goes to the line's acknowledge stream.
    pub fn ack(&mut self, line: I, ack: Ack) {
        self.acks[line].push(ack);
    }

    /// The acknowledge stream of the line at index `index` of `I`, what the wire hands its requester: the stream of
    /// port `index` of the port table's stream group ([`super::StreamDef`]).
    #[must_use]
    pub fn acks_at(&self, index: usize) -> &Stream<Ack> {
        &self.acks.items[index]
    }

    /// Every watched receiver of the acknowledges of the line at index `index` of `I` has seen `seen` of them
    /// ([`Stream::release`]).
    pub fn release_at(&mut self, index: usize, seen: u64) {
        self.acks.items[index].release(seen);
    }

    /// The noted store of the request lines, for the framework's delivery and the noted reaction.
    pub const fn req_mut(&mut self) -> &mut super::noted::NotedLines<R> {
        &mut self.req
    }
}

impl<I: PortIndex, R: PartialEq + Clone + Serialize + DeserializeOwned> NotedHandshake<I, R> {
    /// Visits the store and the acknowledge streams, for the framework's visit of the model's cells.
    pub fn visit<V: super::ModelCellVisitor>(&mut self, v: &mut V) {
        v.noted(&mut self.req);
        for line in &mut self.acks.items {
            v.stream(line);
        }
    }

    /// Reads the store and the acknowledge streams, for the framework's read-only visit.
    pub fn read<V: super::CellReader>(&self, v: &mut V) {
        v.noted(&self.req);
        for (_, line) in self.acks.iter() {
            v.stream(line);
        }
    }
}

/// `self.req` reads the noted request lines: their pending changes and their values.
impl<I: PortIndex, R> Deref for NotedHandshake<I, R> {
    type Target = super::noted::NotedLines<R>;

    fn deref(&self) -> &Self::Target {
        &self.req
    }
}

/// A pin pair's input half (ports.md "The pin pair"): the resolved level of the pin's wire.
///
/// `Pin<Sampled<Level>>` or `Pin<Polled<Level>>`; the level includes the party's own drive, and `*self.sda` reads it
/// as its input kind says. The output half is the model's `pub fn` of the field's name, which returns the drive.
///
/// The half also keeps the wire's whole resolution, with whether it's clean ([`Pin::resolved`]): the framework writes
/// it at the commit of each change of the resolution, for a sampled pin as for a polled one, while the level's
/// reaction and sampling see only a change of the level.
///
/// A lazy pin (ports.md "Guarantees"), a polled pin in no net and without a pin tap, is resolved only where its level
/// is read: at a register read of its part, at a tap's addition, at the start, and at the model's reset. So a
/// floating lazy pin (driven, then released with no pull) reads the level of its last resolution, not of every
/// drive in between; a driven or pulled one reads as a one-party net does. A tool's peek of the part, which resolves
/// nothing, reads a lazy pin at the peek's instant: its level and resolution are those its drive's walk gives there.
#[derive(Debug)]
pub struct Pin<I> {
    input: I,
    resolved: State<Resolved>,
    /// While the machine resolves the pin only where it's read, the key a peek gives its walked resolution under
    /// ([`track::peeked`]): build state the machine sets, no cell.
    lazy: Option<u32>,
}

impl Pin<Polled<Level>> {
    /// Whether the machine resolves the pin only where it's read (generated code only).
    #[doc(hidden)]
    #[must_use]
    pub const fn is_lazy(&self) -> bool {
        self.lazy.is_some()
    }

    /// While the machine resolves the pin only where it's read, the key of its resolution in a peek, to set
    /// (generated code only).
    #[doc(hidden)]
    pub const fn lazy_mut(&mut self) -> &mut Option<u32> {
        &mut self.lazy
    }

    /// The pin resolves `drive`, its own drive alone, after its last resolution, as a one-party net does: the
    /// model's reset resolves a lazy pin before it changes the drive (generated code only).
    #[doc(hidden)]
    pub fn resolve_alone<K: PinDrive>(&mut self, drive: &K) {
        let resolved = K::resolve(std::slice::from_ref(drive), &self.resolved);
        if *self.resolved != resolved {
            *self.resolved = resolved;
        }
        let level = Level::from(resolved);
        if **self.input.cell_ref() != level {
            **self.input.cell() = level;
        }
    }
}

/// A pin as its model is created: the input half's default, and a floating wire until the machine's first
/// resolution of it, which its net gives, or, in no net, its own drive (ports.md "Guarantees").
impl<I: Default> Default for Pin<I> {
    fn default() -> Self {
        Self {
            input: I::default(),
            resolved: State::new(Resolved::default()),
            lazy: None,
        }
    }
}

impl<I> Pin<I> {
    /// The wire's resolution since the commit of its last change: a read of a cell, so a view that reads it goes red
    /// at the change (a floating wire before the first delivery). In a peek, a lazy pin's walked resolution.
    #[must_use]
    pub fn resolved(&self) -> Resolved {
        self.peeked().unwrap_or(*self.resolved)
    }

    /// A lazy pin's resolution in a peek, its drive walked to the peek's instant ([`track::peeking`]).
    fn peeked(&self) -> Option<Resolved> {
        self.lazy.and_then(track::peeked).map(peek_value::resolved)
    }

    /// The input half, for the framework's delivery and visit (generated code only).
    #[doc(hidden)]
    pub const fn input_mut(&mut self) -> &mut I {
        &mut self.input
    }

    /// The input half, for the framework's read-only visit (generated code only).
    #[doc(hidden)]
    pub const fn input(&self) -> &I {
        &self.input
    }

    /// The cell of the wire's resolution, for the framework's delivery and visit (generated code only).
    #[doc(hidden)]
    pub const fn resolved_mut(&mut self) -> &mut State<Resolved> {
        &mut self.resolved
    }

    /// The cell of the wire's resolution, for the framework's read-only visit (generated code only).
    #[doc(hidden)]
    pub const fn resolved_ref(&self) -> &State<Resolved> {
        &self.resolved
    }
}

/// `*self.sda` reads the level as the input half delivers it.
impl<T: Sampleable> Deref for Pin<Sampled<T>> {
    type Target = T::Held;

    fn deref(&self) -> &T::Held {
        &self.input
    }
}

/// `*self.sda` reads the level as the input half delivers it; in a peek, a lazy pin's walked level.
impl Deref for Pin<Polled<Level>> {
    type Target = Level;

    fn deref(&self) -> &Level {
        match self.peeked().map(Level::from) {
            Some(Level::High) => &Level::High,
            Some(Level::Low) => &Level::Low,
            None => &self.input,
        }
    }
}

/// A resolution as a value of a peek ([`track::peeking`]): its kind and its level, as the machine hands a lazy
/// pin's walked resolution to the peek of its part (ports.md "Guarantees").
pub(crate) mod peek_value {
    use sim_types::Level;

    use crate::{DigitalLevel, Resolved};

    /// The key of a lazy pin in a peek: the flat port of its drive output, which the machine knows it by.
    ///
    /// # Panics
    /// If `drive` is 2^32 or more: a model has fewer than 2^30 output ports (`entry-ports`).
    pub(crate) fn key(drive: usize) -> u32 {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: entry-ports a model has fewer than 2^30 output ports; no type bounds \
                      the length of the port table `#[model]` generates"
        )]
        let key = u32::try_from(drive).expect("a model has fewer than 2^30 output ports");
        key
    }

    /// `resolved` as a value: the level in bit 0, the kind (clean, contention, undefined, floating) above it.
    pub(crate) fn of(resolved: Resolved) -> u32 {
        let (kind, level) = match resolved.digital {
            DigitalLevel::Clean(level) => (0, level),
            DigitalLevel::Contention { last } => (1, last),
            DigitalLevel::Undefined { last } => (2, last),
            DigitalLevel::Floating { last } => (3, last),
        };
        kind << 1 | u32::from(level == Level::High)
    }

    /// The resolution of value `value` ([`of`]).
    pub(crate) fn resolved(value: u32) -> Resolved {
        let level = Level::from(value & 1 == 1);
        Resolved::new(match value >> 1 {
            0 => DigitalLevel::Clean(level),
            1 => DigitalLevel::Contention { last: level },
            2 => DigitalLevel::Undefined { last: level },
            _ => DigitalLevel::Floating { last: level },
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn every_resolution_reads_back_from_its_value() {
            let digital = [Level::Low, Level::High].into_iter().flat_map(|level| {
                [
                    DigitalLevel::Clean(level),
                    DigitalLevel::Contention { last: level },
                    DigitalLevel::Undefined { last: level },
                    DigitalLevel::Floating { last: level },
                ]
            });
            for digital in digital {
                let r = Resolved::new(digital);
                assert_eq!(resolved(of(r)), r, "{digital:?}");
            }
            assert_eq!(key(7), 7);
        }

        #[test]
        #[should_panic(expected = "a model has fewer than 2^30 output ports")]
        fn a_peek_key_of_a_drive_port_past_32_bits_panics() {
            let _ = key(usize::MAX);
        }
    }
}

/// The drive a pin pair's output half returns: a party's contribution to its pin's wire, which the wire resolves
/// ([`crate::Resolve`]) into a [`Resolved`]: a party's input half keeps it, and every party and observer reads its
/// [`Level`] (the pin interface's [`crate::Drive`]).
#[doc(hidden)]
pub trait PinDrive: crate::Resolve<Level = Resolved> + super::OutputItem {}

impl<K: crate::Resolve<Level = Resolved> + super::OutputItem> PinDrive for K {}

/// The drive types of a description's pin pairs (`Description::Drives`), as a list `(K, (L, ()))`: the machine
/// builds a pin wire of each (generated code only).
#[doc(hidden)]
pub trait PinKinds: 'static {
    /// Visits each drive type, in list order.
    fn each<V: KindVisitor>(visitor: &mut V);
}

/// What [`PinKinds::each`] visits each drive type with.
#[doc(hidden)]
pub trait KindVisitor {
    /// The drive type `K`.
    fn kind<K: PinDrive>(&mut self);
}

/// No pin pair.
impl PinKinds for () {
    fn each<V: KindVisitor>(_: &mut V) {}
}

/// A drive type, then the rest of the list.
impl<K: PinDrive, R: PinKinds> PinKinds for (K, R) {
    fn each<V: KindVisitor>(visitor: &mut V) {
        visitor.kind::<K>();
        R::each(visitor);
    }
}

mod sealed {
    /// The seal of [`super::Finite`]: only this crate implements it, with a bit of its own for each value.
    pub trait Sealed {
        /// The value's own bit, one per value of the type: what a counting clock holds of the value
        /// ([`super::Countable`]).
        fn bit(self) -> u32;
    }
    /// The seal of [`super::Sampleable`]: only the framework's value kinds are sampled.
    #[diagnostic::on_unimplemented(
        message = "`{Self}` is no value a `Sampled<T>` holds",
        label = "a hand-written `impl Sampleable`",
        note = "a `Sampled<T>` holds a port value that copies, a `Clock`, or a `Stream<T>`; `Sampleable` is sealed"
    )]
    pub trait Sampleable {}
    /// The seal of [`super::Pollable`]: only the framework's value kinds are polled.
    #[diagnostic::on_unimplemented(
        message = "`{Self}` is no value a `Polled<T>` reads",
        label = "a hand-written `impl Pollable`",
        note = "a `Polled<T>` reads a port value that copies or a `Clock`; `Pollable` is sealed"
    )]
    pub trait Pollable {}
    /// The seal of [`super::Countable`]: only the framework's sampled inputs are counted.
    #[diagnostic::on_unimplemented(
        message = "`{Self}` is no input a counting clock counts",
        label = "`Clock::counting` takes this input",
        note = "a counting clock counts a `Sampled<T>` of a `bool` or a `Level`, or a `Sampled<Stream<T>>`"
    )]
    pub trait Countable {}
    impl Sealed for bool {
        fn bit(self) -> u32 {
            if self { 0b10 } else { 0b01 }
        }
    }
    impl Sealed for sim_types::Level {
        fn bit(self) -> u32 {
            match self {
                sim_types::Level::Low => 0b01,
                sim_types::Level::High => 0b10,
            }
        }
    }
}

/// A value type with a finite domain (`bool`, `Level`), whose changes a watch filter searches by trying every
/// `(from, to)` pair (ports.md "Watch guards and filters"). Sealed.
pub trait Finite: sealed::Sealed + Copy + Eq + 'static {
    /// Every value, in a fixed order.
    const ALL: &'static [Self];
}

impl Finite for bool {
    const ALL: &'static [Self] = &[false, true];
}

impl Finite for Level {
    const ALL: &'static [Self] = &[Level::Low, Level::High];
}

#[cfg(test)]
#[path = "ports_tests.rs"]
mod tests;
