//! The stream cells of a model as its port table names them: each stream port's entry names its stream's cell
//! (`StreamDef::place`), so a push reaches its own port whatever the order in which the model's visit places the
//! cells. The model is hand-written, as `#[model]` places its streams in declaration order: its visit places `b`
//! before `a`, and its port table lists `a` as stream port 0 and `b` as port 1. The tests drive the model's instance
//! ([`sim_periph::instance_of`]) and hand the command to its input by hand.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

use std::num::NonZeroU32;
use std::rc::Rc;

use sim_periph::__private::{AnchorCommit, MappedMemory};
use sim_periph::describe::PartState;
use sim_periph::model::{
    CellReader, Description, Dispatch, Effects, GuardKind, InputDef, InputField, InputKind,
    InputStore, Kept, KeptReader, KeptVisitor, ModelCellVisitor, ModelDef, ModelInput,
    ModelStreamOutput, PortTable, ReactionCall, ReactionDef, ReactionSource, Sampled, StreamDef,
};
use sim_periph::{Env, Fire, Instance, Instant, StandInHost, State, Stream};

/// The description of [`Twin`].
struct Twins {
    part: Rc<PartState>,
}

impl Description for Twins {
    type Model = Twin;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Twins";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Twin {
        Twin {
            cmd: Sampled::default(),
            b: Stream::default(),
            plain: State::new(0),
            a: Stream::default(),
        }
    }
}

/// Two streams, `a` and `b`, that a command pushes: 1 pushes 10 onto `a`, 2 pushes 20 onto `b`, 3 pushes both.
struct Twin {
    cmd: Sampled<u8>,
    b: Stream<u8>,
    plain: State<u8>,
    a: Stream<u8>,
}

#[derive(Default)]
struct Kepts {
    cmd: Kept<Sampled<u8>>,
}

impl InputStore<Twin> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut Twin, v: &mut V) {
        v.slot(0, &mut self.cmd, &mut m.cmd);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.slot(&self.cmd);
    }
}

const CMD: ModelInput<Twin, u8> = ModelInput {
    input: 0,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.cmd.at(p, &mut m.cmd)),
};
const A: ModelStreamOutput<Twin, u8> = ModelStreamOutput {
    stream: 0,
    index: 0,
    field: |m, _| &m.a,
};
const B: ModelStreamOutput<Twin, u8> = ModelStreamOutput {
    stream: 1,
    index: 0,
    field: |m, _| &m.b,
};

/// The flat ports: no value output, so stream port 0 (`a`) and stream port 1 (`b`).
const PORT_A: usize = 0;
const PORT_B: usize = 1;

impl ModelDef for Twin {
    type Description = Twins;
    type Reset = ();
    type Reaction = ();
    type Output = ();
    type Inputs = Kepts;
    type Outputs = ();
    const REGISTERS: Option<MappedMemory<Self>> = None;
    const PORTS: PortTable<Self> = PortTable {
        inputs: &[InputDef {
            survives: &[],
            name: "cmd",
            count: 1,
            kind: InputKind::Sampled {
                clock: None,
                edges: NonZeroU32::MIN,
            },
        }],
        outputs: &[],
        streams: &[
            StreamDef {
                name: "a",
                ports: 1,
                place: |m, _| m.a.place(),
                count: |m, _| m.a.count(),
                release: |m, _, seen| m.a.release(seen),
            },
            StreamDef {
                name: "b",
                ports: 1,
                place: |m, _| m.b.place(),
                count: |m, _| m.b.count(),
                release: |m, _, seen| m.b.release(seen),
            },
        ],
        reactions: &[ReactionDef {
            source: ReactionSource::Input(0),
            which: (),
            guard: GuardKind::None,
        }],
    };

    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, (), C>, _: &mut Effects<'_>) {
        let change = call.call.inputs().cmd.change(call.call.port());
        let cmd = change.to();
        if cmd & 1 != 0 {
            self.a.push(10);
        }
        if cmd & 2 != 0 {
            self.b.push(20);
        }
        *self.plain = cmd;
    }

    /// The cells in field order: `b`'s stream cell before `a`'s, against the port table's order.
    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(self.cmd.cell());
        v.stream(&mut self.b);
        v.cell(&mut self.plain);
        v.stream(&mut self.a);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(self.cmd.cell_ref());
        v.stream(&self.b);
        v.cell(&self.plain);
        v.stream(&self.a);
    }

    type Anchors = ();

    fn commit_anchors(&mut self, _: &mut AnchorCommit<'_>) {}
}

/// A started instance of a [`Twin`] with its host.
struct Rig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl Rig {
    fn new() -> Self {
        let model = Twins {
            part: PartState::new(),
        }
        .create();
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let mut rig = Self {
            m: sim_periph::instance_of::<Twin, StandInHost>(row, model),
            host: StandInHost::default(),
        };
        rig.m.start(&mut Env {
            now: Instant::ZERO,
            host: &mut rig.host,
        });
        rig
    }

    /// The command `cmd` arrives at `ps` and its reaction runs at its sampling, one picosecond later.
    fn command(&mut self, cmd: u8, ps: u64) {
        self.m
            .store_input(CMD, (cmd, Instant::from_ps(ps)), &mut self.host);
        let env = &mut Env {
            now: Instant::from_ps(ps + 1),
            host: &mut self.host,
        };
        assert_eq!(self.m.fire_timer(env), Fire::Framework, "the reaction ran");
    }

    /// The listed ports.
    fn changes(&self) -> Vec<usize> {
        self.m.changes().iter().map(|s| s.port()).collect()
    }

    /// The commit phase and the end of the instant.
    fn commit(&mut self) {
        self.m.commit(&mut self.host);
        self.m.end_instant(&mut self.host);
    }

    /// The count and the retained items of a stream.
    fn stream(&self, port: ModelStreamOutput<Twin, u8>) -> (u64, Vec<u8>) {
        let stream = self.m.stream_output(port);
        (stream.count(), stream.since(0).to_vec())
    }
}

#[test]
fn streams_reach_their_ports_whatever_the_cell_order() {
    let mut rig = Rig::new();
    rig.command(1, 100);
    assert_eq!(rig.changes(), [PORT_A], "a push of `a`: port 0");
    rig.commit();
    rig.command(2, 200);
    assert_eq!(rig.changes(), [PORT_B], "a push of `b`: port 1");
    rig.commit();
    rig.command(3, 300);
    assert_eq!(rig.changes(), [PORT_A, PORT_B], "both");
    rig.commit();
    assert_eq!((rig.stream(A).0, rig.stream(B).0), (2, 2));
}

#[test]
fn retained_stream_items_snapshot_unchanged() {
    let mut rig = Rig::new();
    rig.command(3, 100);
    assert_eq!(rig.stream(A), (1, vec![10]), "retained until its release");
    assert_eq!(rig.stream(B), (1, vec![20]));
    let saved = rig.m.save_state();

    let mut restored = Rig::new();
    let mut state = restored
        .m
        .decode_state(&saved)
        .expect("the bytes read back");
    assert!(restored.m.restore_state(
        &mut *state,
        Instant::from_ps(101),
        &mut StandInHost::default()
    ));
    assert_eq!(restored.stream(A), (1, vec![10]), "`a`'s items");
    assert_eq!(restored.stream(B), (1, vec![20]), "`b`'s items");
    assert_eq!(restored.m.save_state(), saved, "the snapshot unchanged");
    // The first handler after the restore compares every stream (the restore counts every cell as written).
    restored.command(1, 200);
    restored.commit();
    restored.command(2, 300);
    assert_eq!(
        restored.changes(),
        [PORT_B],
        "a push of `b` after the restore"
    );
    assert_eq!(restored.stream(B).0, 2, "the restored item and the new one");
}
