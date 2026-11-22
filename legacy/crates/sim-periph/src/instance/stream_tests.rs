//! Stream inputs of a `#[model]` instance on a hand-written [`ModelDef`] (ports.md "Streams"): the items kept until
//! the sampling, the count an input that doesn't watch sees, the join, and the snapshot of kept items.

use std::num::NonZeroU32;
use std::rc::Rc;

use sim_types::track::Row;

use crate::describe::PartState;
use crate::model::{
    CellReader, Description, Dispatch, Effects, GuardKind, InputDef, InputKind, ModelCellVisitor,
    ModelDef, Polled, PortTable, ReactionCall, ReactionDef, ReactionInputs, Stream,
};
use crate::slot::Instance;
use crate::time::anchors::AnchorCommit;
use crate::{
    Anchored, Bus, CatchUpRequest, Clock, Deferral, Env, Instant, MappedMemory, StandInHost, State,
};

use super::Sampled;
use super::{
    InputField, InputStore, KeptReader, KeptStream, KeptVisitor, ModelInput, ModelStream,
    StreamInput,
};

/// The description of [`Listener`].
struct Listen {
    part: Rc<PartState>,
}

impl Description for Listen {
    type Model = Listener;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Listen";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Listener {
        Listener {
            rx: Sampled::default(),
            gated: Sampled::default(),
            slow: Sampled::default(),
            clk: Polled::new(Anchored::first(Clock::root().divide(1_000_000))),
            en: Polled::new(1),
            log: State::new(Vec::with_capacity(16)),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

/// `rx` on the root clock, `gated` on the root clock while `en` isn't 0, `slow` at the first edge of `clk` (1 MHz);
/// each reaction logs its input and the items as the digits of a number (its log has room for 16 entries).
struct Listener {
    rx: Sampled<Stream<u8>>,
    gated: Sampled<Stream<u8>>,
    slow: Sampled<Stream<u8>>,
    clk: Polled<Clock>,
    en: Polled<u8>,
    log: State<Vec<(u8, u32)>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Rx,
    Gated,
    Slow,
}

/// The kept items of [`Listener`]'s stream inputs, as `#[model]` generates the store.
#[derive(Default)]
struct Kepts {
    rx: KeptStream<u8>,
    gated: KeptStream<u8>,
    slow: KeptStream<u8>,
}

impl InputStore<Listener> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut Listener, v: &mut V) {
        v.stream(0, &mut self.rx, &mut m.rx);
        v.stream(1, &mut self.gated, &mut m.gated);
        v.stream(2, &mut self.slow, &mut m.slow);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.stream(&self.rx);
        v.stream(&self.gated);
        v.stream(&self.slow);
    }
}

const RX: ModelStream<Listener, u8> = ModelStream {
    input: 0,
    field: StreamInput::Sampled((|i: &mut Kepts| &mut i.rx, |m| &mut m.rx)),
};
const GATED: ModelStream<Listener, u8> = ModelStream {
    input: 1,
    field: StreamInput::Sampled((|i: &mut Kepts| &mut i.gated, |m| &mut m.gated)),
};
const SLOW: ModelStream<Listener, u8> = ModelStream {
    input: 2,
    field: StreamInput::Sampled((|i: &mut Kepts| &mut i.slow, |m| &mut m.slow)),
};
const CLK: ModelInput<Listener, Anchored<Clock>> = ModelInput {
    input: 3,
    index: 0,
    field: InputField::Polled(|m, _| m.clk.cell()),
};
const EN: ModelInput<Listener, u8> = ModelInput {
    input: 4,
    index: 0,
    field: InputField::Polled(|m, _| m.en.cell()),
};

/// A stream input on the root clock, or on `clock`.
const fn stream(
    name: &'static str,
    clock: Option<fn(&Listener) -> Anchored<Clock>>,
) -> InputDef<Listener> {
    InputDef {
        survives: &[],
        name,
        count: 1,
        kind: InputKind::Sampled {
            clock,
            edges: NonZeroU32::MIN,
        },
    }
}

/// A polled input.
const fn polled(name: &'static str) -> InputDef<Listener> {
    InputDef {
        survives: &[],
        name,
        count: 1,
        kind: InputKind::Polled,
    }
}

impl ModelDef for Listener {
    type Description = Listen;
    type Reset = ();
    type Reaction = On;
    type Output = ();
    type Inputs = Kepts;
    type Outputs = ();
    const REGISTERS: Option<MappedMemory<Self>> = None;
    const PORTS: PortTable<Self> = PortTable {
        inputs: &[
            stream("rx", None),
            stream("gated", None),
            stream("slow", Some(|m| *m.clk)),
            polled("clk"),
            polled("en"),
        ],
        outputs: &[],
        streams: &[],
        reactions: &[
            ReactionDef {
                source: crate::model::ReactionSource::Input(0),
                which: On::Rx,
                guard: GuardKind::None,
            },
            ReactionDef {
                source: crate::model::ReactionSource::Input(1),
                which: On::Gated,
                guard: GuardKind::Guard,
            },
            ReactionDef {
                source: crate::model::ReactionSource::Input(2),
                which: On::Slow,
                guard: GuardKind::None,
            },
        ],
    };

    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, On, C>, _: &mut Effects<'_>) {
        let inputs = call.call.inputs();
        let (input, items) = match call.which {
            On::Rx => (0, inputs.rx.items()),
            On::Gated => (1, inputs.gated.items()),
            On::Slow => (2, inputs.slow.items()),
        };
        let digits = items.iter().fold(0, |n, &item| n * 10 + u32::from(item));
        self.log.push((input, digits));
    }

    fn passes<C: ReactionInputs<Self>>(&self, call: &Dispatch<'_, On, C>) -> bool {
        call.which != On::Gated || *self.en != 0
    }

    fn reset_cells(&mut self, (): ()) {}

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(self.rx.cell());
        v.cell(self.gated.cell());
        v.cell(self.slow.cell());
        v.cell(self.clk.cell());
        v.cell(self.en.cell());
        v.cell(&mut self.log);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(self.rx.cell_ref());
        v.cell(self.gated.cell_ref());
        v.cell(self.slow.cell_ref());
        v.cell(self.clk.cell_ref());
        v.cell(self.en.cell_ref());
        v.cell(&self.log);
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

/// A started instance of a [`Listener`] with its host, and the source streams.
struct Rig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
    source: Stream<u8>,
}

impl Rig {
    fn new() -> Self {
        let model = Listen {
            part: PartState::new(),
        }
        .create();
        let row = Row::try_from(1).expect("a row");
        let mut rig = Self {
            m: super::super::instance_of::<Listener, StandInHost>(row, model),
            host: StandInHost::default(),
            source: Stream::default(),
        };
        rig.m.start(&mut Env {
            now: Instant::ZERO,
            host: &mut rig.host,
        });
        rig
    }

    fn model(&self) -> &Listener {
        (&*self.m as &dyn std::any::Any)
            .downcast_ref::<crate::instance::InstanceOf<Listener>>()
            .expect("a listener")
            .model()
    }

    /// The source appends `items`, and its commit at `ps` hands the stream to `port`.
    fn push(&mut self, port: ModelStream<Listener, u8>, items: &[u8], ps: u64) -> crate::Delivered {
        for &item in items {
            self.source.push(item);
        }
        self.m
            .store_stream(port, (&self.source, Instant::from_ps(ps)), &mut self.host)
    }

    fn poll<V: crate::model::InputValue>(
        &mut self,
        port: ModelInput<Listener, V>,
        value: V,
        ps: u64,
    ) {
        self.m
            .store_input(port, (value, Instant::from_ps(ps)), &mut self.host);
    }

    fn join(&mut self, port: ModelStream<Listener, u8>, ps: u64) {
        let env = &mut Env {
            now: Instant::from_ps(ps),
            host: &mut self.host,
        };
        self.m.join_stream(port, &self.source, env);
    }

    /// Runs every entry due up to `ps`; the instants they ran at.
    fn run_to(&mut self, ps: u64) -> Vec<u64> {
        let mut ran = Vec::new();
        while let Some((at, _)) = self.m.next_timer().filter(|(at, _)| at.as_ps() <= ps) {
            let env = &mut Env {
                now: at,
                host: &mut self.host,
            };
            assert_eq!(self.m.fire_timer(env), crate::Fire::Framework);
            ran.push(at.as_ps());
        }
        ran
    }

    fn log(&self) -> Vec<(u8, u32)> {
        (*self.model().log).clone()
    }
}

const US: u64 = 1_000_000;

#[test]
fn items_wait_for_the_sampling_and_arrive_in_order_with_their_reaction() {
    let mut rig = Rig::new();
    let first = rig.push(RX, &[1, 2], 100);
    assert_eq!(
        (first.changed, first.timer),
        (false, true),
        "kept, a sampling asked"
    );
    assert!(!rig.push(RX, &[3], 100).timer, "one waits already");
    assert_eq!(
        rig.model().rx.count(),
        0,
        "nothing delivered before the sampling"
    );
    assert_eq!(rig.run_to(1_000), [101]);
    assert_eq!(rig.log(), [(0, 123)]);
    assert_eq!(
        rig.model().rx.count(),
        3,
        "the field counts the delivered items"
    );
    rig.push(RX, &[4], 2_000);
    rig.run_to(3_000);
    assert_eq!(
        rig.log()[1],
        (0, 4),
        "only the items since the last sampling"
    );
    assert!(!rig.push(RX, &[], 4_000).timer, "no new item asks nothing");
    assert_eq!(rig.run_to(5_000), [] as [u64; 0]);
}

#[test]
fn a_stopped_sampling_clock_counts_the_items_and_loses_them() {
    use crate::time::{ClockEnable, Continuous};
    let mut rig = Rig::new();
    let form = Clock::root().divide(1_000_000);
    let (off, on) = (Instant::from_ps(0), Instant::from_ps(3 * US));
    let stopped = Anchored::continued(
        form.gate(ClockEnable::Disabled),
        &Anchored::first(form).carried(off),
        off,
    );
    rig.poll(CLK, stopped, 0);
    let counted = rig.push(SLOW, &[7, 8], 10);
    assert_eq!(
        (counted.changed, counted.timer),
        (true, false),
        "counted, nothing asked"
    );
    assert_eq!(rig.model().slow.count(), 2);
    assert!(
        !rig.push(SLOW, &[], 20).changed,
        "an equal count changes nothing"
    );
    let restart = Anchored::continued(form, &stopped.carried(on), on);
    rig.poll(CLK, restart, 3 * US);
    rig.push(SLOW, &[9], 3 * US + 500_000);
    assert_eq!(
        rig.run_to(10 * US),
        [4 * US],
        "the first edge after the item"
    );
    assert_eq!(
        rig.log(),
        [(2, 9)],
        "the items while the clock stood are lost"
    );
    assert_eq!(rig.model().slow.count(), 3);
}

#[test]
fn an_unwatched_input_counts_the_items_and_a_guard_turning_true_delivers_the_later_ones() {
    let mut rig = Rig::new();
    rig.poll(EN, 0, 0);
    assert!(rig.push(GATED, &[1, 2], 10).changed, "counted");
    assert_eq!(rig.model().gated.count(), 2);
    rig.poll(EN, 1, 20);
    rig.run_to(100);
    assert_eq!(
        rig.log(),
        [] as [(u8, u32); 0],
        "nothing from before the guard turned true"
    );
    rig.push(GATED, &[3], 200);
    rig.run_to(300);
    assert_eq!(rig.log(), [(1, 3)]);
}

#[test]
fn a_guard_turning_false_counts_the_kept_items_and_delivers_none() {
    let mut rig = Rig::new();
    rig.push(GATED, &[1, 2], 10);
    rig.poll(EN, 0, 10);
    assert_eq!(rig.model().gated.count(), 2, "counted at the leave");
    assert_eq!(rig.run_to(100), [] as [u64; 0], "the sampling went");
    assert_eq!(rig.log(), [] as [(u8, u32); 0]);
}

#[test]
fn a_join_counts_every_item_delivers_none_and_drops_a_sampling_in_flight() {
    let mut rig = Rig::new();
    rig.push(RX, &[1, 2], 10);
    rig.join(RX, 10);
    assert_eq!(rig.model().rx.count(), 2);
    assert_eq!(rig.run_to(100), [] as [u64; 0]);
    rig.push(RX, &[3], 200);
    rig.run_to(300);
    assert_eq!(rig.log(), [(0, 3)], "a later item reacts");
}

#[test]
fn a_snapshot_between_the_items_and_their_sampling_restores_to_the_same_run() {
    let mut rig = Rig::new();
    rig.push(RX, &[5, 6], 10);
    let bytes = rig.m.save_state();
    let kept = super::super::before_places::<Listener>(&*rig.m, &bytes);
    let sampled = rig.m.sampled_inputs();
    let mut other = Rig::new();
    let saved = &mut *other.m.decode_state(&bytes).expect("the bytes read back");
    assert!(
        other
            .m
            .restore_state(saved, Instant::from_ps(10), &mut other.host)
    );
    other.m.sample_restored(&sampled);
    assert_eq!(other.run_to(100), [11]);
    assert_eq!(other.log(), [(0, 56)], "the kept items survive");
    other.source = rig.source.clone();
    other.push(RX, &[7], 200);
    other.run_to(300);
    assert_eq!(other.log()[1], (0, 7), "the taken count survives");
    assert!(
        other.m.decode_state(&kept[..kept.len() - 1]).is_err(),
        "cut kept items"
    );
}

#[test]
fn a_stream_in_steady_state_allocates_nothing() {
    let mut rig = Rig::new();
    for round in 0..4 {
        rig.push(RX, &[1, 2], 10 + round * 100);
        rig.run_to(50 + round * 100);
    }
    rig.source.release(rig.source.count());
    let info = allocation_counter::measure(|| {
        rig.source.push(3);
        rig.m
            .store_stream(RX, (&rig.source, Instant::from_ps(1_000)), &mut rig.host);
        let env = &mut Env {
            now: Instant::from_ps(1_001),
            host: &mut rig.host,
        };
        rig.m.fire_timer(env);
    });
    assert_eq!(info.count_total, 0);
}

#[test]
fn a_stream_slot_shows_its_counts() {
    fn copied<T: Clone>(t: &T) -> T {
        t.clone()
    }
    let kept = KeptStream::<u8>::default();
    assert_eq!(
        format!("{kept:?}"),
        "KeptStream { taken: 0, pending: 0, delivered: 0 }"
    );
    assert!(format!("{RX:?}").starts_with("ModelStream { input: 0"));
    assert_eq!(format!("{:?}", copied(&RX.field)), "Sampled");
    assert_eq!(copied(&RX).input, 0);
}

#[test]
fn a_stream_slot_snapshots_its_delivered_items_for_a_reaction_still_to_run() {
    let kept = super::KeptStream {
        taken: 3,
        pending: vec![9_u8],
        delivered: vec![7, 8],
    };
    let mut bytes = Vec::new();
    kept.save(&mut bytes);
    let mut back = super::KeptStream::<u8>::default();
    back.load(&mut bytes.as_slice(), true)
        .expect("the slot's bytes");
    assert_eq!(
        (back.taken, &back.pending[..], back.items()),
        (3, &[9][..], &[7, 8][..])
    );
}
