//! Pin pairs of `#[model]` parts in a built machine (ports.md "The pin pair").
//!
//! On a hand-written [`ModelDef`], as `#[model]` generates one (pin-usage.md "Parties and observers"): two parties
//! resolve (a strong low wins), an observer reads and never drives, a sampled pin reacts at its edge, and a polled
//! pin reads the resolved level, its own drive included, with no reaction.
//!
//! `PadModel` stays hand-written, not a `#[model]`: it tests the contract of [`ModelDef`] that the machine's pin
//! pairs rely on (the pin's input half, its drive output, and their port table) apart from the code the macro
//! generates; [`super::pin_pairs`] tests pin pairs through the handles `#[model]` generates.

use std::num::NonZeroU32;
use std::rc::Rc;

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_iface::Drive;
use sim_periph::__private::AnchorCommit;
use sim_periph::__private::MappedMemory;
use sim_periph::describe::{InputHandle, PartState, PinHandle};
use sim_periph::model::{
    CellReader, Description, Dispatch, Effects, GuardKind, InputDef, InputField, InputKind,
    InputStore, Kept, KeptReader, KeptVisitor, ModelCellVisitor, ModelDef, ModelInput, ModelOutput,
    OutputDef, OutputSink, OutputSlot, Pin, Polled, PortTable, ReactionCall, ReactionDef,
    ReactionSource, Sampled,
};
use sim_periph::{
    Anchored, Bus, CatchUpRequest, Clock, Deferral, Freq, Instant, Level, SimDuration, State, Step,
    TimelineExt as _,
};
use sim_periph_generic::FixedClock;

use sim_machine::{Composite, Machine};

/// The drive of one pin: `first`, then `then` from `at` ps on.
#[derive(Clone, Copy)]
struct Plan {
    first: Drive,
    then: Drive,
    at: u64,
}

/// Releases its pin for good.
const IDLE: Plan = Plan {
    first: Drive::Released,
    then: Drive::Released,
    at: 0,
};

/// A pad by hand: `pa` (a sampled pin pair) and `pb` (a polled one) drive by their plans; `obs` is a plain sampled
/// level input. The reactions count the changes of `pa` and of `obs`.
struct Pad {
    plans: [Plan; 2],
    part: Rc<PartState>,
}

impl Pad {
    fn new(pa: Plan, pb: Plan) -> Self {
        Self {
            plans: [pa, pb],
            part: PartState::new(),
        }
    }

    fn pa(&self) -> PinHandle<Self, Drive> {
        PinHandle::of(&self.part, (PA, PA_DRIVE))
    }

    fn pb(&self) -> PinHandle<Self, Drive> {
        PinHandle::of(&self.part, (PB, PB_DRIVE))
    }

    fn obs(&self) -> InputHandle<Self, Level> {
        InputHandle::of(&self.part, OBS)
    }
}

impl Description for Pad {
    type Model = PadModel;
    type Params = ();
    type Drives = (Drive, ());
    const NAME: &'static str = "Pad";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> PadModel {
        PadModel {
            plans: self.plans,
            pa: Pin::default(),
            pb: Pin::default(),
            obs: Sampled::default(),
            pa_edges: State::new(0),
            obs_edges: State::new(0),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

struct PadModel {
    plans: [Plan; 2],
    pa: Pin<Sampled<Level>>,
    pb: Pin<Polled<Level>>,
    obs: Sampled<Level>,
    pa_edges: State<u8>,
    obs_edges: State<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Pa,
    Obs,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Out {
    Pa,
    Pb,
}

#[derive(Default)]
struct Kepts {
    pa: Kept<Sampled<Level>>,
    obs: Kept<Sampled<Level>>,
}

impl InputStore<PadModel> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut PadModel, v: &mut V) {
        v.slot(0, &mut self.pa, m.pa.input_mut());
        v.slot(2, &mut self.obs, &mut m.obs);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.slot(&self.pa);
        v.slot(&self.obs);
    }
}

struct Outs {
    pa: OutputSlot<Drive>,
    pb: OutputSlot<Drive>,
}

impl Default for Outs {
    fn default() -> Self {
        Self {
            pa: OutputSlot::new(1),
            pb: OutputSlot::new(1),
        }
    }
}

const PA: ModelInput<PadModel, Level> = ModelInput {
    input: 0,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.pa.at(p, m.pa.input_mut())),
};
const PB: ModelInput<PadModel, Level> = ModelInput {
    input: 1,
    index: 0,
    field: InputField::Polled(|m, _| m.pb.input_mut().cell()),
};
const OBS: ModelInput<PadModel, Level> = ModelInput {
    input: 2,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.obs.at(p, &mut m.obs)),
};
const PA_DRIVE: ModelOutput<PadModel, Drive> = ModelOutput {
    output: 0,
    index: 0,
    slot: |o| &o.pa,
};
const PB_DRIVE: ModelOutput<PadModel, Drive> = ModelOutput {
    output: 1,
    index: 0,
    slot: |o| &o.pb,
};

/// An input `name` of `kind`.
const fn input(name: &'static str, kind: InputKind<PadModel>) -> InputDef<PadModel> {
    InputDef {
        survives: &[],
        name,
        count: 1,
        kind,
    }
}

/// Sampled on the root clock at the first edge.
const SAMPLED: InputKind<PadModel> = InputKind::Sampled {
    clock: None,
    edges: NonZeroU32::MIN,
};

/// An output `name`.
const fn output(name: &'static str, which: Out) -> OutputDef<PadModel> {
    OutputDef {
        name,
        which,
        count: 1,
    }
}

impl ModelDef for PadModel {
    type Description = Pad;
    type Reset = ();
    type Reaction = On;
    type Output = Out;
    type Inputs = Kepts;
    type Outputs = Outs;
    const REGISTERS: Option<MappedMemory<Self>> = None;
    const PORTS: PortTable<Self> = PortTable {
        inputs: &[
            input("pa", SAMPLED),
            input("pb", InputKind::Polled),
            input("obs", SAMPLED),
        ],
        outputs: &[output("pa", Out::Pa), output("pb", Out::Pb)],
        streams: &[],
        reactions: &[
            ReactionDef {
                source: ReactionSource::Input(0),
                which: On::Pa,
                guard: GuardKind::None,
            },
            ReactionDef {
                source: ReactionSource::Input(2),
                which: On::Obs,
                guard: GuardKind::None,
            },
        ],
    };

    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, On, C>, _: &mut Effects<'_>) {
        match call.which {
            On::Pa => *self.pa_edges += 1,
            On::Obs => *self.obs_edges += 1,
        }
    }

    fn output<S: OutputSink>(&self, which: Out, _: usize, o: &mut Outs, sink: &mut S) {
        let (plan, slot) = match which {
            Out::Pa => (self.plans[0], &mut o.pa),
            Out::Pb => (self.plans[1], &mut o.pb),
        };
        let drive = Step::now(plan.first).then_at(Instant::from_ps(plan.at), plan.then);
        sink.put_timeline(slot, drive.map(|d| d));
    }

    fn reset_cells(&mut self, (): ()) {}

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(self.pa.input_mut().cell());
        v.cell(self.pb.input_mut().cell());
        v.cell(self.obs.cell());
        v.cell(&mut self.pa_edges);
        v.cell(&mut self.obs_edges);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(self.pa.input().cell_ref());
        v.cell(self.pb.input().cell_ref());
        v.cell(self.obs.cell_ref());
        v.cell(&self.pa_edges);
        v.cell(&self.obs_edges);
    }

    type Anchors = ();
    const CONTINUOUS: usize = 0;

    fn commit_anchors(&mut self, _: &mut AnchorCommit<'_>) {}

    const CLOCK_OUTPUTS: &'static [Option<usize>] = &[];

    fn continuous_clock(&self, _: usize) -> Option<Anchored<Clock>> {
        None
    }

    fn visit_clocks(&self, _: impl FnMut(usize, &Anchored<Clock>)) {}

    fn deferral(&mut self) -> Option<&mut Deferral> {
        None
    }

    fn on_catch_up(&mut self, _: CatchUpRequest, _: &mut dyn Bus) {}
}

/// A clocked core and three pads.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    a: Pad,
    b: Pad,
    c: Pad,
}

fn board([a, b]: [Plan; 2]) -> Board {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    Board {
        cpu,
        hclk,
        a: Pad::new(a, IDLE),
        b: Pad::new(b, IDLE),
        c: Pad::new(IDLE, IDLE),
    }
}

/// What pad `name` sees: `pa`, `pb`, `obs`, and the changes `pa` and `obs` reacted to.
fn seen(m: &Machine, name: &str) -> (Level, Level, Level, u8, u8) {
    let pad = m.model(m.find::<Pad>(name).expect("a pad"));
    (*pad.pa, *pad.pb, *pad.obs, *pad.pa_edges, *pad.obs_edges)
}

const PULL_UP: Drive = Drive::Weak(Level::High);
const LOW: Drive = Drive::Strong(Level::Low);

#[test]
fn two_parties_resolve_and_an_observer_reads_the_wire_without_driving_it() {
    let pull_up = Plan {
        first: PULL_UP,
        then: PULL_UP,
        at: 0,
    };
    let pulls_low = Plan {
        first: Drive::Released,
        then: LOW,
        at: 5_000,
    };
    // The wire from `a` shows its ends (on a board of its own: taking the steps leaves its wires none).
    let shown = board([pull_up, pulls_low]);
    shown.a.pa().to(shown.b.pa());
    let ends = format!("{:?}", shown.a.part.take_steps()[0]);
    assert!(
        ends.starts_with(
            "Pin(PinEnds { drives: true, level: LevelWire { port: 0, .. }, .. }, PinEnds"
        ),
        "{ends}"
    );
    let board = board([pull_up, pulls_low]);
    board.a.pa().to(board.b.pa());
    board.a.pa().to(board.c.obs());
    let mut m = Machine::build(&board).expect("the board builds");
    assert_eq!(
        (seen(&m, "a").0, seen(&m, "b").0, seen(&m, "c").2),
        (Level::High, Level::High, Level::High),
        "the pull-up alone: high for both parties and the observer, joined with no reaction"
    );
    assert_eq!((seen(&m, "a").3, seen(&m, "c").4), (0, 0));
    m.run_for(SimDuration::from_ps(10_000)).expect("the run");
    assert_eq!(
        (seen(&m, "a").0, seen(&m, "b").0, seen(&m, "c").2),
        (Level::Low, Level::Low, Level::Low),
        "a strong low wins over the pull-up"
    );
    assert_eq!(
        (seen(&m, "a").3, seen(&m, "b").3, seen(&m, "c").4),
        (1, 1, 1),
        "each sampled reader reacted once to the fall"
    );
}

#[test]
fn a_polled_pin_reads_the_resolved_level_its_own_drive_included_with_no_reaction() {
    let board = board([IDLE, IDLE]);
    let own = Plan {
        first: Drive::Released,
        then: Drive::Strong(Level::High),
        at: 5_000,
    };
    let board = Board {
        a: Pad::new(IDLE, own),
        ..board
    };
    board.a.pb().to(board.b.pb());
    let mut m = Machine::build(&board).expect("the board builds");
    assert_eq!(
        (seen(&m, "a").1, seen(&m, "b").1),
        (Level::Low, Level::Low),
        "floating: low"
    );
    m.run_for(SimDuration::from_ps(10_000)).expect("the run");
    assert_eq!(
        (seen(&m, "a").1, seen(&m, "b").1),
        (Level::High, Level::High),
        "the drive of `a` reaches both, `a` included"
    );
}
