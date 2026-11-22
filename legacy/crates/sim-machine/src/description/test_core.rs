//! The test core of a harness in a description (testing.md "The harness machine"): the part in slot 0, whose master
//! ports are the inputs of the harness's interconnect, and, after every part was added, a recorder on each output of a
//! placed `#[model]` part that a typed handle was taken of (a clock output's on its clock net), and a party on the wire
//! of each unconnected pin pair that a typed handle was taken of (a host pin the harness drives).

use std::cell::RefCell;
use std::rc::Rc;

use sim_periph::__private::{History, RecorderStep};
use sim_periph::PortHandle;
use sim_periph::describe::PartState;
use sim_periph::middleware::MasterPorts;
use sim_periph::model::PortIndex;

use super::flatten::{Component, Flatten, Register};
use super::{Build, Header, NamedNode, Node};
use crate::builder::MachineBuilder;
use crate::error::BuildError;
use crate::harness::HostPin;
use crate::wire::ClockSink;

/// A port of the harness's test core: `P0` issues `h.access`, and `h.on(port)` issues on another
/// ([`Harness::on`](crate::Harness::on)); `h.port(port)` gives its `MasterPort` ([`Harness::port`](crate::Harness::port)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TestPort {
    /// The port of `h.access`.
    P0,
    /// The second port.
    P1,
    /// The third port.
    P2,
    /// The fourth port.
    P3,
}

impl TestPort {
    /// The ports in their order.
    pub(crate) const ALL: [Self; 4] = [Self::P0, Self::P1, Self::P2, Self::P3];
}

/// The test core's ports as a port group: each one's index is its position in [`TestPort`], its name the variant's.
impl PortIndex for TestPort {
    const COUNT: usize = Self::ALL.len();
    type Key = Self;

    fn index(self) -> usize {
        self as usize
    }

    fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    fn name(self) -> &'static str {
        match self {
            Self::P0 => "P0",
            Self::P1 => "P1",
            Self::P2 => "P2",
            Self::P3 => "P3",
        }
    }

    fn key_index(key: Self) -> usize {
        key.index()
    }
}

/// The slots, the recorders, and the pin parties the build gave the placed `#[model]` parts of a harness.
#[derive(Debug, Default)]
pub(crate) struct Wired {
    /// Each placed part's state and slot, in placement order.
    pub(crate) slots: Vec<(Rc<PartState>, usize)>,
    /// Each recorder: the part's state, the output's flat port, and the recorder's number in the test core.
    pub(crate) recorders: Vec<(Rc<PartState>, usize, usize)>,
    /// The empty history of each recorder, by its number, for the test core to install.
    pub(crate) histories: Vec<(usize, History)>,
    /// Each party of the test core on the wire of a pin: the part's state, the pin's numbers (its input half's
    /// position and element index), and the party's host pin.
    pub(crate) pins: Vec<(Rc<PartState>, (usize, usize), String)>,
    /// The slot of the test core: 0 in a harness, a slot of its own in a core bench.
    pub(crate) slot: usize,
}

/// The test core as a part of a description, with the `#[model]` parts it records: a harness's in slot 0
/// ([`TestCorePart::new`]), or a core bench's in a slot of its own beside the core ([`TestCorePart::beside`]).
pub(crate) struct TestCorePart(Rc<TestCoreNode>);

/// The recorders of a part: each output's flat port and its step.
type Recorders = Vec<(usize, RecorderStep)>;

/// A placed part with its recorders and the maker of its pins' parties.
type Placed = (Rc<PartState>, Recorders, HostPin);

struct TestCoreNode {
    header: Header,
    /// The placed `#[model]` parts with the recorders of their unconnected outputs, until the build wires them.
    placed: RefCell<Vec<Placed>>,
    /// What the build gave them.
    wired: RefCell<Wired>,
    /// It is the harness's core in slot 0, not a part beside the core of a core bench.
    core: bool,
}

impl TestCorePart {
    /// The test core of a harness whose placed `#[model]` parts are `placed` (each with the maker of its pins'
    /// parties), as wired now: it records each output a typed handle was taken of and no wire of its part delivers,
    /// and it is a party on the wire of each pin pair a typed handle was taken of and no wire of its part joins
    /// (testing.md "Ports of the test core").
    pub(crate) fn new(placed: Vec<(Rc<PartState>, HostPin)>) -> Self {
        Self::of(placed, true)
    }

    /// The test core of a core bench, in a slot of its own beside the core in slot 0: as [`TestCorePart::new`],
    /// recording the core `placed`.
    pub(crate) fn beside(placed: Vec<(Rc<PartState>, HostPin)>) -> Self {
        Self::of(placed, false)
    }

    /// The test core recording `placed`, in slot 0 if `core`.
    fn of(placed: Vec<(Rc<PartState>, HostPin)>, core: bool) -> Self {
        let mut count = 0;
        let placed = placed.into_iter().map(|(part, pins)| {
            let recorders = part.recorders(count);
            count += recorders.len();
            (part, recorders, pins)
        });
        Self(Rc::new(TestCoreNode {
            header: Header::new::<Self>(),
            placed: RefCell::new(placed.collect()),
            wired: RefCell::new(Wired::default()),
            core,
        }))
    }

    /// The slots, recorders, and pin parties the build gave the placed parts (empty before the build).
    pub(crate) fn take_wired(&self) -> Wired {
        self.0.wired.take()
    }

    /// The handle of its master port `port`, an input of the harness's interconnect.
    pub(crate) fn port(&self, port: TestPort) -> PortHandle<TestPort> {
        PortHandle::of::<Self>(&self.0.header.state, port)
    }
}

impl Node for TestCoreNode {
    fn header(&self) -> &Header {
        &self.header
    }

    fn add(&self, name: &str, b: &mut Build) -> Result<(), BuildError> {
        if self.core {
            b.builder.add_test_core(name.to_owned());
        } else {
            self.wired.borrow_mut().slot = b.builder.add_recorders(name.to_owned());
        }
        Ok(())
    }

    /// Its slot, which its master ports issue from: 0 in a harness, its own in a core bench (once added).
    fn slot(&self) -> Option<usize> {
        Some(self.wired.borrow().slot)
    }

    /// The recorders: on each unconnected output a typed handle of a placed part was taken of, a wire to the test
    /// core's slot; the parties: on each unconnected pin pair a typed handle was taken of, a host pin joined to it.
    fn wire(&self, nodes: &[NamedNode], b: &mut MachineBuilder) {
        let mut wired = self.wired.borrow_mut();
        let receiver = wired.slot;
        for (part, recorders, pins) in self.placed.take() {
            let (slot, node) = placed(nodes, &part);
            wired.slots.push((Rc::clone(&part), slot));
            for (port, step) in recorders {
                let recorder = wired.recorders.len();
                let history = record(b, (slot, port), (receiver, recorder), step);
                wired.recorders.push((Rc::clone(&part), port, recorder));
                wired.histories.push((recorder, history));
            }
            parties(b, (&part, slot, node), pins, &mut wired.pins);
        }
    }
}

/// The slot of the placed `#[model]` part `part` among `nodes`, and its node with its name.
fn placed<'n>(nodes: &'n [NamedNode], part: &Rc<PartState>) -> (usize, (&'n str, &'n dyn Node)) {
    let node = (nodes.iter()).find(|(_, n)| n.header().state.id() == part.id());
    let found = node.and_then(|(name, n)| n.slot().map(|s| (s, (name.as_str(), &**n))));
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: test-core-parts (the harness and the core bench list each part they \
                  register in their description, a `#[model]` part with a slot)"
    )]
    let found = found.expect("a placed part of the description");
    found
}

/// Wires `step`, the recorder `recorder` of output `port` of the part in slot `slot`, to the test core in slot
/// `receiver`; the empty history it records into.
fn record(
    b: &mut MachineBuilder,
    (slot, port): (usize, usize),
    (receiver, recorder): (usize, usize),
    step: RecorderStep,
) -> History {
    // The test core has no inputs: the recorder's number names its end (never a polled input).
    match step {
        RecorderStep::Value(step, history) => {
            b.model_net(((slot, port), (receiver, recorder)), step);
            history
        }
        RecorderStep::Clock(step, history) => {
            b.model_clock((slot, port), ClockSink::new(receiver, step));
            history
        }
    }
}

/// The parties of the test core on the wires of the unconnected pin pairs of `part` in slot `slot` (`node`, with its
/// name): a host pin `pins` makes, joined to each pin; each one's numbers and host pin into `parties`.
fn parties(
    b: &mut MachineBuilder,
    (part, slot, (name, node)): (&Rc<PartState>, usize, (&str, &dyn Node)),
    pins: HostPin,
    parties: &mut Vec<(Rc<PartState>, (usize, usize), String)>,
) {
    for ((number, index), ends) in part.open_pins() {
        let kind = ends.kind;
        let host = format!("test_core:{name}.{number}[{index}]");
        let own = node.pin_maker(kind).map(|make| make(b, (slot, ends)));
        let joined = own.zip(pins.add(b, kind, &host));
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: test-core-parts (a description lists the drive type of each of its \
                      pin pairs, generated code, so its node and its host pins make a pin of that type)"
        )]
        let (own, party) = joined.expect("a pin of the pair's drive type");
        b.pin_join(own, party);
        parties.push((Rc::clone(part), (number, index), host));
    }
}

/// The test core issues the harness's accesses on its four ports.
impl MasterPorts for TestCorePart {
    type Port = TestPort;
}

impl Component for TestCorePart {}

impl Register for TestCorePart {
    fn register(&self, at: &mut Flatten) {
        at.claim(Rc::clone(&self.0));
    }
}
