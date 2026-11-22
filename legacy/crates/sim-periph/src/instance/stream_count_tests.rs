//! A value output that reads the count of a source `Stream<T>` field: the field is a
//! tracked cell, so the output's memo goes red at a push and the commit delivers the new count.

use std::num::NonZeroU32;
use std::rc::Rc;

use sim_types::track::Row;

use super::{ModelOutput, OutputSlot};
use crate::describe::PartState;
use crate::instance::{InputField, InputStore, Kept, KeptReader, KeptVisitor, ModelInput};
use crate::model::{
    CellReader, Description, Dispatch, Effects, GuardKind, InputDef, InputKind, ModelCellVisitor,
    ModelDef, OutputDef, OutputSink, PortTable, ReactionCall, ReactionDef, ReactionSource, Sampled,
    Stream, StreamDef,
};
use crate::slot::Instance;
use crate::time::anchors::AnchorCommit;
use crate::{
    Anchored, Bus, CatchUpRequest, Clock, Deferral, Env, Instant, MappedMemory, StandInHost,
};

/// The description of [`Pusher`].
struct PusherPart {
    part: Rc<PartState>,
}

impl Description for PusherPart {
    type Model = Pusher;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Pusher";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Pusher {
        Pusher {
            cmd: Sampled::default(),
            tx: Stream::default(),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

/// A command's reaction pushes as many items onto `tx` as the command says; `pushed` is `tx`'s count. `tx` is a
/// stream output of the port table too, as `#[model]` makes every `Stream<T>` field.
struct Pusher {
    cmd: Sampled<u8>,
    tx: Stream<u8>,
}

#[derive(Default)]
struct Kepts {
    cmd: Kept<Sampled<u8>>,
}

impl InputStore<Pusher> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut Pusher, v: &mut V) {
        v.slot(0, &mut self.cmd, &mut m.cmd);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.slot(&self.cmd);
    }
}

/// The slot of `pushed`.
struct Outs {
    pushed: OutputSlot<u64>,
}

impl Default for Outs {
    fn default() -> Self {
        Self {
            pushed: OutputSlot::new(1),
        }
    }
}

const CMD: ModelInput<Pusher, u8> = ModelInput {
    input: 0,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.cmd.at(p, &mut m.cmd)),
};
const PUSHED: ModelOutput<Pusher, u64> = ModelOutput {
    output: 0,
    index: 0,
    slot: |o| &o.pushed,
};

impl ModelDef for Pusher {
    type Description = PusherPart;
    type Reset = ();
    type Reaction = ();
    type Output = ();
    type Inputs = Kepts;
    type Outputs = Outs;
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
        outputs: &[OutputDef {
            name: "pushed",
            which: (),
            count: 1,
        }],
        streams: &[StreamDef {
            name: "tx",
            ports: 1,
            place: |m, _| m.tx.place(),
            count: |m, _| m.tx.count(),
            release: |m, _, seen| m.tx.release(seen),
        }],
        reactions: &[ReactionDef {
            source: ReactionSource::Input(0),
            which: (),
            guard: GuardKind::None,
        }],
    };

    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, (), C>, _: &mut Effects<'_>) {
        let count = call.call.inputs().cmd.change(call.call.port()).to();
        for item in 0..count {
            self.tx.push(item);
        }
    }

    fn output<S: OutputSink>(&self, (): (), _: usize, o: &mut Outs, sink: &mut S) {
        sink.put(&mut o.pushed, self.tx.count());
    }

    fn reset_cells(&mut self, (): ()) {}

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(self.cmd.cell());
        v.stream(&mut self.tx);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(self.cmd.cell_ref());
        v.stream(&self.tx);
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

/// The handler environment of `host` at `ps`.
fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

/// Command `cmd` arrives at `ps`, its reaction runs at its sampling a picosecond later, and the instant commits.
fn command(m: &mut Box<dyn Instance<StandInHost>>, host: &mut StandInHost, (cmd, ps): (u8, u64)) {
    m.store_input(CMD, (cmd, Instant::from_ps(ps)), host);
    while let Some((at, _)) = m.next_timer().filter(|(at, _)| at.as_ps() <= ps + 1) {
        m.fire_timer(&mut env(host, at.as_ps()));
    }
    m.commit(host);
    m.end_instant(host);
}

#[test]
fn a_value_output_over_a_source_stream_s_count_follows_each_push() {
    let row = Row::try_from(1).expect("a row");
    let model = PusherPart {
        part: PartState::new(),
    }
    .create();
    let mut m = crate::instance_of::<Pusher, StandInHost>(row, model);
    let mut host = StandInHost::default();
    m.start(&mut env(&mut host, 0));
    assert_eq!(m.output_value(PUSHED).copied(), Some(0));
    command(&mut m, &mut host, (1, 100));
    assert_eq!(m.output_value(PUSHED).copied(), Some(1), "red at the push");
    command(&mut m, &mut host, (2, 200));
    assert_eq!(m.output_value(PUSHED).copied(), Some(3));
}
