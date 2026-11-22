//! The delivery of a wire between `#[model]` parts (ports.md "Wiring"): the typed step a `.to` makes from the
//! two handles' ends, and what the machine calls on it.
//!
//! ```text
//!  OutputHandle<D, V> ── V::Source<D::Model> ───┐
//!                                               ├─► Wire<V, D::Model, R::Model> ──► the machine's net
//!  InputHandle<R, V> ── V::Receiver<R::Model> ──┘    (a WireStep)
//!
//!  commit of the source ──► the machine lends the receiver, the source beside it ──► WireStep::store
//!                             └─► WireValue::read (the source's instance) ──► WireValue::store (the receiver's)
//! ```
//!
//! A wire's step is typed by its value type and both models, so a delivery makes one `dyn` call, the step's,
//! and the downcast of each instance from its slot; the reads and stores of its ends are
//! monomorphized into it. The step is built where both handles meet (`.to`) and needs no type of the machine: the
//! machine lends the receiving instance and hands the source's beside it, as `&dyn Any`. The value is read in place
//! from the source's output (a stream's items included), so a delivery copies nothing but what the receiver keeps.
//! A wire to its own source has one instance at both ends, lent: a value copies out of it before it goes in, and the
//! receiver takes a stream's items in place from the model's own output, in the one borrow of the model
//! ([`WireValue::store_own`]).

use std::any::Any;
use std::fmt;
use std::marker::PhantomData;

use sim_types::{Instant, Level};

use crate::instance::{
    InstanceOf, Items, ModelInput, ModelOutput, ModelStream, ModelStreamOutput, StreamItem,
};
use crate::model::{InputValue, ModelDef, Stream};
use crate::{
    Anchored, Clock, Covered, Delivered, EntryReaders, EntrySink, Env, HandlerEffects,
    RegisterHost, Resolved, SlotId,
};

/// The typed end of an output of value type `Self` in a `#[model]` model, which its handle carries: a value
/// output of a value ([`InputValue`]), or a stream output of a [`Stream`].
#[doc(hidden)]
pub trait OutputEnd: 'static {
    /// The source end in a model `M`: its output.
    type Source<M: ModelDef>: Copy + Send + 'static;

    /// The source's numbers: a value output's position in its model's table of value outputs and its element index,
    /// a stream output's position in the table of streams and its element index, or a clock output's flat output
    /// port and 0.
    fn source_numbers<M: ModelDef>(from: &Self::Source<M>) -> (usize, usize);
}

/// The typed end of an input of value type `Self` in a `#[model]` model, which its handle carries: an input of a
/// value ([`InputValue`]), a stream input of a [`Stream`], or a polled clock input (`Polled<Clock>`) of a
/// [`Clock`], which a clock output drives on a clock net.
#[doc(hidden)]
pub trait InputEnd: 'static {
    /// The receiving end in a model `M`: its input.
    type Receiver<M: ModelDef>: Copy + Send + 'static;

    /// The receiver's position among its model's inputs, and its element index.
    fn receiver_numbers<M: ModelDef>(to: &Self::Receiver<M>) -> (usize, usize);
}

/// A value type a wire between `#[model]` parts carries from its source end to its receiving end.
#[doc(hidden)]
pub trait WireValue: OutputEnd + InputEnd + Clone {
    /// The source's flat output port (value ports, then streams).
    fn port<M: ModelDef>(from: &Self::Source<M>) -> usize;

    /// The value the source's last commit delivered (its first evaluation before one), read in its instance.
    fn read<'a, M: ModelDef>(from: &Self::Source<M>, instance: &'a dyn Any) -> &'a Self;

    /// The value the source's last evaluation gave, read in its instance (a join at the start).
    fn read_current<'a, M: ModelDef>(from: &Self::Source<M>, instance: &'a dyn Any) -> &'a Self;

    /// The receiver's instance learns the cell of a polled input `to` at `now`.
    fn note<M: ModelDef>(_to: &Self::Receiver<M>, _instance: &mut dyn Any, _now: Instant) {}

    /// A delivery of a commit at `now` into the receiver's instance (`InstanceOf::store`).
    fn store<M: ModelDef>(
        to: &Self::Receiver<M>,
        instance: &mut dyn Any,
        at: (&Self, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered;

    /// The receiver joins `value` as a handler (`InstanceOf::join`).
    fn join<M: ModelDef>(
        to: &Self::Receiver<M>,
        instance: &mut dyn Any,
        value: &Self,
        env: &mut Env<'_, Lent<'_>>,
    );

    /// [`WireValue::store`] of a wire to its own source (`from` in model `S`, which is the receiver's `R`): the value
    /// goes from the source's output to the receiver's input inside the one instance, without a copy of a stream.
    fn store_own<S: ModelDef, R: ModelDef>(
        ends: (&Self::Source<S>, &Self::Receiver<R>),
        instance: &mut dyn Any,
        now: Instant,
        flips: &mut dyn EntrySink,
    ) -> Delivered;

    /// [`WireValue::join`] of a wire to its own source, as [`WireValue::store_own`].
    fn join_own<S: ModelDef, R: ModelDef>(
        ends: (&Self::Source<S>, &Self::Receiver<R>),
        instance: &mut dyn Any,
        env: &mut Env<'_, Lent<'_>>,
    );
}

/// The value ports of model `M` before output `output`, then the port `index` of it: the flat port.
fn flat<M: ModelDef>(output: u16, index: usize) -> usize {
    before(M::PORTS.outputs.iter().map(|def| def.count), output) + index
}

/// The input ports of model `M` before input `input`, then the port `index` of it: the flat input port.
fn flat_input<M: ModelDef>(input: u16, index: usize) -> usize {
    before(M::PORTS.inputs.iter().map(|def| def.count), input) + index
}

/// The ports of the first `n` entries, by their port counts `counts`.
fn before(counts: impl Iterator<Item = usize>, n: u16) -> usize {
    counts.take(usize::from(n)).sum()
}

impl<V: InputValue> OutputEnd for V {
    type Source<M: ModelDef> = ModelOutput<M, V>;

    fn source_numbers<M: ModelDef>(from: &ModelOutput<M, V>) -> (usize, usize) {
        (usize::from(from.output), from.index)
    }
}

impl<V: InputValue> InputEnd for V {
    type Receiver<M: ModelDef> = ModelInput<M, V>;

    fn receiver_numbers<M: ModelDef>(to: &ModelInput<M, V>) -> (usize, usize) {
        (usize::from(to.input), to.index)
    }
}

impl<V: InputValue> WireValue for V {
    fn port<M: ModelDef>(from: &ModelOutput<M, V>) -> usize {
        flat::<M>(from.output, from.index)
    }

    fn read<'a, M: ModelDef>(from: &ModelOutput<M, V>, instance: &'a dyn Any) -> &'a V {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: committed-output (a wire hands an output after the commit that \
                      delivered it)"
        )]
        of::<M>(instance)
            .output(*from)
            .expect("a committed output's value")
    }

    fn read_current<'a, M: ModelDef>(from: &ModelOutput<M, V>, instance: &'a dyn Any) -> &'a V {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: committed-output (a join follows the source's first evaluation)"
        )]
        of::<M>(instance)
            .current_output(*from)
            .expect("an evaluated output's value")
    }

    fn note<M: ModelDef>(to: &ModelInput<M, V>, instance: &mut dyn Any, now: Instant) {
        of_mut::<M>(instance).note_input(*to, now);
    }

    fn store<M: ModelDef>(
        to: &ModelInput<M, V>,
        instance: &mut dyn Any,
        (value, now): (&V, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        of_mut::<M>(instance).store(*to, (*value, now), flips)
    }

    fn join<M: ModelDef>(
        to: &ModelInput<M, V>,
        instance: &mut dyn Any,
        value: &V,
        env: &mut Env<'_, Lent<'_>>,
    ) {
        of_mut::<M>(instance).join(*to, *value, env);
    }

    /// A value copies out of the instance before it goes in.
    fn store_own<S: ModelDef, R: ModelDef>(
        (from, to): (&ModelOutput<S, V>, &ModelInput<R, V>),
        instance: &mut dyn Any,
        now: Instant,
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        let value = *Self::read::<S>(from, instance);
        Self::store::<R>(to, instance, (&value, now), flips)
    }

    fn join_own<S: ModelDef, R: ModelDef>(
        (from, to): (&ModelOutput<S, V>, &ModelInput<R, V>),
        instance: &mut dyn Any,
        env: &mut Env<'_, Lent<'_>>,
    ) {
        let value = *Self::read_current::<S>(from, instance);
        Self::join::<R>(to, instance, &value, env);
    }
}

impl<T: StreamItem> OutputEnd for Stream<T> {
    type Source<M: ModelDef> = ModelStreamOutput<M, T>;

    fn source_numbers<M: ModelDef>(from: &ModelStreamOutput<M, T>) -> (usize, usize) {
        (usize::from(from.stream), from.index)
    }
}

impl<T: StreamItem> InputEnd for Stream<T> {
    type Receiver<M: ModelDef> = ModelStream<M, T>;

    fn receiver_numbers<M: ModelDef>(to: &ModelStream<M, T>) -> (usize, usize) {
        (usize::from(to.input), 0)
    }
}

/// A stream's port comes after every value port of its model and the ports of the streams before it.
impl<T: StreamItem> WireValue for Stream<T> {
    fn port<M: ModelDef>(from: &ModelStreamOutput<M, T>) -> usize {
        from.flat()
    }

    fn read<'a, M: ModelDef>(from: &ModelStreamOutput<M, T>, instance: &'a dyn Any) -> &'a Self {
        from.of(of::<M>(instance).model())
    }

    fn read_current<'a, M: ModelDef>(
        from: &ModelStreamOutput<M, T>,
        instance: &'a dyn Any,
    ) -> &'a Self {
        Self::read::<M>(from, instance)
    }

    fn store<M: ModelDef>(
        to: &ModelStream<M, T>,
        instance: &mut dyn Any,
        at: (&Self, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        let (stream, now) = at;
        of_mut::<M>(instance).store_items(*to, (Items::Lent(stream), now), flips)
    }

    fn join<M: ModelDef>(
        to: &ModelStream<M, T>,
        instance: &mut dyn Any,
        stream: &Self,
        env: &mut Env<'_, Lent<'_>>,
    ) {
        of_mut::<M>(instance).join_items(*to, Items::Lent(stream), env);
    }

    /// The input takes the items of the instance's own stream in place, where the model holds them
    /// ([`Items::Own`]).
    fn store_own<S: ModelDef, R: ModelDef>(
        (from, to): (&ModelStreamOutput<S, T>, &ModelStream<R, T>),
        instance: &mut dyn Any,
        now: Instant,
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        let from = Items::Own(own::<S, R, T>(*from));
        of_mut::<R>(instance).store_items(*to, (from, now), flips)
    }

    fn join_own<S: ModelDef, R: ModelDef>(
        (from, to): (&ModelStreamOutput<S, T>, &ModelStream<R, T>),
        instance: &mut dyn Any,
        env: &mut Env<'_, Lent<'_>>,
    ) {
        let from = Items::Own(own::<S, R, T>(*from));
        of_mut::<R>(instance).join_items(*to, from, env);
    }
}

/// A polled clock input holds its source's anchored clock (`Pollable`).
impl InputEnd for Clock {
    type Receiver<M: ModelDef> = ModelInput<M, Anchored<Clock>>;

    fn receiver_numbers<M: ModelDef>(to: &ModelInput<M, Anchored<Clock>>) -> (usize, usize) {
        (usize::from(to.input), to.index)
    }
}

/// A clock output of a `#[model]` model `M`: the clock net it drives starts at its flat output port (the value ports,
/// the streams, then the clock outputs: `ModelDef::CLOCK_OUTPUTS`), which the producer hands its committed clock at
/// the commit of clocks (generated code only).
#[doc(hidden)]
pub struct ModelClockOutput<M> {
    port: usize,
    _model: PhantomData<fn() -> M>,
}

impl<M> ModelClockOutput<M> {
    /// The clock output at flat output port `port`.
    #[must_use]
    pub const fn new(port: usize) -> Self {
        Self {
            port,
            _model: PhantomData,
        }
    }

    /// Its flat output port.
    #[must_use]
    pub const fn port(&self) -> usize {
        self.port
    }
}

impl<M> Clone for ModelClockOutput<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for ModelClockOutput<M> {}

impl<M> fmt::Debug for ModelClockOutput<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelClockOutput")
            .field("port", &self.port)
            .finish()
    }
}

/// A clock output's end is its clock net's source.
impl OutputEnd for Clock {
    type Source<M: ModelDef> = ModelClockOutput<M>;

    fn source_numbers<M: ModelDef>(from: &ModelClockOutput<M>) -> (usize, usize) {
        (from.port, 0)
    }
}

/// The delivery of a clock net into a `#[model]` part's polled clock input (`Polled<Clock>`): what the machine calls
/// at the commit of clocks on the receiving instance it lends.
#[doc(hidden)]
pub trait ClockStep: Send + fmt::Debug {
    /// The receiver's flat input port.
    fn port(&self) -> usize;

    /// The input takes `clock` at `now` as a delivery of the commit of clocks: no handler runs, and the store hands
    /// its flips to `flips`. What the store did.
    fn store(
        &self,
        to: &mut dyn Any,
        at: (Anchored<Clock>, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered;

    /// The input joins `clock` as a handler (the start, a reset; ports.md "Joining").
    fn join(&self, to: &mut dyn Any, clock: Anchored<Clock>, env: &mut Env<'_, Lent<'_>>);
}

/// A clock net's delivery into the polled clock input `.0` of model `R`.
pub(super) struct ClockWire<R: ModelDef>(pub(super) ModelInput<R, Anchored<Clock>>);

impl<R: ModelDef> fmt::Debug for ClockWire<R> {
    /// The receiver's port; the end is generated code.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClockWire")
            .field("port", &self.port())
            .finish_non_exhaustive()
    }
}

impl<R: ModelDef> ClockStep for ClockWire<R> {
    fn port(&self) -> usize {
        flat_input::<R>(self.0.input, self.0.index)
    }

    fn store(
        &self,
        to: &mut dyn Any,
        at: (Anchored<Clock>, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        of_mut::<R>(to).store(self.0, at, flips)
    }

    fn join(&self, to: &mut dyn Any, clock: Anchored<Clock>, env: &mut Env<'_, Lent<'_>>) {
        of_mut::<R>(to).join(self.0, clock, env);
    }
}

/// A pin party's drive, the output half of its pin pair: what the machine reads in the party's instance after its
/// commit and hands the pin's wire (a drive of type `K`).
#[doc(hidden)]
pub trait DriveStep<K>: Send {
    /// The drive output's flat port.
    fn port(&self) -> usize;

    /// The drive the party's last commit delivered (its first evaluation before one), read in its instance.
    fn drive<'a>(&self, from: &'a dyn Any) -> &'a K;

    /// The drive the party's last evaluation gave (a join at the start).
    fn current<'a>(&self, from: &'a dyn Any) -> &'a K;

    /// The drives of a lazy pin (ports.md "Guarantees") over `span` (from its last resolution to now: the drive at
    /// its start and at each change in it) into `out`, evaluated in its instance `to` if the drive's memo is red (a
    /// cell it read changed, or its next change came); whether it was (else the pin's last resolution holds).
    fn walk_stale(&self, to: &mut dyn Any, span: (Instant, Instant), out: &mut Vec<K>) -> bool;

    /// The drives over `span` into `out` as for [`DriveStep::walk_stale`], evaluated in instance `from` apart from
    /// its memos: a host's read, which changes nothing.
    fn peek(&self, from: &dyn Any, span: (Instant, Instant), out: &mut Vec<K>);
}

/// The drive output `.0` of model `M`.
pub(super) struct DriveWire<M: ModelDef, K>(pub(super) ModelOutput<M, K>);

impl<M: ModelDef, K: crate::model::OutputItem> DriveStep<K> for DriveWire<M, K> {
    fn port(&self) -> usize {
        flat::<M>(self.0.output, self.0.index)
    }

    fn drive<'a>(&self, from: &'a dyn Any) -> &'a K {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: committed-output (a pin's wire reads a drive after the commit that \
                      delivered it, or its first evaluation at the start)"
        )]
        of::<M>(from)
            .output(self.0)
            .expect("a committed output's value")
    }

    fn current<'a>(&self, from: &'a dyn Any) -> &'a K {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: committed-output (a join follows the drive's first evaluation)"
        )]
        of::<M>(from)
            .current_output(self.0)
            .expect("an evaluated output's value")
    }

    fn walk_stale(&self, to: &mut dyn Any, span: (Instant, Instant), out: &mut Vec<K>) -> bool {
        of_mut::<M>(to).walk_stale(self.0, (span, out))
    }

    fn peek(&self, from: &dyn Any, span: (Instant, Instant), out: &mut Vec<K>) {
        of::<M>(from).peek_output(self.0, (span, out));
    }
}

/// The delivery of a pin's wire into a level input of a `#[model]` part: a party's input half, or an observer's
/// plain level input (ports.md "The pin pair"); what the machine calls on the receiving instance it lends.
#[doc(hidden)]
pub trait LevelStep: Send + fmt::Debug {
    /// The input's flat port.
    fn port(&self) -> usize;

    /// The input's path in its part: its field's name, with the element index in a group (`pin[3]`).
    fn path(&self) -> String;

    /// The input takes the wire's resolution at `now` as a delivery of the commit: its level, and a party's input
    /// half also the resolution itself. No handler runs. What the store did.
    fn store(
        &self,
        to: &mut dyn Any,
        at: (Resolved, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered;

    /// The input joins the wire's resolution `resolved` as a handler (the start; ports.md "Joining").
    fn join(&self, to: &mut dyn Any, resolved: Resolved, env: &mut Env<'_, Lent<'_>>);

    /// The receiver learns the cell of a polled level input before the start's joins.
    fn note(&self, to: &mut dyn Any, now: Instant);

    /// The wire's last resolution as the input keeps it, read in its instance `from`: a party's input half's cell
    /// ([`Pin::resolved`](crate::Pin::resolved)), which a pin in no net resolves its own drive after
    /// (ports.md "Guarantees"); a floating one for an observer's plain level input, which keeps none.
    fn resolved(&self, from: &dyn Any) -> Resolved;

    /// Whether the input is polled: a pin in no net whose input half is polled and that has no tap is lazy, it
    /// resolves only when something reads it (ports.md "Guarantees").
    fn polled(&self) -> bool;

    /// The pin pair of this input half and the drive output `drive` (its flat port) in instance `to` resolves as
    /// `laziness` says from `now` on (ports.md "Guarantees"): its drive is consumed only while it's eager.
    fn set_lazy(&self, to: &mut dyn Any, drive: usize, laziness: Laziness, now: Instant);
}

/// When a lone pin resolves: at each change of its drive, or only when something reads it (ports.md "Guarantees").
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Laziness {
    /// The pin resolves at each change of its drive, which its part consumes.
    Eager,
    /// The pin resolves only at a read of its level, a tap added to it, the start, and a reset of its model; its
    /// drive isn't consumed.
    Lazy,
}

/// The level input `.0` of model `R`.
pub(super) struct LevelWire<R: ModelDef>(pub(super) ModelInput<R, Level>);

impl<R: ModelDef> fmt::Debug for LevelWire<R> {
    /// The input's port; the end is generated code.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LevelWire")
            .field("port", &self.port())
            .finish_non_exhaustive()
    }
}

impl<R: ModelDef> LevelStep for LevelWire<R> {
    fn port(&self) -> usize {
        flat_input::<R>(self.0.input, self.0.index)
    }

    fn path(&self) -> String {
        let def = &R::PORTS.inputs[usize::from(self.0.input)];
        if def.count > 1 {
            format!("{}[{}]", def.name, self.0.index)
        } else {
            def.name.to_owned()
        }
    }

    fn store(
        &self,
        to: &mut dyn Any,
        at: (Resolved, Instant),
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        of_mut::<R>(to).store_pin(self.0, at, flips)
    }

    fn join(&self, to: &mut dyn Any, resolved: Resolved, env: &mut Env<'_, Lent<'_>>) {
        of_mut::<R>(to).join_pin(self.0, resolved, env);
    }

    fn note(&self, to: &mut dyn Any, now: Instant) {
        of_mut::<R>(to).note_input(self.0, now);
    }

    fn resolved(&self, from: &dyn Any) -> Resolved {
        of::<R>(from).pin_level(self.0).unwrap_or_default()
    }

    fn polled(&self) -> bool {
        matches!(self.0.field, crate::instance::InputField::Polled(_))
    }

    fn set_lazy(&self, to: &mut dyn Any, drive: usize, laziness: Laziness, now: Instant) {
        of_mut::<R>(to).set_lazy((drive, self.0), laziness, now);
    }
}

/// The two instances of a delivery: the source's (`None` for a wire to its own source) and the receiver's.
#[doc(hidden)]
pub type WireEnds<'a, 'b> = (Option<&'a dyn Any>, &'b mut dyn Any);

/// A wire's delivery step: what the machine calls after its source's commit, on the instances it lends.
#[doc(hidden)]
pub trait WireStep: Send + fmt::Debug {
    /// The source's port the step delivers: its flat output port (value ports, then streams).
    fn port(&self) -> usize;

    /// The receiver learns the cell of the wire's polled input, before the start's joins read it.
    fn note(&self, _to: &mut dyn Any, _now: Instant) {}

    /// Hands the source's committed value to the receiver at `now` as a delivery of a commit: no handler runs, and
    /// the store hands its flips to `flips`. What the store did: the machine books it.
    fn store(&self, ends: WireEnds<'_, '_>, now: Instant, flips: &mut dyn EntrySink) -> Delivered;

    /// The receiver joins the source's value as a handler (the build, a reset; ports.md "Joining").
    fn join(&self, ends: WireEnds<'_, '_>, env: &mut Env<'_, Lent<'_>>);
}

/// The typed instance of model `M` in `instance`.
fn of<M: ModelDef>(instance: &dyn Any) -> &InstanceOf<M> {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-handle-model the build resolves each wire's ends to the slots of \
                  their parts' models"
    )]
    instance
        .downcast_ref()
        .expect("a wire end of another model")
}

/// The typed instance of model `M` in `instance`, to deliver into it.
fn of_mut<M: ModelDef>(instance: &mut dyn Any) -> &mut InstanceOf<M> {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-handle-model the build resolves each wire's ends to the slots of \
                  their parts' models"
    )]
    instance
        .downcast_mut()
        .expect("a wire end of another model")
}

/// A wire of values `V` from an output of model `S` to an input of model `R`.
pub(super) struct Wire<V: WireValue, S: ModelDef, R: ModelDef> {
    from: V::Source<S>,
    to: V::Receiver<R>,
    _models: PhantomData<fn() -> (S, R)>,
}

impl<V: WireValue, S: ModelDef, R: ModelDef> Wire<V, S, R> {
    pub(super) const fn new(from: V::Source<S>, to: V::Receiver<R>) -> Self {
        Self {
            from,
            to,
            _models: PhantomData,
        }
    }
}

impl<V: WireValue, S: ModelDef, R: ModelDef> fmt::Debug for Wire<V, S, R> {
    /// The source's port; the ends are generated code.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Wire")
            .field("port", &V::port(&self.from))
            .finish_non_exhaustive()
    }
}

impl<V: WireValue, S: ModelDef, R: ModelDef> WireStep for Wire<V, S, R> {
    fn port(&self) -> usize {
        V::port(&self.from)
    }

    fn note(&self, to: &mut dyn Any, now: Instant) {
        V::note::<R>(&self.to, to, now);
    }

    fn store(
        &self,
        (from, to): WireEnds<'_, '_>,
        now: Instant,
        flips: &mut dyn EntrySink,
    ) -> Delivered {
        match from {
            Some(from) => V::store::<R>(&self.to, to, (V::read::<S>(&self.from, from), now), flips),
            None => V::store_own::<S, R>((&self.from, &self.to), to, now, flips),
        }
    }

    fn join(&self, (from, to): WireEnds<'_, '_>, env: &mut Env<'_, Lent<'_>>) {
        match from {
            Some(from) => V::join::<R>(&self.to, to, V::read_current::<S>(&self.from, from), env),
            None => V::join_own::<S, R>((&self.from, &self.to), to, env),
        }
    }
}

/// The source end `from` of a wire to its own source, typed by the receiver's model `R`, which is the source's `S`.
fn own<S: ModelDef, R: ModelDef, T: StreamItem>(
    from: ModelStreamOutput<S, T>,
) -> ModelStreamOutput<R, T> {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-handle-model the build resolves both ends of a wire to its own \
                  source to the slot of the one part's model"
    )]
    *(&from as &dyn Any)
        .downcast_ref()
        .expect("a wire to its own source of another model")
}

/// The register host the machine lends a join, behind its `dyn` (a join runs at build and at a reset only).
#[doc(hidden)]
pub struct Lent<'a>(pub &'a mut dyn RegisterHost);

impl fmt::Debug for Lent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Lent")
    }
}

impl EntrySink for Lent<'_> {
    fn flip(&mut self, entries: &EntryReaders) {
        self.0.flip(entries);
    }
}

impl RegisterHost for Lent<'_> {
    fn order(&mut self) -> &mut u64 {
        self.0.order()
    }

    fn defer(&mut self, covered: &[Covered], granted: &mut [bool]) {
        self.0.defer(covered, granted);
    }

    fn touch(&mut self, slot: SlotId, now: Instant) {
        self.0.touch(slot, now);
    }

    fn after(&mut self, slot: SlotId, effects: HandlerEffects) {
        self.0.after(slot, effects);
    }
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
