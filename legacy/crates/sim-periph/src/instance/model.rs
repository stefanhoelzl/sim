//! [`InstanceOf`]: the instance of a `#[model]` model ([`ModelDef`]), monomorphized over the model type.
//!
//! The model lives in a [`Tracked`] as [`Placed`], whose cells the framework places through
//! [`ModelDef::visit_cells`]. Its memos are those of its `#[continuous]` methods, then its `#[on(timeline)]`
//! triggers, then the read methods of its registers by register index, then its value outputs ([`MemoIds`]). After a
//! handler it evaluates its red value outputs, lists the changed ones for the commit, and releases its streams at
//! the end of the instant. A handler runs in an operation of the instance; after it the instance acts on the
//! framework's cells the handler wrote (a deferred writer's ranges) and books its effects with the owner, an anchor
//! to commit among them. Warnings reach the instance through the action's [`model::Effects`]. The snapshot is the
//! cells' values in visit order: saved through [`ModelDef::save_cells`], checked and restored through
//! [`ModelDef::visit_cells`].

use std::any::Any;
use std::num::NonZeroU32;
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use sim_types::Instant;
use sim_types::image::{ImagePage, MappedLayout};
use sim_types::track::{self, Row, RowPlace, Table};

use super::{Fire, Operation, Places, Served, Tracked, bookkeeping};
use crate::access::route::SelectorValue;
use crate::access::{Kind, Neutral, Request};
use crate::describe::Laziness;
use crate::model::noted::{NoteChange, Noted, NotedLines};
use crate::model::peek_value;
use crate::model::{
    self, CellReader, InputKind, InputValue, ModelDef, ResetRequest, Sampleable, Sampled, Stream,
};
use crate::regs::{Access, RegDesc, RegisterBlock};
use crate::slot::{
    ClockCommit, Delivered, GreenFormula, GreenView, Instance, RouteAccess, SampledInputs,
};
use crate::state::{self, StateError};
use crate::time::anchors::{AnchorCommit, AnchorSlots, Continued};
use crate::timer::{Due, Sampling, TimerQueue};
use crate::track::{CellsSeal, MemoId};
use crate::{
    Anchored, Attrs, BusError, BusHost, CatchUpRequest, CellId, CellVisitor, Cells, Clock,
    EntryIndex, EntrySink, Env, HandlerEffects, Host, Level, Mmio, RegisterHost, Resolved, SlotId,
    Stamp, State, Warning,
};

#[path = "inputs.rs"]
mod inputs;
pub use inputs::{
    InputField, InputStore, Kept, KeptPort, KeptReader, KeptStream, KeptVisitor, ModelInput,
    ModelStream, NotedField, NotedStreamField, SampledField, SampledGroup, StreamField,
    StreamInput, StreamItem,
};
use inputs::{Inputs, Keep, Rewatched};

#[path = "outputs.rs"]
mod outputs;
use outputs::Outputs;
pub use outputs::{ModelOutput, ModelStreamOutput, OutputSlot};

#[path = "reads.rs"]
mod reads;

#[path = "lent.rs"]
mod lent;

/// A model of the `#[model]` form as the tracking holds it: its cells are those [`ModelDef::visit_cells`] visits,
/// the cell of its [`ModelDef::deferral`] field among them, placed as the framework field it is (its write is the
/// effect the collect after a handler acts on).
pub(crate) struct Placed<M>(pub(crate) M);

impl<M> CellsSeal for Placed<M> {}

impl<M: ModelDef> Cells for Placed<M> {
    /// The model's cells, then the cell of each stream port as its entry of the port table names it.
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        self.0.visit_cells(v);
        for def in M::PORTS.streams {
            for index in 0..def.ports {
                v.stream_port((def.place)(&self.0, index));
            }
        }
    }

    /// The open of an instant of a model with `#[on(timeline)]` triggers: their entries due at it decided on the
    /// state before it ([`TimerQueue::open_triggers`]); none for a model without one.
    const __OPEN_INSTANT: Option<fn(&mut Self, Instant, &mut Operation<'_>)> =
        if MemoIds::<M>::TRIGGERS == 0 {
            None
        } else {
            Some(Self::open)
        };
}

impl<M: ModelDef> Placed<M> {
    /// The open of instant `at` ([`Cells::__OPEN_INSTANT`]).
    fn open(&mut self, at: Instant, operation: &mut Operation<'_>) {
        let model = &self.0;
        TimerQueue::open_triggers(operation, at, MemoIds::<M>::TRIGGERS, |index, from| {
            trigger_at(model, index, from)
        });
    }
}

/// `#[on(timeline)]` trigger `index` of `model` evaluated at `at` ([`ModelDef::trigger`]): `None` while its guard is
/// false.
fn trigger_at<M: ModelDef>(model: &M, index: usize, at: Instant) -> Option<model::Watch> {
    inputs::trigger_of::<M>(index).and_then(|which| model.trigger(which, at))
}

/// The placement of a `#[model]` model's cells: each visited cell, stamp, and register block takes its place as the
/// tracking's own visit gives it.
impl model::ModelCellVisitor for CellVisitor<'_> {
    fn cell<T: PartialEq + Clone + Serialize + DeserializeOwned>(&mut self, cell: &mut State<T>) {
        cell.visit_cells(self);
    }

    /// The input's identity is the id its cell takes here.
    fn sampled<T: Sampleable<Held: PartialEq + Clone + Serialize + DeserializeOwned>>(
        &mut self,
        input: &mut Sampled<T>,
    ) {
        input.identified(self.next_id()).visit_cells(self);
    }

    fn array<T: PartialEq + Clone + Serialize + DeserializeOwned, const N: usize>(
        &mut self,
        cell: &mut State<[T; N]>,
    ) {
        cell.visit_cells(self);
    }

    fn stamp(&mut self, stamp: &mut Stamp) {
        stamp.visit_cells(self);
    }

    fn noted<T: PartialEq + Clone + Serialize + DeserializeOwned>(
        &mut self,
        store: &mut NotedLines<T>,
    ) {
        store.visit_cells(self);
    }

    /// A source stream is one cell: a push writes it, a read of its count records it, and the framework acts on the
    /// writes of the cell the port table names for each stream port (the refresh after a handler compares the
    /// streams only after a push).
    fn stream<T: StreamItem>(&mut self, stream: &mut Stream<T>) {
        stream.visit_output(self);
    }

    fn fields<B: RegisterBlock + Cells + Serialize + DeserializeOwned>(&mut self, block: &mut B) {
        block.visit_cells(self);
    }

    fn anchors<A: AnchorSlots>(&mut self, slots: &mut A) {
        slots.visit(self);
    }

    /// The deferral field takes its place as the framework field it is.
    fn deferral(&mut self, deferral: &mut crate::Deferral) {
        deferral.visit(self);
    }
}

/// The memo ids of a model of type `M`: its `#[continuous]` methods in method order, then its `#[on(timeline)]`
/// triggers in source order, then the read methods of its registers by register index, then its value outputs by flat
/// port ([`Outputs`]).
struct MemoIds<M>(std::marker::PhantomData<M>);

impl<M: ModelDef> MemoIds<M> {
    /// The number of the model's `#[on(timeline)]` triggers.
    const TRIGGERS: usize = inputs::triggers::<M>();

    /// The first read method's memo, after the triggers.
    const READ_METHODS: usize = M::CONTINUOUS + Self::TRIGGERS;

    /// The memo of trigger `index`: its guard and its timeline, evaluated together.
    const fn trigger(index: usize) -> MemoId {
        MemoId::new(M::CONTINUOUS + index)
    }

    /// The memo of `#[continuous]` method `index`.
    const fn continuous(index: usize) -> MemoId {
        MemoId::new(index)
    }
}

/// Whether a model whose [`ModelDef::CLOCK_OUTPUTS`] are `outputs` has a clock output: an entry is a port, not
/// only there (a `#[continuous]` method that is no output has `None`). Its clock is handed over by comparison at
/// every commit of clocks.
const fn has_clock_outputs(outputs: &[Option<usize>]) -> bool {
    let mut i = 0;
    while i < outputs.len() {
        if outputs[i].is_some() {
            return true;
        }
        i += 1;
    }
    false
}

/// What the operations wrote that the framework acts on after a handler ([`InstanceOf::logged_since`]), for the
/// tests of `light-catch-up`: a light catch-up writes none of it.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pending {
    /// Whether a stream output pushed.
    pushed: bool,
    /// The consumed value outputs whose memo a write turned red, by flat port.
    red: Vec<usize>,
    /// The `#[on(timeline)]` triggers whose memo a write turned red (a stamp recorded), by trigger index.
    triggers: Vec<usize>,
    /// Whether the cell of the deferral's covered ranges was written.
    deferral: bool,
}

/// One `#[model]` model in its slot with its framework state: the tracking with the timer queue, the instant of
/// the last handler, the warnings not taken yet, and which of its output ports are consumed.
pub(crate) struct InstanceOf<M: ModelDef> {
    tracked: Tracked<Placed<M>>,
    /// The time of the last handler: the instant its commit and its end belong to.
    now: Instant,
    /// The warnings the model raised since they were last taken (capacity kept).
    warnings: Vec<Warning>,
    /// Per clock output port ([`ModelDef::CLOCK_OUTPUTS`]): whether something consumes it (all until
    /// [`InstanceOf::consume`]).
    consumed: Vec<bool>,
    /// The inputs: the kept changes of the sampled ports.
    inputs: Inputs<M>,
    /// Whether a noted input holds changes its noted reaction has not taken yet.
    noted: bool,
    /// The value and stream outputs.
    outputs: Outputs<M>,
    /// The place of each `#[on(timeline)]` trigger among the reactions of `M::PORTS`, by trigger index.
    triggers: Box<[crate::timer::Place]>,
    /// The memos of the drive outputs of the lazy pins (ports.md "Guarantees"), whose drives are never consumed while
    /// they are lazy.
    lazy_memos: Vec<crate::track::MemoId>,
    /// The cells of the sampled value ports and of the polled inputs the start noted, as (cell index in the row,
    /// flat input port), learned at the start ([`Instance::start_reads`]).
    sampled_cells: Vec<(u32, usize)>,
    /// The reads of the attempt of a register access, where the model's access may answer timed ([`Recorded`]):
    /// emptied after each access, kept for its capacity.
    attempt: Vec<track::Read>,
}

impl<M: ModelDef> InstanceOf<M> {
    /// `model` in the slot of `row` as created (its cells at their reset values), nothing evaluated yet:
    /// [`InstanceOf::start`] comes next.
    pub(crate) fn new(row: Row, model: M) -> Self {
        let read_methods = M::REGISTERS.map_or(0, |table| (table.descs)(&model).len());
        let formulas = M::REGISTERS.map_or(0, |table| table.formulas);
        let first = MemoIds::<M>::READ_METHODS;
        let outputs = Outputs::new(first + read_methods);
        let mut tracked = Tracked::new(row, Placed(model), first + read_methods + outputs.memos())
            .with_formulas(formulas)
            .with_continuous(0..M::CONTINUOUS)
            .with_read_methods(first..first + read_methods);
        *tracked.timers_mut() = timer_queue::<M>();
        let ports = M::CLOCK_OUTPUTS.iter().flatten().max().map_or(0, |p| p + 1);
        Self {
            tracked,
            now: Instant::ZERO,
            warnings: Vec::new(),
            consumed: vec![true; ports],
            inputs: Inputs::new(),
            noted: false,
            outputs,
            triggers: inputs::trigger_positions::<M>().into(),
            lazy_memos: Vec::new(),
            sampled_cells: Vec::new(),
            attempt: Vec::new(),
        }
    }

    /// A delivery of a commit at `now` to input `port` (ports.md "Inputs"): a sampled port keeps `value` and asks
    /// for its sampling at the `edges`-th edge of its sampling clock after `now`, unless one waits; a
    /// polled port takes it in its field. No handler runs.
    pub(crate) fn store<V: InputValue>(
        &mut self,
        port: ModelInput<M, V>,
        (value, now): (V, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        self.now = now;
        let delivered = self.deliver(port, (value, now));
        self.stored(delivered, now, flips)
    }

    /// A delivery of a pin's wire at `now` to level input `port`: [`InstanceOf::store`] of the level of `resolved`,
    /// and, where `port` is a pin pair's input half, its cell of the resolution takes `resolved`
    /// ([`ModelDef::pin_resolved`]). A change of the resolution is a change of the field, also where the level stays:
    /// what read the resolution goes red, and no reaction runs.
    pub(crate) fn store_pin(
        &mut self,
        port: ModelInput<M, Level>,
        (resolved, now): (Resolved, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        self.now = now;
        let renewed = self.resolve_pin(port, (resolved, now));
        let mut delivered = self.deliver(port, (Level::from(resolved), now));
        delivered.changed |= renewed;
        self.stored(delivered, now, flips)
    }

    /// The cell of the resolution of the pin pair whose input half is `port`, if it is one, takes `resolved` at
    /// `now`; a guard that reads it is evaluated again. Whether it changed.
    fn resolve_pin(
        &mut self,
        port: ModelInput<M, Level>,
        (resolved, now): (Resolved, Instant),
    ) -> bool {
        let changed = self.tracked.with_operation(now, |model, _| {
            let cell = model.0.pin_resolved(port.input, port.index);
            cell.filter(|cell| ***cell != resolved)
                .map(|cell| **cell = resolved)
                .is_some()
        });
        self.reguard_if(changed, now)
    }

    /// The resolution the cell of the pin pair whose input half is `port` holds ([`ModelDef::pin_level`]), `None`
    /// for an input that is no pin pair's half: a read outside the model's operations, which changes nothing.
    pub(crate) fn pin_level(&self, port: ModelInput<M, Level>) -> Option<Resolved> {
        self.model().pin_level(port.input, port.index)
    }

    /// The values of the drive output `port` of a lazy pin (ports.md "Guarantees") over `span`, from the pin's last
    /// resolution to now, into `out` if its memo is red: evaluated in its memo, which then holds until a cell it read
    /// changes or the drive's next change comes, with nothing listed or placed. Whether it was red (else the pin's
    /// last resolution holds).
    pub(crate) fn walk_stale<V: model::OutputItem>(
        &mut self,
        port: ModelOutput<M, V>,
        (span, out): ((Instant, Instant), &mut Vec<V>),
    ) -> bool {
        let outputs = &mut self.outputs;
        (self.tracked).with_memos(span.1, |model, _, memos| {
            outputs.walk_stale(&model.0, memos, port, (span, out))
        })
    }

    /// The values of output `port` over `span` into `out`, evaluated apart from the model's memos and outputs: a
    /// host's read of a lazy pin, which changes nothing.
    pub(crate) fn peek_output<V: model::OutputItem>(
        &self,
        port: ModelOutput<M, V>,
        (span, out): ((Instant, Instant), &mut Vec<V>),
    ) {
        Outputs::peek(self.model(), (port.output, port.index), (span, out));
    }

    /// The pin pair of drive output `drive` (flat) and input half `level` resolves as `laziness` says (ports.md
    /// "Guarantees"): while it is lazy, the drive is not consumed, whatever the routes said at the build
    /// (`Instance::consume` comes only there, before the start marks the lazy pins), the model's reset resolves the
    /// pin, and a peek reads it under the drive's port ([`Instance::peek`]).
    /// A pin that stops being lazy at `now` has its drive evaluated there and its next change placed, as a consumed
    /// output's after a handler; the owner takes the timer queue's new head ([`Instance::next_timer`]).
    /// The machine marks a pin at the start and then only when it changes, so a lazy drive's memo is listed once; a
    /// second listing would change no view, which reads each listed memo.
    pub(crate) fn set_lazy(
        &mut self,
        (drive, level): (usize, ModelInput<M, Level>),
        laziness: Laziness,
        now: Instant,
    ) {
        let lazy = laziness == Laziness::Lazy;
        let key = lazy.then(|| peek_value::key(drive));
        // The mark is the machine's bookkeeping of the pin, not a hardware action: its operation opens no instant,
        // writes no framework cell, and changes no queue, as a light catch-up's (`light-catch-up`).
        (self.tracked).with_quiet_operation(now, |model| {
            if let Some(mark) = model.0.pin_lazy(level.input, level.index) {
                *mark = key;
            }
        });
        let id = self.outputs.memo(drive);
        (self.tracked).with_memos(now, |_, _, memos| memos.set_narrowing(id, lazy));
        if lazy {
            self.lazy_memos.push(id);
            self.outputs.set_consumed(drive, false);
            return;
        }
        self.lazy_memos.retain(|&memo| memo != id);
        self.outputs.set_consumed(drive, true);
        self.tracked.with_memos(now, |_, _, memos| memos.redden(id));
        self.refresh_outputs(now, false);
    }

    /// What a delivery of a commit at `now` of `value` to input `port` does in the model ([`InstanceOf::store`]),
    /// before the outputs follow it.
    fn deliver<V: InputValue>(
        &mut self,
        port: ModelInput<M, V>,
        (value, now): (V, Instant),
    ) -> Delivered {
        match port.field {
            InputField::Polled(field) => Delivered {
                changed: self.poll(field, port.index, (value, now)),
                timer: false,
                woke: false,
            },
            InputField::Sampled(field) => {
                let (slot, inputs) = (self.tracked.slot(), &mut self.inputs);
                self.tracked.with_operation(now, |model, operation| {
                    let model = &mut model.0;
                    match inputs.keep(port, field, (model, value)) {
                        Keep::Asked(flat) => Delivered {
                            changed: false,
                            timer: place(operation, flat, inputs.sampling(flat, model, now), slot),
                            woke: false,
                        },
                        Keep::Taken(changed) => Delivered {
                            changed,
                            timer: false,
                            woke: false,
                        },
                    }
                })
            }
            InputField::Noted(store) => self.note(port, store, (value, now)),
        }
    }

    /// A change of noted port `port` (its input's store `store`) to `value` at `now`, in the producer's commit: stored
    /// with its instant, no reaction. A line whose buffer is full first has the model's noted reactions take the
    /// buffered changes there (the overflow wake: no change is merged). A first change asks for the wake of an input
    /// with a wake clock at that clock's next edge.
    fn note<V: InputValue>(
        &mut self,
        port: ModelInput<M, V>,
        store: NotedField<M, V>,
        (value, now): (V, Instant),
    ) -> Delivered {
        let input_port = self.inputs.flat(port) - port.index;
        let mut done = false;
        self.note_each(input_port, now, |model| {
            (!done).then(|| {
                let noted = store(model).note(port.index, now, NoteChange::Level(value));
                done = noted != Noted::Full;
                noted
            })
        })
    }

    /// The changes `next` notes in the model at `now`, one per call until it gives `None`, for flat input port
    /// `input_port`: a full line has the model's noted reactions take its changes first (the overflow wake), then
    /// `next` notes the same change again.
    fn note_each(
        &mut self,
        input_port: usize,
        now: Instant,
        mut next: impl FnMut(&mut M) -> Option<Noted>,
    ) -> Delivered {
        let (slot, inputs, warnings) = (self.tracked.slot(), &mut self.inputs, &mut self.warnings);
        let (delivered, reset) = self.tracked.with_operation(now, |model, operation| {
            let model = &mut model.0;
            let mut delivered = Delivered {
                changed: false,
                timer: false,
                woke: false,
            };
            let mut reset = false;
            while let Some(noted) = next(model) {
                let cx = (&mut *model, &mut *operation, &mut *inputs, &mut *warnings);
                reset |= took_note(noted, cx, (input_port, now, slot), &mut delivered);
            }
            delivered.timer |= delivered.woke;
            (delivered, reset)
        });
        self.after_reset(reset);
        self.noted |= delivered.changed;
        delivered
    }

    /// The noted reactions first in an entry at `now`: each noted input with changes not taken has its reaction
    /// take them. Whether any ran.
    fn drain_pending(&mut self, now: Instant) -> bool {
        if !self.noted {
            return false;
        }
        let (slot, inputs, warnings) = (self.tracked.slot(), &mut self.inputs, &mut self.warnings);
        let reset = self.tracked.with_operation(now, |model, operation| {
            let fx = &mut model::Effects::new(warnings);
            drain_noted(&mut model.0, (fx, operation), inputs, (now, slot))
        });
        self.drained(reset);
        true
    }

    /// After the noted reactions took the changes they had (whether a reset ran in them: `reset`): changes are left
    /// only where a reset noted them again.
    fn drained(&mut self, reset: bool) {
        self.noted = reset && any_noted(self.model());
    }

    /// A delivery of a commit at `now` to stream input `port`: it takes the items its source holds (`items`,
    /// [`Inputs::keep_items`]) and asks for its sampling if none waits. No handler runs.
    pub(crate) fn store_items<T: StreamItem>(
        &mut self,
        port: ModelStream<M, T>,
        (items, now): (Items<'_, M, T>, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        self.now = now;
        let field = match port.field {
            StreamInput::Sampled(field) => field,
            StreamInput::Noted(store) => {
                let count = items.source(&self.tracked.model().0).count();
                let delivered = self.note_items(port.input, store, (count, now));
                return self.stored(delivered, now, flips);
            }
        };
        let (slot, inputs) = (self.tracked.slot(), &mut self.inputs);
        let delivered = self.tracked.with_operation(now, |model, operation| {
            let model = &mut model.0;
            let keep = inputs.keep_items((port.input, field), (model, items, now));
            match keep {
                Keep::Asked(flat) => Delivered {
                    changed: false,
                    timer: place(operation, flat, inputs.sampling(flat, model, now), slot),
                    woke: false,
                },
                Keep::Taken(changed) => Delivered {
                    changed,
                    timer: false,
                    woke: false,
                },
            }
        });
        self.stored(delivered, now, flips)
    }

    /// After a store at `now` that did `delivered`: a clock input that changed moves the samplings on it, a changed
    /// field has the outputs evaluated, and a moved sampling or a timeline output whose next change moved asks the
    /// owner to book the timer; the cache entries the store wrote go to
    /// `flips`.
    fn stored(
        &mut self,
        mut delivered: Delivered,
        now: Instant,
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        delivered.timer |= self.follow_clocks(now);
        if delivered.changed {
            let pushed = self.tracked.take_pushed(self.outputs.pushed_mut());
            delivered.timer |= self.refresh_outputs(now, pushed);
        }
        self.tracked.hand_flips(flips);
        delivered
    }

    /// The items of a source stream that ever held `count` items that noted stream input `input` (its store
    /// `store`) has not seen, each noted as an occurrence at `now`.
    fn note_items<T: StreamItem>(
        &mut self,
        input: u16,
        store: NotedStreamField<M, T>,
        (count, now): (u64, Instant),
    ) -> Delivered {
        let input_port = self.inputs.first_of(usize::from(input));
        self.note_each(input_port, now, |model| {
            let store = store(model);
            (store.count() < count).then(|| store.note(now))
        })
    }

    /// Stream input `port` joins its source's items `items` at [`Env::now`] (the build, a reset): it counts every
    /// item, delivers none, and drops a sampling in flight. The join is a handler.
    pub(crate) fn join_items<T: StreamItem, R: RegisterHost>(
        &mut self,
        port: ModelStream<M, T>,
        items: Items<'_, M, T>,
        env: &mut Env<'_, R>,
    ) {
        self.touch(env);
        let inputs = &mut self.inputs;
        self.tracked.with_operation(env.now, |model, operation| {
            let model = &mut model.0;
            match port.field {
                StreamInput::Sampled(field) => {
                    let flat = inputs.join_items((port.input, field), (model, items));
                    operation.timers().unsample(flat);
                }
                StreamInput::Noted(store) => {
                    let count = items.source(model).count();
                    store(model).join(count);
                }
            }
        });
        self.collect(env);
    }

    /// Polled port `index` (`field`) takes its source's value `value` at `now`; a clock that changed moves the
    /// samplings on it at [`InstanceOf::follow_clocks`]. Whether the value changed.
    fn poll<V: InputValue>(
        &mut self,
        field: fn(&mut M, usize) -> &mut State<V>,
        index: usize,
        (value, now): (V, Instant),
    ) -> bool {
        let changed = (self.tracked).with_operation(now, |model, _| {
            inputs::poll(field, index, (&mut model.0, value))
        });
        if V::CLOCK && changed {
            self.inputs.clock_changed();
        }
        self.reguard_if(changed, now)
    }

    /// Input `port` joins its source's value `value` at [`Env::now`] (the build, a reset; ports.md "Joining"): a
    /// polled port takes it; a sampled port delivers it with no reaction and drops a sampling in flight, and its
    /// next sampling delivers the source's value then, with no reaction. The join is a handler.
    pub(crate) fn join<V: InputValue, R: RegisterHost>(
        &mut self,
        port: ModelInput<M, V>,
        value: V,
        env: &mut Env<'_, R>,
    ) {
        self.touch(env);
        self.join_value(port, value, env.now);
        self.collect(env);
    }

    /// Level input `port` joins its pin's wire, resolved to `resolved`, at [`Env::now`] (the build, a reset): as
    /// [`InstanceOf::join`] of its level, and a pin pair's input half takes `resolved` in its cell of the resolution.
    pub(crate) fn join_pin<R: RegisterHost>(
        &mut self,
        port: ModelInput<M, Level>,
        resolved: Resolved,
        env: &mut Env<'_, R>,
    ) {
        self.touch(env);
        self.resolve_pin(port, (resolved, env.now));
        self.join_value(port, Level::from(resolved), env.now);
        self.collect(env);
    }

    /// What input `port` joining `value` at `now` does in the model ([`InstanceOf::join`]).
    fn join_value<V: InputValue>(&mut self, port: ModelInput<M, V>, value: V, now: Instant) {
        match port.field {
            InputField::Polled(field) => {
                self.poll(field, port.index, (value, now));
                self.note_polled(port, field, now);
            }
            InputField::Sampled(field) => {
                let (slot, inputs) = (self.tracked.slot(), &mut self.inputs);
                self.tracked.with_operation(now, |model, operation| {
                    let joined = inputs.join(port, field, (&mut model.0, value, now));
                    rewatch(operation, joined, slot);
                });
            }
            InputField::Noted(store) => {
                let _ = self.note(port, store, (value, now));
            }
        }
    }

    /// Polled port `port`, whose field is `field`, joined at `now`: the cycle check learns the cell that holds its
    /// value ([`reads::PolledReads::note`]).
    fn note_polled<V: InputValue>(
        &mut self,
        port: ModelInput<M, V>,
        field: fn(&mut M, usize) -> &mut State<V>,
        now: Instant,
    ) {
        let index = port.index;
        let place =
            (self.tracked).with_operation(now, |model, _| *field(&mut model.0, index).place_mut());
        let cell = self.tracked.cell_index(place);
        self.outputs.reads_mut().note(cell, self.inputs.flat(port));
    }

    /// After the operation of an action at which a reset ran if `reset`: whether a noted input holds changes is
    /// decided again (the reset noted the levels again and dropped the changes not taken).
    fn after_reset(&mut self, reset: bool) {
        if reset {
            self.noted = any_noted(self.model());
        }
    }

    /// After a bus access at `now` whose action requested the resets `request`: the framework's part of the reset
    /// ([`rejoin`]) in an operation of its own. Nothing without a request.
    fn rejoin_requested(&mut self, request: ResetRequest, now: Instant) {
        if request.is_empty() {
            return;
        }
        let (slot, inputs) = (self.tracked.slot(), &mut self.inputs);
        self.tracked.with_operation(now, |model, operation| {
            rejoin(&mut model.0, operation, inputs, request, (now, slot));
        });
        self.after_reset(true);
    }

    /// A sampling entry of an input port came at [`Env::now`] (its entry was taken), as a handler: one taken before
    /// the delivery of the instant makes it, latching the ports sampled then ([`InstanceOf::delivered`]), and each
    /// entry runs its reaction, at its own place, if its port's delivered value changed and the sampling is no join's;
    /// the inputs join again after a reset it requested.
    fn sampled<B: BusHost>(&mut self, sampling: Sampling, env: &mut Env<'_, B>) {
        let (now, slot) = (env.now, self.tracked.slot());
        let fresh = sampling
            .fresh
            .unwrap_or_else(|| self.delivered(sampling.port, now));
        if fresh {
            let (inputs, warnings) = (&mut self.inputs, &mut self.warnings);
            let reset = self.tracked.with_operation(now, |model, operation| {
                let bus = env.host.bus();
                let fx = &mut model::Effects::new(warnings);
                let reaction = (sampling.port, sampling.reaction, now);
                inputs.react(reaction, &mut model.0, (fx, bus));
                take_resets(&mut model.0, operation, inputs, (now, slot))
            });
            self.after_reset(reset);
        }
        self.collect(env);
    }

    /// The delivery of the instant `now`, at a sampling of flat port `port` taken before it, as its own operation:
    /// every port sampled then latches. Whether the reactions of `port` run.
    ///
    /// If a reaction of the instant runs, the model's red `#[continuous]` methods then commit at the delivery, once,
    /// before the first input reaction: a counting clock of an input takes its step while the cells still select
    /// it, so a mux or a gate a reaction moves counts the step through its old arm, whether it is a method of its
    /// own or inline in a counter's or a latch's form. The commit at the instant's quiet point evaluates those
    /// methods again, from what this one stored, as their memos ([`Continued::Delivery`]).
    fn delivered(&mut self, port: usize, now: Instant) -> bool {
        let inputs = &mut self.inputs;
        let (fresh, reacts) = self.tracked.with_operation(now, |model, operation| {
            let mut reacts = false;
            let fresh = operation.timers().latch((port, now), |flat| {
                let fresh = inputs.latch(flat, &mut model.0);
                reacts |= fresh;
                fresh
            });
            (fresh, reacts)
        });
        if reacts {
            self.commit_anchors_of(Continued::Delivery, now);
        }
        fresh
    }

    /// Runs the earliest entry due at or before [`Env::now`] at that time, the model's noted reactions first: an
    /// input's sampling or a noted input's wake, a trigger's change (its action runs), or a timeline output's next
    /// change; [`Fire::Nothing`] if nothing ran.
    fn fire_timer<B: BusHost>(&mut self, env: &mut Env<'_, B>) -> Fire {
        self.touch(env);
        // The open of the instant may move entries even when nothing runs: the commit the owner then makes belongs to
        // this instant.
        self.now = env.now;
        let drained = self.drain_pending(env.now);
        let inputs = &mut self.inputs;
        let (due, reacts) = (self.tracked).with_operation(env.now, |model, operation| {
            let timers = operation.timers();
            let due = timers.take_due(env.now);
            let reacts = matches!(due, Some((_, Due::Timeline(_))))
                && timers.latch_waiting(env.now, |flat| inputs.latch(flat, &mut model.0));
            (due, reacts)
        });
        if reacts {
            self.commit_anchors_of(Continued::Delivery, env.now);
        }
        if let Some((at, Due::Timeline(index))) = due {
            self.triggered((index, at), env);
            Fire::Trigger(index)
        } else {
            self.fired(due.map(|(_, due)| due), drained, env)
        }
    }

    /// [`InstanceOf::fire_timer`] of any entry but a trigger's (`due`, `None` for none), after the noted reactions
    /// (whether they ran: `drained`).
    fn fired<B: BusHost>(&mut self, due: Option<Due>, drained: bool, env: &mut Env<'_, B>) -> Fire {
        if let Some(Due::Sample(sampling)) = due {
            self.sampled(sampling, env);
            Fire::Framework
        } else if drained || due.is_some() {
            self.collect(env);
            Fire::Framework
        } else {
            self.tracked.hand_flips(&mut *env.host);
            Fire::Nothing
        }
    }

    /// The change of `#[on(timeline)]` trigger `index` came at `due` (its entry, due then, was taken at [`Env::now`],
    /// later where it runs late), as a handler: its action runs, and the inputs join again after a reset it requested.
    fn triggered<B: BusHost>(&mut self, (index, due): (usize, Instant), env: &mut Env<'_, B>) {
        let (now, slot) = (env.now, self.tracked.slot());
        let (inputs, warnings) = (&mut self.inputs, &mut self.warnings);
        let which = M::PORTS.reactions[usize::from(self.triggers[index])].which;
        let reset = self.tracked.with_operation(now, |model, operation| {
            let fx = &mut model::Effects::new(warnings);
            inputs.trigger((which, due), &mut model.0, (fx, env.host.bus()));
            take_resets(&mut model.0, operation, inputs, (now, slot))
        });
        self.after_reset(reset);
        self.collect(env);
    }

    /// The scheduling of the model's `#[on(timeline)]` triggers at the commit of instant `now` (time.md "Triggers
    /// on timelines"): each trigger whose memo is red (a cell its guard or its timeline read changed, or its
    /// scheduled instant came) is evaluated in its memo's frame and its entry replaced, at `now` itself for a change
    /// an action of `now` caused that the trigger has not run for (once per instant, after that action); a trigger
    /// whose decided change is still to run is not evaluated before it ran. Whether an entry was replaced. Nothing
    /// for a model without triggers.
    fn schedule_triggers(&mut self, now: Instant) -> bool {
        MemoIds::<M>::TRIGGERS != 0 && self.schedule_each_trigger(now)
    }

    /// [`InstanceOf::schedule_triggers`] of a model with triggers.
    fn schedule_each_trigger(&mut self, now: Instant) -> bool {
        let slot = self.slot();
        let triggers = &self.triggers;
        (self.tracked).with_memos(now, |model, operation, memos| {
            let (model, timers) = (&model.0, operation.timers());
            let mut scheduled = false;
            for (index, &position) in triggers.iter().enumerate() {
                let which = M::PORTS.reactions[usize::from(position)].which;
                let at = (slot, index, MemoIds::<M>::trigger(index));
                let timeline = |at| model.trigger(which, at);
                scheduled |= super::schedule_trigger((timers, memos), at, now, timeline);
            }
            scheduled
        })
    }

    /// Whether the memo of one of the model's `#[continuous]` methods or `#[on(timeline)]` triggers is red at the
    /// last handler's instant: the commit of the instant stores the anchor or schedules the trigger's next change,
    /// so the owner reaches the instant's quiet point before time passes.
    fn commit_red(&self) -> bool {
        MemoIds::<M>::READ_METHODS != 0
            && self
                .tracked
                .any_red_in(0..MemoIds::<M>::READ_METHODS, self.now)
    }

    /// The guards that name no `change` evaluated at `now` ([`Inputs::reguard`]): a port that joins asks for the
    /// sampling of its join, one that leaves drops its sampling in flight.
    fn reguard(&mut self, now: Instant) {
        (Self::REGUARD)(self, now);
    }

    /// [`InstanceOf::reguard`] at `now` if a store into an input's cell `changed` it; whether it did.
    fn reguard_if(&mut self, changed: bool, now: Instant) -> bool {
        if changed {
            self.reguard(now);
        }
        changed
    }

    /// What [`InstanceOf::reguard`] runs, chosen per model type: a model with a guard that names no `change`
    /// evaluates its guards, any other nothing (so no copy of the reguard has a side its model never takes).
    const REGUARD: fn(&mut Self, Instant) = if inputs::guarded::<M>() {
        Self::reguard_ports
    } else {
        Self::nothing
    };

    /// Nothing at `now`: what a model without the work of [`InstanceOf::REGUARD`] runs.
    const fn nothing(_: &mut Self, _: Instant) {}

    /// The evaluation of [`InstanceOf::reguard`] for a model with such a guard.
    fn reguard_ports(&mut self, now: Instant) {
        let (slot, inputs) = (self.slot(), &mut self.inputs);
        self.tracked.with_operation(now, |model, operation| {
            inputs.reguard(&mut model.0, now, |flat, rewatched| {
                rewatch(operation, Some((flat, rewatched)), slot);
            });
        });
    }

    /// The samplings on the clock inputs follow them at `now`, if the field of one changed since the last time
    /// ([`InstanceOf::clocks_moved`]): a polled clock at its store, a sampled one at its sampling, a join, a leave,
    /// or an unwatched take. Whether samplings may have moved, so the head of the timer queue may have moved.
    fn follow_clocks(&mut self, now: Instant) -> bool {
        self.inputs.take_clock_moved() && self.clocks_moved(now)
    }

    /// A clock input changed at `now`: each sampling on a clock moves to its edge on the clock as it is now, one on
    /// a stopped clock waits for the restart, and a waiting one is placed at its edge after a restart. Nothing while
    /// no sampling was ever on a clock. Whether samplings may have moved. Out of line: a sampling clock changes
    /// rarely.
    #[cold]
    #[inline(never)]
    fn clocks_moved(&mut self, now: Instant) -> bool {
        if !self.tracked.timers().clocked() {
            return false;
        }
        let (slot, inputs) = (self.slot(), &self.inputs);
        self.tracked.with_operation(now, |model, operation| {
            let (model, timers) = (&model.0, operation.timers());
            timers.move_clocked(|flat, edge| inputs.edge(flat, model, edge), slot);
            timers.retry_waiting(|flat| inputs.sampling(flat, model, now), slot);
        });
        true
    }

    /// The model.
    pub(crate) const fn model(&self) -> &M {
        &self.tracked.model().0
    }

    /// The tracking of the model with its timer queue (the tests' inspection seam).
    #[cfg(test)]
    pub(crate) const fn tracked(&mut self) -> &mut Tracked<Placed<M>> {
        &mut self.tracked
    }

    /// The inspection seam of the tests of `light-catch-up` (instants.md "Invariants not enforced by types"):
    /// what the operations since the last handler wrote that the framework acts on, read without acting on it.
    #[cfg(test)]
    pub(crate) fn logged_since(&self) -> Pending {
        let logged = self.tracked.logged();
        let red = |id| self.tracked.memo_red(id, self.now);
        let outputs = &self.outputs;
        Pending {
            pushed: logged.pushed(),
            red: (0..outputs.memos())
                .filter(|&port| outputs.consumed().contains(outputs.memo(port).index()))
                .filter(|&port| red(outputs.memo(port)))
                .collect(),
            triggers: (0..MemoIds::<M>::TRIGGERS)
                .filter(|&index| red(MemoIds::<M>::trigger(index)))
                .collect(),
            deferral: logged.deferral(),
        }
    }

    /// The memo table of the instance, read only (the tests' inspection seam of the memos' bookkeeping).
    #[cfg(test)]
    pub(crate) const fn memo_table(
        &self,
    ) -> &crate::track::MemoTable<crate::request::MethodAnswer> {
        self.tracked.tables().1
    }

    /// The slot of the instance.
    const fn slot(&self) -> SlotId {
        self.tracked.slot()
    }

    /// The first instant of the model at [`Env::now`]: collects what its creation set up, as after a handler.
    fn start<R: RegisterHost>(&mut self, env: &mut Env<'_, R>) {
        self.touch(env);
        let inputs = &mut self.inputs;
        let places =
            (self.tracked).with_operation(env.now, |model, _| inputs.sampled_places(&mut model.0));
        let cells = places
            .into_iter()
            .filter_map(|(place, flat)| self.tracked.cell_index(place).map(|cell| (cell, flat)));
        self.sampled_cells = cells.collect();
        self.collect(env);
    }

    /// Before a handler at [`Env::now`] (a pure read included): the owner notes it.
    fn touch<R: RegisterHost>(&self, env: &mut Env<'_, R>) {
        env.host.touch(self.slot(), env.now);
    }

    /// After a handler run at `env.now`: the ranges of a deferred writer decided if the handler wrote them, then the
    /// owner books the effects, an anchor to commit among them.
    fn collect<R: RegisterHost>(&mut self, env: &mut Env<'_, R>) {
        self.now = env.now;
        self.tracked.tick();
        self.reguard(env.now);
        self.follow_clocks(env.now);
        self.tracked.settle();
        let pushed = self.tracked.take_pushed(self.outputs.pushed_mut());
        if self.tracked.logged().deferral() {
            let logged = self.tracked.take_logged();
            self.tracked.with_operation(env.now, |model, operation| {
                reconcile(model.0.deferral(), operation, env.host);
            });
            self.tracked.give_logged(logged);
        }
        self.refresh_outputs(env.now, pushed);
        let effects = HandlerEffects {
            outputs: self.commit_red() || !self.outputs.changes().is_empty(),
            timer: self.tracked.timers_mut().next_key(),
        };
        self.tracked.hand_flips(&mut *env.host);
        env.host.after(self.slot(), effects);
    }

    /// The value outputs whose memos are red at `now` evaluated, the streams compared if one `pushed`
    /// ([`Outputs::refresh`]). Whether the next change of a timeline output moved in the timer queue, so its head
    /// may have moved. Nothing for a model without outputs.
    fn refresh_outputs(&mut self, now: Instant, pushed: bool) -> bool {
        (Self::REFRESH)(self, now, pushed)
    }

    /// What [`InstanceOf::refresh_outputs`] runs, chosen per model type: the refresh of a model with value or stream
    /// outputs, nothing for any other.
    const REFRESH: fn(&mut Self, Instant, bool) -> bool =
        if M::PORTS.outputs.is_empty() && M::PORTS.streams.is_empty() {
            Self::no_outputs
        } else {
            Self::refresh_each
        };

    /// The refresh of a model without outputs: nothing is evaluated or placed.
    const fn no_outputs(_: &mut Self, _: Instant, _: bool) -> bool {
        false
    }

    /// The refresh of [`InstanceOf::refresh_outputs`] for a model with outputs: no operation while no stream pushed
    /// and the memo of every consumed value port is green without an expiry, as the refresh would evaluate nothing.
    fn refresh_each(&mut self, now: Instant, pushed: bool) -> bool {
        (pushed || !self.tracked.all_green(self.outputs.consumed()))
            && self.refresh_red(now, pushed)
    }

    /// The operation of [`InstanceOf::refresh_each`] that evaluates the red consumed ports: out of line, so that
    /// the test before it costs no more than itself.
    #[inline(never)]
    fn refresh_red(&mut self, now: Instant, pushed: bool) -> bool {
        let (slot, outputs) = (self.tracked.slot(), &mut self.outputs);
        self.tracked.with_memos(now, |model, operation, memos| {
            outputs.refresh(&model.0, (memos, operation.timers()), (now, slot, pushed))
        })
    }

    /// The delivered value of output `port`.
    pub(crate) fn output<V: model::OutputItem>(&self, port: ModelOutput<M, V>) -> Option<&V> {
        self.outputs.delivered(port)
    }

    /// The value of output `port` its last evaluation gave: what a join at the start reads.
    pub(crate) fn current_output<V: model::OutputItem>(
        &self,
        port: ModelOutput<M, V>,
    ) -> Option<&V> {
        self.outputs.current(port)
    }

    /// A polled input `port` adds its cell to the cells the start's joins order by ([`Instance::start_reads`]).
    pub(crate) fn note_input<V: InputValue>(&mut self, port: ModelInput<M, V>, now: Instant) {
        let InputField::Polled(field) = port.field else {
            return;
        };
        let index = port.index;
        let place =
            (self.tracked).with_operation(now, |model, _| *field(&mut model.0, index).place_mut());
        let flat = self.inputs.flat(port);
        let cell = self.tracked.cell_index(place);
        self.sampled_cells.extend(cell.map(|cell| (cell, flat)));
    }

    /// The flat input ports (sampled, polled values and pins noted for the start, and joined polled inputs, clock
    /// inputs among them) whose cells output port `port`'s last recorded evaluation read: a value or drive port, or
    /// an `#[output] #[continuous]` clock port; the start joins them before the wires of `port`. A port noted and
    /// joined comes twice.
    fn start_reads(&mut self, port: usize, reads: &mut dyn FnMut(usize)) {
        let memo = self.output_memo(port);
        let mask = memo.map_or(&[][..], |memo| self.tracked.memo_mask(memo));
        read_ports(mask, &self.sampled_cells, self.outputs.reads_cells(), reads);
    }

    /// The memo whose last recorded evaluation output port `port` read: an `#[output] #[continuous]` clock port's
    /// method's, a value or drive port's, none for a stream port.
    fn output_memo(&self, port: usize) -> Option<MemoId> {
        let clock = M::CLOCK_OUTPUTS.iter().position(|&p| p == Some(port));
        clock
            .map(MemoIds::<M>::continuous)
            .or(self.outputs.value_memo(port))
    }

    /// Whether the memo of one of the model's `#[continuous]` methods is red at `now`.
    fn anchors_red(&self, now: Instant) -> bool {
        M::CONTINUOUS != 0 && self.tracked.any_red_in(0..M::CONTINUOUS, now)
    }

    /// The commit of the model's anchors at the instant's quiet point: each `#[continuous]` method whose memo is
    /// red evaluated once, as its memo, and its carried part stored where it changed; then the read sets of the
    /// watched clock outputs are compared ([`InstanceOf::check_clock_reads`]). Nothing if all are green.
    fn commit_anchors(&mut self) {
        self.commit_anchors_of(Continued::All, self.now);
    }

    /// [`InstanceOf::commit_anchors`] of `methods` at `now`.
    fn commit_anchors_of(&mut self, methods: Continued, now: Instant) {
        if !self.anchors_red(now) {
            return;
        }
        (self.tracked).with_memos_kept(now, 0..M::CONTINUOUS, |model, memos| {
            let commit = &mut AnchorCommit::new(memos.reborrow(), 0, now, methods);
            model.0.commit_anchors(commit);
        });
        if self.outputs.reads_mut().watches_clocks() {
            self.check_clock_reads();
        }
    }

    /// After a commit of the anchors: each clock output the cycle check watches compares its memo's read set with
    /// the one it had; an unwatched one costs one length test.
    fn check_clock_reads(&mut self) {
        for (index, port) in M::CLOCK_OUTPUTS.iter().enumerate() {
            if let Some(port) = *port {
                let mask = self.tracked.memo_mask(MemoIds::<M>::continuous(index));
                self.outputs.reads_mut().check(port, mask);
            }
        }
    }

    /// The commit of clocks: the anchors commit, then each consumed clock output whose anchored clock has another
    /// timeline than the one handed last goes to `sink` as `(output port, clock)`, then the triggers are scheduled
    /// ([`InstanceOf::schedule_triggers`]). Whether an entry moved (then [`Instance::next_timer`] may be earlier,
    /// even due now).
    fn commit_clocks(&mut self, sink: &mut dyn FnMut(usize, Anchored<Clock>)) -> bool {
        self.commit_anchors();
        for (index, port) in M::CLOCK_OUTPUTS.iter().enumerate() {
            let consumed = port.filter(|&port| self.consumed[port]);
            let clock = consumed.and_then(|_| self.model().continuous_clock(index));
            if let (Some(port), Some(clock)) = (consumed, clock)
                && (self.tracked.timers_mut()).hand_continuous(index, clock, self.now)
            {
                sink(port, clock);
            }
        }
        self.schedule_triggers(self.now)
    }

    /// Catches a deferred writer up to [`Env::now`]: with `exact` a handler whose effects are collected, without
    /// it a light catch-up (`light-catch-up`) that collects nothing.
    fn catch_up<B: BusHost>(&mut self, exact: bool, env: &mut Env<'_, B>) {
        if exact {
            self.touch(env);
        }
        let req = CatchUpRequest {
            exact,
            batch: env.host.batch(),
        };
        let mut catch_up = |model: &mut Placed<M>| model.0.on_catch_up(req, env.host.bus());
        if exact {
            (self.tracked).with_operation(env.now, |model, _| catch_up(model));
            self.collect(env);
        } else {
            // invariant-not-enforced: light-catch-up without `exact` the catch-up changes only memory and the
            // writer's private state, so its operation doesn't open the instant (instants.md "Invariants not
            // enforced by types")
            (self.tracked).with_quiet_operation(env.now, catch_up);
            self.tracked.hand_flips(&mut *env.host);
        }
    }

    /// The model's cells in the snapshot format, in visit order, then the kept changes of its sampled inputs, then
    /// what its stream outputs delivered, then the instance's place in the order of its instant.
    pub(crate) fn save_state(&self) -> Vec<u8> {
        let mut save = Save(Vec::new());
        self.model().save_cells(&mut save);
        self.inputs.read(&mut save);
        self.outputs.save(&mut save.0);
        save.put(&self.tracked.places());
        save.0
    }

    /// Whether `bytes` read back as the model's cells, its inputs' kept changes, its stream outputs' deliveries,
    /// and the instance's place, every byte used: a visit that only parses.
    pub(crate) fn check_state(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let mut check = Load {
            bytes,
            error: None,
            write: false,
        };
        self.load(&mut check, self.now);
        check.finish::<M>()
    }

    /// The visit of `load` at `now`: the model's cells, then its inputs' kept changes, then its stream outputs'
    /// deliveries, then the instance's place. The visit is the framework's bookkeeping, so it takes no place, and
    /// the place it takes from the snapshot holds for the operations after the restore.
    fn load(&mut self, load: &mut Load<'_>, now: Instant) {
        bookkeeping(
            self,
            |s| &mut s.tracked,
            |s| {
                let inputs = &mut s.inputs;
                s.tracked.with_operation(now, |model, _| {
                    model.0.visit_cells(load);
                    inputs.visit(&mut model.0, load);
                });
            },
        );
        load.kept(&mut |bytes, write| self.outputs.load(bytes, write));
        if let Some(places) = load.take::<Places>()
            && load.write
        {
            self.tracked.resume_places(places);
        }
    }

    /// Restores the instance's place and the model's cells from `bytes` (checked by [`InstanceOf::check_state`])
    /// at `now`: the operations after it continue the order of the instant of the snapshot, every cell counts as
    /// written, and every memo goes red. The restore is the framework's bookkeeping, so it takes no place.
    pub(crate) fn restore_state(&mut self, bytes: &[u8], now: Instant) {
        bookkeeping(self, |s| &mut s.tracked, |s| s.restore_kept(bytes, now));
    }

    /// [`InstanceOf::restore_state`] inside its bookkeeping.
    fn restore_kept(&mut self, bytes: &[u8], now: Instant) {
        let mut load = Load {
            bytes,
            error: None,
            write: true,
        };
        self.load(&mut load, now);
        // invariant-not-enforced: cells-in-place the restore wrote each cell in place; every cell counts as written.
        self.tracked.replaced_in_place();
        self.now = now;
        self.noted = any_noted(self.model());
        self.warnings.clear();
        let inputs = &mut self.inputs;
        (self.tracked).with_operation(now, |model, _| inputs.restored(&model.0));
        self.restart_timers(now);
        self.outputs.restored();
        self.refresh_outputs(now, true);
    }

    /// After a restore at `now`: the timer queue rebuilt (the owner places the samplings in flight again,
    /// [`Instance::sample_restored`]), the clock outputs counted as handed over (the consumers' restored inputs hold
    /// them), and every trigger scheduled at its next change strictly after `now`: the snapshot was taken after every
    /// action of `now`, as a machine takes one only at a quiet point (`sim-machine`'s `SnapshotError::NotQuiet`), so
    /// no trigger is due at `now` between two of its entries.
    fn restart_timers(&mut self, now: Instant) {
        self.tracked.with_operation(now, |model, operation| {
            let timers = operation.timers();
            *timers = timer_queue::<M>();
            let clocks = (0..M::CLOCK_OUTPUTS.len())
                .filter_map(|index| model.0.continuous_clock(index).map(|clock| (index, clock)));
            for (index, clock) in clocks {
                timers.hand_continuous(index, clock, now);
            }
            for index in 0..MemoIds::<M>::TRIGGERS {
                timers.ran_until(index, now);
            }
        });
        self.schedule_triggers(now);
    }

    /// After a restore: a deferred writer's restored ranges decided by `host`; every framework cell the restore
    /// wrote is then acted on.
    fn relink<R: RegisterHost>(&mut self, host: &mut R) {
        self.tracked.with_operation(self.now, |model, operation| {
            reconcile(model.0.deferral(), operation, host);
        });
        self.tracked.forget_logged();
    }

    /// Runs `step`, a middleware step of a chain (`crate::walk`), on the model (type-erased, so the step's own
    /// downcast finds it) with the model's effects, at [`Env::now`] as a handler of the slot that may master the
    /// bus: booked like a core call ([`InstanceOf::lend`]: touched before, its effects collected after), but an
    /// access of the model, numbered in its order of the instant ([`InstanceOf::lend_access`]); its reads
    /// recorded for the slot's table in the walk frame that is open.
    pub(crate) fn step<B: BusHost>(
        &mut self,
        step: &mut dyn FnMut(&mut dyn Any, &mut model::Effects<'_>),
        env: &mut Env<'_, B>,
    ) {
        let outer = track::record_for(track::Table::Slot(self.tracked.row()));
        self.lend_access(env, |model, fx, _| step(model, fx));
        let _ = track::record_for(outer);
    }
}

/// The attempt of one register access of a model: where the model's access may answer timed
/// ([`crate::MappedMemory::stalls`]), the reads of the model's calls in it, recorded for the table of its slot
/// ([`track::attempt`]); for any other model nothing, at no cost.
trait Attempt {
    /// `call`, a call of the model's register methods, its reads recorded if the model's access may answer timed.
    fn run<T>(&mut self, call: impl FnOnce() -> T) -> T;
    /// Hands the reads to the host if the access answered `response` timed ([`RegisterHost::attempt_reads`]).
    fn hand<T, R: RegisterHost>(&self, response: &Result<T, BusError>, env: &mut Env<'_, R>);
}

/// The attempt of a model whose access never answers timed: nothing recorded.
struct Untimed;

impl Attempt for Untimed {
    #[inline]
    fn run<T>(&mut self, call: impl FnOnce() -> T) -> T {
        call()
    }

    #[inline]
    fn hand<T, R: RegisterHost>(&self, _: &Result<T, BusError>, _: &mut Env<'_, R>) {}
}

/// The attempt of a model whose access may answer timed: its reads, recorded for the table of the slot of `row`
/// into the instance's buffer, and its expiry, the earliest of its calls'.
struct Recorded {
    row: Row,
    reads: Vec<track::Read>,
    expiry: track::Expiry,
}

impl Attempt for Recorded {
    fn run<T>(&mut self, call: impl FnOnce() -> T) -> T {
        let (result, expiry) = track::attempt(track::Table::Slot(self.row), &mut self.reads, call);
        self.expiry = self.expiry.min(expiry);
        result
    }

    /// A stall also repeats at the attempt's expiry, where a timeline value it read may change: the expiry joins
    /// the timed answer that the access's [`BusError::Timed`] marker stands for ([`track::repeat_timed_by`]), so a
    /// stall without a known end repeats there and one with a known end at the earlier of the two. A latency's
    /// completion stays: its answer is final.
    fn hand<T, R: RegisterHost>(&self, response: &Result<T, BusError>, env: &mut Env<'_, R>) {
        if matches!(response, Err(BusError::Timed(_))) {
            if let Some(expiry) = self.expiry.instant() {
                track::repeat_timed_by(expiry);
            }
            env.host.attempt_reads(&self.reads);
        }
    }
}

/// The register accesses of the model, through its register table ([`ModelDef::REGISTERS`]); a model without
/// registers is never mapped and answers [`BusError::Unmapped`]. The table is constant per model type, so the
/// entries take it with a combinator, not a `match`.
impl<M: ModelDef> InstanceOf<M> {
    /// Bus read `access` of the register access `at`: a pure read leaves the framework state as it is, any other
    /// read is collected like a write.
    fn read<R: RegisterHost>(&mut self, at: Access, access: Mmio, env: &mut Env<'_, R>) -> Served {
        let recorded = Self::stalls().then(|| {
            let attempt = &mut self.recorded();
            let served = self.read_with(at, access, env, attempt);
            self.recorded_back(attempt);
            served
        });
        recorded.unwrap_or_else(|| self.read_with(at, access, env, &mut Untimed))
    }

    /// Whether the model's access may answer timed ([`crate::MappedMemory::stalls`]): a constant of the model type,
    /// which the accesses take with a combinator, as the table.
    #[inline]
    fn stalls() -> bool {
        M::REGISTERS.is_some_and(|table| table.stalls)
    }

    /// The attempt of a model whose access may answer timed, recording into the instance's buffer, which
    /// [`InstanceOf::recorded_back`] gives back.
    fn recorded(&mut self) -> Recorded {
        Recorded {
            row: self.tracked.row(),
            reads: std::mem::take(&mut self.attempt),
            expiry: track::Expiry::NONE,
        }
    }

    /// Keeps the buffer of `attempt`, emptied, for the next attempt: an attempt allocates nothing once it is warm.
    fn recorded_back(&mut self, attempt: &mut Recorded) {
        attempt.reads.clear();
        std::mem::swap(&mut self.attempt, &mut attempt.reads);
    }

    /// [`InstanceOf::read`] with the attempt `attempt`.
    #[inline]
    fn read_with<R: RegisterHost, A: Attempt>(
        &mut self,
        at: Access,
        access: Mmio,
        env: &mut Env<'_, R>,
        attempt: &mut A,
    ) -> Served {
        let unmapped = Served {
            value: Err(BusError::Unmapped),
            handled: false,
        };
        M::REGISTERS.map_or(unmapped, |table| {
            self.touch(env);
            let read_methods = MemoIds::<M>::READ_METHODS;
            let pure = (self.tracked).read_pure(access.now, read_methods, |model, memos| {
                attempt.run(|| (table.read_pure)(&model.0, at, access, memos))
            });
            if self.tracked.lost_stores() {
                self.tracked.hand_flips(&mut *env.host);
            }
            if let Some(value) = pure {
                attempt.hand(&value, env);
                return Served {
                    value,
                    handled: false,
                };
            }
            let fx = &mut model::Effects::new(&mut self.warnings);
            let (value, request) = (self.tracked).read(access.now, read_methods, |model, memos| {
                let value = attempt.run(|| (table.read)(&mut model.0, at, access, memos, fx));
                (value, requested(&mut model.0))
            });
            self.rejoin_requested(request, access.now);
            self.collect(env);
            attempt.hand(&value, env);
            Served {
                value,
                handled: true,
            }
        })
    }

    /// Bus write of `value` with `access` to the register access `at`.
    fn write<R: RegisterHost>(
        &mut self,
        at: Access,
        access: Mmio,
        value: u32,
        env: &mut Env<'_, R>,
    ) -> Result<(), BusError> {
        let recorded = Self::stalls().then(|| {
            let attempt = &mut self.recorded();
            let result = self.write_with(at, (access, value), env, attempt);
            self.recorded_back(attempt);
            result
        });
        recorded.unwrap_or_else(|| self.write_with(at, (access, value), env, &mut Untimed))
    }

    /// [`InstanceOf::write`] with the attempt `attempt`.
    #[inline]
    fn write_with<R: RegisterHost, A: Attempt>(
        &mut self,
        at: Access,
        (access, value): (Mmio, u32),
        env: &mut Env<'_, R>,
        attempt: &mut A,
    ) -> Result<(), BusError> {
        M::REGISTERS.map_or(Err(BusError::Unmapped), |table| {
            self.touch(env);
            let fx = &mut model::Effects::new(&mut self.warnings);
            let (result, request) = (self.tracked).with_access(access.now, |model| {
                let result = attempt.run(|| (table.write)(&mut model.0, at, access, value, fx));
                (result, requested(&mut model.0))
            });
            self.rejoin_requested(request, access.now);
            self.collect(env);
            attempt.hand(&result, env);
            result
        })
    }

    /// The model's access check of an access to the register of `at` with `attrs`, a write if `write`; `Ok` for a
    /// model without a check.
    fn access_check(&self, at: Option<Access>, attrs: Attrs, write: bool) -> Result<(), BusError> {
        M::REGISTERS
            .and_then(|table| table.check)
            .map_or(Ok(()), |check| check(self.model(), at, attrs, write))
    }

    /// The verdict of the model's access rules on `req`, an access to the register of `at` ([`Instance::rules`]):
    /// `None` for a model without rules, and where the model's access check, which decides before the rules,
    /// refuses; for a register no rule covers, nothing hidden and no attribute read; a rule's verdict records the
    /// read of the attributes. The check's and the rules' reads of the model's cells are recorded for the slot's table
    /// in the walk frame that is open, as a step's, so a change of one of them drops the place.
    fn rules(&self, at: Access, req: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        // A copy of this function runs one side of the constant only, so the choice is a closure (coverage counts the
        // best copy of a generic function).
        M::RULES.and_then(|rules| {
            let outer = track::record_for(Table::Slot(self.tracked.row()));
            let passes = self.passes_check(at, req);
            let verdict = passes.then(|| rules(self.model(), at.index(), req.attrs_unrecorded()));
            let _ = track::record_for(outer);
            verdict.map(attributed)
        })
    }

    /// The model's selector into `value` ([`Instance::select`]): whether it changed; `None` for a model without a
    /// selector. Its reads of the model's cells are recorded for the slot's table in the walk frame that is open, as
    /// the rules' are.
    fn select(&self, value: &mut Option<Box<dyn SelectorValue>>) -> Option<bool> {
        // As in `rules`: a closure, since a copy of this function runs one side of the constant only.
        M::SELECTOR.map(|select| {
            let outer = track::record_for(Table::Slot(self.tracked.row()));
            let changed = select(self.model(), value);
            let _ = track::record_for(outer);
            changed
        })
    }

    /// Whether the model's access check (`#[model(.., check = ..)]`) lets `req`, an access to the register of `at`,
    /// through, as the window asks it before the rules (`checked`); a check reads the attributes, recorded as
    /// [`Request::attrs`] records them. `true` for a model without a check.
    fn passes_check(&self, at: Access, req: &Request<Neutral>) -> bool {
        M::REGISTERS
            .and_then(|table| table.check)
            .is_none_or(|check| {
                track::read_in(Table::Machine, track::ATTRS_CELL);
                let attrs = Attrs::from_neutral(*req.attrs_unrecorded(), req.master().into());
                check(self.model(), Some(at), attrs, req.kind() == Kind::Write).is_ok()
            })
    }

    /// Whether the register image may serve the word stores of register index `index` inline, for image entry `id`.
    fn store_ok(&mut self, index: usize, id: u32) -> bool {
        let model = self.model();
        let writable =
            M::REGISTERS.and_then(|t| (t.descs)(model).get(index).map(RegDesc::writable));
        let image = M::REGISTERS.and_then(|t| (t.image)(model));
        let cells = image.and_then(|(image, _)| self.tracked.word_cells(&image, index));
        cells.zip(writable).is_some_and(|((cell, word), writable)| {
            self.tracked.store_ok((cell, word.changed(writable)), id)
        })
    }

    /// The formula of the counter read method of register index `index` at `now` for cache entry `entry`; a register
    /// without a formula slot has none.
    fn formula_green(&mut self, index: usize, entry: EntryIndex, now: Instant) -> GreenFormula {
        let slots = M::REGISTERS.map_or(&[][..], |table| table.formula_hooks);
        let Some((slot, _)) = slots.get(index).copied().flatten() else {
            return GreenFormula::NotYet;
        };
        let id = crate::track::MemoId::new(MemoIds::<M>::READ_METHODS + index);
        self.tracked.formula_green((id, slot), entry, now)
    }

    /// The image of the model's register block with its layout as its windows map it.
    fn window_image(&self) -> Option<(Arc<[ImagePage]>, MappedLayout)> {
        M::REGISTERS.and_then(|table| {
            let image = (table.image)(self.model());
            image.map(|(image, block)| {
                (
                    image,
                    MappedLayout::new(block, (table.image_hooks)(self.model())),
                )
            })
        })
    }
}

/// Where a delivery to a stream input of `M` takes its source's items (ports.md "Streams"): a stream lent from
/// another instance, or a stream output of the receiving model itself, a wire to its own source. The receiver's
/// kept items read the source in place, while the model is only read: no copy of the stream, and no move of its
/// cell.
pub(crate) enum Items<'a, M, T> {
    /// The source's stream in another instance.
    Lent(&'a Stream<T>),
    /// A stream output of the receiving model.
    Own(ModelStreamOutput<M, T>),
}

impl<'a, M: ModelDef, T> Items<'a, M, T> {
    /// The source's stream, an own stream's in `model`.
    fn source<'s>(self, model: &'s M) -> &'s Stream<T>
    where
        'a: 's,
    {
        match self {
            Self::Lent(stream) => stream,
            Self::Own(from) => from.of(model),
        }
    }
}

/// Places `sampling` of flat input port `flat` of the model in instance `slot`; `None` (its clock is stopped): the
/// port waits for the clock's restart. Whether a sampling was placed.
fn place(
    operation: &mut Operation<'_>,
    flat: usize,
    sampling: Option<(Instant, Option<u64>)>,
    slot: SlotId,
) -> bool {
    let timers = operation.timers();
    if let Some(at) = sampling {
        timers.sample(flat, at, slot);
        true
    } else {
        timers.wait(flat);
        false
    }
}

/// The timer queue of an instance of `M`, nothing placed: its samplings and triggers at their places in source
/// order.
fn timer_queue<M: ModelDef>() -> TimerQueue {
    let positions = (inputs::positions::<M>(), inputs::trigger_positions::<M>());
    TimerQueue::of_model(M::BUS_MASTER, positions)
}

/// The noted reactions of `model` (`inputs`) at `now` (instance `slot`), with `fx` in `operation`: each noted input
/// whose store holds changes has its reaction take them, and its wake in flight goes; after a reaction that
/// requested a reset the inputs join again ([`take_resets`]), and the inputs after it in the port table whose stores
/// the reset noted again take those notes in the same loop. Whether a reset ran.
fn drain_noted<M: ModelDef>(
    model: &mut M,
    (fx, operation): (&mut model::Effects<'_>, &mut Operation<'_>),
    inputs: &mut Inputs<M>,
    (now, slot): (Instant, SlotId),
) -> bool {
    let mut reset = false;
    for (input, def) in M::PORTS.inputs.iter().enumerate() {
        if let InputKind::Noted {
            wake, noted, drain, ..
        } = def.kind
            && noted(model)
        {
            drain(model, fx);
            if wake.is_some() {
                operation.timers().unsample(inputs.first_of(input));
            }
            reset |= take_resets(model, operation, inputs, (now, slot));
        }
    }
    reset
}

/// The verdict of the rules on a register, `verdict`: a rule's, which read the attributes (recorded as
/// [`Request::attrs`] records them), or for a register no rule covers, nothing hidden and no attribute read.
fn attributed(verdict: Option<Result<u32, BusError>>) -> Result<u32, BusError> {
    verdict.map_or(Ok(0), |verdict| {
        track::read_in(Table::Machine, track::ATTRS_CELL);
        verdict
    })
}

/// The resets an action of `model` requested, taken (none for a model without the request field).
fn requested<M: ModelDef>(model: &mut M) -> ResetRequest {
    (model.reset_request()).map_or_else(ResetRequest::default, ResetRequest::take)
}

/// After an action of `model` at `now` (instance `slot`), in its operation: the resets it requested, taken, have
/// their framework's part run ([`rejoin`]). Whether a reset ran.
fn take_resets<M: ModelDef>(
    model: &mut M,
    operation: &mut Operation<'_>,
    inputs: &mut Inputs<M>,
    (now, slot): (Instant, SlotId),
) -> bool {
    let request = requested(model);
    !request.is_empty() && {
        rejoin(model, operation, inputs, request, (now, slot));
        true
    }
}

/// The framework's part of a reset of `model` at `now` (instance `slot`) for the kinds of `request`, after its cells
/// and anchors (model.md "Reset", ports.md "Joining"): every input whose [`model::InputDef::survives`] doesn't list
/// one of the kinds joins its source again ([`Inputs::rejoin`]), and so does every such noted input
/// ([`renote`]); a surviving one keeps its store and its wake.
fn rejoin<M: ModelDef>(
    model: &mut M,
    operation: &mut Operation<'_>,
    inputs: &mut Inputs<M>,
    request: ResetRequest,
    (now, slot): (Instant, SlotId),
) {
    for kind in request.kinds() {
        inputs.rejoin(kind, model);
    }
    for flat in 0..inputs.flats() {
        rewatch(operation, inputs.take_rejoined(flat, model, now), slot);
    }
    for (input, def) in M::PORTS.inputs.iter().enumerate() {
        if request.kinds().any(|kind| !def.survives.contains(&kind)) {
            renote(model, (operation, inputs), input, (now, slot));
        }
    }
}

/// Noted input `input` of `model` (any other input: nothing) joins its source again at a reset at `now` (instance
/// `slot`): its store notes its levels again at `now`, its changes not taken dropped, and an input with a wake clock
/// has its wake in flight replaced by one at that clock's next edge.
fn renote<M: ModelDef>(
    model: &mut M,
    (operation, inputs): (&mut Operation<'_>, &Inputs<M>),
    input: usize,
    (now, slot): (Instant, SlotId),
) {
    if let InputKind::Noted {
        wake,
        noted,
        rejoin,
        ..
    } = M::PORTS.inputs[input].kind
    {
        rejoin(model, now);
        if wake.is_some() && noted(model) {
            let flat = inputs.first_of(input);
            operation.timers().unsample(flat);
            place(operation, flat, inputs.sampling(flat, model, now), slot);
        }
    }
}

/// What one note `noted` of flat input port `input_port` at `now` (in instance `slot`) adds to `delivered`: a full line
/// has the model's noted reactions take the buffered changes (the overflow wake); a first stored change asks for the
/// input's wake, if it has a wake clock. Whether a reset ran (a noted reaction of the overflow wake requested it).
fn took_note<M: ModelDef>(
    noted: Noted,
    (model, operation, inputs, warnings): (
        &mut M,
        &mut Operation<'_>,
        &mut Inputs<M>,
        &mut Vec<Warning>,
    ),
    (input_port, now, slot): (usize, Instant, SlotId),
    delivered: &mut Delivered,
) -> bool {
    match noted {
        Noted::Full => {
            delivered.woke = true;
            let fx = &mut model::Effects::new(warnings);
            return drain_noted(model, (fx, operation), inputs, (now, slot));
        }
        Noted::Stored { first } => {
            delivered.changed = true;
            if first && inputs.wakes(input_port) {
                let sampling = inputs.sampling(input_port, model, now);
                delivered.timer |= place(operation, input_port, sampling, slot);
            }
        }
        Noted::Same => {}
    }
    false
}

/// Whether a noted input of `model` holds changes not taken yet.
fn any_noted<M: ModelDef>(model: &M) -> bool {
    (M::PORTS.inputs.iter())
        .any(|def| matches!(def.kind, InputKind::Noted { noted, .. } if noted(model)))
}

/// A flat port that joined or left the watch set, if any: its sampling in flight is dropped, and a join's is
/// placed.
fn rewatch(operation: &mut Operation<'_>, rewatched: Option<(usize, Rewatched)>, slot: SlotId) {
    if let Some((flat, rewatched)) = rewatched {
        operation.timers().unsample(flat);
        if let Rewatched::Joined(sampling) = rewatched {
            place(operation, flat, sampling, slot);
        }
    }
}

/// `bytes`, the snapshot of the instance of `M` `instance`, without its last part, the instance's place: the tests
/// cut the part before it.
#[cfg(test)]
fn before_places<'a, M: ModelDef>(instance: &dyn Any, bytes: &'a [u8]) -> &'a [u8] {
    let instance = instance
        .downcast_ref::<InstanceOf<M>>()
        .expect("an instance of `M`");
    let places = state::encode(&instance.tracked.places()).len();
    &bytes[..bytes.len() - places]
}

/// To `reads`, the flat input port of each cell of `noted` (the noted inputs), then of `joined` (the joined polled
/// inputs), as (cell, flat port), that the memo mask `mask` holds ([`InstanceOf::start_reads`]).
fn read_ports(
    mask: &[(u32, u64)],
    noted: &[(u32, usize)],
    joined: &[(u32, usize)],
    reads: &mut dyn FnMut(usize),
) {
    for &(cell, flat) in noted.iter().chain(joined) {
        let (w, bit) = (cell / 64, 1u64 << (cell % 64));
        if mask.iter().any(|&(at, held)| at == w && held & bit != 0) {
            reads(flat);
        }
    }
}

/// After a handler of a deferred writer that wrote its `deferral` field (`None` for any other model): its host
/// decides the ranges.
fn reconcile<R: RegisterHost>(
    deferral: Option<&mut crate::Deferral>,
    operation: &mut Operation<'_>,
    host: &mut R,
) {
    if let Some(deferral) = deferral {
        deferral.reconcile(|covered, granted| host.defer(covered, granted), operation);
    }
}

/// The save of a model's cells: each value appended in the snapshot format, in visit order.
struct Save(Vec<u8>);

impl Save {
    /// Appends `value`.
    fn put<T: Serialize>(&mut self, value: &T) {
        self.0.extend_from_slice(&state::encode(value));
    }
}

impl CellReader for Save {
    fn cell<T: PartialEq + Clone + Serialize + DeserializeOwned>(&mut self, cell: &State<T>) {
        self.put(&**cell);
    }

    fn array<T: PartialEq + Clone + Serialize + DeserializeOwned, const N: usize>(
        &mut self,
        cell: &State<[T; N]>,
    ) {
        for item in cell.iter() {
            self.put(item);
        }
    }

    fn stamp(&mut self, stamp: &Stamp) {
        self.put(stamp);
    }

    fn noted<T: PartialEq + Clone + Serialize + DeserializeOwned>(
        &mut self,
        store: &NotedLines<T>,
    ) {
        self.put(store);
    }

    fn stream<T: StreamItem>(&mut self, stream: &Stream<T>) {
        self.put(stream);
    }

    fn fields<B: RegisterBlock + Cells + Serialize + DeserializeOwned>(&mut self, block: &B) {
        self.put(block);
    }

    fn anchors<A: AnchorSlots>(&mut self, slots: &A) {
        self.put(slots);
    }

    fn deferral(&mut self, deferral: &crate::Deferral) {
        self.put(deferral);
    }
}

/// The save of the kept changes of a model's sampled inputs, after its cells.
impl KeptReader for Save {
    fn slot<G: SampledGroup>(&mut self, kept: &Kept<G>) {
        kept.save(&mut self.0);
    }

    fn stream<T: StreamItem>(&mut self, kept: &KeptStream<T>) {
        kept.save(&mut self.0);
    }
}

/// The load of a kept part of a snapshot from the front of the bytes, taken if `write` ([`Load::kept`]).
type KeptLoad<'a> = dyn FnMut(&mut &[u8], bool) -> Result<(), StateError> + 'a;

/// The check (`write` false) or the restore (`write` true) of a model's cells from `bytes`, in visit order: the
/// first value that doesn't read back ends it with its error.
struct Load<'a> {
    bytes: &'a [u8],
    error: Option<StateError>,
    write: bool,
}

impl Load<'_> {
    /// The next value, `None` after an error.
    fn take<T: DeserializeOwned>(&mut self) -> Option<T> {
        if self.error.is_some() {
            return None;
        }
        match state::take(self.bytes) {
            Ok((value, rest)) => {
                self.bytes = rest;
                Some(value)
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// The load of a kept slot with `load` (from the bytes, taken if `write`), unless an error came first.
    fn kept(&mut self, load: &mut KeptLoad<'_>) {
        if self.error.is_none()
            && let Err(error) = load(&mut self.bytes, self.write)
        {
            self.error = Some(error);
        }
    }

    /// The end of the visit of a model of type `M`: its first error, or one for bytes left over.
    fn finish<M>(self) -> Result<(), StateError> {
        self.error
            .map_or_else(|| state::finished::<M>(self.bytes), Err)
    }
}

/// After the cells: the kept changes of a model's sampled inputs, taken if `write`.
impl KeptVisitor for Load<'_> {
    fn slot<G: SampledGroup>(&mut self, _: usize, kept: &mut Kept<G>, _: &mut G) {
        self.kept(&mut |bytes, write| kept.load(bytes, write));
    }

    fn stream<T: StreamItem>(
        &mut self,
        _: usize,
        kept: &mut KeptStream<T>,
        _: &mut Sampled<Stream<T>>,
    ) {
        self.kept(&mut |bytes, write| kept.load(bytes, write));
    }
}

impl model::ModelCellVisitor for Load<'_> {
    fn cell<T: PartialEq + Clone + Serialize + DeserializeOwned>(&mut self, cell: &mut State<T>) {
        if let Some(value) = self.take::<T>()
            && self.write
        {
            **cell = value;
        }
    }

    fn array<T: PartialEq + Clone + Serialize + DeserializeOwned, const N: usize>(
        &mut self,
        cell: &mut State<[T; N]>,
    ) {
        // An element is written only in a restore: a check writes no cell.
        for index in 0..N {
            if let Some(value) = self.take::<T>().filter(|_| self.write) {
                cell[index] = value;
            }
        }
    }

    fn stamp(&mut self, stamp: &mut Stamp) {
        if let Some(saved) = self.take::<Stamp>()
            && self.write
        {
            stamp.restore(&saved);
        }
    }

    fn noted<T: PartialEq + Clone + Serialize + DeserializeOwned>(
        &mut self,
        store: &mut NotedLines<T>,
    ) {
        let Some(saved) = self.take::<NotedLines<T>>() else {
            return;
        };
        match store.fits(&saved) {
            Err(error) => self.error = Some(error),
            Ok(()) if self.write => store.restore(saved),
            Ok(()) => {}
        }
    }

    fn stream<T: StreamItem>(&mut self, stream: &mut Stream<T>) {
        if let Some(saved) = self.take::<Stream<T>>()
            && self.write
        {
            stream.restore(saved);
        }
    }

    fn fields<B: RegisterBlock + Cells + Serialize + DeserializeOwned>(&mut self, block: &mut B) {
        if let Some(saved) = self.take::<B>()
            && self.write
        {
            // In place: the block keeps the image the instance registered.
            block.restore(&saved);
        }
    }

    /// The slots take the saved carried parts with nothing queued; the restore places their cells again
    /// ([`Tracked::replaced_in_place`]).
    fn anchors<A: AnchorSlots>(&mut self, slots: &mut A) {
        if let Some(saved) = self.take::<A>()
            && self.write
        {
            *slots = saved;
        }
    }

    /// The field takes the saved ranges with their grants in place; the relink decides them again.
    fn deferral(&mut self, deferral: &mut crate::Deferral) {
        if let Some(saved) = self.take::<crate::Deferral>()
            && self.write
        {
            deferral.restore(&saved);
        }
    }
}

/// `model` in the slot of `row` as created (its cells at their reset values), nothing evaluated yet
/// ([`Instance::start`] comes next), as the slot of an owner with host family `H`.
#[must_use]
pub fn instance_of<M: ModelDef + Send, H: Host>(row: Row, model: M) -> Box<dyn Instance<H>> {
    Box::new(InstanceOf::new(row, model))
}

impl<M: ModelDef + Send, H: Host> Instance<H> for InstanceOf<M> {
    fn peek(
        &self,
        offset: u32,
        size: crate::Size,
        (now, pins): (Instant, &[(usize, Resolved)]),
    ) -> Option<u32> {
        M::REGISTERS.and_then(|table| {
            let walked = (pins.iter())
                .map(|&(drive, resolved)| (peek_value::key(drive), peek_value::of(resolved)))
                .collect();
            sim_types::track::peeking(walked, || table.peek_at(self.model(), (offset, size), now))
        })
    }

    fn start(&mut self, env: &mut Env<'_, H::Bus<'_>>) {
        Self::start(self, env);
    }

    fn fire_timer(&mut self, env: &mut Env<'_, H::Bus<'_>>) -> Fire {
        Self::fire_timer(self, env)
    }

    fn catch_up(&mut self, exact: bool, env: &mut Env<'_, H::Bus<'_>>) {
        Self::catch_up(self, exact, env);
    }

    fn changes(&self) -> &[crate::Signal] {
        self.outputs.changes()
    }

    fn commit(&mut self, flips: &mut dyn EntrySink) -> bool {
        self.outputs.commit(&self.tracked.model().0);
        self.tracked.hand_flips(flips);
        self.outputs.reads_mut().take_changed()
    }

    fn polled(&self, input: usize) -> bool {
        self.inputs.is_polled(input)
    }

    fn watch_reads(&mut self, port: usize, reads: &mut dyn FnMut(usize)) {
        let mask = self.tracked.watched_mask(self.output_memo(port));
        self.outputs.reads_mut().watch(port, mask, reads);
    }

    fn start_reads(&mut self, port: usize, reads: &mut dyn FnMut(usize)) {
        Self::start_reads(self, port, reads);
    }

    fn commit_clocks(
        &mut self,
        sink: &mut dyn FnMut(usize, Anchored<Clock>),
        flips: &mut dyn EntrySink,
    ) -> ClockCommit {
        let moved = bookkeeping(self, |s| &mut s.tracked, |s| Self::commit_clocks(s, sink));
        self.tracked.hand_flips(flips);
        ClockCommit {
            moved,
            reread: self.outputs.reads_mut().take_changed(),
        }
    }

    fn next_timer(&mut self) -> Option<(Instant, u64)> {
        self.tracked.timers_mut().next_key()
    }

    fn has_end_work(&self) -> bool {
        !self.warnings.is_empty() || self.outputs.has_end_work()
    }

    fn has_clock_work(&self) -> bool {
        (const { has_clock_outputs(M::CLOCK_OUTPUTS) }) || self.commit_red()
    }

    fn end_instant(&mut self, flips: &mut dyn EntrySink) {
        bookkeeping(
            self,
            |s| &mut s.tracked,
            |s| {
                let outputs = &mut s.outputs;
                (s.tracked).with_operation(s.now, |model, _| outputs.release(&mut model.0));
            },
        );
        self.tracked.hand_flips(flips);
    }

    fn drop_instant(&mut self, flips: &mut dyn EntrySink) {
        self.tracked.hand_flips(flips);
    }

    fn take_warnings(&mut self, out: &mut Vec<Warning>) {
        out.append(&mut self.warnings);
    }

    fn consume(&mut self, consumed: &mut dyn FnMut(usize) -> bool) {
        for (port, slot) in self.consumed.iter_mut().enumerate() {
            *slot = consumed(port);
        }
        self.outputs.consume(consumed);
    }

    fn restore_state(
        &mut self,
        state: &mut dyn Any,
        now: Instant,
        flips: &mut dyn EntrySink,
    ) -> bool {
        let Some(saved) = state
            .downcast_mut::<Option<Saved<M>>>()
            .and_then(Option::take)
        else {
            return false;
        };
        Self::restore_state(self, &saved.bytes, now);
        self.tracked.hand_flips(flips);
        true
    }

    fn register_entry(&mut self, cell: CellId, entry: EntryIndex) {
        self.tracked.register_entry(cell, entry);
    }

    fn forget_entry(&mut self, entry: EntryIndex) {
        self.tracked.forget_entry(entry);
    }

    fn listed_entries(&self) -> usize {
        self.tracked.listed_entries()
    }

    fn move_to(&mut self, offset: NonZeroU32, owner: u64) -> RowPlace {
        self.tracked.move_to(offset, owner)
    }

    fn model_name(&self) -> &'static str {
        std::any::type_name::<M>()
    }

    fn state_bytes(&self) -> usize {
        size_of::<M>()
    }

    fn save_state(&self) -> Vec<u8> {
        Self::save_state(self)
    }

    fn decode_state(&mut self, bytes: &[u8]) -> Result<Box<dyn Any + Send>, StateError> {
        self.check_state(bytes)?;
        let saved = Saved::<M> {
            bytes: bytes.to_vec(),
            model: std::marker::PhantomData,
        };
        Ok(Box::new(Some(saved)))
    }

    fn images(&self) -> &[Arc<[ImagePage]>] {
        self.tracked.images()
    }

    fn image_entries(&self) -> usize {
        self.tracked.image_entries()
    }

    fn window_image(&self) -> Option<(Arc<[ImagePage]>, MappedLayout)> {
        Self::window_image(self)
    }

    fn visit_clocks(&self, visit: &mut dyn FnMut(usize, &Anchored<Clock>)) {
        self.model().visit_clocks(visit);
    }

    fn relink(&mut self, host: &mut H::Register<'_>) {
        bookkeeping(self, |s| &mut s.tracked, |s| Self::relink(s, host));
    }

    fn keep_places(&mut self, mode: crate::PlaceMode) -> crate::PlaceMode {
        self.tracked.keep_places(mode)
    }

    fn read(&mut self, at: Access, access: Mmio, env: &mut Env<'_, H::Bus<'_>>) -> Served {
        Self::read(self, at, access, env)
    }

    fn write(
        &mut self,
        at: Access,
        access: Mmio,
        value: u32,
        env: &mut Env<'_, H::Bus<'_>>,
    ) -> Result<(), BusError> {
        Self::write(self, at, access, value, env)
    }

    fn access_check(&self, at: Option<Access>, attrs: Attrs, write: bool) -> Result<(), BusError> {
        Self::access_check(self, at, attrs, write)
    }

    fn rules(&self, at: Access, req: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        Self::rules(self, at, req)
    }

    fn select(&self, value: &mut Option<Box<dyn SelectorValue>>) -> Option<bool> {
        Self::select(self, value)
    }

    fn routed_read(
        &mut self,
        route: &RouteAccess,
        access: Mmio,
        host: &mut H::Register<'_>,
    ) -> Served {
        let env = &mut Env {
            now: access.now,
            host,
        };
        Self::read(self, route.at, access, env)
    }

    fn routed_write(
        &mut self,
        route: &RouteAccess,
        access: Mmio,
        value: u32,
        host: &mut H::Register<'_>,
    ) -> Served {
        let env = &mut Env {
            now: access.now,
            host,
        };
        Served {
            value: Self::write(self, route.at, access, value, env).map(|()| 0),
            handled: true,
        }
    }

    fn view_green(&mut self, index: usize, entry: EntryIndex, now: Instant) -> GreenView {
        let id = crate::track::MemoId::new(MemoIds::<M>::READ_METHODS + index);
        self.tracked.view_green((id, &self.lazy_memos), entry, now)
    }

    fn formula_green(&mut self, index: usize, entry: EntryIndex, now: Instant) -> GreenFormula {
        Self::formula_green(self, index, entry, now)
    }

    fn store_ok(&mut self, index: usize, id: u32) -> bool {
        Self::store_ok(self, index, id)
    }

    fn hand_flips(&mut self, flips: &mut dyn EntrySink) {
        self.tracked.hand_flips(flips);
    }

    fn sampled_inputs(&self) -> SampledInputs {
        // The kept changes are the instance's own state (`save_state`); in flight are the samplings only.
        let samplings = self.tracked.timers().samplings();
        SampledInputs::of(samplings)
    }

    fn fits_sampled(&self, sampled: &SampledInputs) -> bool {
        let timers = self.tracked.timers();
        timers.fits(sampled, |flat| self.inputs.on_clock(flat))
    }

    fn sample_restored(&mut self, sampled: &SampledInputs) {
        let slot = self.slot();
        let timers = self.tracked.timers_mut();
        for placed in sampled.placed() {
            timers.restore_sample(placed, slot);
        }
        for port in sampled.waiting() {
            timers.wait(port);
        }
    }
}

/// The checked snapshot bytes of a model of type `M` ([`Instance::decode_state`]), which only an instance of `M`
/// restores.
struct Saved<M> {
    bytes: Vec<u8>,
    model: std::marker::PhantomData<fn() -> M>,
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "noted_tests.rs"]
mod noted_tests;

#[cfg(test)]
#[path = "ack_tests.rs"]
mod ack_tests;

#[cfg(test)]
#[path = "trigger_tests.rs"]
mod trigger_tests;

#[cfg(test)]
#[path = "reset_tests.rs"]
mod reset_tests;

#[cfg(test)]
#[path = "filter_tests.rs"]
mod filter_tests;

#[cfg(test)]
#[path = "handshake_tests.rs"]
mod handshake_tests;

#[cfg(test)]
#[path = "catch_up_tests.rs"]
pub(super) mod catch_up_tests;

#[cfg(test)]
#[path = "memo_table_tests.rs"]
mod memo_table_tests;
