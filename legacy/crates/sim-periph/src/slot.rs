//! [`Instance`]: one model in its slot as its owner (the machine, a stand-in) drives it without the model type
//! (mmio.md "Concepts"). The typed instance of a `#[model]` model ([`InstanceOf`], crate-private) implements the
//! trait for every host family ([`Host`]): the owner's run loop is code over `dyn Instance<H>`, one `dyn` call per
//! operation, and every host call inside the instance is static. Typed operations (wire deliveries, a path
//! element's handlers) recover the typed instance with the one checked downcast, behind the typed functions on
//! `dyn Instance<H>`; the register accesses, generic and routed, are trait methods and have none.

use std::any::Any;
use std::num::NonZeroU32;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use sim_types::image::{ImagePage, MappedLayout};
use sim_types::track::RowPlace;

use sim_types::Instant;

use crate::instance::{
    Fire, InstanceOf, Items, ModelInput, ModelOutput, ModelStream, ModelStreamOutput, StreamItem,
};
use crate::model::{Effects, ModelDef, Stream};
use crate::model::{InputValue, OutputItem};
use crate::regs::Access;
use crate::state::StateError;
use crate::{
    Anchored, Attrs, BusError, CellId, Clock, ElementHandler, EntryIndex, EntrySink, Env,
    FrontElement, Host, Mmio, Served, Signal, Warning,
};

/// One model in its slot with its framework state, as its owner drives it.
///
/// The operations of the typed instance [`crate::instance_of`] makes, without the model type; the instance books
/// every handler itself through the lent host. The owner of the slot table names its host family `H`: handlers that
/// may master the bus get its [`Host::Bus`] host.
pub trait Instance<H: Host>: Any + Send {
    /// The model's first instant at [`Env::now`] (after power-on): collects what its constructor set up, as
    /// after a handler.
    fn start(&mut self, env: &mut Env<'_, H::Bus<'_>>);
    /// Runs the earliest trigger or timeline-output change of the slot's queue due at or before
    /// [`Env::now`]; what ran ([`Fire::Nothing`] if none is due).
    fn fire_timer(&mut self, env: &mut Env<'_, H::Bus<'_>>) -> Fire;
    /// Catches a deferred writer up to [`Env::now`] (`exact`: it goes exact, a handler).
    fn catch_up(&mut self, exact: bool, env: &mut Env<'_, H::Bus<'_>>);
    /// The value outputs whose value changed in the current instant.
    fn changes(&self) -> &[Signal];
    /// The commit phase delivered the changes. Whether an evaluation since the last commit changed the set of polled
    /// inputs a watched value output reads ([`Instance::watch_reads`]): the owner looks for a derivation cycle again
    /// before it hands the changes on (ports.md "Cycles").
    fn commit(&mut self, flips: &mut dyn EntrySink) -> bool;
    /// Whether flat input port `input` is a polled one (the build's cycle check).
    fn polled(&self, input: usize) -> bool;
    /// Watches output port `port` (its flat port), a value output or an `#[output] #[continuous]` clock output:
    /// hands `reads` every flat polled input port the output's last evaluation read, and from now on an evaluation
    /// that changes that set says so: a value output's at the next [`Instance::commit`], a clock output's at the
    /// commit of clocks that evaluates it ([`ClockCommit::reread`]). The output's memo records every evaluation
    /// from now on, so its read set stays current (it never turns direct for a red streak or its writes). Nothing for
    /// another port.
    fn watch_reads(&mut self, port: usize, reads: &mut dyn FnMut(usize));
    /// Hands `reads` every flat input port (sampled, polled, pin level, and polled clock inputs) whose cell the last
    /// evaluation of output port `port` read: a value or drive output, or an `#[output] #[continuous]` clock output.
    /// The start joins the wires into these inputs before the wires out of `port` (ports.md "Joining"). Nothing for
    /// another port.
    fn start_reads(&mut self, port: usize, reads: &mut dyn FnMut(usize));
    /// The commit of clocks of the instant (timelines.md "One source per clock"): the model's anchors commit, its
    /// triggers are scheduled, and every consumed `#[output]` clock that changed goes to `sink` as `(output port,
    /// clock)`, once (the owner delivers it to the consumers after the call); what the commit did beside.
    fn commit_clocks(
        &mut self,
        sink: &mut dyn FnMut(usize, Anchored<Clock>),
        flips: &mut dyn EntrySink,
    ) -> ClockCommit;
    /// The `(time, order)` key of the earliest entry of the slot's queue: a trigger or a timeline output's next
    /// change.
    fn next_timer(&mut self) -> Option<(Instant, u64)>;
    /// Whether ending the instant would do anything for this instance: output values are listed, a stream output
    /// holds items (consumed or not) or warnings wait to be stamped.
    fn has_end_work(&self) -> bool;
    /// Whether the commit of clocks ([`Instance::commit_clocks`]) would do anything for this instance:
    /// `#[output] #[continuous]` clocks to hand over, or a red `#[continuous]` or trigger memo.
    fn has_clock_work(&self) -> bool;
    /// Ends the instant.
    fn end_instant(&mut self, flips: &mut dyn EntrySink);
    /// Drops the rest of the instant.
    fn drop_instant(&mut self, flips: &mut dyn EntrySink);
    /// Moves the warnings the model raised since the last call to the end of `out`, in order.
    fn take_warnings(&mut self, out: &mut Vec<Warning>);
    /// Fixes the consumed output ports (`consumed(port)`), before the first handler or after a restore.
    fn consume(&mut self, consumed: &mut dyn FnMut(usize) -> bool);
    /// Restore in place at `now` (state only, into an instance built from the same description): `state` holds
    /// the model's restored state as [`Instance::decode_state`] gave it (checked bytes of the instance's model
    /// type), which this takes; the instance keeps its consumed set and evaluates only the consumed outputs once
    /// (laziness.md "Consumed outputs"). `false`, nothing changed, if `state` is of another type.
    fn restore_state(
        &mut self,
        state: &mut dyn Any,
        now: Instant,
        flips: &mut dyn EntrySink,
    ) -> bool;
    /// Lists cache entry `entry` as a reader of the model's cell `cell`: the walk that made the entry read it
    /// (memory-access.md "Learned answers"). Listing it twice changes nothing.
    fn register_entry(&mut self, cell: CellId, entry: EntryIndex);
    /// Forgets cache entry `entry` as a reader of the model's cells (a hold that ended); nothing if it isn't one.
    fn forget_entry(&mut self, entry: EntryIndex);
    /// The number of cache entries that read a cell of the model, for the tests of a bound.
    fn listed_entries(&self) -> usize;
    /// Moves the model's row of the dirty buffer of owner `owner` to word `offset` (its layout, at build, before the
    /// first handler); its row. Every cell counts as written, and every memo goes red.
    fn move_to(&mut self, offset: NonZeroU32, owner: u64) -> RowPlace;
    /// The model's type name: part of a machine's description fingerprint (a snapshot's bytes read back only as
    /// the type that wrote them, [`crate::state`]).
    fn model_name(&self) -> &'static str;
    /// Host bytes of the model's state (`size_of::<M>()`, shallow: what its boxes and vectors point to is not
    /// counted; profiling.md "Memory figures").
    fn state_bytes(&self) -> usize;
    /// The model's state in the snapshot format, at a snapshot point (a quiet point: output buffers empty, no
    /// timer request pending).
    fn save_state(&self) -> Vec<u8>;
    /// The model state `bytes` hold ([`Instance::save_state`] of an instance of the same model), as the `state`
    /// [`Instance::restore_state`] takes, checked against the instance's model type. Decoding
    /// changes nothing (`&mut`: a `#[model]` model checks the bytes by a visit of its cells
    /// that only parses), so an owner decodes every part of a snapshot before it restores the first.
    ///
    /// # Errors
    /// [`StateError`] if the bytes do not read back as the model.
    fn decode_state(&mut self, bytes: &[u8]) -> Result<Box<dyn Any + Send>, StateError>;
    /// The registered images of the model's register blocks, in visit order (a read-only inspection seam).
    #[doc(hidden)]
    fn images(&self) -> &[Arc<[ImagePage]>];
    /// The number of the register image's entries listed as readers of the model's cells (a read-only inspection
    /// seam): only those that read one of them, whatever the number of the machine's image mappings.
    #[doc(hidden)]
    fn image_entries(&self) -> usize;
    /// The image of the model's register block with its layout as its windows map it (the engine's image
    /// mapping); `None` for a model without a register block.
    #[doc(hidden)]
    fn window_image(&self) -> Option<(Arc<[ImagePage]>, MappedLayout)>;
    /// Visits the model's clock inputs with their input port indices.
    fn visit_clocks(&self, visit: &mut dyn FnMut(usize, &Anchored<Clock>));
    /// After a restore: places the next changes of the model's timeline outputs again and lets `host` decide a
    /// deferred writer's restored ranges ([`crate::Deferral`]).
    fn relink(&mut self, host: &mut H::Register<'_>);
    /// Starts the framework's bookkeeping of the instance ([`PlaceMode::Kept`]) or ends it
    /// ([`PlaceMode::Numbered`]): while it's on, the instance's operations take the place of its last numbered
    /// operation in the order of their instant and number nothing (instants.md "The order of actions in one
    /// instant"). The mode before. The machine's restore runs the probes' accesses of the re-attach so, since
    /// they're part of the restore.
    #[doc(hidden)]
    fn keep_places(&mut self, mode: PlaceMode) -> PlaceMode;
    /// Bus read `access` (with its time) of the register access `at`, decoded by the register-policy layer in
    /// front of the window ([`crate::PolicyLayer`]); a pure read changes nothing ([`Served::handled`]). A model
    /// without registers (never mapped) answers [`BusError::Unmapped`].
    fn read(&mut self, at: Access, access: Mmio, env: &mut Env<'_, H::Bus<'_>>) -> Served;
    /// Bus write of `value` with `access` (with its time) to the register access `at`, decoded by the
    /// register-policy layer.
    ///
    /// # Errors
    /// The model's [`BusError`]; [`BusError::Unmapped`] for a model without registers (never mapped).
    fn write(
        &mut self,
        at: Access,
        access: Mmio,
        value: u32,
        env: &mut Env<'_, H::Bus<'_>>,
    ) -> Result<(), BusError>;
    /// The model's access check of an access to the register of `at` (`None`: an offset without a register)
    /// with `attrs`, a write if `write`, as the register-policy layer asks it; pure, nothing is booked. `Ok` for
    /// a model without a check.
    ///
    /// # Errors
    /// The model's refusal.
    fn access_check(&self, at: Option<Access>, attrs: Attrs, write: bool) -> Result<(), BusError>;
    /// The verdict of the model's access rules (model.md "Access rules") on `req`, an access to the register of `at`
    /// in a chain's walk, in front of the window's fields: the bits they hide, or the error of the first rule that
    /// refuses; `None` for a model without rules. A register no rule covers hides nothing and reads no attribute, so
    /// the walk's place holds that register's bytes only and serves no register under a rule; a rule's verdict reads
    /// the attributes, recorded as [`crate::access::Request::attrs`] records them. The rules'
    /// reads of the model's cells go to the walk frame that is open, so the walk's place lists them. Nothing is
    /// booked: the rules are views.
    ///
    /// # Errors
    /// The error of the first rule that refuses, inside the verdict.
    fn rules(
        &self,
        at: Access,
        req: &crate::access::Request<crate::access::Neutral>,
    ) -> Option<Result<u32, BusError>>;
    /// The model's selector (memory-access.md "Selectors") into `value`, the value the machine keeps between its
    /// computations: whether it changed; `None` for a model without a selector. Its reads of the model's cells are
    /// recorded for the slot's table in the walk frame that is open, so the machine lists the key as their reader
    /// (`EntryIndex::Selector`). Nothing is booked: the selector is a view.
    fn select(&self, value: &mut Option<Box<dyn crate::__private::SelectorValue>>) -> Option<bool>;
    /// The tools' read of `size` bytes at `offset` of the window at `now` (a harness's `peek`): the read views and
    /// storage only, no read action runs and nothing changes; `None` where no register is, for a register whose read
    /// changes the model, and for a model without registers. `at` is `now` and `pins`, the resolutions of the
    /// model's lazy pins at `now` by the flat port of their drive (ports.md "Guarantees"), which the machine walks: a
    /// lazy pin reads its own there, not its last resolution.
    #[doc(hidden)]
    fn peek(
        &self,
        offset: u32,
        size: crate::Size,
        at: (Instant, &[(usize, crate::Resolved)]),
    ) -> Option<u32>;
    /// Routed bus read `access` (at `route.offset`, with its time; mmio.md "The routed path"): the owner's register
    /// host as [`Instance::read`] of `route.at`, booked through `host`. The owner's one dynamic call per routed access.
    fn routed_read(
        &mut self,
        route: &RouteAccess,
        access: Mmio,
        host: &mut H::Register<'_>,
    ) -> Served;
    /// Routed bus write of `value` with `access` (as [`Instance::routed_read`]).
    fn routed_write(
        &mut self,
        route: &RouteAccess,
        access: Mmio,
        value: u32,
        host: &mut H::Register<'_>,
    ) -> Served;
    /// The view of the `&self` read method of the register of index `index` at `now` for cache entry
    /// `entry`: while the read method's memo is green and settled, its value and its expiry, `entry` listed as a
    /// reader of every cell the memo read, so a change of one flips it.
    #[doc(hidden)]
    fn view_green(&mut self, index: usize, entry: EntryIndex, now: Instant) -> GreenView;
    /// The formula of the `&self` read method of the register of index `index`, which returns an anchored
    /// counter, at `now` for cache entry `entry`: while the read method's memo is green and settled, the counter's
    /// formula record from `now` on, `entry` listed as a reader of every cell the memo read, so a change of one
    /// flips it.
    #[doc(hidden)]
    fn formula_green(&mut self, index: usize, entry: EntryIndex, now: Instant) -> GreenFormula;
    /// Whether the register image may serve the word stores of the register of index `index` inline,
    /// for image entry `id` (`EntryIndex::Image(id)`), which sets the store kind: no framework cell, cache entry,
    /// or green memo reads the word's cell, and no memo of the model is direct. Then a reader that comes to the
    /// cell later, or a memo that turns direct, hands the entry to the next flips the instance hands over.
    #[doc(hidden)]
    fn store_ok(&mut self, index: usize, id: u32) -> bool;
    /// Hands the cache entries the instance has to flip to `flips`: after the owner listed it as a reader of a
    /// cell ([`Instance::register_entry`]), which may end a store kind of the register image.
    #[doc(hidden)]
    fn hand_flips(&mut self, flips: &mut dyn EntrySink);
    /// The samplings of the watched inputs that are in flight: in-flight snapshot state
    /// (docs/reference/model/ports.md "Sampled inputs"; the kept values are in the inputs' fields).
    fn sampled_inputs(&self) -> SampledInputs;
    /// Whether `sampled` lists samplings of this instance's model ([`Instance::sampled_inputs`] of a model of its
    /// type), so [`Instance::sample_restored`] takes it: an owner checks it with the other parts of a snapshot
    /// before it restores the first.
    fn fits_sampled(&self, sampled: &SampledInputs) -> bool;
    /// After a restore ([`Instance::restore_state`]): the samplings of `sampled` are placed at their instants again,
    /// and the inputs that waited for a stopped sampling clock wait again.
    fn sample_restored(&mut self, sampled: &SampledInputs);
}

/// How an instance's operations take their places in the order of their instant ([`Instance::keep_places`]).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceMode {
    /// Each operation numbers its place: a run's operations.
    Numbered,
    /// The framework's bookkeeping: each operation takes the place of the last numbered one and numbers nothing.
    Kept,
}

/// What a commit of clocks did beside handing the changed clocks ([`Instance::commit_clocks`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockCommit {
    /// The commit scheduled or moved an entry of the slot's queue: [`Instance::next_timer`] may be earlier, even
    /// due now.
    pub moved: bool,
    /// An anchor's evaluation changed the set of polled inputs a watched clock output reads
    /// ([`Instance::watch_reads`]): the owner looks for a derivation cycle again before it delivers the handed
    /// clocks (ports.md "Cycles").
    pub reread: bool,
}

/// What a delivery of a commit did (`store_input`, `store_stream`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delivered {
    /// An input's field changed: what reads it goes red, and the owner touches the instance.
    pub changed: bool,
    /// A sampling was asked, or the next change of a timeline output moved: the owner books the instance's
    /// timer.
    pub timer: bool,
    /// A noted line's buffer was full: the receiver's noted reactions took its changes inside the producer's
    /// commit (an overflow wake, which the owner counts).
    pub woke: bool,
}

/// The samplings of an instance's watched inputs in flight ([`Instance::sampled_inputs`]).
///
/// The part of a snapshot that is in flight: each placed sampling entry (one per port and reaction of its input) with
/// its instant, its edge on a sampling clock, and its latch, in entry order, and the inputs that wait for a stopped
/// sampling clock (a watched input's field holds its kept value).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampledInputs {
    placed: Vec<crate::timer::Placed>,
    waiting: Vec<usize>,
}

impl SampledInputs {
    /// The sampling entries `placed` (entry, instant, edge, latch), in entry order, and the inputs `waiting` for a
    /// stopped clock.
    pub(crate) fn of((placed, waiting): (Vec<crate::timer::Placed>, &[usize])) -> Self {
        Self {
            placed,
            waiting: waiting.to_vec(),
        }
    }

    /// The placed sampling entries (entry, instant, edge on the sampling clock, latch), in entry order.
    pub(crate) fn placed(&self) -> impl Iterator<Item = crate::timer::Placed> + '_ {
        self.placed.iter().copied()
    }

    /// The inputs that wait for a stopped sampling clock, in the order they asked.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = usize> + '_ {
        self.waiting.iter().copied()
    }

    /// Whether no sampling is in flight.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.placed.is_empty() && self.waiting.is_empty()
    }
}

/// What the memo of a register's view that returns an anchored counter gives the register image
/// ([`Instance::formula_green`]).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GreenFormula {
    /// The memo is direct: no formula until the route that asked flips.
    Direct,
    /// No formula now: the memo is red or not settled, the register has no formula slot, or the counter's clock
    /// has edges at fractional picoseconds.
    NotYet,
    /// The counter's formula record (`sim_types::image::formula_value`), which the image computes until a cell the
    /// memo read changes.
    Formula(sim_types::image::FormulaRecord),
}

/// What the memo of a register's view gives the register image ([`Instance::view_green`]).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GreenView {
    /// The memo is direct: no view until the route that asked flips.
    Direct,
    /// No view now: the memo is red, not settled, or gives no value.
    NotYet,
    /// The memo's green value, which the image serves until `expiry`, if it has one, or until a cell it read
    /// changes.
    View {
        /// The register's value.
        value: u32,
        /// The memo's expiry.
        expiry: Option<Instant>,
    },
}

/// The resolved route of an access key to a register of a window (mmio.md "The routed path").
///
/// The access's offset in the
/// window, its register access as the window's register-policy layer decodes it ([`crate::PolicyLayer::route`]: only
/// where the layer is transparent). Fixed once the owner is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteAccess {
    /// The offset in the window.
    pub offset: u32,
    /// The decoded register access.
    pub at: Access,
}

/// The functions of an instance as the slot of a path element ([`FrontElement`]): the element's model, and its
/// handlers.
impl<H: Host> dyn Instance<H> {
    /// The model of path element `E`, if the instance holds it.
    #[must_use]
    pub fn element<E: FrontElement>(&self) -> Option<&E::Model> {
        let typed: Option<&InstanceOf<E::Model>> = (self as &dyn Any).downcast_ref();
        typed.map(InstanceOf::model)
    }

    /// Runs `handler` on the model of path element `E` at [`Env::now`] as a handler of its slot that may master the
    /// bus (memory-access.md "Concepts"), lent the bus as a core call is (`InstanceOf::lend`), if the instance
    /// holds it.
    pub fn handle_element<E: FrontElement>(
        &mut self,
        handler: &mut ElementHandler<'_, E::Model>,
        env: &mut Env<'_, H::Bus<'_>>,
    ) {
        let typed: Option<&mut InstanceOf<E::Model>> = (self as &mut dyn Any).downcast_mut();
        if let Some(typed) = typed {
            typed.lend(env, |model, _, bus| handler(model, Some(bus)));
        }
    }

    /// Runs `step`, a middleware step of a chain (`crate::walk`), on the model `M` of this slot, a middleware's
    /// slot the build resolved the step's part to: as a handler of the slot ([`InstanceOf::step`]).
    ///
    /// # Panics
    /// If the instance does not hold `M`.
    pub fn step<M: ModelDef>(
        &mut self,
        step: &mut dyn FnMut(&mut dyn Any, &mut Effects<'_>),
        env: &mut Env<'_, H::Bus<'_>>,
    ) {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-handle-model the build resolves each middleware step's part to \
                      the slot of its middleware's model"
        )]
        let typed: &mut InstanceOf<M> = (self as &mut dyn Any)
            .downcast_mut()
            .expect("a step of another model");
        typed.step(step, env);
    }
}

/// The typed functions of an instance of a `#[model]` model (`M: ModelDef`): the wire deliveries into its inputs.
/// Those taking a port of `M` panic for another model: the build resolves each port's end to the slot of its
/// part's model.
impl<H: Host> dyn Instance<H> {
    /// The typed instance of a port's `#[model]` model, to change it.
    fn model_of<M: ModelDef>(&mut self) -> &mut InstanceOf<M> {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-handle-model the build resolves each port's end to the slot of \
                      its part's model"
        )]
        (self as &mut dyn Any)
            .downcast_mut()
            .expect("a port of another model")
    }

    /// The typed instance of a port's `#[model]` model, to read it.
    fn model_ref<M: ModelDef>(&self) -> &InstanceOf<M> {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: slot-handle-model the build resolves each port's end to the slot of \
                      its part's model"
        )]
        (self as &dyn Any)
            .downcast_ref()
            .expect("a port of another model")
    }

    /// The value output `port` of a `#[model]` model delivered at its last commit (its first evaluation before
    /// one): what a wire hands its receivers after the commit, and what a receiver joins at the build. `None` for an
    /// output nothing consumes.
    ///
    /// # Panics
    /// If the instance does not hold `M`.
    #[must_use]
    pub fn output_value<M: ModelDef, V: OutputItem>(&self, port: ModelOutput<M, V>) -> Option<&V> {
        self.model_ref::<M>().output(port)
    }

    /// The stream output `port` of a `#[model]` model, which a wire hands its receivers after the commit
    /// (`store_stream`).
    ///
    /// # Panics
    /// If the instance does not hold `M`.
    #[must_use]
    pub fn stream_output<M: ModelDef, T>(&self, port: ModelStreamOutput<M, T>) -> &Stream<T> {
        port.of(self.model_ref::<M>().model())
    }

    /// A delivery of a commit at `now` (instants.md): input `port` of a `#[model]` model takes `value` (a sampled
    /// port keeps it for its sampling, a polled port takes it in its field), no handler runs; the cache entries
    /// that read the input go to `flips`. What it did: the owner books the instance's timer after a sampling, and
    /// touches it after a changed field.
    ///
    /// # Panics
    /// If the instance does not hold `M`.
    pub fn store_input<M: ModelDef, V: InputValue>(
        &mut self,
        port: ModelInput<M, V>,
        (value, now): (V, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        self.model_of::<M>().store(port, (value, now), flips)
    }

    /// Input `port` of a `#[model]` model joins its source's value `value` at [`Env::now`] (the build, a reset;
    /// ports.md "Joining"), with no reaction; the join is a handler.
    ///
    /// # Panics
    /// If the instance does not hold `M`.
    pub fn join_input<M: ModelDef, V: InputValue>(
        &mut self,
        port: ModelInput<M, V>,
        value: V,
        env: &mut Env<'_, H::Bus<'_>>,
    ) {
        self.model_of::<M>().join(port, value, env);
    }

    /// A delivery of a commit at `now`: stream input `port` of a `#[model]` model takes the items its source
    /// `stream` holds (ports.md "Delivery"), no handler runs; as `store_input`.
    ///
    /// # Panics
    /// If the instance does not hold `M`.
    pub fn store_stream<M: ModelDef, T: StreamItem>(
        &mut self,
        port: ModelStream<M, T>,
        (stream, now): (&Stream<T>, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        self.model_of::<M>()
            .store_items(port, (Items::Lent(stream), now), flips)
    }

    /// Stream input `port` of a `#[model]` model joins its source `stream` at [`Env::now`] (the build, a reset):
    /// it counts the items and delivers none; the join is a handler.
    ///
    /// # Panics
    /// If the instance does not hold `M`.
    pub fn join_stream<M: ModelDef, T: StreamItem>(
        &mut self,
        port: ModelStream<M, T>,
        stream: &Stream<T>,
        env: &mut Env<'_, H::Bus<'_>>,
    ) {
        self.model_of::<M>()
            .join_items(port, Items::Lent(stream), env);
    }
}

#[cfg(test)]
#[path = "slot_tests.rs"]
mod tests;
