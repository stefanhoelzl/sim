//! The delivery of `#[model]` wires in a built machine (ports.md "Delivery", "Joining", "Cycles") on a hand-written
//! [`ModelDef`], as `#[model]` generates one: values to sampled and polled inputs, a stream to a stream input, a
//! value output that reads a polled input, fan-out, and a wire to its own source.
//!
//! `NodeModel` stays hand-written, not a `#[model]`: it tests the contract of [`ModelDef`] that the machine's
//! delivery relies on (its input and output tables, kept streams, and reaction dispatch) apart from the code the
//! macro generates.

use std::num::NonZeroU32;
use std::rc::Rc;

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_periph::__private::AnchorCommit;
use sim_periph::describe::{ConnectorHandle, InputHandle, OutputHandle, PartState};

use sim_periph::__private::MappedMemory;
use sim_periph::model::noted::NotedLines;
use sim_periph::model::{
    CellReader, Connector, Description, Dispatch, Effects, GuardKind, InputDef, InputField,
    InputKind, InputStore, Kept, KeptReader, KeptStream, KeptVisitor, ModelCellVisitor, ModelDef,
    ModelInput, ModelOutput, ModelStream, ModelStreamOutput, OutputDef, OutputSink, OutputSlot,
    Polled, PortTable, ReactionCall, ReactionDef, ReactionSource, Sampled, Stream, StreamDef,
    StreamInput,
};
use sim_periph::{
    Anchored, Bus, CatchUpRequest, Clock, Deferral, Freq, Instant, SimDuration, State, Step,
    TimelineExt as _,
};
use sim_periph_generic::FixedClock;

use crate::{Composite, Machine};
use osc::Osc;

/// A node by hand: `wave` rises from 1 to 2 at `edge` (never at 0); `cmd` (sampled) pushes each value it reacts to
/// into `tx`; `echo` is `vin` (polled) plus 10; `rx` (a sampled stream) adds its items to `sum`; `val` is polled.
struct Node {
    edge: u64,
    part: Rc<PartState>,
}

impl Node {
    fn new(edge: u64) -> Self {
        Self {
            edge,
            part: PartState::new(),
        }
    }

    fn wave(&self) -> OutputHandle<Self, u8> {
        OutputHandle::of(&self.part, WAVE)
    }

    fn echo(&self) -> OutputHandle<Self, u8> {
        OutputHandle::of(&self.part, ECHO)
    }

    fn tx(&self) -> OutputHandle<Self, Stream<u8>> {
        OutputHandle::stream(&self.part, TX)
    }

    fn cmd(&self) -> InputHandle<Self, u8> {
        InputHandle::of(&self.part, CMD)
    }

    fn vin(&self) -> InputHandle<Self, u8> {
        InputHandle::of(&self.part, VIN)
    }

    fn val(&self) -> InputHandle<Self, u8> {
        InputHandle::of(&self.part, VAL)
    }

    fn clk(&self) -> InputHandle<Self, Clock> {
        InputHandle::clock(&self.part, CLK)
    }

    fn rx(&self) -> InputHandle<Self, Stream<u8>> {
        InputHandle::stream(&self.part, RX)
    }
}

impl Description for Node {
    type Model = NodeModel;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Node";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> NodeModel {
        NodeModel {
            edge: State::new(self.edge),
            cmd: Sampled::default(),
            vin: Polled::default(),
            val: Polled::default(),
            rx: Sampled::default(),
            tx: Stream::default(),
            reacted: State::new(0),
            sum: State::new(0),
            irq: NotedLines::new(1, &0),
            notes: State::new(0),
            clk: Polled::default(),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

struct NodeModel {
    edge: State<u64>,
    cmd: Sampled<u8>,
    vin: Polled<u8>,
    val: Polled<u8>,
    rx: Sampled<Stream<u8>>,
    tx: Stream<u8>,
    reacted: State<u8>,
    sum: State<u8>,
    irq: NotedLines<u8>,
    notes: State<u8>,
    clk: Polled<Clock>,
}

impl NodeModel {
    /// The noted reaction of `irq`: it counts the notes it takes.
    fn take_irq(&mut self, _: &mut Effects<'_>) {
        while self.irq.pop().is_some() {
            *self.notes += 1;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Cmd,
    Rx,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Out {
    Wave,
    Echo,
    Burst,
}

#[derive(Default)]
struct Kepts {
    cmd: Kept<Sampled<u8>>,
    rx: KeptStream<u8>,
}

impl InputStore<NodeModel> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut NodeModel, v: &mut V) {
        v.slot(0, &mut self.cmd, &mut m.cmd);
        v.stream(3, &mut self.rx, &mut m.rx);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.slot(&self.cmd);
        v.stream(&self.rx);
    }
}

struct Outs {
    wave: OutputSlot<u8>,
    echo: OutputSlot<u8>,
    burst: OutputSlot<u8>,
}

impl Default for Outs {
    fn default() -> Self {
        Self {
            wave: OutputSlot::new(1),
            echo: OutputSlot::new(1),
            burst: OutputSlot::new(1),
        }
    }
}

const CMD: ModelInput<NodeModel, u8> = ModelInput {
    input: 0,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.cmd.at(p, &mut m.cmd)),
};
const VIN: ModelInput<NodeModel, u8> = ModelInput {
    input: 1,
    index: 0,
    field: InputField::Polled(|m, _| m.vin.cell()),
};
const VAL: ModelInput<NodeModel, u8> = ModelInput {
    input: 2,
    index: 0,
    field: InputField::Polled(|m, _| m.val.cell()),
};
const RX: ModelStream<NodeModel, u8> = ModelStream {
    input: 3,
    field: StreamInput::Sampled((|i: &mut Kepts| &mut i.rx, |m| &mut m.rx)),
};
const WAVE: ModelOutput<NodeModel, u8> = ModelOutput {
    output: 0,
    index: 0,
    slot: |o| &o.wave,
};
const ECHO: ModelOutput<NodeModel, u8> = ModelOutput {
    output: 1,
    index: 0,
    slot: |o| &o.echo,
};
const IRQ: ModelInput<NodeModel, u8> = ModelInput {
    input: 4,
    index: 0,
    field: InputField::Noted(|m| &mut m.irq),
};
const BURST: ModelOutput<NodeModel, u8> = ModelOutput {
    output: 2,
    index: 0,
    slot: |o| &o.burst,
};
const CLK: ModelInput<NodeModel, Anchored<Clock>> = ModelInput {
    input: 5,
    index: 0,
    field: InputField::Polled(|m, _| m.clk.cell()),
};
const TX: ModelStreamOutput<NodeModel, u8> = ModelStreamOutput {
    stream: 0,
    index: 0,
    field: |m, _| &m.tx,
};

/// An input `name` of `kind`.
const fn input(name: &'static str, kind: InputKind<NodeModel>) -> InputDef<NodeModel> {
    InputDef {
        survives: &[],
        name,
        count: 1,
        kind,
    }
}

/// Sampled on the root clock at the first edge.
const SAMPLED: InputKind<NodeModel> = InputKind::Sampled {
    clock: None,
    edges: NonZeroU32::MIN,
};

impl ModelDef for NodeModel {
    type Description = Node;
    type Reset = ();
    type Reaction = On;
    type Output = Out;
    type Inputs = Kepts;
    type Outputs = Outs;
    const REGISTERS: Option<MappedMemory<Self>> = None;
    const PORTS: PortTable<Self> = PortTable {
        inputs: &[
            input("cmd", SAMPLED),
            input("vin", InputKind::Polled),
            input("val", InputKind::Polled),
            input("rx", SAMPLED),
            input(
                "irq",
                InputKind::Noted {
                    wake: None,
                    noted: |m| m.irq.is_noted(),
                    drain: Self::take_irq,
                    rejoin: |m, at| m.irq.rejoin(at),
                },
            ),
            input("clk", InputKind::Polled),
        ],
        outputs: &[
            OutputDef {
                name: "wave",
                which: Out::Wave,
                count: 1,
            },
            OutputDef {
                name: "echo",
                which: Out::Echo,
                count: 1,
            },
            OutputDef {
                name: "burst",
                which: Out::Burst,
                count: 1,
            },
        ],
        streams: &[StreamDef {
            name: "tx",
            ports: 1,
            place: |m, _| m.tx.place(),
            count: |m, _| m.tx.count(),
            release: |m, _, seen| m.tx.release(seen),
        }],
        reactions: &[
            ReactionDef {
                source: ReactionSource::Input(0),
                which: On::Cmd,
                guard: GuardKind::None,
            },
            ReactionDef {
                source: ReactionSource::Input(3),
                which: On::Rx,
                guard: GuardKind::None,
            },
        ],
    };

    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, On, C>, _: &mut Effects<'_>) {
        let inputs = call.call.inputs();
        match call.which {
            On::Cmd => {
                *self.reacted += 1;
                self.tx.push(inputs.cmd.change(call.call.port()).to());
            }
            On::Rx => *self.sum += inputs.rx.items().iter().sum::<u8>(),
        }
    }

    fn output<S: OutputSink>(&self, which: Out, _: usize, o: &mut Outs, sink: &mut S) {
        match which {
            Out::Wave => {
                let edge = *self.edge;
                let wave =
                    Step::now(1).then_at(Instant::from_ps(edge), if edge == 0 { 1 } else { 2 });
                sink.put_timeline(&mut o.wave, wave.map(|v| v));
            }
            Out::Echo => sink.put(&mut o.echo, *self.vin + 10),
            Out::Burst => {
                let at = |n: u64| Instant::from_ps(*self.edge + 1_000 + n);
                let on = u8::from(*self.edge != 0);
                let burst = Step::now(0).then_at(at(0), on).then_at(at(1), 0);
                let burst = burst
                    .then_at(at(2), on)
                    .then_at(at(3), 0)
                    .then_at(at(4), on);
                sink.put_timeline(&mut o.burst, burst.map(|v| v));
            }
        }
    }

    fn reset_cells(&mut self, (): ()) {}

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(&mut self.edge);
        v.cell(self.cmd.cell());
        v.cell(self.vin.cell());
        v.cell(self.val.cell());
        v.cell(self.rx.cell());
        v.stream(&mut self.tx);
        v.cell(&mut self.reacted);
        v.cell(&mut self.sum);
        v.noted(&mut self.irq);
        v.cell(&mut self.notes);
        v.cell(self.clk.cell());
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(&self.edge);
        v.cell(self.cmd.cell_ref());
        v.cell(self.vin.cell_ref());
        v.cell(self.val.cell_ref());
        v.cell(self.rx.cell_ref());
        v.stream(&self.tx);
        v.cell(&self.reacted);
        v.cell(&self.sum);
        v.noted(&self.irq);
        v.cell(&self.notes);
        v.cell(self.clk.cell_ref());
    }

    type Anchors = ();
    const CONTINUOUS: usize = 0;

    fn commit_anchors(&mut self, _: &mut AnchorCommit<'_>) {}

    const CLOCK_OUTPUTS: &'static [Option<usize>] = &[];

    fn continuous_clock(&self, _: usize) -> Option<Anchored<Clock>> {
        None
    }

    fn visit_clocks(&self, mut visit: impl FnMut(usize, &Anchored<Clock>)) {
        visit(5, &self.clk);
    }

    fn deferral(&mut self) -> Option<&mut Deferral> {
        None
    }

    fn on_catch_up(&mut self, _: CatchUpRequest, _: &mut dyn Bus) {}
}

/// A clocked core and three nodes; `a` rises at 5 ns.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    a: Node,
    b: Node,
    c: Node,
}

fn board(edge: u64) -> Board {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    Board {
        cpu,
        hclk,
        a: Node::new(edge),
        b: Node::new(0),
        c: Node::new(0),
    }
}

/// What a node received: `cmd`, `vin`, `val`, its reactions to `cmd`, and the sum of `rx`'s items.
fn seen(m: &Machine, name: &str) -> (u8, u8, u8, u8, u8) {
    let node = m.model(m.find::<Node>(name).expect("a node"));
    (*node.cmd, *node.vin, *node.val, *node.reacted, *node.sum)
}

/// `a.wave` to `b.cmd` and `b.vin`, `b.echo` to `c.val`, `b.tx` to `c.rx`.
fn chain(edge: u64) -> Machine {
    let board = board(edge);
    board.a.wave().to(board.b.cmd());
    board.a.wave().to(board.b.vin());
    board.b.echo().to(board.c.val());
    board.b.tx().to(board.c.rx());
    Machine::build(&board).expect("the board builds")
}

#[test]
fn a_build_joins_every_wired_input_with_no_reaction() {
    let m = chain(5_000);
    assert_eq!(
        seen(&m, "b"),
        (1, 1, 0, 0, 0),
        "cmd and vin joined to the wave, no reaction"
    );
    assert_eq!(
        seen(&m, "c"),
        (0, 0, 11, 0, 0),
        "val joined to b's echo of vin"
    );
}

#[test]
fn a_change_reaches_polled_inputs_in_its_instant_and_sampled_ones_at_their_edge() {
    let mut m = chain(5_000);
    m.run_for(SimDuration::from_ps(10_000)).expect("the run");
    assert_eq!(seen(&m, "b"), (2, 2, 0, 1, 0), "the rise reacted once");
    assert_eq!(
        seen(&m, "c"),
        (0, 0, 12, 0, 2),
        "echo followed vin, rx took the pushed item"
    );
}

#[test]
fn a_wire_to_its_own_source_joins_and_delivers() {
    let board = board(5_000);
    board.a.wave().to(board.a.vin());
    board.a.tx().to(board.a.rx());
    board.a.wave().to(board.a.cmd());
    let mut m = Machine::build(&board).expect("the board builds");
    assert_eq!(seen(&m, "a"), (1, 1, 0, 0, 0));
    m.run_for(SimDuration::from_ps(10_000)).expect("the run");
    assert_eq!(seen(&m, "a"), (2, 2, 0, 1, 2), "its own stream came back");
}

/// An author's connector: the asking half gives a value and takes a stream back.
struct Ask;
/// The mirror of [`Ask`].
struct Grant;

impl Connector for Ask {
    type In = Sampled<Stream<u8>>;
    type Out = u8;
    type Mirror = Grant;
}

impl Connector for Grant {
    type In = Sampled<u8>;
    type Out = Stream<u8>;
    type Mirror = Ask;
}

#[test]
fn a_connector_delivers_both_halves_of_one_to() {
    let board = board(5_000);
    let ask = ConnectorHandle::<Node, Ask>::of(&board.a.part, (RX, WAVE));
    ask.to(ConnectorHandle::<Node, Grant>::of(&board.b.part, (CMD, TX)));
    let mut m = Machine::build(&board).expect("the board builds");
    assert_eq!(seen(&m, "b").0, 1, "the asking half joined");
    m.run_for(SimDuration::from_ps(10_000)).expect("the run");
    assert_eq!(seen(&m, "b").3, 1, "the granting half reacted to the rise");
    assert_eq!(
        seen(&m, "a").4,
        2,
        "and its stream came back to the asking half"
    );
}

#[test]
fn a_fifth_noted_change_before_the_receivers_entry_wakes_it_once() {
    let board = board(5_000);
    OutputHandle::<Node, u8>::of(&board.a.part, BURST)
        .to(InputHandle::<Node, u8>::of(&board.c.part, IRQ));
    let mut m = Machine::build(&board).expect("the board builds");
    m.run_for(SimDuration::from_ps(10_000)).expect("the run");
    assert_eq!(m.overflow_wakes(), 1, "one wake for five changes");
    let c = m.model(m.find::<Node>("c").expect("c"));
    assert_eq!(*c.notes, 4, "the wake took the four buffered changes");
}

#[test]
fn a_wire_shows_its_source_port() {
    let board = board(5_000);
    board.a.tx().to(board.b.rx());
    let step = format!("{:?}", board.a.part.take_steps()[0]);
    assert_eq!(step, "Value(Wire { port: 3, .. })");
}

/// A clock: 1 MHz, 2 MHz from 3 ns on.
#[sim_regs_macro::model]
pub mod osc {
    use sim_periph::{Clock, Instant, State, Step, Timeline};

    /// The clock's description.
    pub struct Osc {}

    struct Model {
        fast: State<bool>,
        /// When it switches to 2 MHz.
        #[default(Instant::from_ps(3_000))]
        switch: State<Instant>,
    }

    impl Model {
        /// The clock: 2 MHz once `fast`, 1 MHz before.
        #[continuous]
        pub fn clk(&self) -> Clock {
            let hz = if *self.fast { 2_000_000 } else { 1_000_000 };
            Clock::root().ratio(hz, 1_000_000_000_000)
        }

        /// Low, then high at `switch`: the switch to 2 MHz.
        fn switch_at(&self) -> impl Timeline<Value = bool> {
            Step::now(false).then_at(*self.switch, true)
        }

        #[on(self.switch_at())]
        fn switched(&mut self) {
            *self.fast = true;
        }
    }
}

/// A clocked core, a clock, and a node.
#[derive(Composite)]
struct Clocked {
    cpu: CortexM,
    hclk: FixedClock,
    osc: Osc,
    a: Node,
}

#[test]
fn a_clock_output_drives_a_polled_clock_input_from_the_build_on() {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let board = Clocked {
        cpu,
        hclk,
        osc: Osc::default(),
        a: Node::new(5_000),
    };
    board.osc.clk().to(board.a.clk());
    let mut m = Machine::build(&board).expect("the board builds");
    let rate = |m: &Machine| m.model(m.find::<Node>("a").expect("a")).clk.freq();
    assert_eq!(rate(&m), Freq::hz(1_000_000).ok(), "joined at the build");
    assert!(!m.unconnected().contains(&("a".to_owned(), "clk")));
    m.run_for(SimDuration::from_ps(10_000)).expect("the run");
    assert_eq!(rate(&m), Freq::hz(2_000_000).ok(), "the change arrived");
}
