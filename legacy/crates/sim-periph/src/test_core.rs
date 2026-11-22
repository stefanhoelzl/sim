//! The test core's slot-0 instance (`sim_machine::Harness`, testing.md "The harness machine"): no ports, no cells,
//! no window, so the machine runs no handler on it; it holds the histories of the recorders, the wire steps that the
//! harness puts on every unconnected output a port handle was taken of, and the positions of the harness's stream
//! sources.
//!
//! ```text
//!  output of a placed part ──commit──► ValueRecorder / StreamRecorder (a WireStep, receiver: slot 0)
//!                                         └─► TestCore: the history of the recorder ◄── history(core, recorder)
//!  Harness::push ──► TestCore::push: the items its source pushed before ──► a StreamSource of the input log
//! ```
//!
//! A recorder's receiver is the test core's instance, which it reaches through the `slot-handle-model` downcast
//! (recorders sit only on wires to a `TestCore`: slot 0 of a harness, or a core bench's). The histories are the test's
//! observation: a reset keeps them, and a snapshot holds them (the test core's executor saves them,
//! [`TestCore::save`]; a test core outside slot 0, the recorders of a core bench, saves them as its slot's state),
//! so a restore puts every history, stream position, and source position back to the
//! snapshot's, and the run from there records what the run from the snapshot recorded.

use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU32;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sim_types::Instant;
use sim_types::image::{ImagePage, MappedLayout};
use sim_types::track::RowPlace;

use crate::describe::{ClockStep, Lent, ModelClockOutput, WireEnds, WireStep, WireValue};
use crate::instance::{ModelOutput, ModelStreamOutput, StreamItem};
use crate::model::{InputValue, ModelDef, Stream};
use crate::regs::Access;
use crate::state::{self, StateError};
use crate::{
    Anchored, Attrs, BusError, CellId, Clock, Delivered, EntryIndex, EntrySink, Env, Fire, Freq,
    GreenFormula, GreenView, Host, Instance, Mmio, RouteAccess, SampledInputs, Served, Signal,
    Warning,
};

/// The test core in slot 0: the history of each recorder, by recorder number, how many items each stream
/// recorder counted, and how many items each stream source pushed, by its slot and input.
#[derive(Default)]
pub struct TestCore {
    histories: BTreeMap<usize, Box<dyn Records>>,
    counts: BTreeMap<usize, u64>,
    pushed: BTreeMap<(usize, u16), u64>,
}

impl fmt::Debug for TestCore {
    /// The recorders that have a history; the histories are typed by their outputs.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestCore")
            .field("recorders", &self.histories.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl TestCore {
    /// A test core whose recorders recorded nothing yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The test core in `core`: slot 0 of a harness, or the slot of a core bench's recorders.
    ///
    /// # Panics
    /// If `core` is not a test core (`slot-handle-model`).
    pub fn of<H: Host>(core: &mut dyn Instance<H>) -> &mut Self {
        core_of(core)
    }

    /// Recorder `recorder` records into `history` (the build, for each recorder): a history it already has stays.
    pub fn install(&mut self, recorder: usize, history: History) {
        self.histories.entry(recorder).or_insert(history.0);
    }

    /// The stream source of input `input` (its slot and input) pushes one more item: how many it pushed before.
    pub fn push(&mut self, input: (usize, u16)) -> u64 {
        let pushed = self.pushed.entry(input).or_insert(0);
        *pushed += 1;
        *pushed - 1
    }

    /// The histories, the stream recorders' counts, and the stream sources' positions in the snapshot format.
    #[must_use]
    pub fn save(&self) -> Vec<u8> {
        let histories = self.histories.iter().map(|(r, h)| (*r, h.encode()));
        state::encode(&Saved {
            histories: histories.collect(),
            counts: self.counts.clone(),
            pushed: self.pushed.clone(),
        })
    }

    /// What `bytes` ([`TestCore::save`]) hold, each history read back as the type of this core's recorder of its
    /// number.
    ///
    /// # Errors
    /// [`StateError`] if the bytes do not read back, or hold the histories of other recorders.
    pub fn decode(&self, bytes: &[u8]) -> Result<TestCoreState, StateError> {
        let saved: Saved = state::decode(bytes)?;
        if !saved.histories.keys().eq(self.histories.keys()) {
            return Err(StateError {
                what: "test core",
                reason: format!(
                    "the histories of recorders {:?}, the test core has {:?}",
                    saved.histories.keys().collect::<Vec<_>>(),
                    self.histories.keys().collect::<Vec<_>>()
                ),
            });
        }
        let histories = self.histories.iter().zip(saved.histories.values());
        Ok(TestCoreState {
            histories: histories
                .map(|((r, h), bytes)| Ok((*r, h.decoded(bytes)?)))
                .collect::<Result<_, StateError>>()?,
            counts: saved.counts,
            pushed: saved.pushed,
        })
    }

    /// Takes `state` ([`TestCore::decode`]): the histories, counts, and positions of the snapshot.
    pub fn restore(&mut self, state: TestCoreState) {
        self.histories = state.histories;
        self.counts = state.counts;
        self.pushed = state.pushed;
    }

    /// The history of recorder `recorder`, created empty at its first record before the build installs it.
    fn history_mut<E: Serialize + DeserializeOwned + Send + 'static>(
        &mut self,
        recorder: usize,
    ) -> &mut Vec<(Instant, E)> {
        let history = self
            .histories
            .entry(recorder)
            .or_insert_with(|| Box::new(Vec::<(Instant, E)>::new()));
        let history: &mut dyn Any = &mut **history;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-handle-model (each recorder number belongs to one recorder, \
                      typed by its output, and only that recorder records into it)"
        )]
        history
            .downcast_mut()
            .expect("a history of the recorder's type")
    }
}

/// The snapshot form of a test core ([`TestCore::save`]): each history in the snapshot format, by recorder.
#[derive(Serialize, Deserialize)]
struct Saved {
    histories: BTreeMap<usize, Vec<u8>>,
    counts: BTreeMap<usize, u64>,
    pushed: BTreeMap<(usize, u16), u64>,
}

/// A test core's state read back from a snapshot ([`TestCore::decode`]), for [`TestCore::restore`].
#[derive(Default)]
pub struct TestCoreState {
    histories: BTreeMap<usize, Box<dyn Records>>,
    counts: BTreeMap<usize, u64>,
    pushed: BTreeMap<(usize, u16), u64>,
}

impl fmt::Debug for TestCoreState {
    /// The recorders; the histories are typed by their outputs.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestCoreState")
            .field("recorders", &self.histories.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

/// The records of one recorder, typed by its output, in the snapshot format.
trait Records: Any + Send {
    /// The records in the snapshot format.
    fn encode(&self) -> Vec<u8>;

    /// Records of the same type, read back from `bytes`.
    ///
    /// # Errors
    /// [`StateError`] if `bytes` do not hold records of this type.
    fn decoded(&self, bytes: &[u8]) -> Result<Box<dyn Records>, StateError>;
}

impl<E: Serialize + DeserializeOwned + Send + 'static> Records for Vec<(Instant, E)> {
    fn encode(&self) -> Vec<u8> {
        state::encode(self)
    }

    fn decoded(&self, bytes: &[u8]) -> Result<Box<dyn Records>, StateError> {
        Ok(Box::new(state::decode::<Self>(bytes)?))
    }
}

/// The empty history of a recorder, typed by its output's records: what the build installs into the test core
/// ([`TestCore::install`]), so a snapshot's histories read back as their types.
pub struct History(Box<dyn Records>);

impl History {
    /// An empty history of records `E`.
    fn of<E: Serialize + DeserializeOwned + Send + 'static>() -> Self {
        Self(Box::new(Vec::<(Instant, E)>::new()))
    }
}

impl fmt::Debug for History {
    /// The records are typed by the output.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("History").finish_non_exhaustive()
    }
}

/// The test core in `instance`: slot 0 of a harness, or the slot of a core bench's recorders.
fn core_of(instance: &mut dyn Any) -> &mut TestCore {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-handle-model (a recorder's receiver is a test core: slot 0 of a \
                  harness, or the slot of a core bench's recorders)"
    )]
    instance.downcast_mut().expect("the test core")
}

/// The step that records an output into the test core: a wire of the output's values or items, or a sink on the
/// clock net of a clock output.
///
/// Each comes with the empty history of its records, which the build installs.
pub enum RecorderStep {
    /// A wire step into the test core (a value or stream output).
    Value(Box<dyn WireStep>, History),
    /// A clock net's sink in the test core (a clock output).
    Clock(Box<dyn ClockStep>, History),
}

impl RecorderStep {
    /// The recorder of value output `from` of a model `S` into history `recorder`.
    pub(crate) fn value<V, S>(from: ModelOutput<S, V>, recorder: usize) -> Self
    where
        V: InputValue + Serialize + DeserializeOwned,
        S: ModelDef,
    {
        Self::Value(
            Box::new(ValueRecorder::new(from, recorder)),
            History::of::<V>(),
        )
    }

    /// The recorder of stream output `from` of a model `S` into history `recorder`.
    pub(crate) fn stream<T: StreamItem, S: ModelDef>(
        from: ModelStreamOutput<S, T>,
        recorder: usize,
    ) -> Self {
        Self::Value(
            Box::new(StreamRecorder::new(from, recorder)),
            History::of::<T>(),
        )
    }
}

impl fmt::Debug for RecorderStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value(step, _) => f.debug_tuple("Value").field(step).finish(),
            Self::Clock(step, _) => f.debug_tuple("Clock").field(step).finish(),
        }
    }
}

/// What a recorder records of an output of value type `Self`: each changed value of a value output, each item of a
/// stream output, each frequency of a clock output.
pub trait Recorded: crate::describe::OutputEnd {
    /// One record.
    type Item: Clone + Serialize + DeserializeOwned + Send + 'static;

    /// The recorder of output `from` of a model `M` into the test core's history `recorder`.
    fn recorder<M: ModelDef>(from: Self::Source<M>, recorder: usize) -> RecorderStep;

    /// The flat output port of `from`, which names its recorder.
    fn recorded_port<M: ModelDef>(from: &Self::Source<M>) -> usize;
}

impl<V: InputValue + Serialize + DeserializeOwned> Recorded for V {
    type Item = V;

    fn recorder<M: ModelDef>(from: ModelOutput<M, V>, recorder: usize) -> RecorderStep {
        RecorderStep::value(from, recorder)
    }

    fn recorded_port<M: ModelDef>(from: &ModelOutput<M, V>) -> usize {
        V::port::<M>(from)
    }
}

impl<T: StreamItem> Recorded for Stream<T> {
    type Item = T;

    fn recorder<M: ModelDef>(from: ModelStreamOutput<M, T>, recorder: usize) -> RecorderStep {
        RecorderStep::stream(from, recorder)
    }

    fn recorded_port<M: ModelDef>(from: &ModelStreamOutput<M, T>) -> usize {
        Stream::<T>::port::<M>(from)
    }
}

/// A clock output is recorded as its frequency, `None` while it is stopped.
impl Recorded for Clock {
    type Item = Option<Freq>;

    fn recorder<M: ModelDef>(_: ModelClockOutput<M>, recorder: usize) -> RecorderStep {
        RecorderStep::Clock(
            Box::new(ClockRecorder { recorder }),
            History::of::<Option<Freq>>(),
        )
    }

    fn recorded_port<M: ModelDef>(from: &ModelClockOutput<M>) -> usize {
        from.port()
    }
}

/// What `Harness::output` gives of an output of value type `Self`: a value output's current value, a clock output's
/// current frequency.
pub trait Observed: Recorded {
    /// The current value.
    type Value;

    /// The current value of output `from` of the model in `source`, whose recorder recorded `history`; `None` for an
    /// output nothing consumes.
    fn current<H: Host, M: ModelDef>(
        from: &Self::Source<M>,
        source: &dyn Instance<H>,
        history: &[(Instant, Self::Item)],
    ) -> Option<Self::Value>;
}

impl<V: InputValue + Serialize + DeserializeOwned> Observed for V {
    type Value = V;

    fn current<H: Host, M: ModelDef>(
        from: &ModelOutput<M, V>,
        source: &dyn Instance<H>,
        _: &[(Instant, V)],
    ) -> Option<V> {
        source.output_value(*from).copied()
    }
}

/// A clock output's last record is its current frequency; before its first, it is stopped, as the clock input of a
/// receiver is until its net hands it a clock.
impl Observed for Clock {
    type Value = Option<Freq>;

    fn current<H: Host, M: ModelDef>(
        _: &ModelClockOutput<M>,
        _: &dyn Instance<H>,
        history: &[(Instant, Option<Freq>)],
    ) -> Option<Option<Freq>> {
        Some(history.last().and_then(|(_, freq)| *freq))
    }
}

/// Every change recorder `recorder` of the test core `core` recorded, with its instant.
///
/// The changes of a value output, or the items of a stream output (`E` the value or item type); none before its
/// first record.
///
/// # Panics
/// If `core` is not a test core or the recorder recorded values of another type (`slot-handle-model`).
#[must_use]
pub fn history<H: Host, E: 'static>(core: &dyn Instance<H>, recorder: usize) -> &[(Instant, E)] {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-handle-model (a harness or a core bench reads its test core, \
                  with the type of the recorder's output)"
    )]
    let core: &TestCore = (core as &dyn Any).downcast_ref().expect("the test core");
    core.histories.get(&recorder).map_or(&[], |h| {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-handle-model (as above)"
        )]
        let h: &Vec<(Instant, E)> = (&**h as &dyn Any)
            .downcast_ref()
            .expect("a history of the output's type");
        h
    })
}

/// The source instance of a recorder's delivery: a placed part, never slot 0 itself.
fn source(from: Option<&dyn Any>) -> &dyn Any {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-handle-model (the harness wires a recorder from a placed part's \
                  output to slot 0, so its source is another slot)"
    )]
    from.expect("a recorder's source in another slot")
}

/// What a recorder's store did: it changes no input of the test core, which has none.
const RECORDED: Delivered = Delivered {
    changed: false,
    timer: false,
    woke: false,
};

/// The recorder of value output `from` of a model `S` into the test core's history `recorder`: every commit of a
/// change adds the committed value with its instant. A join (the start, a reset) records nothing.
pub(crate) struct ValueRecorder<V: InputValue, S: ModelDef> {
    from: ModelOutput<S, V>,
    recorder: usize,
}

impl<V: InputValue, S: ModelDef> ValueRecorder<V, S> {
    /// The recorder of `from` into history `recorder`.
    #[must_use]
    pub(crate) const fn new(from: ModelOutput<S, V>, recorder: usize) -> Self {
        Self { from, recorder }
    }
}

impl<V: InputValue, S: ModelDef> fmt::Debug for ValueRecorder<V, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ValueRecorder")
            .field("recorder", &self.recorder)
            .finish_non_exhaustive()
    }
}

impl<V: InputValue + Serialize + DeserializeOwned, S: ModelDef> WireStep for ValueRecorder<V, S> {
    fn port(&self) -> usize {
        V::port::<S>(&self.from)
    }

    fn store(
        &self,
        (from, to): WireEnds<'_, '_>,
        now: Instant,
        _: &mut dyn EntrySink,
    ) -> Delivered {
        let value = *V::read::<S>(&self.from, source(from));
        core_of(to).history_mut(self.recorder).push((now, value));
        RECORDED
    }

    fn join(&self, _: WireEnds<'_, '_>, _: &mut Env<'_, Lent<'_>>) {}
}

/// The recorder of stream output `from` of a model `S` into the test core's history `recorder`: every commit adds
/// the items the stream appended since the last one, each with the commit's instant. A join records nothing and
/// counts the items the stream holds as seen.
pub(crate) struct StreamRecorder<T: StreamItem, S: ModelDef> {
    from: ModelStreamOutput<S, T>,
    recorder: usize,
}

impl<T: StreamItem, S: ModelDef> StreamRecorder<T, S> {
    /// The recorder of `from` into history `recorder`.
    #[must_use]
    pub(crate) const fn new(from: ModelStreamOutput<S, T>, recorder: usize) -> Self {
        Self { from, recorder }
    }
}

impl<T: StreamItem, S: ModelDef> fmt::Debug for StreamRecorder<T, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamRecorder")
            .field("recorder", &self.recorder)
            .finish_non_exhaustive()
    }
}

impl<T: StreamItem, S: ModelDef> WireStep for StreamRecorder<T, S> {
    fn port(&self) -> usize {
        Stream::<T>::port::<S>(&self.from)
    }

    fn store(
        &self,
        (from, to): WireEnds<'_, '_>,
        now: Instant,
        _: &mut dyn EntrySink,
    ) -> Delivered {
        let stream = Stream::<T>::read::<S>(&self.from, source(from));
        let core = core_of(to);
        let seen = core.counts.get(&self.recorder).copied().unwrap_or(0);
        let items = stream.since(seen).iter().map(|item| (now, item.clone()));
        core.history_mut(self.recorder).extend(items);
        core.counts.insert(self.recorder, stream.count());
        RECORDED
    }

    fn join(&self, (from, to): WireEnds<'_, '_>, _: &mut Env<'_, Lent<'_>>) {
        let count = Stream::<T>::read::<S>(&self.from, source(from)).count();
        core_of(to).counts.insert(self.recorder, count);
    }
}

/// The recorder of a clock output into the test core's history `recorder`, a sink of the output's clock net: the
/// frequency of each clock its net hands, at the start (the join of a running clock) and at every change, with its
/// instant.
#[derive(Debug)]
pub(crate) struct ClockRecorder {
    recorder: usize,
}

impl ClockRecorder {
    /// `freq` at `now`.
    fn record(&self, to: &mut dyn Any, now: Instant, freq: Option<Freq>) {
        core_of(to).history_mut(self.recorder).push((now, freq));
    }
}

impl ClockStep for ClockRecorder {
    /// The test core has no inputs: the recorder's number names its end.
    fn port(&self) -> usize {
        self.recorder
    }

    fn store(
        &self,
        to: &mut dyn Any,
        (clock, now): (Anchored<Clock>, Instant),
        _: &mut dyn EntrySink,
    ) -> Delivered {
        self.record(to, now, clock.freq());
        RECORDED
    }

    fn join(&self, to: &mut dyn Any, clock: Anchored<Clock>, env: &mut Env<'_, Lent<'_>>) {
        self.record(to, env.now, clock.freq());
    }
}

/// The test core in slot 0: nothing is due on it, it has no ports, no cells and no window, so every operation is
/// empty and every access is refused as unmapped (the machine routes none to it).
impl<H: Host> Instance<H> for TestCore {
    fn start(&mut self, _: &mut Env<'_, H::Bus<'_>>) {}

    fn fire_timer(&mut self, _: &mut Env<'_, H::Bus<'_>>) -> Fire {
        Fire::Nothing
    }

    fn catch_up(&mut self, _: bool, _: &mut Env<'_, H::Bus<'_>>) {}

    fn changes(&self) -> &[Signal] {
        &[]
    }

    fn commit(&mut self, _: &mut dyn EntrySink) -> bool {
        false
    }

    fn polled(&self, _: usize) -> bool {
        false
    }

    fn watch_reads(&mut self, _: usize, _: &mut dyn FnMut(usize)) {}

    fn start_reads(&mut self, _: usize, _: &mut dyn FnMut(usize)) {}

    fn commit_clocks(
        &mut self,
        _: &mut dyn FnMut(usize, Anchored<Clock>),
        _: &mut dyn EntrySink,
    ) -> crate::ClockCommit {
        crate::ClockCommit::default()
    }

    fn next_timer(&mut self) -> Option<(Instant, u64)> {
        None
    }

    fn has_end_work(&self) -> bool {
        false
    }

    fn has_clock_work(&self) -> bool {
        false
    }

    fn end_instant(&mut self, _: &mut dyn EntrySink) {}

    fn drop_instant(&mut self, _: &mut dyn EntrySink) {}

    fn take_warnings(&mut self, _: &mut Vec<Warning>) {}

    fn consume(&mut self, _: &mut dyn FnMut(usize) -> bool) {}

    /// The records of the snapshot ([`TestCore::restore`]); only a test core outside slot 0 is restored as a slot
    /// (a core bench's), the harness's test core in slot 0 by its executor.
    fn restore_state(&mut self, state: &mut dyn Any, _: Instant, _: &mut dyn EntrySink) -> bool {
        let state = state.downcast_mut::<TestCoreState>().map(std::mem::take);
        state.map(|state| self.restore(state)).is_some()
    }

    fn register_entry(&mut self, _: CellId, _: EntryIndex) {}

    fn forget_entry(&mut self, _: EntryIndex) {}

    fn listed_entries(&self) -> usize {
        0
    }

    fn move_to(&mut self, _: NonZeroU32, _: u64) -> RowPlace {
        RowPlace::UNPLACED
    }

    fn model_name(&self) -> &'static str {
        "TestCore"
    }

    fn state_bytes(&self) -> usize {
        0
    }

    /// The records ([`TestCore::save`]): a test core has no model state, only what its recorders observed.
    fn save_state(&self) -> Vec<u8> {
        self.save()
    }

    fn decode_state(&mut self, bytes: &[u8]) -> Result<Box<dyn Any + Send>, StateError> {
        self.decode(bytes)
            .map(|state| Box::new(state) as Box<dyn Any + Send>)
    }

    fn images(&self) -> &[Arc<[ImagePage]>] {
        &[]
    }

    fn image_entries(&self) -> usize {
        0
    }

    fn window_image(&self) -> Option<(Arc<[ImagePage]>, MappedLayout)> {
        None
    }

    fn visit_clocks(&self, _: &mut dyn FnMut(usize, &Anchored<Clock>)) {}

    fn relink(&mut self, _: &mut H::Register<'_>) {}

    fn keep_places(&mut self, _: crate::PlaceMode) -> crate::PlaceMode {
        crate::PlaceMode::Numbered
    }

    fn read(&mut self, _: Access, _: Mmio, _: &mut Env<'_, H::Bus<'_>>) -> Served {
        UNMAPPED
    }

    fn write(
        &mut self,
        _: Access,
        _: Mmio,
        _: u32,
        _: &mut Env<'_, H::Bus<'_>>,
    ) -> Result<(), BusError> {
        Err(BusError::Unmapped)
    }

    fn access_check(&self, _: Option<Access>, _: Attrs, _: bool) -> Result<(), BusError> {
        Err(BusError::Unmapped)
    }

    /// No rules: the test core has no registers.
    fn rules(
        &self,
        _: Access,
        _: &crate::access::Request<crate::access::Neutral>,
    ) -> Option<Result<u32, BusError>> {
        None
    }

    /// No selector: the test core is on no path as a middleware.
    fn select(&self, _: &mut Option<Box<dyn crate::__private::SelectorValue>>) -> Option<bool> {
        None
    }

    fn peek(
        &self,
        _: u32,
        _: crate::Size,
        _: (Instant, &[(usize, crate::Resolved)]),
    ) -> Option<u32> {
        None
    }

    fn routed_read(&mut self, _: &RouteAccess, _: Mmio, _: &mut H::Register<'_>) -> Served {
        UNMAPPED
    }

    fn routed_write(
        &mut self,
        _: &RouteAccess,
        _: Mmio,
        _: u32,
        _: &mut H::Register<'_>,
    ) -> Served {
        UNMAPPED
    }

    fn view_green(&mut self, _: usize, _: EntryIndex, _: Instant) -> GreenView {
        GreenView::NotYet
    }

    fn formula_green(&mut self, _: usize, _: EntryIndex, _: Instant) -> GreenFormula {
        GreenFormula::NotYet
    }

    fn store_ok(&mut self, _: usize, _: u32) -> bool {
        false
    }

    fn hand_flips(&mut self, _: &mut dyn EntrySink) {}

    fn sampled_inputs(&self) -> SampledInputs {
        SampledInputs::default()
    }

    fn fits_sampled(&self, sampled: &SampledInputs) -> bool {
        sampled.is_empty()
    }

    fn sample_restored(&mut self, _: &SampledInputs) {}
}

/// The answer of the test core to an access: it has no window.
const UNMAPPED: Served = Served {
    value: Err(BusError::Unmapped),
    handled: false,
};

#[cfg(test)]
#[path = "test_core_tests.rs"]
mod tests;
