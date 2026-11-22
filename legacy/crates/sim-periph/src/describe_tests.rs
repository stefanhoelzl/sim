use super::*;
use crate::model::{
    CellReader, Dispatch, InputField, ModelCellVisitor, OutputSlot, Polled, ReactionCall,
    ReactionInputs, ResetKind,
};
use crate::time::anchors::{AnchorCommit, Continued};
use crate::{Bus, BusError, CatchUpRequest, Instant, MappedMemory, State};

/// A description by hand, as `#[model]` generates one: a part with one parameter.
struct Lamp {
    watts: u32,
    part: Rc<PartState>,
}

impl Lamp {
    fn new(watts: u32) -> Self {
        Self {
            watts,
            part: PartState::new(),
        }
    }
}

impl Description for Lamp {
    type Model = LampModel;
    type Params = u32;
    type Drives = ();
    const NAME: &'static str = "Lamp";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &u32 {
        &self.watts
    }

    fn create(&self) -> LampModel {
        LampModel {
            watts: State::new(self.watts),
            clk: Polled::default(),
            power: Polled::default(),
            lit: Polled::default(),
            on: Polled::default(),
            step: Polled::default(),
        }
    }
}

struct LampModel {
    watts: State<u32>,
    clk: Polled<Clock>,
    power: Polled<u32>,
    lit: Polled<crate::Level>,
    on: Polled<bool>,
    step: Polled<u8>,
}

/// The slots of the lamp's value outputs, which the typed ends below name.
struct LampOutputs {
    watts: OutputSlot<u32>,
    pull: OutputSlot<Pull>,
    on: OutputSlot<bool>,
    step: OutputSlot<u8>,
}

impl Default for LampOutputs {
    fn default() -> Self {
        Self {
            watts: OutputSlot::new(1),
            pull: OutputSlot::new(1),
            on: OutputSlot::new(1),
            step: OutputSlot::new(1),
        }
    }
}

/// The typed ends of the lamp's ports at the numbers a test gives, as its generated entries would be: every handle
/// carries one. The tests here record wires; no machine delivers them.
fn watts_out(output: u16, index: usize) -> ModelOutput<LampModel, u32> {
    ModelOutput {
        output,
        index,
        slot: |o| &o.watts,
    }
}

fn pull_out(output: u16, index: usize) -> ModelOutput<LampModel, Pull> {
    ModelOutput {
        output,
        index,
        slot: |o| &o.pull,
    }
}

fn on_out(output: u16, index: usize) -> ModelOutput<LampModel, bool> {
    ModelOutput {
        output,
        index,
        slot: |o| &o.on,
    }
}

fn step_out(output: u16, index: usize) -> ModelOutput<LampModel, u8> {
    ModelOutput {
        output,
        index,
        slot: |o| &o.step,
    }
}

fn power_in(input: u16, index: usize) -> ModelInput<LampModel, u32> {
    ModelInput {
        input,
        index,
        field: InputField::Polled(|m, _| m.power.cell()),
    }
}

fn lit_in(input: u16, index: usize) -> ModelInput<LampModel, crate::Level> {
    ModelInput {
        input,
        index,
        field: InputField::Polled(|m, _| m.lit.cell()),
    }
}

fn on_in(input: u16, index: usize) -> ModelInput<LampModel, bool> {
    ModelInput {
        input,
        index,
        field: InputField::Polled(|m, _| m.on.cell()),
    }
}

fn step_in(input: u16, index: usize) -> ModelInput<LampModel, u8> {
    ModelInput {
        input,
        index,
        field: InputField::Polled(|m, _| m.step.cell()),
    }
}

impl ModelDef for LampModel {
    type Description = Lamp;
    type Reset = ();
    type Reaction = ();
    type Output = ();
    type Inputs = ();
    type Outputs = LampOutputs;
    const REGISTERS: Option<MappedMemory<Self>> = None;

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(&mut self.watts);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(&self.watts);
    }

    // Every other member is the default: no reactions, no resets of its own, no anchors, clocks, or deferral.
    type Anchors = ();
}

#[test]
fn a_hand_written_description_lists_no_pin_ends_and_its_model_keeps_no_resolution() {
    // A lone pin (ports.md "Guarantees"): only generated code lists a model's pin elements; a hand-written one's
    // pins stay as they were.
    let lamp = Lamp::new(7);
    assert!(Lamp::pin_ends().is_empty());
    let part = DescribedPart::new(&lamp);
    assert!(part.state().take_pin_elements().is_empty());
    let model = part.take_model().unwrap();
    assert_eq!(model.pin_level(0, 0), None, "no input is a pin pair's half");
}

#[test]
fn a_described_part_hands_its_model_once_and_shows_its_name() {
    let lamp = Lamp::new(7);
    let part = DescribedPart::new(&lamp);
    assert!(
        Rc::ptr_eq(&lamp.part, &part.state),
        "the description's own state"
    );
    assert!(!part.state().claimed());
    assert_eq!(format!("{part:?}"), r#"DescribedPart("Lamp")"#);
    assert_eq!(*part.take_model().unwrap().watts, 7);
    assert!(part.take_model().is_none());
    assert_eq!((*lamp.params(), lamp.extent()), (7, None));
}

#[test]
fn a_part_state_is_claimed_once_and_built_once() {
    let state = PartState::new();
    assert_eq!((state.claimed(), state.built()), (false, false));
    assert!(!state.claim(), "no composite had it");
    assert!(state.claim(), "the second claim finds the first");
    assert!(state.claimed());
    state.set_built();
    assert!(state.built());
}

#[test]
fn a_wire_of_group_handles_records_both_ports_and_the_number_as_written() {
    let (a, b) = (Lamp::new(1), Lamp::new(2));
    let out =
        OutputHandle::<Lamp, u32>::of_at(&a.part, |i| watts_out(2, i), PortAt::numbered(1, 5));
    out.to(InputHandle::<Lamp, u32>::of_at(
        &b.part,
        |i| power_in(0, i),
        PortAt::numbered(3, 7),
    ));
    let wire = &a.part.wires()[0];
    assert_eq!((wire.from, wire.to.2, wire.written), ((2, 1), 3, 7));
}

#[test]
fn a_part_state_finds_the_source_of_a_wire_into_it_outside_the_description() {
    let (a, b) = (Lamp::new(1), Lamp::new(2));
    OutputHandle::<Lamp, u32>::of(&a.part, watts_out(0, 0))
        .to(InputHandle::<Lamp, _>::of(&b.part, power_in(0, 0)));
    assert_eq!(b.part.outside(), Some(std::any::type_name::<Lamp>()));
    assert_eq!(
        a.part.outside(),
        None,
        "the wire from a part is checked at its record"
    );
    a.part.claim();
    assert_eq!(b.part.outside(), None);
}

/// Behind the layer, a present model that refuses nothing and records every call, so a refusal is the layer's.
#[test]
fn the_window_layer_of_a_model_without_registers_refuses_every_access() {
    let layer = crate::PolicyLayer::of_model::<LampModel>();
    let mut behind = crate::bus_policy::tests::Behind::new(true, None);
    for (offset, size, data) in [
        (0, crate::Size::Word, None),
        (6, crate::Size::Byte, Some(1)),
    ] {
        assert_eq!(layer.route(offset, size), None);
        let req = crate::Request::new(offset, size, data, Instant::ZERO, crate::Attrs::PRIVILEGED);
        assert_eq!(layer.access(&req, &mut behind), Err(BusError::Unmapped));
    }
    assert!(
        behind.calls().is_empty(),
        "nothing reaches the model or the log"
    );
}

#[test]
fn a_model_def_by_default_resets_commits_and_clocks_nothing() {
    let mut model = Lamp::new(3).create();
    model.reset_cells(());
    assert_eq!(
        *model.watts, 3,
        "a model that never resets itself writes nothing"
    );
    let (mut memos, cells) = (
        crate::track::MemoTable::new(0),
        crate::track::CellTable::default(),
    );
    let commit = &mut AnchorCommit::new(
        memos.with(&cells, Instant::ZERO),
        0,
        Instant::ZERO,
        Continued::All,
    );
    model.commit_anchors(commit);
    assert_eq!(*model.watts, 3, "no anchors to commit");
    assert_eq!(
        (LampModel::CONTINUOUS, LampModel::CLOCK_OUTPUTS),
        (0, &[][..])
    );
    assert!(model.continuous_clock(0).is_none());
    assert!(model.deferral().is_none());
    assert_eq!(<() as ResetKind>::ALL, [()]);
    assert_eq!(<() as ResetKind>::index(()), 0);
}

#[test]
fn a_model_def_by_default_visits_no_clock_and_catches_up_nothing() {
    let mut model = Lamp::new(3).create();
    let mut clocks = 0;
    model.visit_clocks(|_, _| clocks += 1);
    assert_eq!(clocks, 0, "no clock inputs");
    let req = CatchUpRequest {
        exact: false,
        batch: false,
    };
    let mut bus = crate::MemBus::default();
    model.on_catch_up(req, &mut bus);
    assert!(bus.accesses().is_empty(), "no catch-up reaches the bus");
    assert_eq!(*model.watts, 3, "no catch-up writes the model");
}

/// A call by hand: no kept inputs, the first port, and a bus of its own.
struct Call(crate::MemBus);

impl ReactionInputs<LampModel> for Call {
    fn inputs(&self) -> &() {
        &()
    }

    fn port(&self) -> usize {
        0
    }
}

impl ReactionCall<LampModel> for Call {
    fn bus(&mut self) -> &mut dyn Bus {
        &mut self.0
    }

    fn due(&self) -> Instant {
        Instant::ZERO
    }
}

#[test]
fn a_reaction_call_hands_the_port_the_change_and_the_bus() {
    let dispatch = Dispatch {
        which: (),
        call: &mut Call(crate::MemBus::default()),
    };
    assert_eq!(dispatch.which, ());
    let _: &mut dyn Bus = dispatch.call.bus();
    assert!(
        dispatch.call.0.accesses().is_empty(),
        "the call's own bus, unused"
    );
    let mut model = Lamp::new(3).create();
    let mut warnings = Vec::new();
    model.react(dispatch, &mut crate::model::Effects::new(&mut warnings));
    assert_eq!(
        (*model.watts, warnings.len()),
        (3, 0),
        "a model without reactions runs none"
    );
    let call = Call(crate::MemBus::default());
    assert_eq!((call.inputs(), call.port()), (&(), 0));
}

/// A request line and its mirror, as a DMA handshake's halves: `Ask` drives a level and takes an acknowledge.
struct Ask;
struct Grant;

impl crate::model::Connector for Ask {
    type In = bool;
    type Out = u8;
    type Mirror = Grant;
}

impl crate::model::Connector for Grant {
    type In = u8;
    type Out = bool;
    type Mirror = Ask;
}

/// A wire as the tests show it: source port, target state, target port, kind.
type Shown = ((usize, usize), *const PartState, (usize, usize), WireKind);

/// The wires `part` recorded.
fn wires(part: &PartState) -> Vec<Shown> {
    part.wires()
        .iter()
        .map(|w| (w.from, w.to.0.as_ptr(), (w.to.1, w.to.2), w.kind))
        .collect()
}

#[test]
fn to_records_each_wire_in_its_source_and_fans_out() {
    let (a, b, c) = (Lamp::new(1), Lamp::new(2), Lamp::new(3));
    let out = || OutputHandle::<Lamp, u32>::of(&a.part, watts_out(2, 1));
    out().to(InputHandle::<Lamp, _>::of(&b.part, power_in(0, 0)));
    out().to(InputHandle::<Lamp, _>::of(&c.part, power_in(1, 5)));
    assert_eq!(
        wires(&a.part),
        [
            ((2, 1), Rc::as_ptr(&b.part), (0, 0), WireKind::Value),
            ((2, 1), Rc::as_ptr(&c.part), (1, 5), WireKind::Value),
        ]
    );
    assert!(wires(&b.part).is_empty(), "a receiver records nothing");
    assert_eq!(
        a.part.wires()[0].receiver,
        std::any::type_name::<Lamp>(),
        "the receiver's type, for the build's errors"
    );
}

#[test]
fn a_connector_wires_both_halves_in_one_to() {
    let (a, b) = (Lamp::new(1), Lamp::new(2));
    let ask = ConnectorHandle::<Lamp, Ask>::of(&a.part, (on_in(3, 2), step_out(6, 2)));
    ask.to(ConnectorHandle::<Lamp, Grant>::of(
        &b.part,
        (step_in(5, 0), on_out(7, 0)),
    ));
    assert_eq!(
        wires(&a.part),
        [((6, 2), Rc::as_ptr(&b.part), (5, 0), WireKind::Connector)],
        "the output half of the source drives the mirror's input half"
    );
    assert_eq!(
        wires(&b.part),
        [((7, 0), Rc::as_ptr(&a.part), (3, 2), WireKind::Connector)],
        "and the mirror's output half the source's input half"
    );
}

/// A part state shows the pin pairs a handle was taken of by their numbers; the party behind each, a closure, shows
/// only its name.
#[test]
fn a_part_state_shows_its_pin_parties_by_their_numbers() {
    let lamp = Lamp::new(1);
    let _pin = PinHandle::<Lamp, Pull>::of(&lamp.part, (lit_in(4, 2), pull_out(4, 2)));
    let shown = format!("{:?}", lamp.part);
    assert!(
        shown.contains("pins: RefCell { value: [((4, 2), PinParty)] }"),
        "{shown}"
    );
}

#[test]
fn a_pin_joins_a_pin_both_ways_and_an_observer_one_way() {
    let (a, b, c) = (Lamp::new(1), Lamp::new(2), Lamp::new(3));
    let pin = |l: &Lamp| PinHandle::<Lamp, Pull>::of(&l.part, (lit_in(4, 0), pull_out(4, 0)));
    pin(&a).to(pin(&b));
    pin(&a).to(InputHandle::<Lamp, _>::of(&c.part, lit_in(1, 0)));
    assert_eq!(
        wires(&a.part),
        [
            ((4, 0), Rc::as_ptr(&b.part), (4, 0), WireKind::Pin),
            ((4, 0), Rc::as_ptr(&c.part), (1, 0), WireKind::Pin),
        ]
    );
    assert_eq!(
        wires(&b.part),
        [((4, 0), Rc::as_ptr(&a.part), (4, 0), WireKind::Pin)],
        "the other party drives the first"
    );
    assert!(wires(&c.part).is_empty(), "an observer never drives");
}

/// The polled clock input of `LampModel`, as its entry gives it.
const LAMP_CLK: crate::model::ModelInput<LampModel, Anchored<Clock>> = crate::model::ModelInput {
    input: 0,
    index: 0,
    field: crate::model::InputField::Polled(|m, _| m.clk.cell()),
};

#[test]
fn a_clock_output_records_its_clock_net_with_the_receiver_s_step() {
    let (a, b, c) = (Lamp::new(1), Lamp::new(2), Lamp::new(3));
    let out = ModelClockOutput::<LampModel>::new(5);
    assert_eq!(
        (format!("{:?}", out.clone()), out.port()),
        ("ModelClockOutput { port: 5 }".to_owned(), 5)
    );
    let clk = || OutputHandle::<Lamp, Clock>::clock(&a.part, out);
    clk().to(InputHandle::<Lamp, Clock>::clock(&b.part, LAMP_CLK));
    clk().to(InputHandle::<Lamp, Clock>::clock(&c.part, LAMP_CLK));
    assert_eq!(
        wires(&a.part),
        [
            ((5, 0), Rc::as_ptr(&b.part), (0, 0), WireKind::Value),
            ((5, 0), Rc::as_ptr(&c.part), (0, 0), WireKind::Value),
        ],
        "the source port is the clock output's flat port"
    );
    let taken = a.part.take_steps();
    assert_eq!(
        format!("{:?}", taken[0]),
        "Clock(5, ClockWire { port: 0, .. })",
        "a clock net from port 5 into the input's flat port"
    );
    assert_eq!(taken.len(), 2, "every wire has its step");
    assert!(
        a.part.take_steps().is_empty(),
        "the build takes the steps once"
    );
    assert_eq!(a.part.wires().len(), 2, "the records stay");
}

#[test]
fn handles_show_the_description_and_the_port() {
    let lamp = Lamp::new(1);
    let name = std::any::type_name::<Lamp>();
    let show = |handle: &str, port: u16, index: u32| {
        format!("{handle} {{ part: {name:?}, port: {port}, index: {index} }}")
    };
    let part = &lamp.part;
    assert_eq!(
        format!("{:?}", OutputHandle::<Lamp, u32>::of(part, watts_out(1, 2))),
        show("OutputHandle", 1, 2)
    );
    assert_eq!(
        format!("{:?}", InputHandle::<Lamp, u32>::of(part, power_in(0, 0))),
        show("InputHandle", 0, 0)
    );
    assert_eq!(
        format!(
            "{:?}",
            ConnectorHandle::<Lamp, Ask>::of(part, (on_in(3, 1), step_out(4, 1)))
        ),
        format!("ConnectorHandle {{ part: {name:?}, input: 3, output: 4, index: 1, .. }}")
    );
    assert_eq!(
        format!(
            "{:?}",
            PinHandle::<Lamp, Pull>::of(part, (lit_in(4, 9), pull_out(4, 9)))
        ),
        show("PinHandle", 4, 9)
    );
}

/// A pin drive by hand: a party pulls its wire high or leaves it; the wire is clean high where any party pulls, else
/// clean low (a pin's wire resolves to a [`crate::Resolved`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Pull(bool);

impl crate::Resolve for Pull {
    type Level = crate::Resolved;

    fn resolve(drives: &[Self], _: &crate::Resolved) -> crate::Resolved {
        let level = crate::Level::from(drives.iter().any(|d| d.0));
        crate::Resolved::new(crate::DigitalLevel::Clean(level))
    }
}

/// A polled clock group's handle carries the typed end of its element and the number as written.
#[test]
fn a_clock_input_of_a_group_carries_its_element_s_end() {
    let lamp = Lamp::new(1);
    let end = |index| crate::model::ModelInput { index, ..LAMP_CLK };
    let input = InputHandle::<Lamp, Clock>::clock_at(&lamp.part, end, PortAt::numbered(2, 9));
    assert_eq!((input.number(), input.end().index), ((0, 2), 2));
    let out = OutputHandle::<Lamp, Clock>::clock(&lamp.part, ModelClockOutput::new(5));
    out.to(input);
    assert_eq!(lamp.part.wires()[0].written, 9, "the number as written");
}
