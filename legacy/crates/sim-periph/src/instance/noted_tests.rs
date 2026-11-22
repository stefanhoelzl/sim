//! The noted inputs of a `#[model]` instance (ports.md "Decisions") on a hand-written [`ModelDef`] whose own rule
//! takes the noted changes at its next entry: the store in the commit, the overflow wake, the edge wake, the join,
//! and the snapshot.

use std::num::NonZeroU32;
use std::rc::Rc;

use sim_types::Level;
use sim_types::track::Row;

use crate::describe::PartState;
use crate::model::noted::{NoteChange, NotedLines};
use crate::model::{
    CellReader, Description, Dispatch, Effects, GuardKind, InputDef, InputKind, ModelCellVisitor,
    ModelDef, PortTable, ReactionCall, ReactionDef,
};
use crate::slot::Instance;
use crate::time::anchors::AnchorCommit;
use crate::{
    Anchored, Bus, CatchUpRequest, Clock, Deferral, Env, Instant, MappedMemory, StandInHost, State,
};

use super::{InputField, InputStore, Kept, KeptReader, KeptVisitor, ModelInput, Sampled};
use crate::model::Polled;

/// The description of [`Recv`].
struct RecvPart {
    part: Rc<PartState>,
}

impl Description for RecvPart {
    type Model = Recv;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Recv";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Recv {
        Recv {
            irq: NotedLines::new(4, &Level::Low),
            req: NotedLines::new(1, &false),
            clk: Polled::default(),
            trg: Sampled::default(),
            log: State::new(Vec::with_capacity(64)),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

/// `irq` four noted lines with no wake, `req` one noted line woken at the next edge of `clk`, and `trg` sampled on
/// the root clock. The noted reactions log each change as (input, line, instant, value), `trg`'s reaction as
/// (9, 0, instant 0, value).
struct Recv {
    irq: NotedLines<Level>,
    req: NotedLines<bool>,
    clk: Polled<Clock>,
    trg: Sampled<Level>,
    log: State<Vec<(u8, usize, u64, u8)>>,
}

impl Recv {
    fn take_irq(&mut self, _: &mut Effects<'_>) {
        while let Some(note) = self.irq.pop() {
            let NoteChange::Level(level) = note.change else {
                continue;
            };
            let entry = (
                0,
                note.line,
                note.at.as_ps(),
                u8::from(level == Level::High),
            );
            self.log.push(entry);
        }
    }

    fn take_req(&mut self, _: &mut Effects<'_>) {
        while let Some(note) = self.req.pop() {
            let NoteChange::Level(value) = note.change else {
                continue;
            };
            self.log
                .push((1, note.line, note.at.as_ps(), u8::from(value)));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Trg,
}

/// The kept change of [`Recv`]'s sampled input.
#[derive(Default)]
struct Kepts {
    trg: Kept<Sampled<Level>>,
}

impl InputStore<Recv> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut Recv, v: &mut V) {
        v.slot(3, &mut self.trg, &mut m.trg);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.slot(&self.trg);
    }
}

/// Line `line` of `irq`.
const fn irq(line: usize) -> ModelInput<Recv, Level> {
    ModelInput {
        input: 0,
        index: line,
        field: InputField::Noted(|m| &mut m.irq),
    }
}
const REQ: ModelInput<Recv, bool> = ModelInput {
    input: 1,
    index: 0,
    field: InputField::Noted(|m| &mut m.req),
};
const CLK: ModelInput<Recv, Anchored<Clock>> = ModelInput {
    input: 2,
    index: 0,
    field: InputField::Polled(|m, _| m.clk.cell()),
};
const TRG: ModelInput<Recv, Level> = ModelInput {
    input: 3,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.trg.at(p, &mut m.trg)),
};

impl ModelDef for Recv {
    type Description = RecvPart;
    type Reset = ();
    type Reaction = On;
    type Output = ();
    type Inputs = Kepts;
    type Outputs = ();
    const REGISTERS: Option<MappedMemory<Self>> = None;
    const PORTS: PortTable<Self> = PortTable {
        inputs: &[
            InputDef {
                survives: &[],
                name: "irq",
                count: 4,
                kind: InputKind::Noted {
                    wake: None,
                    noted: |m| m.irq.is_noted(),
                    drain: Self::take_irq,
                    rejoin: |m, at| m.irq.rejoin(at),
                },
            },
            InputDef {
                survives: &[],
                name: "req",
                count: 1,
                kind: InputKind::Noted {
                    wake: Some(|m| *m.clk),
                    noted: |m| m.req.is_noted(),
                    drain: Self::take_req,
                    rejoin: |m, at| m.req.rejoin(at),
                },
            },
            InputDef {
                survives: &[],
                name: "clk",
                count: 1,
                kind: InputKind::Polled,
            },
            InputDef {
                survives: &[],
                name: "trg",
                count: 1,
                kind: InputKind::Sampled {
                    clock: None,
                    edges: NonZeroU32::MIN,
                },
            },
        ],
        outputs: &[],
        streams: &[],
        reactions: &[ReactionDef {
            source: crate::model::ReactionSource::Input(3),
            which: On::Trg,
            guard: GuardKind::None,
        }],
    };

    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, On, C>, _: &mut Effects<'_>) {
        let On::Trg = call.which;
        let high = call.call.inputs().trg.change(call.call.port()).to() == Level::High;
        self.log.push((9, 0, 0, u8::from(high)));
    }

    fn reset_cells(&mut self, (): ()) {}

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.noted(&mut self.irq);
        v.noted(&mut self.req);
        v.cell(self.clk.cell());
        v.cell(self.trg.cell());
        v.cell(&mut self.log);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.noted(&self.irq);
        v.noted(&self.req);
        v.cell(self.clk.cell_ref());
        v.cell(self.trg.cell_ref());
        v.cell(&self.log);
    }

    type Anchors = ();
    const CONTINUOUS: usize = 0;

    fn commit_anchors(&mut self, _: &mut AnchorCommit<'_>) {}

    const CLOCK_OUTPUTS: &'static [Option<usize>] = &[];

    fn continuous_clock(&self, _: usize) -> Option<Anchored<Clock>> {
        None
    }

    fn visit_clocks(&self, mut visit: impl FnMut(usize, &Anchored<Clock>)) {
        visit(2, &self.clk);
    }

    fn deferral(&mut self) -> Option<&mut Deferral> {
        None
    }

    fn on_catch_up(&mut self, _: CatchUpRequest, _: &mut dyn Bus) {}
}

/// A started instance of a [`Recv`] with its host.
struct Rig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl Rig {
    fn new() -> Self {
        let row = Row::try_from(1).expect("a row");
        let model = RecvPart {
            part: PartState::new(),
        }
        .create();
        let mut rig = Self {
            m: super::instance_of::<Recv, StandInHost>(row, model),
            host: StandInHost::default(),
        };
        rig.m.start(&mut env(&mut rig.host, 0));
        rig
    }

    fn model(&self) -> &Recv {
        (&*self.m as &dyn std::any::Any)
            .downcast_ref::<super::InstanceOf<Recv>>()
            .expect("a recv")
            .model()
    }

    fn store<V: crate::model::InputValue>(
        &mut self,
        port: ModelInput<Recv, V>,
        value: V,
        ps: u64,
    ) -> crate::Delivered {
        let now = Instant::from_ps(ps);
        self.m.store_input(port, (value, now), &mut self.host)
    }

    fn join<V: crate::model::InputValue>(&mut self, port: ModelInput<Recv, V>, value: V, ps: u64) {
        self.m.join_input(port, value, &mut env(&mut self.host, ps));
    }

    /// Runs every entry due up to `ps`, each at its own instant; the instants they ran at.
    fn run_to(&mut self, ps: u64) -> Vec<u64> {
        let mut ran = Vec::new();
        while let Some((at, _)) = self.m.next_timer().filter(|(at, _)| at.as_ps() <= ps) {
            assert!(
                self.m
                    .fire_timer(&mut env(&mut self.host, at.as_ps()))
                    .ran()
            );
            ran.push(at.as_ps());
        }
        ran
    }

    /// An entry at `ps` with nothing due but what the store holds.
    fn entry(&mut self, ps: u64) -> crate::Fire {
        self.m.fire_timer(&mut env(&mut self.host, ps))
    }

    fn log(&self) -> Vec<(u8, usize, u64, u8)> {
        (*self.model().log).clone()
    }

    fn pending(&self) -> usize {
        self.model().irq.pending().count() + self.model().req.pending().count()
    }
}

/// The handler environment of `host` at `ps`.
fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

const US: u64 = 1_000_000;

#[test]
fn a_change_is_stored_in_the_commit_with_no_reaction_and_taken_first_at_the_next_entry() {
    let mut rig = Rig::new();
    let stored = rig.store(irq(2), Level::High, 100);
    assert_eq!(
        (stored.changed, stored.timer, stored.woke),
        (true, false, false),
        "noted: the owner gives the instance its next event; no sampling, no wake"
    );
    assert_eq!(rig.m.next_timer(), None, "nothing deferred");
    assert!(rig.log().is_empty(), "no reaction in the commit");
    assert_eq!(
        rig.pending(),
        1,
        "the read view sees the note before the entry"
    );
    let same = rig.store(irq(2), Level::High, 120);
    assert!(!same.changed, "an equal level is no change");
    rig.store(TRG, Level::High, 150);
    assert_eq!(rig.run_to(1_000), [151]);
    assert_eq!(
        rig.log(),
        [(0, 2, 100, 1), (9, 0, 0, 1)],
        "the noted reaction first, only the noted line, then the entry's reaction"
    );
    assert_eq!(rig.pending(), 0);
}

#[test]
fn a_lend_takes_the_noted_changes_before_its_call() {
    let mut rig = Rig::new();
    rig.store(irq(2), Level::High, 100);
    let instance = (&mut *rig.m as &mut dyn std::any::Any)
        .downcast_mut::<super::InstanceOf<Recv>>()
        .expect("a recv");
    let seen = instance.lend(&mut env(&mut rig.host, 200), |model, _, _| {
        ((*model.log).clone(), model.irq.pending().count())
    });
    assert_eq!(
        seen,
        (vec![(0, 2, 100, 1)], 0),
        "the noted reaction ran before the lent call saw the model"
    );
    assert_eq!(
        rig.entry(300),
        crate::Fire::Nothing,
        "the lend took the changes: no entry drains them again"
    );
}

#[test]
fn a_rise_and_fall_before_the_entry_hand_both_instants_in_order_line_by_line() {
    let mut rig = Rig::new();
    rig.store(irq(1), Level::High, 10);
    rig.store(irq(3), Level::High, 15);
    rig.store(irq(1), Level::Low, 20);
    assert_eq!(
        rig.entry(30),
        crate::Fire::Framework,
        "the noted reaction ran"
    );
    assert_eq!(
        rig.log(),
        [(0, 1, 10, 1), (0, 1, 20, 0), (0, 3, 15, 1)],
        "lines in the order they were noted"
    );
    assert_eq!(rig.entry(40), crate::Fire::Nothing, "nothing left");
}

#[test]
fn a_fifth_change_before_the_entry_wakes_the_receiver_once_inside_the_commit() {
    let mut rig = Rig::new();
    let mut woke = 0;
    for (at, level) in [
        (1, Level::High),
        (2, Level::Low),
        (3, Level::High),
        (4, Level::Low),
    ] {
        woke += u32::from(rig.store(irq(0), level, at).woke);
    }
    assert_eq!((woke, rig.log().len()), (0, 0), "four fit the buffer");
    let fifth = rig.store(irq(0), Level::High, 5);
    assert!(
        fifth.woke && fifth.changed && fifth.timer,
        "the overflow wake"
    );
    let first = [(0, 0, 1, 1), (0, 0, 2, 0), (0, 0, 3, 1), (0, 0, 4, 0)];
    assert_eq!(rig.log(), first, "the receiver's logic took all four first");
    assert_eq!(rig.pending(), 1, "then the fifth is stored");
    rig.entry(6);
    assert_eq!(
        rig.log()[4],
        (0, 0, 5, 1),
        "and taken at the next entry: no pulse lost"
    );
}

#[test]
fn a_noted_input_with_a_wake_clock_wakes_its_receiver_at_the_next_edge() {
    let mut rig = Rig::new();
    let mhz = Anchored::first(Clock::root().divide(1_000_000));
    rig.join(CLK, mhz, 0);
    let stored = rig.store(REQ, true, 5 * US + 300_000);
    assert!(stored.changed && stored.timer, "the wake asked");
    assert_eq!(
        rig.run_to(10 * US),
        [6 * US],
        "the next edge of the wake clock"
    );
    assert_eq!(rig.log(), [(1, 0, 5 * US + 300_000, 1)]);
    assert_eq!(rig.m.next_timer(), None);
}

#[test]
fn an_entry_before_the_edge_takes_the_changes_and_drops_the_wake() {
    let mut rig = Rig::new();
    let mhz = Anchored::first(Clock::root().divide(1_000_000));
    rig.join(CLK, mhz, 0);
    rig.store(REQ, true, 5 * US + 300_000);
    rig.store(TRG, Level::High, 5 * US + 400_000);
    assert_eq!(
        rig.run_to(10 * US),
        [5 * US + 400_001],
        "no wake left after the entry"
    );
    assert_eq!(rig.log(), [(1, 0, 5 * US + 300_000, 1), (9, 0, 0, 1)]);
}

#[test]
fn a_wake_on_a_stopped_clock_waits_for_the_restart() {
    let mut rig = Rig::new();
    rig.store(REQ, true, 100);
    assert_eq!(rig.m.next_timer(), None, "the wake clock is stopped");
    let mhz = Anchored::first(Clock::root().divide(1_000_000));
    rig.join(CLK, mhz, 200);
    assert_eq!(
        rig.run_to(10 * US),
        [US],
        "the first edge after the restart"
    );
    assert_eq!(rig.log(), [(1, 0, 100, 1)]);
}

#[test]
fn a_join_notes_the_level_it_delivers() {
    let mut rig = Rig::new();
    rig.join(irq(1), Level::High, 0);
    assert_eq!(
        rig.pending(),
        1,
        "a line held high at a join (a reset) is noted"
    );
    rig.entry(1);
    assert_eq!(rig.log(), [(0, 1, 0, 1)]);
}

#[test]
fn a_light_catch_up_leaves_the_notes_and_the_receiver_unchanged() {
    let mut rig = Rig::new();
    rig.store(irq(2), Level::High, 100);
    rig.m.catch_up(false, &mut env(&mut rig.host, 110));
    assert_eq!((rig.pending(), rig.log().len()), (1, 0));
}

#[test]
fn a_snapshot_between_a_change_and_its_wake_restores_to_the_same_run() {
    let mut rig = Rig::new();
    let mhz = Anchored::first(Clock::root().divide(1_000_000));
    rig.join(CLK, mhz, 0);
    rig.store(irq(3), Level::High, 4 * US);
    rig.store(REQ, true, 5 * US + 300_000);
    let bytes = rig.m.save_state();
    let sampled = rig.m.sampled_inputs();
    let mut other = Rig::new();
    let saved = &mut *other.m.decode_state(&bytes).expect("the bytes read back");
    let now = Instant::from_ps(5 * US + 300_000);
    assert!(
        other
            .m
            .restore_state(saved, now, &mut StandInHost::default())
    );
    other.m.sample_restored(&sampled);
    assert_eq!(other.pending(), 2, "the noted lines and their instants");
    assert_eq!(other.run_to(10 * US), rig.run_to(10 * US), "the same wake");
    assert_eq!(other.log(), rig.log());
    assert_eq!(other.log()[0], (0, 3, 4 * US, 1));
}

/// A snapshot whose noted store has another number of lines than the model's (another version of the model, or
/// damaged bytes) does not read back, so no restore takes it: every line of the store stays readable.
#[test]
fn a_snapshot_with_a_noted_store_of_another_line_count_is_refused_and_restores_nothing() {
    let mut rig = Rig::new();
    rig.store(irq(3), Level::High, 100);
    let bytes = rig.m.save_state();
    let (_, rest) =
        crate::state::take::<NotedLines<Level>>(&bytes).expect("the store leads the bytes");
    let mut other = crate::state::encode(&NotedLines::new(2, &Level::Low));
    other.extend_from_slice(rest);
    let refused = rig.m.decode_state(&other).map(|_| ()).expect_err("refused");
    assert_eq!(refused.reason, "2 lines, the store has 4");
    assert_eq!(
        rig.model().irq.at(3),
        &Level::High,
        "line 3 keeps its value"
    );
    assert!(
        rig.m.decode_state(&bytes).is_ok(),
        "the store of four lines reads back"
    );
}

/// A snapshot cut off inside its noted store (damaged bytes) does not read back, and the model keeps its lines.
#[test]
fn a_snapshot_cut_inside_its_noted_store_is_refused_and_restores_nothing() {
    let mut rig = Rig::new();
    rig.store(irq(3), Level::High, 100);
    let bytes = rig.m.save_state();
    let refused = rig
        .m
        .decode_state(&bytes[..1])
        .map(|_| ())
        .expect_err("refused");
    assert_eq!(refused.reason, "Hit the end of buffer, expected more data");
    assert_eq!(
        rig.model().irq.at(3),
        &Level::High,
        "line 3 keeps its value"
    );
}

#[test]
fn notes_and_their_entry_allocate_nothing_in_steady_state() {
    let mut rig = Rig::new();
    for round in 0..4 {
        rig.store(irq(1), Level::High, 10 + round * 100);
        rig.store(irq(1), Level::Low, 20 + round * 100);
        rig.entry(50 + round * 100);
    }
    let info = allocation_counter::measure(|| {
        rig.store(irq(1), Level::High, 1_000);
        rig.store(irq(2), Level::High, 1_000);
        for at in 1_001..1_005 {
            let level = if at % 2 == 0 { Level::High } else { Level::Low };
            rig.store(irq(1), level, at);
        }
        rig.entry(1_010);
    });
    assert_eq!(info.count_total, 0);
}

#[test]
fn a_noted_port_shows_its_form() {
    assert!(format!("{REQ:?}").contains("Noted"), "{REQ:?}");
}
