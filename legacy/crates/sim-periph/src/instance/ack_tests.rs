//! The noted occurrence input, which carries the acknowledges until the rebuild of the DMA handshake, on a
//! hand-written requester: a source stream's items noted as occurrences through `store_stream`, a request output
//! evaluated when read that falls in the acknowledge's instant (the form of TIM-061-dma-ack-lower), the overflow
//! wake, the join, the snapshot, and a memo over a noted store that goes red at a note.

use std::num::NonZeroU32;
use std::rc::Rc;

use sim_types::Level;
use sim_types::track::Row;

use super::{
    InputField, InputStore, Kept, KeptReader, KeptVisitor, ModelInput, ModelOutput, ModelStream,
    OutputSlot, StreamInput,
};
use crate::describe::PartState;
use crate::model::noted::{NotedLines, NotedStream};
use crate::model::{
    Ack, CellReader, Description, Dispatch, Effects, GuardKind, InputDef, InputKind,
    ModelCellVisitor, ModelDef, OutputDef, OutputSink, PortTable, ReactionCall, ReactionDef,
    ReactionSource, Sampled, Stream,
};
use crate::slot::Instance;
use crate::time::Step;
use crate::time::anchors::AnchorCommit;
use crate::{
    Anchored, Bus, CatchUpRequest, Clock, Deferral, Env, Instant, MappedMemory, StandInHost, State,
};

/// The description of [`Requester`].
struct Req {
    part: Rc<PartState>,
}

impl Description for Req {
    type Model = Requester;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Req";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Requester {
        Requester {
            cmd: Sampled::default(),
            ack: NotedStream::default(),
            irq: NotedLines::new(1, &Level::Low),
            held: State::new(false),
            acked: State::new(0),
            lines: State::new(0),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

/// A requester: a change of `cmd` raises its held request; `ack` takes the acknowledges as noted occurrences, and its
/// noted reaction lowers the request and counts them; `irq` is a noted line its noted reaction counts the changes of.
/// Its outputs: `req`, the held request cleared by the first noted acknowledge, and `pending`, the noted changes of
/// `irq` not taken yet, which it counts only while `irq` is noted.
struct Requester {
    cmd: Sampled<u8>,
    ack: NotedStream<Ack>,
    irq: NotedLines<Level>,
    held: State<bool>,
    acked: State<u8>,
    lines: State<u8>,
}

impl Requester {
    /// The noted reaction to the acknowledges.
    fn took_acks(&mut self) {
        while self.ack.pop().is_some() {
            *self.held = false;
            *self.acked += 1;
        }
    }

    /// The noted reaction to the line.
    fn took_lines(&mut self) {
        while self.irq.pop().is_some() {
            *self.lines += 1;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Out {
    Req,
    Pending,
}

#[derive(Default)]
struct Kepts {
    cmd: Kept<Sampled<u8>>,
}

impl InputStore<Requester> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut Requester, v: &mut V) {
        v.slot(0, &mut self.cmd, &mut m.cmd);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.slot(&self.cmd);
    }
}

/// The slots of `req` and `pending`.
struct Outs {
    req: OutputSlot<bool>,
    pending: OutputSlot<u8>,
}

impl Default for Outs {
    fn default() -> Self {
        Self {
            req: OutputSlot::new(1),
            pending: OutputSlot::new(1),
        }
    }
}

const CMD: ModelInput<Requester, u8> = ModelInput {
    input: 0,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.cmd.at(p, &mut m.cmd)),
};
const ACK: ModelStream<Requester, Ack> = ModelStream {
    input: 1,
    field: StreamInput::Noted(|m| &mut m.ack),
};
const IRQ: ModelInput<Requester, Level> = ModelInput {
    input: 2,
    index: 0,
    field: InputField::Noted(|m| &mut m.irq),
};
const REQ: ModelOutput<Requester, bool> = ModelOutput {
    output: 0,
    index: 0,
    slot: |o| &o.req,
};
const PENDING: ModelOutput<Requester, u8> = ModelOutput {
    output: 1,
    index: 0,
    slot: |o| &o.pending,
};

impl ModelDef for Requester {
    type Description = Req;
    type Reset = ();
    type Reaction = ();
    type Output = Out;
    type Inputs = Kepts;
    type Outputs = Outs;
    const REGISTERS: Option<MappedMemory<Self>> = None;
    const PORTS: PortTable<Self> = PortTable {
        inputs: &[
            InputDef {
                survives: &[],
                name: "cmd",
                count: 1,
                kind: InputKind::Sampled {
                    clock: None,
                    edges: NonZeroU32::MIN,
                },
            },
            InputDef {
                survives: &[],
                name: "ack",
                count: 1,
                kind: InputKind::Noted {
                    wake: None,
                    noted: |m| m.ack.is_noted(),
                    drain: |m, _| m.took_acks(),
                    rejoin: |m, _| m.ack.rejoin(),
                },
            },
            InputDef {
                survives: &[],
                name: "irq",
                count: 1,
                kind: InputKind::Noted {
                    wake: None,
                    noted: |m| m.irq.is_noted(),
                    drain: |m, _| m.took_lines(),
                    rejoin: |m, at| m.irq.rejoin(at),
                },
            },
        ],
        outputs: &[
            OutputDef {
                name: "req",
                which: Out::Req,
                count: 1,
            },
            OutputDef {
                name: "pending",
                which: Out::Pending,
                count: 1,
            },
        ],
        streams: &[],
        reactions: &[ReactionDef {
            source: ReactionSource::Input(0),
            which: (),
            guard: GuardKind::None,
        }],
    };

    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, (), C>, _: &mut Effects<'_>) {
        if call.call.inputs().cmd.change(call.call.port()).to() != 0 {
            *self.held = true;
        }
    }

    fn output<S: OutputSink>(&self, which: Out, _: usize, o: &mut Outs, sink: &mut S) {
        match which {
            Out::Req => match self.ack.last_noted() {
                Some(at) => {
                    sink.put_timeline(&mut o.req, Step::now(*self.held).then_at(at, false));
                }
                None => sink.put(&mut o.req, *self.held),
            },
            Out::Pending => {
                let pending = if self.irq.is_noted() {
                    self.irq.pending().count()
                } else {
                    0
                };
                sink.put(&mut o.pending, u8::try_from(pending).unwrap_or(0));
            }
        }
    }

    fn reset_cells(&mut self, (): ()) {}

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(self.cmd.cell());
        self.ack.visit(v);
        v.noted(&mut self.irq);
        v.cell(&mut self.held);
        v.cell(&mut self.acked);
        v.cell(&mut self.lines);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(self.cmd.cell_ref());
        self.ack.read(v);
        v.noted(&self.irq);
        v.cell(&self.held);
        v.cell(&self.acked);
        v.cell(&self.lines);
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

/// A started requester with its host and the source of its acknowledges.
struct Rig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
    source: Stream<Ack>,
    cmds: u8,
}

impl Rig {
    fn new() -> Self {
        let model = Req {
            part: PartState::new(),
        }
        .create();
        let row = Row::try_from(1).expect("a row");
        let mut rig = Self {
            m: crate::instance_of::<Requester, StandInHost>(row, model),
            host: StandInHost::default(),
            source: Stream::default(),
            cmds: 0,
        };
        rig.env(0, |m, env| m.start(env));
        rig
    }

    fn env<R>(
        &mut self,
        ps: u64,
        f: impl FnOnce(&mut dyn Instance<StandInHost>, &mut Env<'_, StandInHost>) -> R,
    ) -> R {
        let env = &mut Env {
            now: Instant::from_ps(ps),
            host: &mut self.host,
        };
        f(&mut *self.m, env)
    }

    fn model(&self) -> &Requester {
        (&*self.m as &dyn std::any::Any)
            .downcast_ref::<super::InstanceOf<Requester>>()
            .expect("a requester")
            .model()
    }

    /// Raises the held request at `ps` (its sampling a picosecond later) and commits it.
    fn request(&mut self, ps: u64) {
        let at = Instant::from_ps(ps);
        self.cmds = self.cmds % 200 + 1;
        self.m.store_input(CMD, (self.cmds, at), &mut self.host);
        let fired = self.env(ps + 1, |m, env| m.fire_timer(env));
        assert_eq!(fired, crate::Fire::Framework);
        self.commit();
    }

    /// The source appends `n` acknowledges, and its commit at `ps` hands the stream to the requester.
    fn acknowledge(&mut self, n: usize, ps: u64) -> crate::Delivered {
        for _ in 0..n {
            self.source.push(Ack { last: false });
        }
        let at = Instant::from_ps(ps);
        self.m.store_stream(ACK, (&self.source, at), &mut self.host)
    }

    fn commit(&mut self) {
        self.m.commit(&mut self.host);
        self.m.end_instant(&mut self.host);
    }

    fn changes(&self) -> Vec<usize> {
        self.m.changes().iter().map(|s| s.port()).collect()
    }

    fn req(&self) -> Option<bool> {
        self.m.output_value(REQ).copied()
    }
}

#[test]
fn the_request_falls_in_the_acknowledges_instant_with_no_reaction() {
    let mut rig = Rig::new();
    rig.request(100);
    assert_eq!(rig.req(), Some(true));
    let delivered = rig.acknowledge(1, 1_000);
    assert_eq!(
        (delivered.changed, delivered.timer, delivered.woke),
        (true, false, false),
        "noted, no sampling, no wake"
    );
    assert_eq!(rig.changes(), [0], "the request is evaluated when read");
    assert_eq!(*rig.model().acked, 0, "no reaction ran");
    assert!(*rig.model().held, "the held flag is the requester's own");
    rig.commit();
    assert_eq!(rig.req(), Some(false), "low in the acknowledge's instant");
    let fired = rig.env(2_000, |m, env| m.fire_timer(env));
    assert_eq!(
        fired,
        crate::Fire::Framework,
        "the next entry takes the acknowledge"
    );
    assert_eq!((*rig.model().acked, *rig.model().held), (1, false));
    assert_eq!(rig.changes(), [0_usize; 0], "the request stays low");
}

#[test]
fn a_fifth_acknowledge_before_the_requesters_event_wakes_it_once_in_the_commit() {
    let mut rig = Rig::new();
    rig.request(100);
    let delivered = rig.acknowledge(5, 1_000);
    assert_eq!((delivered.changed, delivered.woke), (true, true));
    assert_eq!(
        *rig.model().acked,
        4,
        "the four buffered taken in the commit"
    );
    assert_eq!(rig.model().ack.count(), 5);
    assert!(rig.model().ack.is_noted(), "the fifth noted after them");
    rig.env(2_000, |m, env| m.fire_timer(env));
    assert_eq!(*rig.model().acked, 5);
}

#[test]
fn a_join_counts_the_sources_items_and_notes_none() {
    let mut rig = Rig::new();
    rig.request(100);
    for _ in 0..3 {
        rig.source.push(Ack { last: true });
    }
    let source = std::mem::take(&mut rig.source);
    rig.env(200, |m, env| m.join_stream(ACK, &source, env));
    assert_eq!(rig.model().ack.count(), 3);
    assert!(!rig.model().ack.is_noted());
    assert_eq!(rig.req(), Some(true), "nothing acknowledged");
    rig.source = source;
    assert!(!rig.acknowledge(0, 300).changed, "no new item");
}

/// While nothing is noted, the view of `pending` reads the store only through `is_noted`, so that read alone turns it
/// red at the note.
#[test]
fn a_memo_over_a_noted_store_goes_red_at_a_note() {
    let mut rig = Rig::new();
    let at = Instant::from_ps(500);
    let delivered = rig.m.store_input(IRQ, (Level::High, at), &mut rig.host);
    assert!(delivered.changed);
    assert_eq!(
        rig.changes(),
        [1],
        "the view over the store, in the note's instant"
    );
    rig.commit();
    assert_eq!(rig.m.output_value(PENDING).copied(), Some(1));
    assert_eq!(*rig.model().lines, 0, "no reaction ran");
    rig.env(600, |m, env| m.fire_timer(env));
    assert_eq!(*rig.model().lines, 1);
    assert_eq!(rig.changes(), [1], "taken: none pending");
}

#[test]
fn a_snapshot_between_an_acknowledge_and_the_requesters_event_restores_the_note() {
    let mut rig = Rig::new();
    rig.request(100);
    rig.acknowledge(1, 1_000);
    rig.commit();
    let bytes = rig.m.save_state();
    let mut other = Rig::new();
    let saved = &mut *other.m.decode_state(&bytes).expect("the bytes read back");
    assert!(
        other
            .m
            .restore_state(saved, Instant::from_ps(1_000), &mut other.host)
    );
    assert_eq!(other.req(), Some(false));
    assert_eq!(other.model().ack.count(), 1);
    other.env(2_000, |m, env| m.fire_timer(env));
    assert_eq!((*other.model().acked, *other.model().held), (1, false));
}

#[test]
fn noting_and_taking_acknowledges_allocates_nothing_in_steady_state() {
    let mut rig = Rig::new();
    for ps in [1_000, 2_000] {
        rig.request(ps);
        rig.acknowledge(2, ps + 100);
        rig.commit();
        rig.env(ps + 200, |m, env| m.fire_timer(env));
        rig.commit();
    }
    let info = allocation_counter::measure(|| {
        rig.request(10_000);
        rig.acknowledge(2, 10_100);
        rig.commit();
        rig.env(10_200, |m, env| m.fire_timer(env));
        rig.commit();
    });
    assert_eq!(info.count_total, 0);
}

#[test]
fn two_acknowledges_in_one_instant_clear_the_request_in_it() {
    let mut rig = Rig::new();
    rig.request(100);
    rig.acknowledge(2, 1_000);
    rig.commit();
    assert_eq!(rig.req(), Some(false), "low in the acknowledges' instant");
    assert_eq!(*rig.model().acked, 0, "no reaction ran");
    rig.env(2_000, |m, env| m.fire_timer(env));
    assert_eq!((*rig.model().acked, rig.req()), (2, Some(false)));
}

#[test]
fn a_noted_stream_inputs_field_debug_prints_its_form() {
    fn copied<T: Clone>(t: &T) -> T {
        t.clone()
    }
    assert_eq!(format!("{:?}", copied(&ACK.field)), "Noted");
}
