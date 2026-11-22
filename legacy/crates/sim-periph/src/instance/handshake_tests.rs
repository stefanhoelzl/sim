//! A DMA's request group in its noted form ([`NotedHandshake`], until the rebuild of the DMA handshake) on a
//! hand-written [`ModelDef`] (`#[model]` generates these items for `Each<I, Handshake<R>>`): a request change is
//! noted in the commit with no reaction and wakes the DMA at its clock's next edge, the noted reaction reads the
//! line and acknowledges it on the line's stream, and a snapshot holds the notes and the acknowledges.

use std::rc::Rc;

use sim_types::track::Row;

use crate::describe::PartState;
use crate::model::noted::NoteChange;
use crate::model::{
    Ack, CellReader, Description, Dispatch, Effects, InputDef, InputKind, ModelCellVisitor,
    ModelDef, NotedHandshake, Polled, PortIndex, PortNumber, PortTable, ReactionCall,
};
use crate::slot::Instance;
use crate::time::anchors::AnchorCommit;
use crate::{
    Anchored, Bus, CatchUpRequest, Clock, Deferral, Env, Instant, MappedMemory, StandInHost, State,
};

use super::{InputField, ModelInput};

/// The request lines of [`Dma`].
type Line = PortNumber<0, 3>;

/// The description of [`Dma`].
struct DmaPart {
    part: Rc<PartState>,
}

impl Description for DmaPart {
    type Model = Dma;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Dma";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Dma {
        Dma {
            req: NotedHandshake::default(),
            hclk: Polled::default(),
            log: State::new(Vec::with_capacity(16)),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

/// `req` four request lines woken at the next edge of `hclk`; the noted reaction logs each change as (line,
/// instant in ps, request) and acknowledges a raised request on its line.
struct Dma {
    req: NotedHandshake<Line, bool>,
    hclk: Polled<Clock>,
    log: State<Vec<(usize, u64, bool)>>,
}

impl Dma {
    /// The noted reaction to `req`, one note at a time.
    fn take(&mut self, _: &mut Effects<'_>) {
        while let Some(note) = self.req.req_mut().pop() {
            let NoteChange::Level(raised) = note.change else {
                continue;
            };
            self.log.push((note.line, note.at.as_ps(), raised));
            let line = Line::from_index(note.line).expect("a line of the group");
            if raised && self.req.request(line) {
                self.req.ack(line, Ack { last: false });
            }
        }
    }
}

/// Line `line` of `req`.
fn req(line: usize) -> ModelInput<Dma, bool> {
    ModelInput {
        input: 0,
        index: line,
        field: InputField::Noted(|m| m.req.req_mut()),
    }
}
const HCLK: ModelInput<Dma, Anchored<Clock>> = ModelInput {
    input: 1,
    index: 0,
    field: InputField::Polled(|m, _| m.hclk.cell()),
};

impl ModelDef for Dma {
    type Description = DmaPart;
    type Reset = ();
    type Reaction = ();
    type Output = ();
    type Inputs = ();
    type Outputs = ();
    const REGISTERS: Option<MappedMemory<Self>> = None;
    const PORTS: PortTable<Self> = PortTable {
        inputs: &[
            InputDef {
                survives: &[],
                name: "req",
                count: Line::COUNT,
                kind: InputKind::Noted {
                    wake: Some(|m| *m.hclk),
                    noted: |m| m.req.is_noted(),
                    drain: Self::take,
                    rejoin: |m, at| m.req.req_mut().rejoin(at),
                },
            },
            InputDef {
                survives: &[],
                name: "hclk",
                count: 1,
                kind: InputKind::Polled,
            },
        ],
        outputs: &[],
        streams: &[],
        reactions: &[],
    };

    fn react<C: ReactionCall<Self>>(&mut self, _: Dispatch<'_, (), C>, _: &mut Effects<'_>) {}

    fn reset_cells(&mut self, (): ()) {}

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        self.req.visit(v);
        v.cell(self.hclk.cell());
        v.cell(&mut self.log);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        self.req.read(v);
        v.cell(self.hclk.cell_ref());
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
        visit(1, &self.hclk);
    }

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

const US: u64 = 1_000_000;

/// A started [`Dma`] on a 1 MHz clock, with its host.
fn started() -> (Box<dyn Instance<StandInHost>>, StandInHost) {
    let row = Row::try_from(1).expect("a row");
    let model = DmaPart {
        part: PartState::new(),
    }
    .create();
    let mut m = super::instance_of::<Dma, StandInHost>(row, model);
    let mut host = StandInHost::default();
    m.start(&mut env(&mut host, 0));
    let mhz = Anchored::first(Clock::root().divide(1_000_000));
    m.store_input(HCLK, (mhz, Instant::ZERO), &mut host);
    (m, host)
}

fn model(m: &dyn Instance<StandInHost>) -> &Dma {
    (m as &dyn std::any::Any)
        .downcast_ref::<super::InstanceOf<Dma>>()
        .expect("a dma")
        .model()
}

fn line(n: usize) -> Line {
    Line::from_index(n).expect("a line")
}

#[test]
fn a_request_change_is_noted_and_wakes_the_dma_at_its_clock_s_next_edge() {
    let (mut m, mut host) = started();
    let stored = m.store_input(req(2), (true, Instant::from_ps(100)), &mut host);
    assert_eq!(
        (stored.changed, stored.timer),
        (true, true),
        "noted, the wake placed"
    );
    assert!(model(&*m).log.is_empty(), "no reaction in the commit");
    assert!(
        model(&*m).req.request(line(2)),
        "the line reads its change at once"
    );
    assert_eq!(m.next_timer().map(|(at, _)| at.as_ps()), Some(US));
    m.fire_timer(&mut env(&mut host, US));
    assert_eq!(*model(&*m).log, [(2, 100, true)]);
    let acks = model(&*m).req.acks_at(2);
    assert_eq!(acks.count(), 1, "acknowledged on its line");
    assert_eq!(model(&*m).req.acks_at(1).count(), 0);
}

#[test]
fn a_snapshot_holds_the_notes_and_the_acknowledges() {
    let (mut m, mut host) = started();
    m.store_input(req(1), (true, Instant::from_ps(100)), &mut host);
    m.fire_timer(&mut env(&mut host, US));
    m.store_input(req(3), (true, Instant::from_ps(US + 5)), &mut host);
    let bytes = m.save_state();
    let (mut fresh, _) = started();
    let state = &mut fresh.decode_state(&bytes).expect("a dma's state");
    let now = Instant::from_ps(US + 5);
    assert!(fresh.restore_state(&mut **state, now, &mut StandInHost::default()));
    let restored = model(&*fresh);
    assert_eq!(restored.req.acks_at(1).count(), 1, "the acknowledge");
    assert_eq!(restored.req.pending().count(), 1, "the note of line 3");
    assert_eq!(fresh.save_state(), bytes);
}

#[test]
fn every_line_of_the_group_starts_at_the_default_and_a_release_drops_seen_acknowledges() {
    let mut group = NotedHandshake::<Line, bool>::default();
    assert!((0..Line::COUNT).all(|n| !group.request(line(n))));
    group.ack(line(0), Ack { last: true });
    group.ack(line(0), Ack { last: false });
    group.release_at(0, 1);
    let acks = group.acks_at(0);
    assert_eq!(
        (acks.count(), acks.since(1)),
        (2, &[Ack { last: false }][..])
    );
}
