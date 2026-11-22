//! Value and stream outputs of a `#[model]` instance on a hand-written [`ModelDef`] (ports.md "Value outputs",
//! "Stream outputs"): the net change per instant at the commit, the memo, a port array, a timeline output, a
//! polled input read by an output, the stream's release, consumed ports, and the restore.
#![expect(
    clippy::disallowed_types,
    reason = "test probe: counts how often the framework asks a stream's count (a test model)"
)]

use std::cell::Cell;
use std::num::NonZeroU32;
use std::rc::Rc;

use sim_types::track::Row;

use super::{ModelOutput, ModelStreamOutput, OutputSlot};
use crate::describe::PartState;
use crate::instance::{
    InputField, InputStore, InstanceOf, Kept, KeptReader, KeptVisitor, ModelInput,
};
use crate::model::{
    CellReader, Description, Dispatch, Effects, GuardKind, InputDef, InputKind, ModelCellVisitor,
    ModelDef, OutputDef, OutputSink, Polled, PortTable, ReactionCall, ReactionDef, ReactionSource,
    Sampled, Stream, StreamDef,
};
use crate::slot::Instance;
use crate::time::Step;
use crate::time::anchors::AnchorCommit;
use crate::{
    Anchored, Bus, CatchUpRequest, Clock, Deferral, Env, Instant, MappedMemory, StandInHost, State,
    TimelineExt as _,
};

/// The description of [`Source`].
struct Src {
    part: Rc<PartState>,
}

impl Description for Src {
    type Model = Source;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Src";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Source {
        Source {
            cmd: Sampled::default(),
            sel: Polled::new(0),
            level: State::new(false),
            lines: State::new([0, 0]),
            edge: State::new(0),
            tx: Stream::default(),
            echo: Stream::default(),
            spare: Stream::default(),
            counts: Cell::new(0),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

/// A source: a command input whose reaction changes its cells, a polled selection, and its outputs `irq` (the
/// level), `line[2]` (each line's count plus the selection), `wave` (a timeline that rises at `edge`), and the
/// streams `tx` and `echo`; `spare`, a stream cell the visit places before them, is in no port of its port table.
struct Source {
    cmd: Sampled<u8>,
    sel: Polled<u8>,
    level: State<bool>,
    lines: State<[u8; 2]>,
    edge: State<u64>,
    tx: Stream<u8>,
    echo: Stream<u8>,
    spare: Stream<u8>,
    /// How often the framework asked a stream's count (a test probe).
    counts: Cell<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Out {
    Irq,
    Line,
    Wave,
}

#[derive(Default)]
struct Kepts {
    cmd: Kept<Sampled<u8>>,
}

impl InputStore<Source> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut Source, v: &mut V) {
        v.slot(0, &mut self.cmd, &mut m.cmd);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.slot(&self.cmd);
    }
}

/// The slots of `irq`, `line`, and `wave`.
struct Outs {
    irq: OutputSlot<bool>,
    line: OutputSlot<u8>,
    wave: OutputSlot<bool>,
}

impl Default for Outs {
    fn default() -> Self {
        Self {
            irq: OutputSlot::new(1),
            line: OutputSlot::new(2),
            wave: OutputSlot::new(1),
        }
    }
}

const CMD: ModelInput<Source, u8> = ModelInput {
    input: 0,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.cmd.at(p, &mut m.cmd)),
};
const SEL: ModelInput<Source, u8> = ModelInput {
    input: 1,
    index: 0,
    field: InputField::Polled(|m, _| m.sel.cell()),
};

const IRQ: ModelOutput<Source, bool> = ModelOutput {
    output: 0,
    index: 0,
    slot: |o| &o.irq,
};
const LINE1: ModelOutput<Source, u8> = ModelOutput {
    output: 1,
    index: 1,
    slot: |o| &o.line,
};
const WAVE: ModelOutput<Source, bool> = ModelOutput {
    output: 2,
    index: 0,
    slot: |o| &o.wave,
};
const TX: ModelStreamOutput<Source, u8> = ModelStreamOutput {
    stream: 0,
    index: 0,
    field: |m, _| &m.tx,
};
const ECHO: ModelStreamOutput<Source, u8> = ModelStreamOutput {
    stream: 1,
    index: 0,
    field: |m, _| &m.echo,
};

/// No listed port.
const NONE: [usize; 0] = [];

/// The flat ports: `irq`, `line[0]`, `line[1]`, `wave`, then the streams `tx` and `echo`.
const PORT_IRQ: usize = 0;
const PORT_LINE1: usize = 2;
const PORT_WAVE: usize = 3;
const PORT_TX: usize = 4;
const PORT_ECHO: usize = 5;

impl Source {
    /// A stream's count `count`, the ask counted.
    fn counted(&self, count: u64) -> u64 {
        self.counts.set(self.counts.get() + 1);
        count
    }
}

impl ModelDef for Source {
    type Description = Src;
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
                name: "sel",
                count: 1,
                kind: InputKind::Polled,
            },
        ],
        outputs: &[
            OutputDef {
                name: "irq",
                which: Out::Irq,
                count: 1,
            },
            OutputDef {
                name: "line",
                which: Out::Line,
                count: 2,
            },
            OutputDef {
                name: "wave",
                which: Out::Wave,
                count: 1,
            },
        ],
        streams: &[
            StreamDef {
                name: "tx",
                ports: 1,
                place: |m, _| m.tx.place(),
                count: |m, _| m.counted(m.tx.count()),
                release: |m, _, seen| m.tx.release(seen),
            },
            StreamDef {
                name: "echo",
                ports: 1,
                place: |m, _| m.echo.place(),
                count: |m, _| m.counted(m.echo.count()),
                release: |m, _, seen| m.echo.release(seen),
            },
        ],
        reactions: &[ReactionDef {
            source: ReactionSource::Input(0),
            which: (),
            guard: GuardKind::None,
        }],
    };

    /// The command's new value: 1 raises the level, 2 lowers it, 3 raises and lowers it, 4 counts line 1, 5
    /// pushes 7 and 8, 7 pushes 9 onto `echo`, 8 pushes 1 onto `spare`, any other places the wave's rise at 5 ns.
    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, (), C>, _: &mut Effects<'_>) {
        let change = call.call.inputs().cmd.change(call.call.port());
        match change.to() {
            1 => *self.level = true,
            2 => *self.level = false,
            3 => {
                *self.level = !*self.level;
                *self.level = !*self.level;
            }
            4 => self.lines[1] += 1,
            5 => {
                self.tx.push(7);
                self.tx.push(8);
            }
            7 => self.echo.push(9),
            8 => self.spare.push(1),
            _ => *self.edge = 5_000,
        }
    }

    fn output<S: OutputSink>(&self, which: Out, index: usize, o: &mut Outs, sink: &mut S) {
        match which {
            Out::Irq => sink.put(&mut o.irq, *self.level),
            Out::Line => sink.put(&mut o.line, self.lines[index] + *self.sel),
            Out::Wave => {
                let at = Instant::from_ps(*self.edge);
                let wave = Step::now(false).then_at(at, *self.edge != 0);
                sink.put_timeline(&mut o.wave, wave.map(|v| v));
            }
        }
    }

    fn reset_cells(&mut self, (): ()) {}

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(self.cmd.cell());
        v.cell(self.sel.cell());
        v.cell(&mut self.level);
        v.cell(&mut self.lines);
        v.cell(&mut self.edge);
        v.stream(&mut self.spare);
        v.stream(&mut self.tx);
        v.stream(&mut self.echo);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(self.cmd.cell_ref());
        v.cell(self.sel.cell_ref());
        v.cell(&self.level);
        v.cell(&self.lines);
        v.cell(&self.edge);
        v.stream(&self.spare);
        v.stream(&self.tx);
        v.stream(&self.echo);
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

/// A started instance of a [`Source`] with its host.
struct Rig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl Rig {
    /// The instance as created, not started.
    fn created() -> Self {
        let model = Src {
            part: PartState::new(),
        }
        .create();
        let row = Row::try_from(1).expect("a row");
        Self {
            m: crate::instance_of::<Source, StandInHost>(row, model),
            host: StandInHost::default(),
        }
    }

    fn new() -> Self {
        let mut rig = Self::created();
        rig.m.start(&mut Env {
            now: Instant::ZERO,
            host: &mut rig.host,
        });
        rig
    }

    /// The command `cmd` arrives at `ps` and its reaction runs at its sampling, one picosecond later.
    fn command(&mut self, cmd: u8, ps: u64) {
        let at = Instant::from_ps(ps);
        self.m.store_input(CMD, (cmd, at), &mut self.host);
        self.run_to(ps + 1);
    }

    /// Runs every entry due up to `ps`.
    fn run_to(&mut self, ps: u64) {
        while let Some((at, _)) = self.m.next_timer().filter(|(at, _)| at.as_ps() <= ps) {
            let env = &mut Env {
                now: at,
                host: &mut self.host,
            };
            assert_eq!(self.m.fire_timer(env), crate::Fire::Framework);
        }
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

    fn value<V: crate::model::OutputItem + Copy>(&self, port: ModelOutput<Source, V>) -> Option<V> {
        self.m.output_value(port).copied()
    }

    /// The operations the instance numbered in its last instant.
    fn operations(&mut self) -> u32 {
        let m = (&mut *self.m as &mut dyn std::any::Any).downcast_mut::<InstanceOf<Source>>();
        m.expect("an instance of the source").tracked().operations()
    }

    /// How often the framework asked a stream's count so far (the refreshes' comparisons and the commits).
    fn compared(&mut self) -> usize {
        let m = (&mut *self.m as &mut dyn std::any::Any).downcast_mut::<InstanceOf<Source>>();
        m.expect("an instance of the source")
            .tracked()
            .model()
            .0
            .counts
            .get()
    }
}

#[test]
fn the_first_evaluation_is_delivered_and_lists_nothing() {
    let rig = Rig::new();
    assert_eq!(rig.value(IRQ), Some(false));
    assert_eq!(rig.value(LINE1), Some(0));
    assert_eq!(rig.changes(), NONE, "a build delivers nothing");
    assert!(!rig.m.has_end_work());
}

#[test]
fn a_changed_output_is_listed_and_delivered_at_the_commit() {
    let mut rig = Rig::new();
    rig.command(1, 100);
    assert_eq!(rig.changes(), [PORT_IRQ]);
    assert!(rig.m.has_end_work());
    assert_eq!(rig.value(IRQ), Some(false), "delivered only at the commit");
    rig.commit();
    assert_eq!(rig.value(IRQ), Some(true));
    assert_eq!(rig.changes(), NONE);
    assert!(!rig.m.has_end_work());
    rig.command(2, 200);
    assert_eq!(rig.changes(), [PORT_IRQ], "the next change again");
    rig.commit();
    assert_eq!(rig.value(IRQ), Some(false));
}

#[test]
fn only_the_net_change_of_an_instant_is_listed() {
    let mut rig = Rig::new();
    rig.command(3, 100);
    assert_eq!(rig.changes(), NONE, "raised and lowered in one handler");
    rig.command(1, 200);
    assert_eq!(rig.changes(), [PORT_IRQ]);
    rig.command(2, 300);
    assert!(
        rig.changes().is_empty(),
        "back to the delivered value before the commit: no change"
    );
    rig.commit();
    assert_eq!(rig.value(IRQ), Some(false));
}

#[test]
fn a_port_of_an_array_is_listed_by_its_flat_port() {
    let mut rig = Rig::new();
    rig.command(4, 100);
    assert_eq!(rig.changes(), [PORT_LINE1]);
    rig.commit();
    assert_eq!(rig.value(LINE1), Some(1));
    let line0 = ModelOutput { index: 0, ..LINE1 };
    assert_eq!(rig.value(line0), Some(0), "the other line");
}

#[test]
fn a_polled_input_an_output_reads_lists_the_output_in_the_same_instant() {
    let mut rig = Rig::new();
    let at = Instant::from_ps(100);
    let delivered = rig.m.store_input(SEL, (2, at), &mut rig.host);
    assert!(delivered.changed);
    assert_eq!(rig.changes(), [1, PORT_LINE1], "both lines, no handler");
    rig.commit();
    assert_eq!(rig.value(LINE1), Some(2));
}

#[test]
fn an_unconsumed_port_is_not_evaluated() {
    let mut rig = Rig::new();
    rig.m.consume(&mut |port| port != PORT_IRQ);
    rig.command(1, 100);
    assert_eq!(rig.changes(), NONE);
    assert_eq!(rig.value(IRQ), Some(false), "as first evaluated");
}

#[test]
fn a_handler_that_reddens_no_consumed_port_runs_no_refresh() {
    // Command 4 counts line 1: its memo turns red, the one of `irq` stays green.
    let ops = |consumed: usize| {
        let mut rig = Rig::new();
        rig.m.consume(&mut |port| port == consumed);
        rig.command(4, 100);
        (rig.operations(), rig.changes())
    };
    let (none, irq, line1) = (ops(usize::MAX), ops(PORT_IRQ), ops(PORT_LINE1));
    assert_eq!(irq, none, "a green consumed port: no refresh");
    assert_eq!(
        line1,
        (none.0 + 1, vec![PORT_LINE1]),
        "a red one: the refresh"
    );
}

#[test]
fn a_refresh_visits_only_the_consumed_ports_of_the_red_ones() {
    let mut rig = Rig::new();
    rig.m.consume(&mut |port| port != 1);
    let at = Instant::from_ps(100);
    rig.m.store_input(SEL, (2, at), &mut rig.host);
    assert_eq!(rig.changes(), [PORT_LINE1], "line 0 isn't consumed");
    rig.commit();
    assert_eq!(rig.value(LINE1), Some(2));
    let line0 = ModelOutput { index: 0, ..LINE1 };
    assert_eq!(rig.value(line0), Some(0), "as first evaluated");
}

#[test]
fn a_timeline_output_is_delivered_from_its_next_change() {
    let mut rig = Rig::new();
    rig.command(6, 100);
    assert_eq!(rig.changes(), NONE, "low until its rise");
    assert_eq!(
        rig.m.next_timer().map(|(at, _)| at.as_ps()),
        Some(5_000),
        "its next change placed"
    );
    rig.run_to(5_000);
    assert_eq!(rig.changes(), [PORT_WAVE]);
    rig.commit();
    assert_eq!(rig.value(WAVE), Some(true));
    assert_eq!(rig.m.next_timer(), None, "no change after it");
}

#[test]
fn a_stream_is_listed_handed_and_released_after_the_commit() {
    let mut rig = Rig::new();
    rig.command(5, 100);
    assert_eq!(rig.changes(), [PORT_TX]);
    rig.m.commit(&mut rig.host);
    assert!(rig.m.has_end_work(), "the release waits for the end");
    let stream = rig.m.stream_output(TX);
    assert_eq!((stream.count(), stream.since(0)), (2, &[7, 8][..]));
    rig.m.end_instant(&mut rig.host);
    let stream = rig.m.stream_output(TX);
    assert_eq!(
        (stream.count(), stream.since(0)),
        (2, &[][..]),
        "released, counted"
    );
    assert!(!rig.m.has_end_work());
    rig.command(1, 200);
    assert_eq!(rig.changes(), [PORT_IRQ], "the stream unchanged");
}

#[test]
fn a_refresh_compares_only_the_streams_that_pushed() {
    // The streams' counts the refresh after command `cmd` at `ps` asks.
    let asked = |rig: &mut Rig, (cmd, ps)| {
        let before = rig.compared();
        rig.command(cmd, ps);
        rig.compared() - before
    };
    let mut rig = Rig::new();
    assert_eq!(asked(&mut rig, (7, 100)), 1, "echo pushed, tx didn't");
    assert_eq!(rig.changes(), [PORT_ECHO]);
    rig.commit();
    assert_eq!(rig.m.stream_output(ECHO).since(0), &[] as &[u8], "released");
    assert_eq!(asked(&mut rig, (1, 200)), 0, "no push, no comparison");
    assert_eq!(asked(&mut rig, (5, 300)), 1, "tx pushed");
    assert_eq!(rig.changes(), [PORT_IRQ, PORT_TX]);
    rig.commit();
    assert!(!rig.m.has_end_work(), "both released");
    let tx = rig.m.stream_output(TX);
    assert_eq!((tx.count(), tx.since(0)), (2, &[][..]));
}

/// A push of a stream cell the port table names for no port is no push of a port, though the visit places that
/// cell before the ports' cells.
#[test]
fn a_stream_cell_the_port_table_lists_no_port_for_is_never_compared() {
    let mut rig = Rig::new();
    let before = rig.compared();
    rig.command(8, 100);
    assert_eq!(rig.compared() - before, 0, "no port to compare");
    assert_eq!(rig.changes(), NONE);
    rig.commit();
    assert!(!rig.m.has_end_work());
}

#[test]
fn an_unconsumed_stream_is_not_listed() {
    let mut rig = Rig::new();
    rig.m.consume(&mut |port| port != PORT_TX);
    rig.command(5, 100);
    assert_eq!(rig.changes(), NONE);
}

/// A started rig whose stream `tx` is wired to nothing.
fn unconnected() -> Rig {
    let mut rig = Rig::new();
    rig.m.consume(&mut |port| port != PORT_TX);
    rig
}

#[test]
fn an_unconsumed_stream_s_items_are_gone_after_their_instant_and_nothing_is_delivered() {
    let mut rig = unconnected();
    rig.command(5, 100);
    assert!(rig.m.has_end_work(), "the items wait for the end");
    rig.m.commit(&mut rig.host);
    assert_eq!(rig.changes(), NONE, "no delivery");
    rig.m.end_instant(&mut rig.host);
    let stream = rig.m.stream_output(TX);
    assert_eq!(
        (stream.count(), stream.since(0)),
        (2, &[][..]),
        "released, counted"
    );
    assert!(!rig.m.has_end_work());
    rig.command(1, 200);
    rig.m.commit(&mut rig.host);
    assert!(!rig.m.has_end_work(), "no push, no end work");
}

#[test]
fn a_consumed_stream_keeps_its_items_until_the_commit_hands_them_to_its_receiver() {
    let mut rig = Rig::new();
    rig.command(5, 100);
    rig.m.end_instant(&mut rig.host);
    assert_eq!(
        rig.m.stream_output(TX).since(0),
        &[7, 8],
        "not handed yet: kept"
    );
    assert_eq!(rig.changes(), [PORT_TX], "still waiting for its delivery");
    rig.commit();
    assert_eq!(rig.m.stream_output(TX).since(0), &[] as &[u8]);
}

#[test]
fn a_snapshot_after_an_unconsumed_stream_s_instant_holds_none_of_its_items() {
    let mut rig = unconnected();
    rig.command(5, 100);
    rig.commit();
    let other = restored(&rig.m.save_state(), 101);
    let stream = other.m.stream_output(TX);
    assert_eq!((stream.count(), stream.since(0)), (2, &[][..]));
    assert!(!other.m.has_end_work());
}

#[test]
fn a_snapshot_inside_an_unconsumed_stream_s_instant_releases_its_items_at_the_end() {
    let mut rig = unconnected();
    rig.command(5, 100);
    let mut other = restored(&rig.m.save_state(), 101);
    other.m.consume(&mut |port| port != PORT_TX);
    assert!(other.m.has_end_work(), "the release waits for the end");
    other.commit();
    assert_eq!(other.changes(), NONE);
    assert_eq!(other.m.stream_output(TX).since(0), &[] as &[u8]);
}

#[test]
fn an_unconsumed_pushing_stream_allocates_nothing_in_steady_state() {
    let mut rig = unconnected();
    for ps in [100, 200] {
        rig.command(5, ps);
        rig.commit();
    }
    let info = allocation_counter::measure(|| {
        rig.command(5, 1_000);
        rig.commit();
    });
    assert_eq!(info.count_total, 0);
}

#[test]
fn a_restore_evaluates_the_outputs_again_and_lists_nothing() {
    let mut rig = Rig::new();
    rig.command(1, 100);
    rig.command(5, 200);
    rig.commit();
    let bytes = rig.m.save_state();
    let mut other = Rig::new();
    let saved = &mut *other.m.decode_state(&bytes).expect("the bytes read back");
    assert!(
        other
            .m
            .restore_state(saved, Instant::from_ps(300), &mut other.host)
    );
    assert_eq!(other.value(IRQ), Some(true));
    assert_eq!(other.changes(), NONE);
}

#[test]
fn a_port_never_evaluated_has_no_value() {
    let mut created = Rig::created();
    created.m.consume(&mut |port| port != PORT_IRQ);
    created.m.start(&mut Env {
        now: Instant::ZERO,
        host: &mut created.host,
    });
    assert_eq!(created.value(IRQ), None, "never evaluated");
}

#[test]
fn the_port_types_debug_print_their_ports() {
    fn copied<T: Clone>(t: &T) -> T {
        t.clone()
    }
    assert_eq!(
        format!("{LINE1:?}"),
        "ModelOutput { output: 1, index: 1, .. }"
    );
    assert_eq!(
        format!("{TX:?}"),
        "ModelStreamOutput { stream: 0, index: 0, .. }"
    );
    assert_eq!(
        format!("{:?}", OutputSlot::<u8>::new(2)),
        "OutputSlot { ports: 2, .. }"
    );
    assert_eq!(copied(&LINE1).index, 1);
    assert_eq!(copied(&TX).stream, 0);
}

#[test]
fn a_change_its_commit_and_a_stream_release_allocate_nothing_in_steady_state() {
    let mut rig = Rig::new();
    for ps in [100, 200] {
        rig.command(1, ps);
        rig.command(5, ps + 10);
        rig.commit();
        rig.command(2, ps + 20);
        rig.commit();
    }
    let info = allocation_counter::measure(|| {
        rig.command(1, 1_000);
        rig.command(5, 1_010);
        rig.commit();
        rig.command(2, 1_020);
        rig.commit();
    });
    assert_eq!(info.count_total, 0);
}

/// A rig restored from `bytes`, the snapshot of another, at `ps`.
fn restored(bytes: &[u8], ps: u64) -> Rig {
    let mut other = Rig::new();
    let saved = &mut *other.m.decode_state(bytes).expect("the bytes read back");
    let at = Instant::from_ps(ps);
    assert!(other.m.restore_state(saved, at, &mut other.host));
    other
}

#[test]
fn a_snapshot_between_a_push_and_its_commit_restores_to_the_same_run() {
    let mut rig = Rig::new();
    rig.command(5, 100);
    let mut other = restored(&rig.m.save_state(), 101);
    for run in [&mut rig, &mut other] {
        assert_eq!(run.changes(), [PORT_TX], "the push waits for its commit");
        run.m.commit(&mut run.host);
        let stream = run.m.stream_output(TX);
        assert_eq!((stream.count(), stream.since(0)), (2, &[7, 8][..]));
        run.m.end_instant(&mut run.host);
        assert_eq!(run.m.stream_output(TX).since(0), &[] as &[u8]);
        assert!(!run.m.has_end_work());
    }
}

#[test]
fn a_restore_compares_every_stream_not_only_the_one_that_pushed_last() {
    let mut rig = Rig::new();
    rig.command(5, 100);
    let bytes = rig.m.save_state();
    let mut other = Rig::new();
    other.command(7, 50);
    other.commit();
    other.m.end_instant(&mut other.host);
    let saved = &mut *other.m.decode_state(&bytes).expect("the bytes read back");
    assert!(
        other
            .m
            .restore_state(saved, Instant::from_ps(101), &mut other.host)
    );
    assert_eq!(other.changes(), [PORT_TX], "tx's push waits for its commit");
}

#[test]
fn a_snapshot_between_a_commit_and_its_release_restores_to_the_same_run() {
    let mut rig = Rig::new();
    rig.command(5, 100);
    rig.m.commit(&mut rig.host);
    let mut other = restored(&rig.m.save_state(), 101);
    for run in [&mut rig, &mut other] {
        assert_eq!(run.changes(), NONE, "delivered");
        assert!(run.m.has_end_work(), "the release waits for the end");
        assert_eq!(run.m.stream_output(TX).since(0), &[7, 8]);
        run.m.end_instant(&mut run.host);
        let stream = run.m.stream_output(TX);
        assert_eq!((stream.count(), stream.since(0)), (2, &[][..]));
    }
}

#[test]
fn a_snapshot_cut_in_the_stream_deliveries_does_not_read_back() {
    let rig = Rig::new();
    let bytes = rig.m.save_state();
    let deliveries = super::super::before_places::<Source>(&*rig.m, &bytes);
    let mut other = Rig::new();
    assert!(
        (other.m)
            .decode_state(&deliveries[..deliveries.len() - 1])
            .is_err()
    );
}

/// The flat polled input ports value port `port` read, as its watch hands them.
fn watched(rig: &mut Rig, port: usize) -> Vec<usize> {
    let mut reads = Vec::new();
    rig.m.watch_reads(port, &mut |input| reads.push(input));
    reads
}

/// A rig whose polled `sel` joined 3 at 0.
fn joined() -> Rig {
    let mut rig = Rig::new();
    let env = &mut Env {
        now: Instant::ZERO,
        host: &mut rig.host,
    };
    rig.m.join_input(SEL, 3, env);
    rig
}

#[test]
fn a_watched_output_hands_the_polled_inputs_its_last_evaluation_read() {
    let mut rig = joined();
    assert!(rig.m.polled(1), "sel is polled");
    assert!(!rig.m.polled(0), "cmd is sampled");
    assert_eq!(watched(&mut rig, PORT_LINE1), [1], "a line reads sel");
    assert_eq!(
        watched(&mut rig, PORT_IRQ),
        NONE,
        "the level reads no polled input"
    );
}

#[test]
fn a_commit_says_no_watched_read_set_changed_while_none_did() {
    let mut rig = joined();
    watched(&mut rig, PORT_LINE1);
    rig.command(4, 100);
    assert!(
        !rig.m.commit(&mut rig.host),
        "line 1 changed, its read set did not"
    );
}

#[test]
fn the_check_of_a_watched_output_allocates_nothing_in_steady_state() {
    let mut rig = joined();
    watched(&mut rig, PORT_LINE1);
    for ps in [100, 200] {
        rig.command(4, ps);
        rig.commit();
    }
    let info = allocation_counter::measure(|| {
        rig.command(4, 1_000);
        rig.commit();
    });
    assert_eq!(info.count_total, 0);
}

/// The parts of the recorder tests: the test core, and the recorders of `IRQ` (history 0) and `TX` (history 1).
mod recorders {
    use std::any::Any;

    use super::*;
    use crate::__private::{RecorderStep, TestCore, history};
    use crate::describe::{Lent, OutputHandle, PortAt, WireStep};

    pub(super) type Core = Box<dyn Instance<StandInHost>>;

    /// The part with a handle taken of `IRQ` (twice), of `LINE1` and of `TX`.
    pub(super) fn handled() -> Rc<PartState> {
        let part = PartState::new();
        let _ = OutputHandle::<Src, bool>::of(&part, IRQ);
        let _ = OutputHandle::<Src, bool>::of(&part, IRQ);
        let line = |i| ModelOutput { index: i, ..LINE1 };
        let _ = OutputHandle::<Src, u8>::of_at(&part, line, PortAt::index(1));
        let _ = OutputHandle::<Src, Stream<u8>>::stream(&part, TX);
        part
    }

    /// `step` joins at the start, its source the rig's instance.
    pub(super) fn join(step: &dyn WireStep, rig: &Rig, core: &mut Core) {
        let source: &dyn Any = &*rig.m;
        let mut host = StandInHost::default();
        let env = &mut Env {
            now: Instant::ZERO,
            host: &mut Lent(&mut host),
        };
        step.join((Some(source), &mut **core as &mut dyn Any), env);
    }

    /// The command `cmd` at `ps`, then its commit, which `steps` record (each if its port changed).
    pub(super) fn record(
        rig: &mut Rig,
        core: &mut Core,
        steps: &[&dyn WireStep],
        (cmd, ps): (u8, u64),
    ) {
        rig.command(cmd, ps);
        let changed = rig.changes();
        rig.m.commit(&mut rig.host);
        for step in steps.iter().filter(|s| changed.contains(&s.port())) {
            let source: &dyn Any = &*rig.m;
            let to = &mut **core as &mut dyn Any;
            let delivered = step.store(
                (Some(source), to),
                Instant::from_ps(ps + 1),
                &mut StandInHost::default(),
            );
            assert!(!delivered.changed && !delivered.timer && !delivered.woke);
        }
        rig.m.end_instant(&mut rig.host);
    }

    /// History `recorder` of `core`.
    pub(super) fn of<E: Clone + 'static>(core: &Core, recorder: usize) -> Vec<(Instant, E)> {
        history::<StandInHost, E>(&**core, recorder).to_vec()
    }

    pub(super) fn core() -> Core {
        Box::new(TestCore::new())
    }

    /// The wire step of a value or stream recorder.
    pub(super) fn wire(step: RecorderStep) -> Box<dyn WireStep> {
        match step {
            RecorderStep::Value(step, _) => step,
            RecorderStep::Clock(step, _) => panic!("a clock recorder: {step:?}"),
        }
    }
}

/// A taken handle of each output makes the output recordable by a harness: one recorder per port, typed by it.
#[test]
fn a_taken_output_handle_makes_its_output_recordable_once() {
    let shown = format!("{:?}", recorders::handled());
    assert!(shown.contains("Recorder"), "{shown}");
    let recorders: Vec<_> = recorders::handled()
        .recorders(3)
        .into_iter()
        .map(|(p, s)| (p, recorders::wire(s)))
        .collect();
    let ports: Vec<usize> = recorders.iter().map(|(p, _)| *p).collect();
    assert_eq!(
        ports,
        [PORT_IRQ, PORT_LINE1, PORT_TX],
        "one per port, none for `WAVE`"
    );
    let steps: Vec<usize> = recorders.iter().map(|(_, s)| s.port()).collect();
    assert_eq!(steps, ports);
    let shown = |i: usize| format!("{:?}", recorders[i].1);
    assert_eq!(shown(0), "ValueRecorder { recorder: 3, .. }");
    assert_eq!(shown(2), "StreamRecorder { recorder: 5, .. }");
    assert!(format!("{:?}", crate::__private::TestCore::new()).starts_with("TestCore"));
}

/// The recorders add each committed change of a value output and each new item of a stream with its instant into the
/// test core's history; a join records nothing.
#[test]
fn the_recorders_of_a_harness_record_each_committed_change_into_the_test_core() {
    let mut steps = recorders::handled()
        .recorders(0)
        .into_iter()
        .map(|(_, s)| recorders::wire(s));
    let (irq, _, tx) = (
        steps.next().expect("IRQ"),
        steps.next(),
        steps.next().expect("TX"),
    );
    let (mut core, mut rig) = (recorders::core(), Rig::new());
    recorders::join(&*irq, &rig, &mut core);
    recorders::join(&*tx, &rig, &mut core);
    assert_eq!(
        recorders::of::<bool>(&core, 0),
        [],
        "a join records nothing"
    );
    for command in [(1, 100), (5, 200), (2, 300), (5, 400)] {
        recorders::record(&mut rig, &mut core, &[&*irq, &*tx], command);
    }
    let at = Instant::from_ps;
    assert_eq!(
        recorders::of::<bool>(&core, 0),
        [(at(101), true), (at(301), false)]
    );
    let items = [(at(201), 7), (at(201), 8), (at(401), 7), (at(401), 8)];
    assert_eq!(
        recorders::of::<u8>(&core, 2),
        items,
        "only the new items of each commit"
    );
}

/// A handle names its part, its port's numbers, and its typed end, for a harness's sources and recorders.
#[test]
fn a_handle_names_its_part_its_port_and_its_typed_end() {
    use crate::describe::{InputHandle, OutputHandle};
    let part = PartState::new();
    let out = OutputHandle::<Src, bool>::of(&part, IRQ);
    assert!(Rc::ptr_eq(out.part(), &part));
    assert_eq!(out.number(), (0, 0));
    assert_eq!(out.end().output, 0);
    let input = InputHandle::<Src, u8>::of(&part, SEL);
    assert!(Rc::ptr_eq(input.part(), &part));
    assert_eq!(input.number(), (usize::from(SEL.input), 0));
    assert_eq!(input.end().input, SEL.input);
}

/// An output no wire delivers stays recordable, and a wired one isn't; the stream recorder of a connector's stream
/// half records the stream's port.
#[test]
fn only_a_delivered_wire_takes_an_output_out_of_the_recorders() {
    use crate::__private::Recorded;
    use crate::describe::{InputHandle, OutputHandle, PortAt};
    let part = recorders::handled();
    let ports = |part: &PartState| -> Vec<usize> {
        part.recorders(0).into_iter().map(|(p, _)| p).collect()
    };
    assert_eq!(
        ports(&part),
        [PORT_IRQ, PORT_LINE1, PORT_TX],
        "no wire: every handled output is unconnected"
    );
    let line = |i| ModelOutput { index: i, ..LINE1 };
    let wired = OutputHandle::<Src, u8>::of_at(&part, line, PortAt::index(1));
    wired.to(InputHandle::<Src, u8>::of(&part, SEL));
    assert_eq!(
        ports(&part),
        [PORT_IRQ, PORT_TX],
        "the wired line is delivered: no recorder takes it"
    );
    let step = recorders::wire(<Stream<u8> as Recorded>::recorder::<Source>(TX, 4));
    assert_eq!(step.port(), PORT_TX);
    assert_eq!(
        <Stream<u8> as Recorded>::recorded_port::<Source>(&TX),
        PORT_TX
    );
    assert!(
        format!("{:?}", <Stream<u8> as Recorded>::recorder::<Source>(TX, 4))
            .starts_with("Value(StreamRecorder")
    );
}

/// A clock output's recorder is a clock net's sink, not a wire step; it shows as one.
#[test]
#[should_panic(expected = "a clock recorder: ClockRecorder { recorder: 2 }")]
fn a_clock_output_s_recorder_is_a_clock_sink() {
    use crate::__private::Recorded;
    use crate::describe::ModelClockOutput;
    let out = ModelClockOutput::<Source>::new(3);
    assert_eq!(<Clock as Recorded>::recorded_port::<Source>(&out), 3);
    let _ = recorders::wire(<Clock as Recorded>::recorder::<Source>(out, 2));
}
