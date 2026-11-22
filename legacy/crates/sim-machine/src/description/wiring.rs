//! The checks of the wires that port handles record (ports.md "Wiring", "Cycles"): each wire ends at an input
//! of a part of the description, its port number lies inside the input's range, an input has one driver (the pins
//! of one net count as one), and the inputs no wire drives are the unconnected ones. A pin joined to a pin net or a
//! host pin counts as connected, and the host pin is a part of the description.

use std::any::Any;
use std::rc::{Rc, Weak};

use sim_periph::describe::{Delivery, PartState, PinEnds, PinJoin, WireKind, WireRecord};

use super::pins::{NetNode, NetRef};
use super::{NamedNode, Node, PinMaker};
use crate::builder::MachineBuilder;
use crate::error::BuildError;
use crate::interconnect::Paths;
use crate::machine::PartSlots;
use crate::wire::ClockSink;

/// One driven input port: the receiving part's place among `nodes`, its input, the index in a group, and the kind of
/// the wire that drives it (a pin's join to a net: `WireKind::Pin`).
type Driven = (usize, usize, usize, WireKind);

/// Checks the wires every part of `nodes` recorded; the unconnected inputs (part name, input name), then the master
/// ports no input of the interconnects of `paths` attaches (part name, port name), in part order: an input group
/// counts as connected if any of its ports is driven.
///
/// # Errors
/// A wire to a component outside the description ([`BuildError::Unreachable`]), a port number outside its input
/// ([`BuildError::PortOutOfRange`]), or a second driver of one input ([`BuildError::MultipleDrivers`]); a pin joined
/// to a host pin outside the description ([`BuildError::Unreachable`]) or a joined pin number outside its pin array
/// ([`BuildError::PortOutOfRange`]).
pub(super) fn check(
    nodes: &[NamedNode],
    paths: &Paths,
) -> Result<Vec<(String, &'static str)>, BuildError> {
    let mut driven: Vec<Driven> = Vec::new();
    for (at, (from, node)) in nodes.iter().enumerate() {
        joined(at, (from, &**node), &mut driven)?;
        for wire in node.header().state.wires().iter() {
            let (port, index) = (wire.to.1, wire.to.2);
            let Some((at, (name, receiver))) = target(nodes, wire) else {
                return Err(BuildError::Unreachable {
                    from: from.clone(),
                    part: wire.receiver,
                });
            };
            let inputs = receiver.inputs();
            let (input, count) = inputs.get(port).copied().unwrap_or(("", 0));
            let receiving = name.clone();
            if index >= count {
                return Err(BuildError::PortOutOfRange {
                    part: receiving,
                    port: input,
                    index: wire.written,
                });
            }
            let to = (at, port, index, wire.kind);
            if driven.iter().any(|&d| second_driver(d, to)) {
                return Err(BuildError::MultipleDrivers {
                    part: receiving,
                    port: input,
                    index: wire.written,
                });
            }
            driven.push(to);
        }
    }
    Ok(unconnected(nodes, &driven, paths))
}

/// Whether `b` drives the input that `a` drives a second time. The parties of one pin net share its wire, so two
/// pins' wires (`WireKind::Pin`) to one input are one driver; any other wire to an input that a wire drives is a
/// second driver, so an observer of a pin's wire that a value output drives as well has two (ports.md "Wiring").
fn second_driver(a: Driven, b: Driven) -> bool {
    (a.0, a.1, a.2) == (b.0, b.1, b.2) && !(a.3 == WireKind::Pin && b.3 == WireKind::Pin)
}

/// Checks the pin joins of `node` (the part `name`, at `at` among the parts) and counts each joined pin driven.
///
/// # Errors
/// A join to a host pin outside the description ([`BuildError::Unreachable`]), a pin number outside its pin array
/// ([`BuildError::PortOutOfRange`]).
fn joined(
    at: usize,
    (name, node): (&str, &dyn Node),
    driven: &mut Vec<Driven>,
) -> Result<(), BuildError> {
    let inputs = node.inputs();
    for join in node.header().state.pin_joins().iter() {
        if let Some(part) = net_of(join).outside() {
            return Err(BuildError::Unreachable {
                from: name.to_owned(),
                part,
            });
        }
        let (port, index) = join.pin;
        let (input, count) = inputs.get(port).copied().unwrap_or(("", 0));
        if index >= count {
            return Err(BuildError::PortOutOfRange {
                part: name.to_owned(),
                port: input,
                index: join.written,
            });
        }
        driven.push((at, port, index, WireKind::Pin));
    }
    Ok(())
}

/// The net `join` joins.
fn net_of(join: &PinJoin) -> Rc<dyn NetNode> {
    let net: &dyn Any = &*join.net;
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: pin-net-kind (a pin join's net is a `NetRef`: only the `Peer` impls of \
                  `PinNet` and `HostPin` record one)"
    )]
    let net = net.downcast_ref::<NetRef>().expect("a pin join's net");
    Rc::clone(&net.0)
}

/// Hands the delivery of every wire the parts of `nodes` recorded to `builder`: a value or stream wire's step as the
/// net from the source's slot and port to the receiver's slot and flat input port, a clock net's step as the
/// receiver of the clock net the source's clock output drives, a pin's wire as the join of both ports into one pin net
/// (the checked wires: [`check`] came first). Every wire has its step: a handle carries its typed end.
pub(super) fn nets(nodes: &[NamedNode], builder: &mut MachineBuilder) {
    for (from, node) in nodes.iter().filter_map(|(_, n)| Some((n.slot()?, n))) {
        let state = &node.header().state;
        let steps = state.take_steps();
        for (wire, step) in state.wires().iter().zip(steps) {
            let to = receiving(nodes, wire);
            match step {
                Delivery::Value(step) => builder.model_net(((from, step.port()), to), step),
                Delivery::Clock(port, step) => {
                    builder.model_clock((from, port), ClockSink::new(to.0, step));
                }
                Delivery::Pin(own, peer) => join(builder, &**node, ((from, own), (to.0, peer))),
            }
        }
    }
}

/// Joins each pin of the parts of `nodes` that joins a pin net or a host pin with that net's node (a pin port has
/// one node however many joins reach it, `PinSet::model_port`; the checked joins: [`check`] came first).
pub(super) fn pin_joins(nodes: &[NamedNode], builder: &mut MachineBuilder) {
    for (slot, node) in nodes.iter().filter_map(|(_, n)| Some((n.slot()?, n))) {
        let state = &node.header().state;
        let ends = state.take_pin_ends();
        for (join, ends) in state.pin_joins().iter().zip(ends) {
            let net = net_of(join);
            let pin = maker(&**node, ends.kind)(builder, (slot, ends));
            let net = net.node(builder);
            builder.pin_join(pin, net);
        }
    }
}

/// Makes every pin element of the `#[model]` parts of `nodes` a pin port (pin.md "Connect pins"), whether or not a
/// handle of it was taken: one that no wire or join reached keeps its node alone and resolves its own drive (a port
/// with a node keeps it, `PinSet::model_port`).
pub(super) fn pin_elements(nodes: &[NamedNode], builder: &mut MachineBuilder) {
    for (slot, node) in nodes.iter().filter_map(|(_, n)| Some((n.slot()?, n))) {
        for ends in node.header().state.take_pin_elements() {
            maker(&**node, ends.kind)(builder, (slot, ends));
        }
    }
}

/// The pin port `ends` of slot `slot` and the peer it is wired to join one pin net; `node` is the recording part,
/// which knows the wire's drive type (`Node::pin_maker`).
fn join(
    b: &mut MachineBuilder,
    node: &dyn Node,
    ((from, own), (to, peer)): ((usize, PinEnds), (usize, PinEnds)),
) {
    let maker = maker(node, own.kind);
    let a = maker(b, (from, own));
    let peer = maker(b, (to, peer));
    b.pin_join(a, peer);
}

/// How a pin port of `node` on a wire of drive type `kind` joins the machine's pin nets.
fn maker(node: &dyn Node, kind: std::any::TypeId) -> PinMaker {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: pin-drive-listed (a description lists the drive type of each of its pin \
                  pairs, `Description::Drives`, which generated code fills)"
    )]
    let maker = node
        .pin_maker(kind)
        .expect("a pin drive the description lists");
    maker
}

/// The receiving slot of `wire` and its flat input port: the ports of the inputs before its input, then its index.
fn receiving(nodes: &[NamedNode], wire: &WireRecord) -> (usize, usize) {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: description-added (`check` found the wire's receiver among the parts, and \
                  `Machine::build` adds every part before it wires any)"
    )]
    let (_, (_, node)) = part_of(nodes, &wire.to.0).expect("a checked wire's receiver");
    let before = node.inputs().into_iter().take(wire.to.1);
    let flat = before.map(|(_, count)| count).sum::<usize>() + wire.to.2;
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: description-added (a part with inputs is a `#[model]` part, added with its \
                  slot before any wire)"
    )]
    let slot = node.slot().expect("an added receiver's slot");
    (slot, flat)
}

/// The part among `nodes` that `wire` ends at, with its place, if it is one of them.
fn target<'n>(nodes: &'n [NamedNode], wire: &WireRecord) -> Option<(usize, &'n NamedNode)> {
    part_of(nodes, &wire.to.0)
}

/// The part among `nodes` whose state is `part`, with its place, if it is one of them.
fn part_of<'n>(nodes: &'n [NamedNode], part: &Weak<PartState>) -> Option<(usize, &'n NamedNode)> {
    let state = part.upgrade()?;
    let at = nodes
        .iter()
        .position(|(_, n)| n.header().state.id() == state.id())?;
    Some((at, &nodes[at]))
}

/// The slot of each `#[model]` part among the added `nodes`, by its part's id.
pub(super) fn part_slots(nodes: &[NamedNode]) -> PartSlots {
    let slots = nodes
        .iter()
        .filter_map(|(_, n)| n.slot().map(|s| (n.header().state.id(), s)));
    slots
        .map(|(id, s)| (id, crate::slot_id(s).index()))
        .collect()
}

/// The inputs of `nodes` that no port of `driven` drives, each part's followed by its master ports that no input of
/// the interconnects of `paths` attaches.
fn unconnected(
    nodes: &[NamedNode],
    driven: &[Driven],
    paths: &Paths,
) -> Vec<(String, &'static str)> {
    let mut open = Vec::new();
    for (at, (name, node)) in nodes.iter().enumerate() {
        for (port, (input, _)) in node.inputs().into_iter().enumerate() {
            if !driven.iter().any(|&(n, p, _, _)| (n, p) == (at, port)) {
                open.push((name.clone(), input));
            }
        }
        let ports = unattached(&**node, paths)
            .into_iter()
            .map(|port| (name.clone(), port));
        open.extend(ports);
    }
    open
}

/// The master ports of `node` that no input of the interconnects of `paths` attaches, by name. A port without a name
/// of its own (`""`: a `()` port, or a numbered group) is listed by its part's name alone, a numbered group once if
/// any of its ports is open, as an input group is.
fn unattached(node: &dyn Node, paths: &Paths) -> Vec<&'static str> {
    let id = node.header().state.id();
    let ports = node.master_ports().into_iter().enumerate();
    let open = ports.filter(|&(index, _)| !paths.attached(id, index));
    let mut names: Vec<_> = open.map(|(_, port)| port).collect();
    names.dedup();
    names
}

#[cfg(test)]
#[path = "wiring_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod delivery_tests;
