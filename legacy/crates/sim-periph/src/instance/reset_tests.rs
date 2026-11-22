//! A reset of a `#[model]` instance (model.md "Reset", ports.md "Joining") on a hand-written [`ModelDef`] with every
//! input kind and two reset kinds: the cells written, every input rejoined from its source but a surviving one,
//! the noted levels noted again, and no reaction. The value inputs of the model all carry [`Level`] and its stream
//! inputs `u8`, so one copy of each generic store and join runs every arm.

use std::num::NonZeroU32;
use std::rc::Rc;

use sim_types::Level;
use sim_types::track::Row;

use crate::describe::PartState;
use crate::model::noted::{NoteChange, NotedLines, NotedStream};
use crate::model::{
    CellReader, Description, Dispatch, Effects, GuardKind, InputDef, InputKind, ModelCellVisitor,
    ModelDef, Polled, PortTable, ReactionCall, ReactionDef, ReactionSource, ResetKind,
    ResetRequest, Stream,
};
use crate::slot::Instance;
use crate::time::anchors::AnchorCommit;
use crate::{
    Anchored, Bus, CatchUpRequest, Clock, Deferral, Env, Instant, MappedMemory, Mmio, Size, Stamp,
    StandInHost, State,
};

use crate::regs::{RegDesc, locate_word};

use super::{
    InputField, InputStore, Kept, KeptReader, KeptStream, KeptVisitor, ModelInput, ModelStream,
    Sampled, StreamInput,
};

/// The description of [`Every`].
struct EveryPart {
    part: Rc<PartState>,
}

impl Description for EveryPart {
    type Model = Every;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Every";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Every {
        Every {
            trg: Sampled::default(),
            keep: Sampled::default(),
            vin: Polled::default(),
            irq: NotedLines::new(2, &Level::Low),
            req: NotedLines::new(1, &Level::Low),
            clk: Polled::default(),
            rx: Sampled::default(),
            ack: NotedStream::default(),
            count: State::new(0),
            sticky: State::new(0),
            log: State::new(Vec::with_capacity(64)),
            pair: State::new([0; 2]),
            sent: Stamp::default(),
            at: Stamp::default(),
            tx: Stream::default(),
            resets: ResetRequest::default(),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

/// The reset kinds of [`Every`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind {
    Cold,
    Warm,
}

impl ResetKind for Kind {
    const ALL: &'static [Self] = &[Self::Cold, Self::Warm];

    fn index(self) -> usize {
        self as usize
    }
}

/// `trg` sampled on the root clock, `keep` sampled on the root clock and surviving a warm reset, `vin` polled,
/// `irq` two noted lines with no wake that survive a warm reset, `req` a noted line woken at the next edge of `clk`
/// (polled), `rx` a sampled stream that survives a warm reset, and `ack` a noted stream woken at the next edge of
/// `clk` too. `count` counts the reactions and goes to 0 at every reset, `sticky` counts them too and survives a
/// warm one. The reactions and the noted reactions log (input, instant in ps, value); a reaction records its
/// instant in `at` first. The other fields hold one cell of each other kind, which only the visits reach.
struct Every {
    trg: Sampled<Level>,
    keep: Sampled<Level>,
    vin: Polled<Level>,
    irq: NotedLines<Level>,
    req: NotedLines<Level>,
    clk: Polled<Clock>,
    rx: Sampled<Stream<u8>>,
    ack: NotedStream<u8>,
    count: State<u32>,
    sticky: State<u32>,
    log: State<Vec<(u8, u64, u32)>>,
    pair: State<[u8; 2]>,
    sent: Stamp,
    at: Stamp,
    tx: Stream<u8>,
    resets: ResetRequest,
}

impl Every {
    /// What the generated `self.reset(kind)` runs: the cells written at once, the request for the framework.
    fn reset(&mut self, kind: Kind) {
        self.reset_cells(kind);
        self.resets.request(kind);
    }

    /// The bus write of the register at 0: 0 resets cold, any other value warm.
    fn write(&mut self, value: u32) {
        self.reset(if value == 0 { Kind::Cold } else { Kind::Warm });
    }

    /// The noted reaction of a store of levels: each change logged as (input, instant, line * 10 + level).
    fn take(&mut self, input: u8) {
        let store = if input == 3 {
            &mut self.irq
        } else {
            &mut self.req
        };
        let mut taken = Vec::new();
        while let Some(note) = store.pop() {
            if let NoteChange::Level(level) = note.change {
                let value =
                    u32::try_from(note.line).unwrap() * 10 + u32::from(level == Level::High);
                taken.push((input, note.at.as_ps(), value));
            }
        }
        self.log.extend(taken);
    }

    /// The noted reaction of `ack`: each occurrence logged.
    fn take_acks(&mut self) {
        let mut taken = Vec::new();
        while let Some(note) = self.ack.pop() {
            taken.push((7, note.at.as_ps(), 0));
        }
        self.log.extend(taken);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Trg,
    Keep,
    Rx,
}

/// The kept changes of [`Every`]'s sampled inputs.
#[derive(Default)]
struct Kepts {
    trg: Kept<Sampled<Level>>,
    keep: Kept<Sampled<Level>>,
    rx: KeptStream<u8>,
}

impl InputStore<Every> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut Every, v: &mut V) {
        v.slot(0, &mut self.trg, &mut m.trg);
        v.slot(1, &mut self.keep, &mut m.keep);
        v.stream(6, &mut self.rx, &mut m.rx);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.slot(&self.trg);
        v.slot(&self.keep);
        v.stream(&self.rx);
    }
}

const TRG: ModelInput<Every, Level> = ModelInput {
    input: 0,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.trg.at(p, &mut m.trg)),
};
const KEEP: ModelInput<Every, Level> = ModelInput {
    input: 1,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.keep.at(p, &mut m.keep)),
};
const VIN: ModelInput<Every, Level> = ModelInput {
    input: 2,
    index: 0,
    field: InputField::Polled(|m, _| m.vin.cell()),
};
/// Line `line` of `irq`.
const fn irq(line: usize) -> ModelInput<Every, Level> {
    ModelInput {
        input: 3,
        index: line,
        field: InputField::Noted(|m| &mut m.irq),
    }
}
const REQ: ModelInput<Every, Level> = ModelInput {
    input: 4,
    index: 0,
    field: InputField::Noted(|m| &mut m.req),
};
const CLK: ModelInput<Every, Anchored<Clock>> = ModelInput {
    input: 5,
    index: 0,
    field: InputField::Polled(|m, _| m.clk.cell()),
};
const RX: ModelStream<Every, u8> = ModelStream {
    input: 6,
    field: StreamInput::Sampled((|i: &mut Kepts| &mut i.rx, |m| &mut m.rx)),
};
const ACK: ModelStream<Every, u8> = ModelStream {
    input: 7,
    field: StreamInput::Noted(|m| &mut m.ack),
};

/// An input sampled on the root clock that survives the reset kinds `survives`.
const fn sampled(name: &'static str, survives: &'static [usize]) -> InputDef<Every> {
    InputDef {
        survives,
        name,
        count: 1,
        kind: InputKind::Sampled {
            clock: None,
            edges: NonZeroU32::MIN,
        },
    }
}

/// A reaction to input `input`.
const fn on(input: u16, which: On) -> ReactionDef<Every> {
    ReactionDef {
        source: ReactionSource::Input(input),
        which,
        guard: GuardKind::None,
    }
}

impl ModelDef for Every {
    type Description = EveryPart;
    type Reset = Kind;
    type Reaction = On;
    type Output = ();
    type Inputs = Kepts;
    type Outputs = ();
    const REGISTERS: Option<MappedMemory<Self>> = Some(MappedMemory::new(
        4,
        locate_word,
        None,
        (
            |_, _, _, _, _| Ok(0),
            |_, _, _, _| Some(Ok(0)),
            |m, _, _, value, _| {
                m.write(value);
                Ok(())
            },
            |_, _, _| Some(0),
        ),
        |_| -> &'static [RegDesc] { &[] },
    ));
    const PORTS: PortTable<Self> = PortTable {
        inputs: &[
            sampled("trg", &[]),
            sampled("keep", &[1]),
            InputDef {
                survives: &[0, 1],
                name: "vin",
                count: 1,
                kind: InputKind::Polled,
            },
            InputDef {
                survives: &[1],
                name: "irq",
                count: 2,
                kind: InputKind::Noted {
                    wake: None,
                    noted: |m| m.irq.is_noted(),
                    drain: |m, _| m.take(3),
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
                    drain: |m, _| m.take(4),
                    rejoin: |m, at| m.req.rejoin(at),
                },
            },
            InputDef {
                survives: &[],
                name: "clk",
                count: 1,
                kind: InputKind::Polled,
            },
            sampled("rx", &[1]),
            InputDef {
                survives: &[],
                name: "ack",
                count: 1,
                kind: InputKind::Noted {
                    wake: Some(|m| *m.clk),
                    noted: |m| m.ack.is_noted(),
                    drain: |m, _| m.take_acks(),
                    rejoin: |m, _| m.ack.rejoin(),
                },
            },
        ],
        outputs: &[],
        streams: &[],
        reactions: &[on(0, On::Trg), on(1, On::Keep), on(6, On::Rx)],
    };

    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, On, C>, _: &mut Effects<'_>) {
        let (inputs, port) = (call.call.inputs(), call.call.port());
        let (input, value) = match call.which {
            On::Trg => (0, u32::from(inputs.trg.change(port).to() == Level::High)),
            On::Keep => (1, u32::from(inputs.keep.change(port).to() == Level::High)),
            On::Rx => (6, u32::try_from(inputs.rx.items().len()).unwrap_or(0)),
        };
        *self.count += 1;
        *self.sticky += 1;
        self.at.record();
        self.log
            .push((input, self.at.expect("recorded").as_ps(), value));
    }

    fn reset_request(&mut self) -> Option<&mut ResetRequest> {
        Some(&mut self.resets)
    }

    fn reset_cells(&mut self, kind: Kind) {
        *self.count = 0;
        if kind != Kind::Warm {
            *self.sticky = 0;
        }
    }

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(self.trg.cell());
        v.cell(self.keep.cell());
        v.cell(self.vin.cell());
        v.noted(&mut self.irq);
        v.noted(&mut self.req);
        v.cell(self.clk.cell());
        v.cell(self.rx.cell());
        self.ack.visit(v);
        v.cell(&mut self.count);
        v.cell(&mut self.sticky);
        v.cell(&mut self.log);
        v.array(&mut self.pair);
        v.stamp(&mut self.sent);
        v.stamp(&mut self.at);
        v.stream(&mut self.tx);
        v.anchors(&mut ());
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(self.trg.cell_ref());
        v.cell(self.keep.cell_ref());
        v.cell(self.vin.cell_ref());
        v.noted(&self.irq);
        v.noted(&self.req);
        v.cell(self.clk.cell_ref());
        v.cell(self.rx.cell_ref());
        self.ack.read(v);
        v.cell(&self.count);
        v.cell(&self.sticky);
        v.cell(&self.log);
        v.array(&self.pair);
        v.stamp(&self.sent);
        v.stamp(&self.at);
        v.stream(&self.tx);
        v.anchors(&());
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

/// A started instance of an [`Every`] with its host and the sources of its stream inputs.
struct Rig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
    rx: Stream<u8>,
    ack: Stream<u8>,
}

impl Rig {
    fn new() -> Self {
        let row = Row::try_from(1).expect("a row");
        let model = EveryPart {
            part: PartState::new(),
        }
        .create();
        let mut rig = Self {
            m: super::instance_of::<Every, StandInHost>(row, model),
            host: StandInHost::default(),
            rx: Stream::default(),
            ack: Stream::default(),
        };
        rig.m.start(&mut env(&mut rig.host, 0));
        rig
    }

    fn model(&self) -> &Every {
        (&*self.m as &dyn std::any::Any)
            .downcast_ref::<super::InstanceOf<Every>>()
            .expect("an every")
            .model()
    }

    fn store<V: crate::model::InputValue>(
        &mut self,
        port: ModelInput<Every, V>,
        value: V,
        ps: u64,
    ) -> crate::Delivered {
        let now = Instant::from_ps(ps);
        self.m.store_input(port, (value, now), &mut self.host)
    }

    fn join<V: crate::model::InputValue>(&mut self, port: ModelInput<Every, V>, value: V, ps: u64) {
        self.m.join_input(port, value, &mut env(&mut self.host, ps));
    }

    /// The source of `port` appends `count` items, and its commit at `ps` hands the stream to `port`.
    fn push(&mut self, port: ModelStream<Every, u8>, count: u8, ps: u64) -> crate::Delivered {
        let source = if port.input == RX.input {
            &mut self.rx
        } else {
            &mut self.ack
        };
        for item in 0..count {
            source.push(item);
        }
        let source = if port.input == RX.input {
            &self.rx
        } else {
            &self.ack
        };
        self.m
            .store_stream(port, (source, Instant::from_ps(ps)), &mut self.host)
    }

    fn join_stream(&mut self, port: ModelStream<Every, u8>, ps: u64) {
        let source = if port.input == RX.input {
            &self.rx
        } else {
            &self.ack
        };
        self.m
            .join_stream(port, source, &mut env(&mut self.host, ps));
    }

    /// A reset of kind `kind` at `ps`, from the model's action of a bus write.
    fn reset(&mut self, kind: Kind, ps: u64) {
        let table = Every::REGISTERS.expect("a table");
        let access = (table.locate)(0, Size::Word).expect("a register");
        let access = access.expect("a register");
        let value = u32::from(kind == Kind::Warm);
        let mmio = Mmio::new(0, Size::Word, Instant::from_ps(ps));
        let env = &mut env(&mut self.host, ps);
        self.m
            .write(access, mmio, value, env)
            .expect("the write answers");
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

    /// An entry at `ps` with nothing due but what the stores hold.
    fn entry(&mut self, ps: u64) {
        self.m.fire_timer(&mut env(&mut self.host, ps));
    }

    fn log(&self) -> Vec<(u8, u64, u32)> {
        (*self.model().log).clone()
    }

    /// The entries of the log the reactions wrote (not the noted reactions).
    fn reacted(&self) -> Vec<(u8, u64, u32)> {
        let log = self.log().into_iter();
        log.filter(|(input, ..)| matches!(input, 0 | 1 | 6))
            .collect()
    }

    /// The instant in ps of the sampling or wake placed for flat input port `flat`, if one is.
    fn placed(&self, flat: usize) -> Option<u64> {
        let instance = (&*self.m as &dyn std::any::Any)
            .downcast_ref::<super::InstanceOf<Every>>()
            .expect("an every");
        let (placed, _) = instance.tracked.timers().samplings();
        // One sampling entry per port: no input of the model has two reactions.
        let at = placed.into_iter().find(|&(entry, ..)| entry == flat);
        at.map(|(_, at, ..)| at.as_ps())
    }

    /// The counts of the reactions: (`count`, `sticky`).
    fn counts(&self) -> (u32, u32) {
        (*self.model().count, *self.model().sticky)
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
/// The flat port of `req`, after `trg`, `keep`, `vin`, and the two lines of `irq`.
const REQ_FLAT: usize = 5;
/// The flat port of `rx`, after `req` and `clk`.
const RX_FLAT: usize = 7;

#[test]
fn a_reset_writes_the_cells_of_its_kind() {
    let mut rig = Rig::new();
    rig.store(TRG, Level::High, 100);
    rig.run_to(200);
    assert_eq!(rig.counts(), (1, 1));
    rig.reset(Kind::Warm, 300);
    assert_eq!(rig.counts(), (0, 1), "sticky survives a warm reset");
    rig.reset(Kind::Cold, 400);
    assert_eq!(rig.counts(), (0, 0), "and not a cold one");
}

#[test]
fn a_reset_rejoins_a_sampled_input_to_its_source_s_current_value_with_no_reaction() {
    let mut rig = Rig::new();
    rig.store(TRG, Level::High, 100);
    assert_eq!(rig.run_to(200), [101]);
    rig.store(TRG, Level::Low, 300);
    rig.reset(Kind::Cold, 300);
    assert_eq!(
        **rig.model().trg.cell_ref(),
        Level::Low,
        "the kept change is the source's value: delivered at the reset"
    );
    assert_eq!(
        rig.run_to(400),
        [301, 301],
        "the samplings of the joins of trg and keep"
    );
    assert_eq!(
        rig.reacted(),
        [(0, 101, 1)],
        "no reaction for the join's delivery"
    );
    rig.store(TRG, Level::High, 500);
    rig.run_to(600);
    assert_eq!(
        rig.reacted(),
        [(0, 101, 1), (0, 501, 1)],
        "a later change reacts"
    );
}

#[test]
fn a_reset_rejoins_a_sampled_input_with_nothing_kept_to_its_delivered_value() {
    let mut rig = Rig::new();
    rig.store(TRG, Level::High, 100);
    rig.run_to(200);
    rig.reset(Kind::Cold, 300);
    assert_eq!(**rig.model().trg.cell_ref(), Level::High);
    assert_eq!(rig.run_to(400), [301, 301]);
    assert_eq!(rig.reacted(), [(0, 101, 1)]);
}

#[test]
fn an_input_that_survives_the_kind_keeps_its_change_for_its_sampling() {
    let mut warm = Rig::new();
    warm.store(KEEP, Level::High, 100);
    warm.reset(Kind::Warm, 100);
    assert_eq!(**warm.model().keep.cell_ref(), Level::Low, "not rejoined");
    warm.run_to(200);
    assert_eq!(
        warm.reacted(),
        [(1, 101, 1)],
        "its sampling reacts as without the reset"
    );

    let mut cold = Rig::new();
    cold.store(KEEP, Level::High, 100);
    cold.reset(Kind::Cold, 100);
    assert_eq!(**cold.model().keep.cell_ref(), Level::High, "rejoined");
    cold.run_to(200);
    assert_eq!(cold.reacted(), [], "the join's delivery runs no reaction");
}

#[test]
fn a_polled_input_holds_its_source_s_value_across_a_reset() {
    let mut rig = Rig::new();
    rig.store(VIN, Level::High, 100);
    rig.join(VIN, Level::High, 100);
    rig.reset(Kind::Cold, 200);
    assert_eq!(**rig.model().vin.cell_ref(), Level::High);
}

#[test]
fn a_reset_notes_every_noted_level_again_and_drops_the_changes_not_taken() {
    let mut rig = Rig::new();
    rig.store(irq(1), Level::High, 100);
    rig.store(irq(1), Level::Low, 110);
    rig.store(irq(1), Level::High, 120);
    rig.reset(Kind::Cold, 150);
    let pending = rig.model().irq.pending().collect::<Vec<_>>();
    assert_eq!(pending.len(), 2, "one note per line: {pending:?}");
    rig.entry(160);
    assert_eq!(
        rig.log(),
        [(3, 150, 0), (3, 150, 11), (4, 150, 0)],
        "each line's level at the reset's instant; the changes before it went"
    );
}

#[test]
fn a_reset_wakes_a_noted_input_with_a_wake_clock_at_its_next_edge() {
    let mut rig = Rig::new();
    rig.store(CLK, Anchored::first(Clock::root().divide(1_000_000)), 0);
    rig.store(REQ, Level::High, 100);
    assert_eq!(rig.m.next_timer().map(|(at, _)| at.as_ps()), Some(US));
    rig.reset(Kind::Cold, 2 * US + 100);
    assert_eq!(
        rig.placed(REQ_FLAT),
        Some(3 * US),
        "the wake at the edge after the reset"
    );
    rig.run_to(3 * US);
    let at = 2 * US + 100;
    assert_eq!(rig.log(), [(3, at, 0), (3, at, 10), (4, at, 1)]);
}

#[test]
fn a_reset_rejoins_a_sampled_stream_input_counting_every_item() {
    let mut rig = Rig::new();
    rig.push(RX, 2, 100);
    rig.reset(Kind::Cold, 100);
    assert_eq!(rig.model().rx.count(), 2, "every item counts");
    assert_eq!(rig.placed(RX_FLAT), None, "the sampling in flight went");
    rig.push(RX, 1, 300);
    rig.run_to(400);
    assert_eq!(
        rig.reacted(),
        [(6, 301, 1)],
        "only the item after the reset"
    );
}

#[test]
fn a_reset_drops_the_occurrences_a_noted_stream_input_holds() {
    let mut rig = Rig::new();
    rig.push(ACK, 2, 100);
    assert!(rig.model().ack.is_noted());
    rig.reset(Kind::Cold, 150);
    assert!(!rig.model().ack.is_noted());
    assert_eq!(
        (rig.model().ack.count(), rig.model().ack.last_noted()),
        (2, None),
        "seen, and none left noted"
    );
    rig.push(ACK, 1, 200);
    rig.entry(210);
    let acks = rig
        .log()
        .into_iter()
        .filter(|e| e.0 == 7)
        .collect::<Vec<_>>();
    assert_eq!(acks, [(7, 200, 0)]);
}

#[test]
fn a_join_of_the_build_reaches_every_input_kind() {
    let mut rig = Rig::new();
    rig.join(TRG, Level::High, 10);
    rig.join(irq(0), Level::High, 10);
    rig.rx.push(1);
    rig.ack.push(1);
    rig.join_stream(RX, 10);
    rig.join_stream(ACK, 10);
    assert_eq!(
        **rig.model().trg.cell_ref(),
        Level::High,
        "delivered at once"
    );
    assert_eq!(
        (rig.model().rx.count(), rig.model().ack.count()),
        (1, 1),
        "the sources' items count"
    );
    rig.push(ACK, 1, 20);
    rig.run_to(100);
    assert_eq!(
        rig.log(),
        [(3, 10, 1), (7, 20, 0)],
        "no reaction for a join"
    );
}

#[test]
fn a_reset_allocates_nothing_in_steady_state() {
    let mut rig = Rig::new();
    let round = |rig: &mut Rig, ps: u64| {
        rig.store(TRG, Level::High, ps);
        rig.store(irq(1), Level::High, ps);
        rig.push(ACK, 1, ps);
        rig.reset(Kind::Cold, ps + 10);
        rig.entry(ps + 20);
        rig.store(TRG, Level::Low, ps + 30);
        rig.run_to(ps + 50);
    };
    for r in 0..4 {
        round(&mut rig, 100 + r * 100);
    }
    let info = allocation_counter::measure(|| rig.reset(Kind::Warm, 1_000));
    assert_eq!(info.count_total, 0);
}

#[test]
fn each_input_field_debug_prints_its_form() {
    let forms = format!("{TRG:?} {VIN:?} {:?} {RX:?} {ACK:?}", irq(0));
    for form in ["Sampled", "Polled", "Noted"] {
        assert!(forms.contains(form), "{forms}");
    }
    assert_eq!(format!("{:?}", RX.field), "Sampled");
    assert_eq!(format!("{:?}", ACK.field), "Noted");
}

#[test]
fn a_stream_input_that_survives_the_kind_keeps_its_items_for_its_sampling() {
    let mut rig = Rig::new();
    rig.push(RX, 2, 100);
    rig.reset(Kind::Warm, 100);
    rig.run_to(200);
    assert_eq!(rig.reacted(), [(6, 101, 2)]);
}

#[test]
fn a_polled_input_and_a_noted_one_without_a_wake_clock_have_no_sampling() {
    let rig = Rig::new();
    let instance = (&*rig.m as &dyn std::any::Any)
        .downcast_ref::<super::InstanceOf<Every>>()
        .expect("an every");
    let now = Instant::from_ps(5);
    let sampling = |flat| instance.inputs.sampling(flat, instance.model(), now);
    assert_eq!(sampling(2), None, "vin");
    assert_eq!(sampling(3), None, "irq");
    assert_eq!(
        sampling(0).map(|(at, _)| at.as_ps()),
        Some(6),
        "trg on the root clock"
    );
}

#[test]
fn a_noted_input_that_survives_the_kind_keeps_its_changes_and_is_not_noted_again() {
    let mut rig = Rig::new();
    rig.store(irq(1), Level::High, 100);
    rig.store(irq(1), Level::Low, 110);
    rig.reset(Kind::Warm, 150);
    rig.entry(160);
    assert_eq!(
        rig.log(),
        [(3, 100, 11), (3, 110, 10), (4, 150, 0)],
        "irq's changes as noted, none at the reset; req noted again"
    );
}
