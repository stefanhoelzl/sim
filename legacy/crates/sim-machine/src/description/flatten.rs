//! The flattening of a description and the typed registration of its parts (machine-description.md "Describe").
//!
//! A composite's field is a component ([`Component`]: a framework part or a nested composite) or the description
//! of a `#[model]` model ([`Description`]). Both register through [`Register`], which `#[derive(Composite)]` calls
//! per field with the field's type: a description registers its [`DescribedPart`], whose instance the build
//! makes with this crate's host family, so each model's instance is monomorphized and the slot table keeps one
//! routed `dyn Instance` call per access. A description is no component: a description alone is no machine.
//!
//! The two kinds don't overlap: [`Register`] has one blanket impl, for descriptions, and one impl per framework
//! part and per composite, all of them types that no other crate can make a description.

use std::any::TypeId;
use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use sim_periph::describe::{self, DescribedPart, DriveStep, PinEnds};
use sim_periph::model::{
    Description, KindVisitor, ModelDef, ModelInput, PartVisitor, PinDrive, PinKinds,
};
use sim_periph::{Anchored, Clock, Cpu, SlotId};

use super::{Build, Header, NamedNode, Node, PinMaker, model_window};
use crate::builder::{MachineBuilder, ModelWindow};
use crate::error::BuildError;

/// A component of a machine description: a part (a description,
/// [`MemoryBlock`](super::MemoryBlock), [`BusMatrix`](crate::BusMatrix),
/// [`Bus`](crate::Bus), or [`HostPin`](super::HostPin)) or a composite (`#[derive(Composite)]`), what
/// [`Machine::build`] builds.
///
/// It is sealed: the framework and `#[derive(Composite)]` implement it. A `#[model]` description is a field of a
/// composite, not a component of its own.
///
/// [`Machine::build`]: crate::Machine::build
pub trait Component: Register {}

/// How a field of a composite takes part in the build: a component visits its parts, a description registers its
/// model (generated code and the framework's own tests only).
#[doc(hidden)]
pub trait Register {
    /// Registers the field with the flattening `at`, under the current name.
    fn register(&self, at: &mut Flatten);
}

/// A description registers its part, typed by the description.
impl<D: Description> Register for D
where
    D::Model: Send,
{
    fn register(&self, at: &mut Flatten) {
        at.claim(Rc::new(Described::<D>::new(self)));
    }
}

/// A boxed component (a description chosen at run time) is the component in the box.
impl Register for Box<dyn Component> {
    fn register(&self, at: &mut Flatten) {
        (**self).register(at);
    }
}

impl Component for Box<dyn Component> {}

/// The flattening of a description: the current name, the parts registered so far with their names, and the first
/// problem.
#[doc(hidden)]
#[derive(Default)]
pub struct Flatten {
    path: Vec<String>,
    nodes: Vec<NamedNode>,
    error: Option<BuildError>,
}

impl fmt::Debug for Flatten {
    /// The current path and the error so far; the registered parts are trait objects.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Flatten")
            .field("path", &self.path)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl Flatten {
    /// Registers `part`, the field `name` of the composite being visited.
    pub fn field<P: Register + ?Sized>(&mut self, name: &str, part: &P) {
        self.path.push(name.to_owned());
        part.register(self);
        self.path.pop();
    }

    /// The part `node` takes the current name, unless it was built before or this build took it already at
    /// another path: the first such problem is the flattening's error. A composite registers each field once and
    /// owns it, so only the framework's own `Register` impls can register a part twice.
    pub(super) fn claim<N: Node + 'static>(&mut self, node: Rc<N>) {
        let name = self.path.join(".");
        let state = &node.header().state;
        // invariant-not-enforced: description-built-once (a part is built once and has one path: the shared parts
        // of a description are reached through `&`, so no type rules out a second build or a second path)
        if state.built() || state.claim() {
            self.error.get_or_insert(BuildError::AlreadyBuilt(name));
            return;
        }
        self.nodes.push((name, node));
    }

    /// Ends the flattening: every registered part counts as built, so a description builds once, and the parts
    /// come back with their names in registration order (the slot order).
    ///
    /// # Errors
    /// The first problem of the flattening.
    pub(super) fn finish(self) -> Result<Vec<NamedNode>, BuildError> {
        for (_, node) in &self.nodes {
            node.header().state.set_built();
        }
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.nodes),
        }
    }
}

/// The part of a `#[model]` description `D` in the build: its header and the part the description gave.
struct Described<D: Description> {
    header: Header,
    part: DescribedPart<D>,
    /// The slot the build gave it.
    slot: Cell<Option<usize>>,
}

impl<D: Description> Described<D> {
    fn new(description: &D) -> Self {
        let part = DescribedPart::new(description);
        Self {
            header: Header::of::<D>(Rc::clone(part.state())),
            part,
            slot: Cell::new(None),
        }
    }
}

impl<D: Description> Node for Described<D>
where
    D::Model: Send,
{
    fn header(&self) -> &Header {
        &self.header
    }

    fn slot(&self) -> Option<usize> {
        self.slot.get()
    }

    fn pin_maker(&self, kind: TypeId) -> Option<PinMaker> {
        let mut find = FindKind { kind, maker: None };
        <D::Drives as PinKinds>::each(&mut find);
        find.maker
    }

    fn inputs(&self) -> Vec<(&'static str, usize)> {
        let inputs = D::Model::PORTS.inputs.iter();
        inputs.map(|input| (input.name, input.count)).collect()
    }

    fn master_ports(&self) -> Vec<&'static str> {
        D::Model::master_ports()
    }

    fn add(&self, name: &str, b: &mut Build) -> Result<(), BuildError> {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: description-built-once (a description is built once, \
                      `PartState::built`, so the model is still in its part)"
        )]
        let model = self.part.take_model().expect("a model not yet moved out");
        let add = AddPart::<D> {
            b,
            name,
            model,
            part: self.part.state(),
        };
        D::visit_part(add).map(|slot| self.slot.set(Some(slot.index() as usize)))
    }
}

/// The build's visit of a description `D` ([`Description::visit_part`]): its model goes to a slot of its own with its
/// register window, or, as a core, to slot 0 with its executor and its processor clock input (a core's window is
/// where its `Cpu::WINDOW` says, so a placed core description is a build error). The slot it took.
struct AddPart<'a, D: Description> {
    b: &'a mut Build,
    name: &'a str,
    model: D::Model,
    part: &'a Rc<describe::PartState>,
}

impl<D: Description> PartVisitor<D> for AddPart<'_, D>
where
    D::Model: Send,
{
    type Out = Result<SlotId, BuildError>;

    fn model(self) -> Self::Out {
        let Self {
            b,
            name,
            model,
            part,
        } = self;
        let window = model_window::<D::Model>(b, name, part);
        let kind = std::any::type_name::<D>();
        window.map(|window| b.builder.model((name.to_owned(), kind), model, window))
    }

    fn core(self, processor_clock: ModelInput<D::Model, Anchored<Clock>>) -> Self::Out
    where
        D::Model: Cpu + Send,
    {
        let Self {
            b,
            name,
            model,
            part,
        } = self;
        let window = model_window::<D::Model>(b, name, part).and_then(|w| unplaced(name, w));
        let kind = std::any::type_name::<D>();
        window.map(|()| {
            let at = (name.to_owned(), kind, part.id());
            (b.builder).add_model_core(at, model, processor_clock)
        })
    }
}

/// Whether the description of a core `name` with the register window `window` is unplaced, as a core's is.
///
/// # Errors
/// A placed core's description ([`BuildError::Placement`]).
fn unplaced(name: &str, window: Option<ModelWindow>) -> Result<(), BuildError> {
    window.map_or(Ok(()), |_| Err(BuildError::Placement(name.to_owned())))
}

/// The maker of the drive type `kind` among a description's drive types.
struct FindKind {
    kind: TypeId,
    maker: Option<PinMaker>,
}

impl KindVisitor for FindKind {
    fn kind<K: PinDrive>(&mut self) {
        let found = TypeId::of::<K>() == self.kind;
        self.maker = self.maker.or(found.then_some(model_pin::<K> as PinMaker));
    }
}

/// Adds the pin port `ends` of the `#[model]` part in slot `slot` to the pin nets of drive `K`; its node.
fn model_pin<K: PinDrive>(b: &mut MachineBuilder, (slot, ends): (usize, PinEnds)) -> usize {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: pin-net-kind (a pin's drive step is built for the drive type its kind \
                  names, `PinHandle::party`)"
    )]
    let drive = ends.drive.map(|d| {
        *d.downcast::<Box<dyn DriveStep<K>>>()
            .expect("a drive step of the wire's kind")
    });
    b.pin_model::<K>(slot, (drive, ends.level))
}

#[cfg(test)]
#[path = "flatten_tests.rs"]
mod tests;
