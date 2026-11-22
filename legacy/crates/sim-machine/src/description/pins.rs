//! Pin nets in a description (machine-description.md "Pin nets"; docs/reference/interfaces/pin.md "Definition"): a
//! `#[model]` pin joins a pin net or a host pin with `pin.to(&net)`, `pin.to(&host)` (the [`Peer`] impls here; its
//! part records the join, `wiring::pin_joins` builds it), and a host pin joins an explicit [`PinNet`] with
//! `host.join(&net)`. An explicit net carries a name and pulls; a pin belongs to at most one explicit net (a build
//! error).

use std::any::type_name;
use std::cell::{OnceCell, RefCell};
use std::fmt;
use std::rc::Rc;

use sim_periph::model::{Description, PinDrive};
use sim_periph::{Peer, PinHandle, Resolve};

use super::{Build, Component, Flatten, Header, NamedNode, Node, Register};
use crate::builder::MachineBuilder;
use crate::error::BuildError;

/// Joins builder node `node` with the explicit nets `nets`.
fn wire_links<K: Resolve>(node: usize, nets: &[Rc<NetState<K>>], b: &mut MachineBuilder) {
    for net in nets {
        let other = net.node(b);
        b.pin_join(node, other);
    }
}

/// An explicit pin net: a net with a name and pulls, which `#[model]` pins and host pins join
/// ([`HostPin::join`]); a net nobody joins is not built.
pub struct PinNet<K: Resolve>(Rc<NetState<K>>);

/// An explicit net as the description keeps it.
struct NetState<K: Resolve> {
    name: String,
    pulls: RefCell<Vec<K>>,
    node: OnceCell<usize>,
}

impl<K: Resolve> fmt::Debug for PinNet<K> {
    /// Its name and pulls.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinNet")
            .field("name", &self.0.name)
            .field("pulls", &self.0.pulls.borrow())
            .finish()
    }
}

impl<K: Resolve> PinNet<K> {
    /// The net `name` (named in build errors), without pulls.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self(Rc::new(NetState {
            name: name.to_owned(),
            pulls: RefCell::new(Vec::new()),
            node: OnceCell::new(),
        }))
    }

    /// Adds the constant contribution `drive` (a pull resistor: for example, `Drive::Weak(Level::High)`).
    pub fn pull(&self, drive: K) {
        self.0.pulls.borrow_mut().push(drive);
    }
}

impl<K: Resolve> NetState<K> {
    /// Its builder node (added at the first call).
    fn node(&self, b: &mut MachineBuilder) -> usize {
        *self
            .node
            .get_or_init(|| b.pin_net(&self.name, self.pulls.take()))
    }
}

/// A net a `#[model]` pin joins, whatever its kind: a pin net or a host pin (`pin.to(&net)`, `pin.to(&host)`).
pub(super) trait NetNode {
    /// Its builder node (a pin net's is added at the first call, a host pin's when its part was added).
    fn node(&self, b: &mut MachineBuilder) -> usize;
    /// The type of the component it is, if that is no part of the description (a host pin no composite has).
    fn outside(&self) -> Option<&'static str>;
}

impl<K: Resolve> NetNode for NetState<K> {
    fn node(&self, b: &mut MachineBuilder) -> usize {
        Self::node(self, b)
    }

    /// A pin net is no part: nothing claims it.
    fn outside(&self) -> Option<&'static str> {
        None
    }
}

impl<K: Resolve> NetNode for HostState<K> {
    fn node(&self, _: &mut MachineBuilder) -> usize {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: description-added (a joined host pin is a part of the description, \
                      `wiring::check`, and `Machine::build` adds every component before it wires any)"
        )]
        let node = *self.node.get().expect("a host pin added to the builder");
        node
    }

    fn outside(&self) -> Option<&'static str> {
        (!self.header.state.claimed()).then_some(self.header.kind)
    }
}

/// The net of a pin join, as the join of `sim-periph` carries it (a `dyn Any`: that crate can't name it). Shared:
/// its owners are the net's description and each pin that joins it.
pub(super) struct NetRef(pub(super) Rc<dyn NetNode>);

impl<K: PinDrive> sim_periph::__private::PeerSeal for &PinNet<K> {}

impl<K: PinDrive> sim_periph::__private::PeerSeal for &HostPin<K> {}

/// A `#[model]` pin joins a pin net of its drive type.
impl<D: Description, K: PinDrive> Peer<PinHandle<D, K>> for &PinNet<K> {
    fn record(self, from: PinHandle<D, K>) {
        from.join_net(Rc::new(NetRef(Rc::clone(&self.0) as Rc<dyn NetNode>)));
    }
}

/// A `#[model]` pin joins a host pin of its drive type: one net, which the host drives. The host pin is connected
/// with the pin's part, so its build check finds a part outside the description (machine-description.md "Build":
/// everything connected is part of the description).
impl<D: Description, K: PinDrive> Peer<PinHandle<D, K>> for &HostPin<K> {
    fn record(self, from: PinHandle<D, K>) {
        let part = (Rc::downgrade(from.part()), type_name::<D>());
        self.0.header.peers.borrow_mut().push(part);
        from.join_net(Rc::new(NetRef(Rc::clone(&self.0) as Rc<dyn NetNode>)));
    }
}

/// A host pin (pin.md "Decisions (human, implementation of the pin types)").
///
/// A leaf component without a model, named like a part, which `#[model]` pins join ([`Peer`]) and which joins
/// explicit nets ([`HostPin::join`]); the host drives it by its name through the machine
/// API ([`Machine::pin_set_at`](crate::Machine::pin_set_at)). Until its first input it drives the kind's
/// `Default` (not contributing).
pub struct HostPin<K: Resolve>(Rc<HostState<K>>);

/// A host pin as the description keeps it: the explicit nets it joins and its builder node once added.
struct HostState<K: Resolve> {
    header: Header,
    links: RefCell<Vec<Rc<NetState<K>>>>,
    node: OnceCell<usize>,
}

impl<K: Resolve> fmt::Debug for HostPin<K> {
    /// Its kind; the links are shared state of the description.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostPin")
            .field("kind", &self.0.header.kind)
            .finish_non_exhaustive()
    }
}

impl<K: Resolve> Default for HostPin<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Resolve> HostPin<K> {
    /// A host pin that is joined to nothing yet.
    #[must_use]
    pub fn new() -> Self {
        Self(Rc::new(HostState {
            header: Header::new::<Self>(),
            links: RefCell::new(Vec::new()),
            node: OnceCell::new(),
        }))
    }

    /// Puts it into `net`.
    pub fn join(&self, net: &PinNet<K>) {
        self.0.links.borrow_mut().push(Rc::clone(&net.0));
    }
}

impl<K: Resolve> Component for HostPin<K> {}

impl<K: Resolve> Register for HostPin<K> {
    fn register(&self, at: &mut Flatten) {
        at.claim(Rc::clone(&self.0));
    }
}

impl<K: Resolve> Node for HostState<K> {
    fn header(&self) -> &Header {
        &self.header
    }

    fn add(&self, name: &str, b: &mut Build) -> Result<(), BuildError> {
        self.node.get_or_init(|| b.builder.pin_host::<K>(name));
        Ok(())
    }

    fn wire(&self, _: &[NamedNode], b: &mut MachineBuilder) {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: description-added (`Machine::build` adds every component before it \
                      wires any)"
        )]
        let node = *self.node.get().expect("a host pin added to the builder");
        wire_links(node, &self.links.borrow(), b);
    }
}
