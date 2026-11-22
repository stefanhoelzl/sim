//! Descriptions at build time (machine-description.md "Concepts", "Describe").
//!
//! The state a part of a description shares with its port handles ([`PartState`]), and the part a `#[model]`
//! description gives the machine's build ([`DescribedPart`]). The build itself (the components, the flattening,
//! and the typed registration of a description) is `sim-machine`'s.
//!
//! A description lives in the crate of its model, which can't depend on `sim-machine`, so this state is here. It is
//! the one module of `sim-periph` with interior mutability (coding guidelines "Determinism
//! hygiene"): a part's handles record into the state the part shares with them, through `&self`. Model code never
//! reaches it, and nothing here runs after the machine is built.
#![expect(
    clippy::disallowed_types,
    reason = "the build-time state a description shares with its port handles; model code \
              never reaches it, nothing here runs after the build"
)]

use std::any::{Any, TypeId, type_name};
use std::cell::{Cell, Ref, RefCell};
use std::fmt;
use std::marker::PhantomData;
use std::rc::{Rc, Weak};

use serde::Serialize;
use serde::de::DeserializeOwned;

use sim_types::track;

use crate::access::MemorySystem;
use crate::instance::{ModelInput, ModelOutput, ModelStream, ModelStreamOutput, StreamItem};
use crate::middleware::MemoryAccessMiddlewareMut;
use crate::model::{Connector, Description, InputValue, ModelDef, PinDrive, PortIndex, Stream};
use crate::test_core::{Recorded, RecorderStep};
use crate::{Anchored, Clock, Level};

#[path = "describe/wire.rs"]
mod wire;
use wire::Wire;
pub use wire::{
    ClockStep, DriveStep, InputEnd, Laziness, Lent, LevelStep, ModelClockOutput, OutputEnd,
    WireEnds, WireStep, WireValue,
};
use wire::{ClockWire, DriveWire, LevelWire};

/// The identity of a part of a description as a plain value: unique in the process, so a part id is never handed out
/// again, and a handle that carries one names its part without holding it. A part id is only compared for equality:
/// its value depends on the tags drawn before it, so it has no order. The build records the slot of each part by
/// its id; a built machine finds the slot of a handle's part by it.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartId(u64);

impl PartId {
    /// An id no part had before, from the process-wide tag source (`track::fresh_tag`).
    fn fresh() -> Self {
        Self(track::fresh_tag())
    }
}

/// What a part of a description shares with its port handles: whether a composite has it and whether it was built.
///
/// A part's identity is its id ([`PartId`]): the build and the machine compare parts by it. The `Rc` only shares the
/// state among its owners, the part's description and its handles.
#[derive(Debug)]
pub struct PartState {
    id: PartId,
    claimed: Cell<bool>,
    built: Cell<bool>,
    /// The sources of the wires into the part, each with its description's type (held weakly, as a wire's end).
    sources: RefCell<Vec<Connected>>,
    wires: RefCell<Vec<WireRecord>>,
    /// The delivery step of each wire, in the order of [`PartState::wires`], until the build takes them.
    steps: RefCell<Vec<Delivery>>,
    /// How to record each output a typed handle was taken of, by its flat port (a harness records it).
    recorders: RefCell<Vec<(usize, Recorder)>>,
    /// The ends of each pin pair a typed handle was taken of, by its numbers (a harness puts a party of its test core
    /// on the wire of an unconnected one).
    pins: RefCell<Vec<((usize, usize), PinParty)>>,
    /// The ends of every pin element of the part's model, its description's list ([`Description::pin_ends`]),
    /// whether or not a handle was taken of it: the build takes them once and makes each a pin port.
    elements: RefCell<Vec<PinEnds>>,
    /// The joins of its pin pairs to a pin net or a host pin (`pin.to(&net)`), in the order its handles recorded
    /// them.
    joins: RefCell<Vec<PinJoin>>,
    /// The ends of each join, in the order of [`PartState::pin_joins`], until the build takes them.
    join_ends: RefCell<Vec<PinEnds>>,
}

/// A part another part is connected with: its state, held weakly, and its type.
type Connected = (Weak<PartState>, &'static str);

/// How a harness records an output of a part: the step that records it into the test core's history of a number.
struct Recorder(Box<dyn Fn(usize) -> RecorderStep>);

impl fmt::Debug for Recorder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Recorder")
    }
}

/// The ends of a pin pair on its wire, made for each build that asks.
struct PinParty(Box<dyn Fn() -> PinEnds>);

impl fmt::Debug for PinParty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PinParty")
    }
}

impl PartState {
    /// The state of a part that no composite has yet.
    #[doc(hidden)]
    #[must_use]
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            id: PartId::fresh(),
            claimed: Cell::default(),
            built: Cell::default(),
            sources: RefCell::default(),
            wires: RefCell::default(),
            steps: RefCell::default(),
            recorders: RefCell::default(),
            pins: RefCell::default(),
            elements: RefCell::default(),
            joins: RefCell::default(),
            join_ends: RefCell::default(),
        })
    }

    /// The part's id: the build records its slot by it.
    #[doc(hidden)]
    #[must_use]
    pub const fn id(&self) -> PartId {
        self.id
    }

    /// Whether a composite of the description being built has the part.
    #[doc(hidden)]
    #[must_use]
    pub fn claimed(&self) -> bool {
        self.claimed.get()
    }

    /// A composite of the description being built takes the part; whether one had it before.
    #[doc(hidden)]
    pub fn claim(&self) -> bool {
        self.claimed.replace(true)
    }

    /// Whether the part was built: a description builds once.
    #[doc(hidden)]
    #[must_use]
    pub fn built(&self) -> bool {
        self.built.get()
    }

    /// The part counts as built.
    #[doc(hidden)]
    pub fn set_built(&self) {
        self.built.set(true);
    }

    /// The type of the first part that the part is connected with as the receiver of its wire, and that no composite
    /// of the description being built has: the build reports it as unreachable (machine-description.md "Describe").
    /// The build checks the wires from the part at their own records ([`PartState::wires`]).
    #[doc(hidden)]
    #[must_use]
    pub fn outside(&self) -> Option<&'static str> {
        let sources = self.sources.borrow();
        let unclaimed = sources
            .iter()
            .find(|(peer, _)| !peer.upgrade().is_some_and(|p| p.claimed()));
        unclaimed.map(|(_, kind)| *kind)
    }

    /// The wires from the part's outputs, in the order its handles recorded them.
    #[doc(hidden)]
    #[must_use]
    pub fn wires(&self) -> Ref<'_, [WireRecord]> {
        Ref::map(self.wires.borrow(), Vec::as_slice)
    }

    /// The delivery steps of the wires, in the order of [`PartState::wires`], once: the build checks the wires first
    /// and then moves the steps into the machine. Empty after the first take; the records stay.
    #[doc(hidden)]
    #[must_use]
    pub fn take_steps(&self) -> Vec<Delivery> {
        self.steps.take()
    }

    fn record(&self, wire: WireRecord, step: Delivery) {
        self.wires.borrow_mut().push(wire);
        self.steps.borrow_mut().push(step);
    }

    /// The output at flat port `port` can be recorded with `make` (a typed handle of it was taken); the first
    /// handle of a port gives it.
    fn recordable(&self, port: usize, make: impl Fn(usize) -> RecorderStep + 'static) {
        let mut recorders = self.recorders.borrow_mut();
        if recorders.iter().all(|(p, _)| *p != port) {
            recorders.push((port, Recorder(Box::new(make))));
        }
    }

    /// The recorders of the unconnected outputs a typed handle was taken of (no wire of the part delivers them), in
    /// the order of their first handle: each output's flat port and the step that records it into the test core's
    /// history of a number, counted from `first`.
    #[doc(hidden)]
    #[must_use]
    pub fn recorders(&self, first: usize) -> Vec<(usize, RecorderStep)> {
        let delivered = |step: &Delivery| match step {
            Delivery::Value(step) => Some(step.port()),
            Delivery::Clock(port, _) => Some(*port),
            Delivery::Pin(..) => None,
        };
        let connected: Vec<usize> = self.steps.borrow().iter().filter_map(delivered).collect();
        let recorders = self.recorders.borrow();
        let open = recorders
            .iter()
            .filter(|(port, _)| !connected.contains(port));
        let numbered = open.zip(first..);
        numbered
            .map(|((port, make), n)| (*port, (make.0)(n)))
            .collect()
    }

    /// The pin pair `numbers` (its input half's position and element index) has the ends `make` gives (a typed handle
    /// of it was taken); the first handle of a pin gives them.
    fn pin(&self, numbers: (usize, usize), make: impl Fn() -> PinEnds + 'static) {
        let mut pins = self.pins.borrow_mut();
        if pins.iter().all(|(n, _)| *n != numbers) {
            pins.push((numbers, PinParty(Box::new(make))));
        }
    }

    /// The pin pair of `join` joins its net (a pin net or a host pin of `sim-machine`): the build adds the pin to that
    /// net.
    fn join_pin(&self, join: PinJoin, ends: PinEnds) {
        self.joins.borrow_mut().push(join);
        self.join_ends.borrow_mut().push(ends);
    }

    /// The joins of the part's pin pairs to a net, in the order its handles recorded them.
    #[doc(hidden)]
    #[must_use]
    pub fn pin_joins(&self) -> Ref<'_, [PinJoin]> {
        Ref::map(self.joins.borrow(), Vec::as_slice)
    }

    /// The ends of the joins, in the order of [`PartState::pin_joins`], once: the build checks the joins first and
    /// then moves the ends into the machine. Empty after the first take; the joins stay.
    #[doc(hidden)]
    #[must_use]
    pub fn take_pin_ends(&self) -> Vec<PinEnds> {
        self.join_ends.take()
    }

    /// The unconnected pin pairs a typed handle was taken of (no wire of the part joins them, and they join no net),
    /// in the order of their first handle: each pin's numbers (its input half's position and element index) and its
    /// ends on a wire.
    #[doc(hidden)]
    #[must_use]
    pub fn open_pins(&self) -> Vec<((usize, usize), PinEnds)> {
        let (wires, joins) = (self.wires(), self.pin_joins());
        let joined = |numbers: &(usize, usize)| {
            (wires.iter()).any(|w| w.kind == WireKind::Pin && w.from == *numbers)
                || joins.iter().any(|j| j.pin == *numbers)
        };
        let pins = self.pins.borrow();
        let open = pins.iter().filter(|(numbers, _)| !joined(numbers));
        open.map(|(numbers, make)| (*numbers, (make.0)())).collect()
    }

    /// The ends of every pin element of the part's model, once ([`Description::pin_ends`]): the build makes each one
    /// a pin port, which resolves its own drive while no net joins it (ports.md "Guarantees"). Empty for a part of a
    /// hand-written description, and after the first take.
    #[doc(hidden)]
    #[must_use]
    pub fn take_pin_elements(&self) -> Vec<PinEnds> {
        self.elements.take()
    }
}

/// The part a description of a `#[model]` model gives the machine's build: its shared state and the model it
/// creates, which the build moves into the part's instance.
#[doc(hidden)]
pub struct DescribedPart<D: Description> {
    state: Rc<PartState>,
    model: RefCell<Option<D::Model>>,
}

impl<D: Description> fmt::Debug for DescribedPart<D> {
    /// The description's model name; the model is the build's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DescribedPart").field(&D::NAME).finish()
    }
}

impl<D: Description> DescribedPart<D> {
    /// The part `description` describes, its model created at its reset values; its state takes the ends of every
    /// pin element of the model ([`Description::pin_ends`]).
    #[must_use]
    pub fn new(description: &D) -> Self {
        description.part().elements.replace(D::pin_ends());
        Self {
            state: Rc::clone(description.part()),
            model: RefCell::new(Some(description.create())),
        }
    }

    /// The state the part shares with its handles: the description's own.
    #[must_use]
    pub fn state(&self) -> &Rc<PartState> {
        &self.state
    }

    /// The model, once: the build moves it into its instance.
    #[must_use]
    pub fn take_model(&self) -> Option<D::Model> {
        self.model.borrow_mut().take()
    }
}

/// A wire from a port of a part, as its handle recorded it: the source port, the port it drives, and what kind of
/// port pair it joins. The build reads the records of every part and checks them.
#[doc(hidden)]
#[derive(Debug)]
pub struct WireRecord {
    /// The source's port (its position in the model's port table) and its element index.
    pub from: (usize, usize),
    /// The receiving part, its port, and the element index (held weakly: a wire forms no reference cycle).
    pub to: (Weak<PartState>, usize, usize),
    /// The receiving port's number as its handle's author wrote it (a numbered port's number), for the build's
    /// errors.
    pub written: usize,
    /// The type of the receiving part's description, for the build's errors.
    pub receiver: &'static str,
    /// The kind of port pair.
    pub kind: WireKind,
}

/// How a wire delivers: a value or stream wire's step after its source's commit, or a clock net from a clock output
/// into a polled clock input at the commit of clocks.
#[doc(hidden)]
#[derive(Debug)]
pub enum Delivery {
    /// The step of a value or stream wire.
    Value(Box<dyn WireStep>),
    /// A clock net: the source's flat clock output port and the receiver's step.
    Clock(usize, Box<dyn ClockStep>),
    /// A pin's wire: the ends of the recording party and of its peer (a party or an observer).
    Pin(PinEnds, PinEnds),
}

/// A pin port's ends on its wire, for the machine: the type of the wire's drive, the drive step of a party (a
/// `Box<dyn DriveStep<K>>`, `None` for an observer), and its level input's step.
#[doc(hidden)]
pub struct PinEnds {
    /// The drive type of the wire (`TypeId` of `K`).
    pub kind: TypeId,
    /// A party's drive step, a `Box<dyn DriveStep<K>>`.
    pub drive: Option<Box<dyn Any>>,
    /// The level input's step.
    pub level: Box<dyn LevelStep>,
}

impl PinEnds {
    /// The ends on its wire of a pin pair of model `M` whose typed ends are `(input, output)`: its level input and
    /// its drive output (a handle's party, and the generated list of [`Description::pin_ends`]).
    #[doc(hidden)]
    #[must_use]
    pub fn of<M: ModelDef, K: PinDrive>(
        (input, output): (ModelInput<M, Level>, ModelOutput<M, K>),
    ) -> Self {
        Self {
            kind: TypeId::of::<K>(),
            drive: Some(Box::new(
                Box::new(DriveWire(output)) as Box<dyn DriveStep<K>>
            )),
            level: Box::new(LevelWire(input)),
        }
    }
}

impl fmt::Debug for PinEnds {
    /// The level input's step; the drive is the wire's type.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinEnds")
            .field("drives", &self.drive.is_some())
            .field("level", &self.level)
            .finish_non_exhaustive()
    }
}

/// A join of a pin pair to a net, as its handle recorded it: the pin and the net it joins (its ends:
/// [`PartState::take_pin_ends`]).
#[doc(hidden)]
#[derive(Debug)]
pub struct PinJoin {
    /// The pin pair's numbers: its input half's position in the model's port table and its element index.
    pub pin: (usize, usize),
    /// The pin's number as its handle's author wrote it (a numbered port's number), for the build's errors.
    pub written: usize,
    /// The net: the machine's reference to a pin net or a host pin, which this crate can't name. Shared: its owners
    /// are the net's description and each pin that joins it.
    pub net: Rc<dyn Any>,
}

/// The kind of port pair a wire joins.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireKind {
    /// A value output to an input of the same value type.
    Value,
    /// A connector to its mirror: the output half of the source drives the input half of the receiver.
    Connector,
    /// A pin to a pin or to an observer: the parties of one net, whose drives the value type resolves.
    Pin,
}

/// Where a port handle points inside its port group: the element index and the number its author wrote (a numbered
/// port's number; the index for any other port).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortAt {
    index: usize,
    written: usize,
}

impl PortAt {
    /// Element `index`, written as its index.
    #[must_use]
    pub const fn index(index: usize) -> Self {
        Self {
            index,
            written: index,
        }
    }

    /// Element `index` of a numbered port the author wrote as `number`.
    #[must_use]
    pub const fn numbered(index: usize, number: usize) -> Self {
        Self {
            index,
            written: number,
        }
    }
}

/// A port of a part, as a handle names it: the part's state, the port's position in the model's port table, and
/// the element index.
struct Port {
    part: Rc<PartState>,
    kind: &'static str,
    number: usize,
    index: usize,
    written: usize,
}

impl Port {
    /// The same port, for another handle of it.
    fn copy(&self) -> Self {
        Self {
            part: Rc::clone(&self.part),
            ..*self
        }
    }

    /// The port of a typed end, by its numbers (position, element index).
    fn of<D>(part: &Rc<PartState>, (number, index): (usize, usize)) -> Self {
        Self::at::<D>(part, number, PortAt::index(index))
    }

    /// The port at position `number` in the model's port table, where `at` points in its group.
    fn at<D>(part: &Rc<PartState>, number: usize, at: PortAt) -> Self {
        Self {
            part: Rc::clone(part),
            kind: type_name::<D>(),
            number,
            index: at.index,
            written: at.written,
        }
    }

    /// The wire of `kind` from this port to `to` with its delivery step, recorded in this port's part; `to`'s part
    /// names this one as a source.
    fn wire(&self, to: &Self, kind: WireKind, step: Delivery) {
        let source = (Rc::downgrade(&self.part), self.kind);
        to.part.sources.borrow_mut().push(source);
        self.part.record(
            WireRecord {
                from: (self.number, self.index),
                to: (Rc::downgrade(&to.part), to.number, to.index),
                written: to.written,
                receiver: to.kind,
                kind,
            },
            step,
        );
    }

    /// Shows the handle `handle`: the description's type and the port.
    fn show(&self, f: &mut fmt::Formatter<'_>, handle: &str) -> fmt::Result {
        f.debug_struct(handle)
            .field("part", &self.kind)
            .field("port", &self.number)
            .field("index", &self.index)
            .finish()
    }
}

/// Declares a handle type: one port of a part described by `D`, typed by `T`, with the typed end it carries (`end`)
/// and its `Debug` (the description's type and the port). Every handle carries its typed end: the generated handle
/// methods make it from the model's entries.
macro_rules! handle {
    ($(#[$doc:meta])* $name:ident<D, $t:ident: $bound:ident> { end: $end:ident }) => {
        $(#[$doc])*
        #[must_use]
        pub struct $name<D: Description, $t: $bound> {
            port: Port,
            end: $t::$end<D::Model>,
            _t: PhantomData<fn() -> (D, $t)>,
        }

        impl<D: Description, $t: $bound> $name<D, $t> {
            /// The state of the handle's part (a harness finds the part's slot by it).
            #[doc(hidden)]
            #[must_use]
            pub fn part(&self) -> &Rc<PartState> {
                &self.port.part
            }

            /// The port's position in the model's port table and its element index.
            #[doc(hidden)]
            #[must_use]
            pub fn number(&self) -> (usize, usize) {
                (self.port.number, self.port.index)
            }

            /// The typed end.
            #[doc(hidden)]
            #[must_use]
            pub fn end(&self) -> $t::$end<D::Model> {
                self.end
            }

            fn with(port: Port, end: $t::$end<D::Model>) -> Self {
                Self {
                    port,
                    end,
                    _t: PhantomData,
                }
            }
        }

        impl<D: Description, $t: $bound> fmt::Debug for $name<D, $t> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.port.show(f, stringify!($name))
            }
        }

        /// Another handle of the same port.
        impl<D: Description, $t: $bound> Clone for $name<D, $t> {
            fn clone(&self) -> Self {
                Self::with(self.port.copy(), self.end)
            }
        }
    };
}

handle! {
    /// The output port of a part described by `D` that gives values of type `V` (ports.md "Wiring"); `.to` wires
    /// it.
    OutputHandle<D, V: OutputEnd> { end: Source }
}

handle! {
    /// The input port of a part described by `D` that takes values of type `V`: the end of a wire.
    InputHandle<D, V: InputEnd> { end: Receiver }
}

/// The pin pair of a part described by `D` whose drive is of type `K` (ports.md "The pin pair"): a party of the
/// pin's wire, with its input half's port number.
#[must_use]
pub struct PinHandle<D: Description, K> {
    port: Port,
    ends: PinEnd<D::Model, K>,
    _t: PhantomData<fn() -> (D, K)>,
}

/// The typed ends of a pin pair in model `M`: its level input and its drive output.
type PinEnd<M, K> = (ModelInput<M, Level>, ModelOutput<M, K>);

impl<D: Description, K> PinHandle<D, K> {
    /// The state of the handle's part (a harness finds the part's slot by it).
    #[doc(hidden)]
    #[must_use]
    pub fn part(&self) -> &Rc<PartState> {
        &self.port.part
    }

    /// The pin pair's numbers: its input half's position in the model's port table and its element index.
    #[doc(hidden)]
    #[must_use]
    pub fn number(&self) -> (usize, usize) {
        (self.port.number, self.port.index)
    }
}

impl<D: Description, K: PinDrive> PinHandle<D, K> {
    /// The pin pair of the part whose state is `part` with its halves' typed ends: the level input `input` and the
    /// drive output `output` (generated handle methods).
    #[doc(hidden)]
    pub fn of(part: &Rc<PartState>, ends: PinEnd<D::Model, K>) -> Self {
        let numbers = (usize::from(ends.0.input), ends.0.index);
        Self::typed(Port::of::<D>(part, numbers), ends)
    }

    /// The pin pair of a pin array of the part whose state is `part`, at `at` in its array: `ends` makes the typed
    /// ends of the element, and `at` keeps the number the author wrote (generated handle methods).
    #[doc(hidden)]
    pub fn of_at(
        part: &Rc<PartState>,
        ends: impl FnOnce(usize) -> PinEnd<D::Model, K>,
        at: PortAt,
    ) -> Self {
        let ends = ends(at.index);
        Self::typed(Port::at::<D>(part, usize::from(ends.0.input), at), ends)
    }

    /// The pin pair `port` with its typed ends `ends`, which its part keeps for a harness's party on its wire.
    fn typed(port: Port, ends: PinEnd<D::Model, K>) -> Self {
        port.part
            .pin((port.number, port.index), move || PinEnds::of(ends));
        Self {
            port,
            ends,
            _t: PhantomData,
        }
    }

    /// The ends of this party on its wire, for the machine.
    fn party(&self) -> PinEnds {
        PinEnds::of(self.ends)
    }

    /// This pin joins `net`, the machine's reference to a pin net or a host pin (`pin.to(&net)`): its part records
    /// the join.
    #[doc(hidden)]
    pub fn join_net(self, net: Rc<dyn Any>) {
        let join = PinJoin {
            pin: (self.port.number, self.port.index),
            written: self.port.written,
            net,
        };
        self.port.part.join_pin(join, self.party());
    }
}

impl<D: Description, K> fmt::Debug for PinHandle<D, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.port.show(f, "PinHandle")
    }
}

/// Another handle of the same pin pair.
impl<D: Description, K> Clone for PinHandle<D, K> {
    fn clone(&self) -> Self {
        Self {
            port: self.port.copy(),
            ends: self.ends,
            _t: PhantomData,
        }
    }
}

impl<D: Description> OutputHandle<D, Clock> {
    /// Clock output `end` of the part whose state is `part` (a `pub` `#[continuous]` method that returns a `Clock`),
    /// with its typed end (generated handle methods).
    #[doc(hidden)]
    pub fn clock(part: &Rc<PartState>, end: ModelClockOutput<D::Model>) -> Self {
        part.recordable(end.port(), move |recorder| {
            Clock::recorder::<D::Model>(end, recorder)
        });
        Self::with(Port::of::<D>(part, Clock::source_numbers(&end)), end)
    }
}

impl<D: Description, V: InputValue + Serialize + DeserializeOwned> OutputHandle<D, V> {
    /// Value output `end` of the part whose state is `part`, with its typed end (generated handle methods).
    #[doc(hidden)]
    pub fn of(part: &Rc<PartState>, end: ModelOutput<D::Model, V>) -> Self {
        recordable::<D, V>(part, end);
        Self::with(Port::of::<D>(part, V::source_numbers(&end)), end)
    }

    /// Value output `end` of a port array of the part whose state is `part`, at `at` in its array: `end` makes the
    /// typed end of the element, and `at` keeps the number the author wrote (generated handle methods).
    #[doc(hidden)]
    pub fn of_at(
        part: &Rc<PartState>,
        end: impl FnOnce(usize) -> ModelOutput<D::Model, V>,
        at: PortAt,
    ) -> Self {
        let end = end(at.index);
        recordable::<D, V>(part, end);
        Self::with(Port::at::<D>(part, usize::from(end.output), at), end)
    }
}

impl<D: Description, T: StreamItem> OutputHandle<D, Stream<T>> {
    /// Stream output `end` of the part whose state is `part`, with its typed end (generated handle methods).
    #[doc(hidden)]
    pub fn stream(part: &Rc<PartState>, end: ModelStreamOutput<D::Model, T>) -> Self {
        let numbers = Stream::<T>::source_numbers(&end);
        part.recordable(Stream::<T>::port::<D::Model>(&end), move |recorder| {
            RecorderStep::stream(end, recorder)
        });
        Self::with(Port::of::<D>(part, numbers), end)
    }
}

impl<D: Description, V: InputValue> InputHandle<D, V> {
    /// Input `end` of the part whose state is `part`, with its typed end (generated handle methods).
    #[doc(hidden)]
    pub fn of(part: &Rc<PartState>, end: ModelInput<D::Model, V>) -> Self {
        Self::with(Port::of::<D>(part, V::receiver_numbers(&end)), end)
    }

    /// Input `end` of a port group of the part whose state is `part`, at `at` in its group: `end` makes the typed end
    /// of the element, and `at` keeps the number the author wrote (generated handle methods of a port group).
    #[doc(hidden)]
    pub fn of_at(
        part: &Rc<PartState>,
        end: impl FnOnce(usize) -> ModelInput<D::Model, V>,
        at: PortAt,
    ) -> Self {
        let end = end(at.index);
        Self::with(Port::at::<D>(part, usize::from(end.input), at), end)
    }
}

impl<D: Description> InputHandle<D, Clock> {
    /// Polled clock input `end` (`Polled<Clock>`) of the part whose state is `part`, with its typed end (generated
    /// handle methods).
    #[doc(hidden)]
    pub fn clock(part: &Rc<PartState>, end: ClockEnd<D::Model>) -> Self {
        Self::with(Port::of::<D>(part, Clock::receiver_numbers(&end)), end)
    }

    /// Polled clock input `end` of a port group (`Each<I, Polled<Clock>>`) of the part whose state is `part`, at
    /// `at` in its group: `end` makes the typed end of the element, and `at` keeps the number the author wrote
    /// (generated handle methods).
    #[doc(hidden)]
    pub fn clock_at(
        part: &Rc<PartState>,
        end: impl FnOnce(usize) -> ClockEnd<D::Model>,
        at: PortAt,
    ) -> Self {
        let end = end(at.index);
        Self::with(Port::at::<D>(part, usize::from(end.input), at), end)
    }
}

/// The step of a clock net into the polled clock input `to` of model `R`.
fn clock_step<R: ModelDef>(to: ClockEnd<R>) -> Box<dyn ClockStep> {
    Box::new(ClockWire(to))
}

impl<D: Description, T: StreamItem> InputHandle<D, Stream<T>> {
    /// Stream input `end` of the part whose state is `part`, with its typed end (generated handle methods).
    #[doc(hidden)]
    pub fn stream(part: &Rc<PartState>, end: ModelStream<D::Model, T>) -> Self {
        let numbers = Stream::<T>::receiver_numbers(&end);
        Self::with(Port::of::<D>(part, numbers), end)
    }
}

/// A connector whose halves a wire can carry: what its output half gives and what its mirror's gives are wire
/// values.
#[doc(hidden)]
pub trait WiredConnector:
    Connector<Out: WireValue + Recorded, Mirror: Connector<Out: WireValue>>
{
}

impl<C: Connector<Out: WireValue + Recorded, Mirror: Connector<Out: WireValue>>> WiredConnector
    for C
{
}

/// The typed ends of a connector `C`'s halves in model `M`: the input half's receiver of what the mirror's output
/// half gives, and the output half's source.
type Halves<M, C> = (MirrorReceiver<M, C>, Source<M, <C as Connector>::Out>);

/// The handles of a connector `C`'s halves in a part described by `D`: its input half and its output half.
#[doc(hidden)]
pub type HandleHalves<D, C> = (
    InputHandle<D, <<C as Connector>::Mirror as Connector>::Out>,
    OutputHandle<D, <C as Connector>::Out>,
);

/// The typed end of a polled clock input in model `M`.
type ClockEnd<M> = ModelInput<M, Anchored<Clock>>;

/// The source end of a wire of values `V` in model `M`.
type Source<M, V> = <V as OutputEnd>::Source<M>;

/// The receiving end in model `M` of what the mirror of connector `C` gives.
type MirrorReceiver<M, C> = <<<C as Connector>::Mirror as Connector>::Out as InputEnd>::Receiver<M>;

/// The connector port of a part described by `D` of the connector `C`: its input and its output half in one handle
/// (ports.md "Connectors"), each with its port number.
#[must_use]
pub struct ConnectorHandle<D: Description, C: WiredConnector> {
    input: Port,
    output: Port,
    ends: Halves<D::Model, C>,
    _t: PhantomData<fn() -> (D, C)>,
}

impl<D: Description, C: WiredConnector> ConnectorHandle<D, C> {
    /// The connector of the part whose state is `part` with its halves' typed ends: the input half `input` and the
    /// output half `output` (generated handle methods).
    #[doc(hidden)]
    pub fn of(part: &Rc<PartState>, (input, output): Halves<D::Model, C>) -> Self {
        let numbers = <<C::Mirror as Connector>::Out as InputEnd>::receiver_numbers(&input);
        recordable_half::<D, C>(part, output);
        Self {
            input: Port::of::<D>(part, numbers),
            output: Port::of::<D>(part, <C::Out as OutputEnd>::source_numbers(&output)),
            ends: (input, output),
            _t: PhantomData,
        }
    }

    /// The connector of a connector group of the part whose state is `part`, at `at` in its group (a DMA's request
    /// group `Each<I, Handshake<R>>`): `ends` makes the halves' typed ends of the element, and `at` keeps the number
    /// the author wrote (generated handle methods).
    #[doc(hidden)]
    pub fn of_at(
        part: &Rc<PartState>,
        ends: impl FnOnce(usize) -> Halves<D::Model, C>,
        at: PortAt,
    ) -> Self {
        let (input, output) = ends(at.index);
        let (number, _) = <<C::Mirror as Connector>::Out as InputEnd>::receiver_numbers(&input);
        let (stream, _) = <C::Out as OutputEnd>::source_numbers(&output);
        recordable_half::<D, C>(part, output);
        Self {
            input: Port::at::<D>(part, number, at),
            output: Port::at::<D>(part, stream, at),
            ends: (input, output),
            _t: PhantomData,
        }
    }
}

/// The output half `output` of a connector `C` of the part whose state is `part` can be recorded (a typed handle of
/// it was taken).
fn recordable_half<D: Description, C: WiredConnector>(
    part: &Rc<PartState>,
    output: Source<D::Model, C::Out>,
) {
    part.recordable(
        <C::Out as WireValue>::port::<D::Model>(&output),
        move |recorder| <C::Out as Recorded>::recorder::<D::Model>(output, recorder),
    );
}

/// Another handle of the same connector.
impl<D: Description, C: WiredConnector> Clone for ConnectorHandle<D, C> {
    fn clone(&self) -> Self {
        Self {
            input: self.input.copy(),
            output: self.output.copy(),
            ends: self.ends,
            _t: PhantomData,
        }
    }
}

impl<D: Description, C: WiredConnector> ConnectorHandle<D, C> {
    /// Its halves as handles: the input half, which takes what the mirror's output half gives, and the output half
    /// (a harness's partner drives the one and records the other).
    #[doc(hidden)]
    pub fn halves(&self) -> HandleHalves<D, C> {
        let (input, output) = self.ends;
        (
            InputHandle::with(self.input.copy(), input),
            OutputHandle::with(self.output.copy(), output),
        )
    }
}

impl<D: Description, C: WiredConnector> fmt::Debug for ConnectorHandle<D, C> {
    /// The description's type, the input half's port and the output half's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectorHandle")
            .field("part", &self.input.kind)
            .field("input", &self.input.number)
            .field("output", &self.output.number)
            .field("index", &self.input.index)
            .finish_non_exhaustive()
    }
}

/// What a handle of kind `From` connects to with `.to`: an input of the same value type, the mirror connector, a
/// pin, or a pin's observer.
///
/// Sealed: the port handles and the machine's pin nets and host pins implement it.
pub trait Peer<From>: crate::__private::PeerSeal {
    /// Records the wire from `from` to this port.
    #[doc(hidden)]
    fn record(self, from: From);
}

impl<D: Description, V: InputEnd> crate::__private::PeerSeal for InputHandle<D, V> {}

impl<D: Description, C: WiredConnector> crate::__private::PeerSeal for ConnectorHandle<D, C> {}

impl<D: Description, K> crate::__private::PeerSeal for PinHandle<D, K> {}

impl<D: Description, V: OutputEnd> OutputHandle<D, V> {
    /// Wires this output to `peer`, an input of the same value type; a second `.to` fans out.
    pub fn to<T: Peer<Self>>(self, peer: T) {
        peer.record(self);
    }
}

impl<D: Description, C: WiredConnector> ConnectorHandle<D, C> {
    /// Joins this connector with `peer`, its mirror: each output half drives the other's input half.
    pub fn to<T: Peer<Self>>(self, peer: T) {
        peer.record(self);
    }
}

impl<D: Description, K> PinHandle<D, K> {
    /// Joins this pin with `peer`, a pin of the same net or an observer of its level.
    pub fn to<T: Peer<Self>>(self, peer: T) {
        peer.record(self);
    }
}

/// The delivery step of a wire of values `V` from `from` in model `S` to `to` in model `R`.
fn step<V: WireValue, S: ModelDef, R: ModelDef>(
    from: V::Source<S>,
    to: V::Receiver<R>,
) -> Delivery {
    Delivery::Value(Box::new(Wire::<V, S, R>::new(from, to)))
}

/// A clock output drives a polled clock input on a clock net (ports.md "Clock ports").
impl<D: Description, R: Description> Peer<OutputHandle<D, Clock>> for InputHandle<R, Clock> {
    fn record(self, from: OutputHandle<D, Clock>) {
        let delivery = Delivery::Clock(from.end.port(), clock_step::<R::Model>(self.end));
        from.port.wire(&self.port, WireKind::Value, delivery);
    }
}

impl<D: Description, V: WireValue, R: Description> Peer<OutputHandle<D, V>> for InputHandle<R, V> {
    fn record(self, from: OutputHandle<D, V>) {
        let delivery = step::<V, D::Model, R::Model>(from.end, self.end);
        from.port.wire(&self.port, WireKind::Value, delivery);
    }
}

impl<D, C, R> Peer<ConnectorHandle<D, C>> for ConnectorHandle<R, C::Mirror>
where
    D: Description,
    R: Description,
    C: WiredConnector<Mirror: WiredConnector<Mirror = C>>,
{
    fn record(self, from: ConnectorHandle<D, C>) {
        let ((input, out), (mirror_in, mirror_out)) = (from.ends, self.ends);
        let there = step::<C::Out, D::Model, R::Model>(out, mirror_in);
        let back = step::<<C::Mirror as Connector>::Out, R::Model, D::Model>(mirror_out, input);
        from.output.wire(&self.input, WireKind::Connector, there);
        self.output.wire(&from.input, WireKind::Connector, back);
    }
}

/// Two pins of one drive type join into one wire: each records the other as its peer.
impl<D: Description, K: PinDrive, R: Description> Peer<PinHandle<D, K>> for PinHandle<R, K> {
    fn record(self, from: PinHandle<D, K>) {
        let there = Delivery::Pin(from.party(), self.party());
        let back = Delivery::Pin(self.party(), from.party());
        from.port.wire(&self.port, WireKind::Pin, there);
        self.port.wire(&from.port, WireKind::Pin, back);
    }
}

/// A plain level input observes a pin's wire: it reads the resolved level and never drives.
impl<D: Description, K: PinDrive, R: Description> Peer<PinHandle<D, K>> for InputHandle<R, Level> {
    fn record(self, from: PinHandle<D, K>) {
        let observer = PinEnds {
            kind: TypeId::of::<K>(),
            drive: None,
            level: Box::new(LevelWire::<R::Model>(self.end)),
        };
        from.port.wire(
            &self.port,
            WireKind::Pin,
            Delivery::Pin(from.party(), observer),
        );
    }
}

/// A master port of a part: the handle `x.port(p)` of a model with [`MasterPorts`].
///
/// It carries the part's id, the name of the part's description type, and the port. A built machine turns it into
/// the access path's [`MasterPort`] (`m.port(&handle)`, `h.port_of(&handle)`); the handle of a part of another machine
/// finds none.
///
/// [`MasterPorts`]: crate::middleware::MasterPorts
/// [`MasterPort`]: crate::access::MasterPort
#[must_use]
#[derive(Clone, Copy, Debug)]
pub struct PortHandle<P> {
    part: PartId,
    kind: &'static str,
    port: P,
}

impl<P: PortIndex> PortHandle<P> {
    /// Port `port` of the part of description type `D` whose state is `state` (generated handles only).
    #[doc(hidden)]
    pub fn of<D: ?Sized>(state: &PartState, port: P) -> Self {
        Self {
            part: state.id,
            kind: type_name::<D>(),
            port,
        }
    }

    /// The id of the handle's part.
    #[doc(hidden)]
    #[must_use]
    pub const fn part(&self) -> PartId {
        self.part
    }

    /// The name of the type of the handle's part's description, for a build error about the part.
    #[doc(hidden)]
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        self.kind
    }

    /// The port.
    #[doc(hidden)]
    #[must_use]
    pub const fn port(&self) -> P {
        self.port
    }
}

/// Whether a middleware implementation writes its response step.
///
/// The framework can't tell a default step from a written one by the trait, so `#[model]` reads the implementation
/// and its position handles carry the answer.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponseStep {
    /// The trait's default: the reply goes back unchanged.
    Default,
    /// The implementation writes `response`.
    Written,
}

/// The position type of a description's middleware of the memory system `M`.
type PositionOf<D, M> = <<D as Description>::Model as MemoryAccessMiddlewareMut<M>>::Position;

/// One position of a part's memory access middleware: the handle `x.middleware()` or a position's (`gtzc1.apb2()`).
///
/// It carries the part's id, the position, and whether the middleware writes a response step.
#[must_use]
pub struct MiddlewareHandle<D: Description, M: MemorySystem>
where
    D::Model: MemoryAccessMiddlewareMut<M>,
{
    part: PartId,
    position: PositionOf<D, M>,
    response: ResponseStep,
    _d: PhantomData<fn() -> (D, M)>,
}

impl<D: Description, M: MemorySystem> MiddlewareHandle<D, M>
where
    D::Model: MemoryAccessMiddlewareMut<M>,
{
    /// Position `position` of the part whose state is `state`, whose middleware's response step is `response`
    /// (generated handles only).
    #[doc(hidden)]
    pub fn at(state: &PartState, position: PositionOf<D, M>, response: ResponseStep) -> Self {
        Self {
            part: state.id,
            position,
            response,
            _d: PhantomData,
        }
    }

    /// The id of the handle's part.
    #[doc(hidden)]
    #[must_use]
    pub const fn part(&self) -> PartId {
        self.part
    }

    /// The position.
    #[doc(hidden)]
    #[must_use]
    pub fn position(&self) -> PositionOf<D, M> {
        self.position
    }

    /// Whether the middleware writes its response step.
    #[doc(hidden)]
    #[must_use]
    pub const fn response(&self) -> ResponseStep {
        self.response
    }
}

impl<D: Description, M: MemorySystem> fmt::Debug for MiddlewareHandle<D, M>
where
    D::Model: MemoryAccessMiddlewareMut<M>,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MiddlewareHandle")
            .field("part", &type_name::<D>())
            .field("position", &self.position)
            .field("response", &self.response)
            .finish()
    }
}

/// Another handle of the same position.
impl<D: Description, M: MemorySystem> Clone for MiddlewareHandle<D, M>
where
    D::Model: MemoryAccessMiddlewareMut<M>,
{
    fn clone(&self) -> Self {
        Self {
            part: self.part,
            position: self.position,
            response: self.response,
            _d: PhantomData,
        }
    }
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;

/// Value output `end` of the part whose state is `part` can be recorded (a typed handle of it was taken).
fn recordable<D: Description, V: InputValue + Serialize + DeserializeOwned>(
    part: &Rc<PartState>,
    end: ModelOutput<D::Model, V>,
) {
    part.recordable(V::port::<D::Model>(&end), move |recorder| {
        RecorderStep::value(end, recorder)
    });
}
