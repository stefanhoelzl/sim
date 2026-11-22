//! The inputs of a `#[model]` instance on a hand-written [`ModelDef`] (`#[model]` generates the table and the fields):
//! sampling at the `k`-th edge, the net change, joining, polled inputs, and the snapshot of a kept change.

use std::num::NonZeroU32;
use std::rc::Rc;

use sim_types::Level;
use sim_types::track::Row;

use crate::describe::PartState;
use crate::model::{
    CellReader, Description, Each, Effects, GuardKind, InputDef, InputKind, ModelCellVisitor,
    ModelDef, PortNumber, PortTable, ReactionCall, ReactionDef,
};
use crate::slot::Instance;
use crate::time::anchors::AnchorCommit;
use crate::{
    Anchored, Bus, CatchUpRequest, Change, Clock, Deferral, Env, Instant, MappedMemory,
    StandInHost, State,
};

use super::{InputField, InputStore, Kept, KeptReader, KeptVisitor, ModelInput, Sampled};
use crate::model::Polled;

/// The description of [`Watch`].
struct Watcher<const MASTER: bool> {
    part: Rc<PartState>,
}

impl<const MASTER: bool> Description for Watcher<MASTER> {
    type Model = Watch<MASTER>;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Watcher";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Watch<MASTER> {
        Watch {
            trg: Sampled::default(),
            slow: Sampled::default(),
            vin: Polled::default(),
            quiet: Sampled::default(),
            lines: Each::from_fn(|_| Sampled::default()),
            clk: Polled::new(mhz()),
            tick: Sampled::default(),
            gated: Sampled::default(),
            falls: Sampled::default(),
            log: State::new(Vec::new()),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

/// `trg` sampled on the root clock, `slow` at the second edge of `clk` (1 MHz), `vin` polled, `quiet` sampled with no
/// reaction, the group `lines` (numbers 1 and 2) on the root clock; each reaction logs (input, from, to), a line as
/// input `10 + number`; `clk` is a polled clock input (1 MHz at creation), and `tick` is sampled at its first edge
/// (input 3 in the log).
struct Watch<const MASTER: bool> {
    trg: Sampled<Level>,
    slow: Sampled<bool>,
    vin: Polled<u8>,
    quiet: Sampled<u8>,
    lines: Each<Line, Sampled<bool>>,
    clk: Polled<Clock>,
    tick: Sampled<Level>,
    gated: Sampled<u8>,
    falls: Sampled<Level>,
    log: State<Vec<(u8, u8, u8)>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Trg,
    Slow,
    Lines,
    Tick,
    Gated,
    Falls,
}

type Line = PortNumber<1, 2>;

/// The kept changes of [`Watch`]'s sampled inputs, as `#[model]` generates the store.
#[derive(Default)]
struct Kepts {
    trg: Kept<Sampled<Level>>,
    slow: Kept<Sampled<bool>>,
    quiet: Kept<Sampled<u8>>,
    lines: Kept<Each<Line, Sampled<bool>>>,
    tick: Kept<Sampled<Level>>,
    gated: Kept<Sampled<u8>>,
    falls: Kept<Sampled<Level>>,
}

impl<const MASTER: bool> InputStore<Watch<MASTER>> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut Watch<MASTER>, v: &mut V) {
        v.slot(0, &mut self.trg, &mut m.trg);
        v.slot(1, &mut self.slow, &mut m.slow);
        v.slot(3, &mut self.quiet, &mut m.quiet);
        v.slot(4, &mut self.lines, &mut m.lines);
        v.slot(6, &mut self.tick, &mut m.tick);
        v.slot(7, &mut self.gated, &mut m.gated);
        v.slot(8, &mut self.falls, &mut m.falls);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.slot(&self.trg);
        v.slot(&self.slow);
        v.slot(&self.quiet);
        v.slot(&self.lines);
        v.slot(&self.tick);
        v.slot(&self.gated);
        v.slot(&self.falls);
    }
}

const TRG: ModelInput<Watch<false>, Level> = ModelInput {
    input: 0,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.trg.at(p, &mut m.trg)),
};
const SLOW: ModelInput<Watch<false>, bool> = ModelInput {
    input: 1,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.slow.at(p, &mut m.slow)),
};

/// Line `number` of the group.
const fn line(number: usize) -> ModelInput<Watch<false>, bool> {
    ModelInput {
        input: 4,
        index: number - 1,
        field: InputField::Sampled(|i: &mut Kepts, m, p| i.lines.at(p, &mut m.lines)),
    }
}
const VIN: ModelInput<Watch<false>, u8> = ModelInput {
    input: 2,
    index: 0,
    field: InputField::Polled(|m, _| m.vin.cell()),
};
const CLK: ModelInput<Watch<false>, Anchored<Clock>> = ModelInput {
    input: 5,
    index: 0,
    field: InputField::Polled(|m, _| m.clk.cell()),
};
const TICK: ModelInput<Watch<false>, Level> = ModelInput {
    input: 6,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.tick.at(p, &mut m.tick)),
};

/// A 1 MHz clock from the start.
fn mhz() -> Anchored<Clock> {
    Anchored::first(Clock::root().divide(1_000_000))
}

impl<const MASTER: bool> ModelDef for Watch<MASTER> {
    type Description = Watcher<MASTER>;
    const BUS_MASTER: bool = MASTER;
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
                name: "trg",
                count: 1,
                kind: InputKind::Sampled {
                    clock: None,
                    edges: NonZeroU32::MIN,
                },
            },
            InputDef {
                survives: &[],
                name: "slow",
                count: 1,
                kind: InputKind::Sampled {
                    clock: Some(|m| *m.clk),
                    edges: NonZeroU32::new(2).unwrap(),
                },
            },
            InputDef {
                survives: &[],
                name: "vin",
                count: 1,
                kind: InputKind::Polled,
            },
            InputDef {
                survives: &[],
                name: "quiet",
                count: 1,
                kind: InputKind::Sampled {
                    clock: None,
                    edges: NonZeroU32::MIN,
                },
            },
            InputDef {
                survives: &[],
                name: "lines",
                count: 2,
                kind: InputKind::Sampled {
                    clock: None,
                    edges: NonZeroU32::MIN,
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
                name: "tick",
                count: 1,
                kind: InputKind::Sampled {
                    clock: Some(|m| *m.clk),
                    edges: NonZeroU32::MIN,
                },
            },
            InputDef {
                survives: &[],
                name: "gated",
                count: 1,
                kind: InputKind::Sampled {
                    clock: None,
                    edges: NonZeroU32::MIN,
                },
            },
            InputDef {
                survives: &[],
                name: "falls",
                count: 1,
                kind: InputKind::Sampled {
                    clock: None,
                    edges: NonZeroU32::MIN,
                },
            },
        ],
        outputs: &[],
        streams: &[],
        reactions: &[
            ReactionDef {
                source: crate::model::ReactionSource::Input(0),
                which: On::Trg,
                guard: GuardKind::None,
            },
            ReactionDef {
                source: crate::model::ReactionSource::Input(1),
                which: On::Slow,
                guard: GuardKind::None,
            },
            ReactionDef {
                source: crate::model::ReactionSource::Input(4),
                which: On::Lines,
                guard: GuardKind::None,
            },
            ReactionDef {
                source: crate::model::ReactionSource::Input(6),
                which: On::Tick,
                guard: GuardKind::None,
            },
            ReactionDef {
                source: crate::model::ReactionSource::Input(7),
                which: On::Gated,
                guard: GuardKind::Guard,
            },
            ReactionDef {
                source: crate::model::ReactionSource::Input(8),
                which: On::Falls,
                guard: GuardKind::Filter,
            },
        ],
    };

    fn react<C: ReactionCall<Self>>(
        &mut self,
        call: crate::model::Dispatch<'_, On, C>,
        _: &mut Effects<'_>,
    ) {
        let _: &mut dyn crate::Bus = call.call.bus();
        let entry = match call.which {
            On::Trg => {
                let change = call.call.inputs().trg.change(call.call.port());
                (
                    0,
                    u8::from(change.from() == Level::High),
                    u8::from(change.to() == Level::High),
                )
            }
            On::Slow => {
                let change: &Change<bool> = call.call.inputs().slow.change(call.call.port());
                (1, u8::from(change.from()), u8::from(change.to()))
            }
            On::Lines => {
                let (inputs, port) = (call.call.inputs(), call.call.port());
                let (line, change) = (inputs.lines.index(port), inputs.lines.change(port));
                let input = 10 + u8::try_from(line.number()).unwrap();
                (input, u8::from(change.from()), u8::from(change.to()))
            }
            On::Tick => {
                let change = call.call.inputs().tick.change(call.call.port());
                (
                    3,
                    u8::from(change.from() == Level::High),
                    u8::from(change.to() == Level::High),
                )
            }
            On::Gated => {
                let change = call.call.inputs().gated.change(call.call.port());
                (4, change.from(), change.to())
            }
            On::Falls => {
                let change = call.call.inputs().falls.change(call.call.port());
                (
                    5,
                    u8::from(change.from() == Level::High),
                    u8::from(change.to() == Level::High),
                )
            }
        };
        self.log.push(entry);
    }

    fn passes<C: crate::model::ReactionInputs<Self>>(
        &self,
        call: &crate::model::Dispatch<'_, On, C>,
    ) -> bool {
        match call.which {
            On::Gated => self.enabled(),
            On::Falls => call.call.inputs().falls.change(call.call.port()).to() == Level::Low,
            On::Trg | On::Slow | On::Lines | On::Tick => true,
        }
    }

    fn reset_cells(&mut self, (): ()) {}

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(self.trg.cell());
        v.cell(self.slow.cell());
        v.cell(self.vin.cell());
        v.cell(self.quiet.cell());
        for number in 1..=2 {
            v.cell(self.lines[Line::try_from(number).unwrap()].cell());
        }
        v.cell(self.clk.cell());
        v.cell(self.tick.cell());
        v.cell(self.gated.cell());
        v.cell(self.falls.cell());
        v.cell(&mut self.log);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(self.trg.cell_ref());
        v.cell(self.slow.cell_ref());
        v.cell(self.vin.cell_ref());
        v.cell(self.quiet.cell_ref());
        for (_, line) in self.lines.iter() {
            v.cell(line.cell_ref());
        }
        v.cell(self.clk.cell_ref());
        v.cell(self.tick.cell_ref());
        v.cell(self.gated.cell_ref());
        v.cell(self.falls.cell_ref());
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

/// A started instance of a [`Watch`] with its host.
struct Rig<const MASTER: bool> {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl<const MASTER: bool> Rig<MASTER> {
    fn new() -> Self {
        let row = Row::try_from(1).expect("a row");
        let model = Watcher::<MASTER> {
            part: PartState::new(),
        }
        .create();
        let mut rig = Self {
            m: super::super::instance_of::<Watch<MASTER>, StandInHost>(row, model),
            host: StandInHost::default(),
        };
        rig.m.start(&mut Env {
            now: Instant::ZERO,
            host: &mut rig.host,
        });
        rig
    }

    fn model(&self) -> &Watch<MASTER> {
        (&*self.m as &dyn std::any::Any)
            .downcast_ref::<crate::instance::InstanceOf<Watch<MASTER>>>()
            .expect("a watch")
            .model()
    }

    fn store<V: crate::model::InputValue>(
        &mut self,
        port: ModelInput<Watch<MASTER>, V>,
        value: V,
        ps: u64,
    ) -> crate::Delivered {
        self.m
            .store_input(port, (value, Instant::from_ps(ps)), &mut self.host)
    }

    fn join<V: crate::model::InputValue>(
        &mut self,
        port: ModelInput<Watch<MASTER>, V>,
        value: V,
        ps: u64,
    ) {
        let env = &mut Env {
            now: Instant::from_ps(ps),
            host: &mut self.host,
        };
        self.m.join_input(port, value, env);
    }

    /// Runs every entry due up to `ps`, each at its own instant; the instants they ran at.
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

    fn log(&self) -> Vec<(u8, u8, u8)> {
        (*self.model().log).clone()
    }
}

impl<const MASTER: bool> Watch<MASTER> {
    /// The guard of `gated`, method calls only: `vin` is not 0.
    fn enabled(&self) -> bool {
        self.vin_value() != 0
    }

    fn vin_value(&self) -> u8 {
        *self.vin
    }
}

/// The rig of a model that masters no bus.
type Plain = Rig<false>;

const QUIET: ModelInput<Watch<false>, u8> = ModelInput {
    input: 3,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.quiet.at(p, &mut m.quiet)),
};

const US: u64 = 1_000_000;

#[test]
fn a_when_guard_of_an_input_s_reaction_makes_the_model_evaluate_its_guards() {
    assert!(
        super::guarded::<Watch<false>>(),
        "`gated`'s guard is an input's"
    );
}

#[test]
fn a_change_on_the_root_clock_is_delivered_one_picosecond_later_with_its_reaction() {
    let mut rig = Plain::new();
    let stored = rig.store(TRG, Level::High, 100);
    assert_eq!(
        (stored.changed, stored.timer),
        (false, true),
        "kept, a sampling asked"
    );
    assert_eq!(
        *rig.model().trg,
        Level::Low,
        "the field holds the delivered value until the sampling"
    );
    assert_eq!(rig.run_to(1_000), [101]);
    assert_eq!(*rig.model().trg, Level::High);
    assert_eq!(rig.log(), [(0, 0, 1)]);
}

#[test]
fn a_change_on_a_clock_is_delivered_at_the_kth_edge_after_it() {
    let mut rig = Plain::new();
    rig.store(SLOW, true, 5 * US + 300_000);
    assert_eq!(
        rig.run_to(10 * US),
        [7 * US],
        "edge 5 is the last before the change; edge 7 the second after"
    );
    assert_eq!(rig.log(), [(1, 0, 1)]);
}

#[test]
fn two_changes_before_the_sampling_ask_once_and_deliver_the_net_change() {
    let mut rig = Plain::new();
    assert!(rig.store(TRG, Level::High, 10).timer);
    assert!(
        !rig.store(TRG, Level::Low, 10).timer,
        "a later change asks for nothing"
    );
    assert!(!rig.store(TRG, Level::High, 10).timer);
    assert_eq!(rig.run_to(100), [11]);
    assert_eq!(rig.log(), [(0, 0, 1)], "one reaction to the net change");
}

#[test]
fn a_pulse_between_two_samplings_and_an_equal_value_cause_no_reaction() {
    let mut rig = Plain::new();
    assert!(
        !rig.store(TRG, Level::Low, 10).timer,
        "the delivered value: nothing asked"
    );
    rig.store(SLOW, true, 5 * US + 300_000);
    rig.store(SLOW, false, 5 * US + 600_000);
    assert_eq!(rig.run_to(10 * US), [7 * US], "the sampling runs");
    assert_eq!(rig.log(), [], "and delivers no change");
}

#[test]
fn samplings_of_one_instant_latch_before_either_reaction_runs() {
    let mut rig = Plain::new();
    // `slow` on its second edge after 5.0 us is 7 us; `trg` sampled one picosecond after 7 us - 1 ps.
    rig.store(SLOW, true, 5 * US);
    rig.store(TRG, Level::High, 7 * US - 1);
    let env = &mut Env {
        now: Instant::from_ps(7 * US),
        host: &mut rig.host,
    };
    rig.m.fire_timer(env);
    assert_eq!(
        (*rig.model().trg, *rig.model().slow),
        (Level::High, true),
        "both latched at the first"
    );
    assert_eq!(
        rig.run_to(7 * US).len(),
        1,
        "the second sampling of the instant"
    );
    assert_eq!(rig.log().len(), 2, "each reacts at its own entry");
}

#[test]
fn a_join_delivers_at_once_and_its_sampling_reacts_to_nothing() {
    let mut rig = Plain::new();
    rig.join(SLOW, true, 5 * US + 300_000);
    assert!(*rig.model().slow, "the source's value at the join");
    assert_eq!(
        rig.run_to(10 * US),
        [7 * US],
        "the join instant counts as a change instant"
    );
    assert_eq!(rig.log(), [], "no reaction for the join's delivery");
    rig.store(SLOW, false, 8 * US);
    rig.run_to(20 * US);
    assert_eq!(rig.log(), [(1, 1, 0)], "a later change reacts as usual");
}

#[test]
fn a_change_after_a_join_is_delivered_at_the_joins_edge_without_a_reaction() {
    let mut rig = Plain::new();
    rig.join(SLOW, true, 5 * US);
    rig.store(SLOW, false, 6 * US);
    assert_eq!(rig.run_to(10 * US), [7 * US]);
    assert!(!*rig.model().slow, "the source's value at the edge");
    assert_eq!(rig.log(), [], "the join's delivery");
}

#[test]
fn a_join_drops_a_sampling_in_flight() {
    let mut rig = Plain::new();
    rig.store(TRG, Level::High, 10);
    rig.join(TRG, Level::High, 10);
    assert_eq!(rig.run_to(100), [11], "one sampling, the join's");
    assert_eq!(rig.log(), []);
}

#[test]
fn a_polled_input_takes_its_sources_value_at_once_with_no_reaction() {
    let mut rig = Plain::new();
    let stored = rig.store(VIN, 7, 10);
    assert_eq!((stored.changed, stored.timer), (true, false));
    assert_eq!(*rig.model().vin, 7);
    assert!(
        !rig.store(VIN, 7, 20).changed,
        "an equal value changes nothing"
    );
    rig.join(VIN, 9, 30);
    assert_eq!(*rig.model().vin, 9, "a join takes it too");
    let placed = rig.m.sampled_inputs();
    let placed: Vec<_> = placed.placed().map(|(port, ..)| port).collect();
    assert_eq!(
        placed,
        [8],
        "nothing of vin is sampled: only the join of the input it guards"
    );
    assert_eq!(rig.log(), []);
}

#[test]
fn nothing_due_fires_nothing() {
    let mut rig = Plain::new();
    let env = &mut Env {
        now: Instant::from_ps(5),
        host: &mut rig.host,
    };
    assert_eq!(rig.m.fire_timer(env), crate::Fire::Nothing);
}

#[test]
fn a_stopped_sampling_clock_lets_the_change_wait() {
    let mut rig = Plain::new();
    assert!(rig.store(CLK, Anchored::stopped(), 0).changed);
    assert!(
        !rig.store(SLOW, true, 10).timer,
        "no sampling while the clock stands"
    );
    assert_eq!(rig.m.sampled_inputs().waiting().collect::<Vec<_>>(), [1]);
}

#[test]
fn a_snapshot_between_a_change_and_its_sampling_restores_to_the_same_run() {
    let mut rig = Plain::new();
    rig.store(SLOW, true, 5 * US);
    let bytes = rig.m.save_state();
    let kept = super::super::before_places::<Watch<false>>(&*rig.m, &bytes);
    let sampled = rig.m.sampled_inputs();
    let mut other = Plain::new();
    other.store(SLOW, false, 0);
    other.join(SLOW, false, 0);
    other.run_to(3 * US);
    let saved = &mut *other.m.decode_state(&bytes).expect("the bytes read back");
    assert!(
        other
            .m
            .restore_state(saved, Instant::from_ps(5 * US), &mut other.host)
    );
    other.m.sample_restored(&sampled);
    assert_eq!(other.run_to(10 * US), [7 * US]);
    assert_eq!(other.log(), [(1, 0, 1)]);
    assert!(
        other.m.decode_state(&kept[..kept.len() - 1]).is_err(),
        "a cut kept change"
    );
}

#[test]
fn a_sampled_input_without_a_reaction_takes_its_value_and_runs_nothing() {
    let mut rig = Plain::new();
    rig.store(QUIET, 4, 10);
    assert!(!rig.store(QUIET, 4, 10).timer, "one waits already");
    assert_eq!(rig.run_to(100), [11]);
    assert_eq!((*rig.model().quiet, rig.log()), (4, vec![]));
    rig.join(QUIET, 5, 200);
    assert_eq!(rig.run_to(300), [201], "a join's sampling");
    assert_eq!((*rig.model().quiet, rig.log()), (5, vec![]));
}

#[test]
fn a_bus_mastering_model_gets_the_bus_in_its_reaction() {
    let mut rig = Rig::<true>::new();
    let trg: ModelInput<Watch<true>, Level> = ModelInput {
        input: 0,
        index: 0,
        field: InputField::Sampled(|i: &mut Kepts, m, p| i.trg.at(p, &mut m.trg)),
    };
    rig.store(trg, Level::High, 10);
    let mut plain = Plain::new();
    plain.store(TRG, Level::High, 10);
    let (master, other) = (rig.m.next_timer(), plain.m.next_timer());
    let at = Some(Instant::from_ps(11));
    assert_eq!((master.map(|e| e.0), other.map(|e| e.0)), (at, at));
    assert!(
        master.map(|e| e.1) < other.map(|e| e.1),
        "in one instant, the sampling of a bus master comes before the same sampling of a model that is none"
    );
    rig.run_to(100);
    assert_eq!(rig.log(), [(0, 0, 1)], "the reaction asserted the bus");
}

#[test]
fn a_polled_port_has_no_sampling_and_ports_copy() {
    fn copied<T: Clone>(t: &T) -> T {
        t.clone()
    }
    let rig = Plain::new();
    let instance = (&*rig.m as &dyn std::any::Any)
        .downcast_ref::<crate::instance::InstanceOf<Watch<false>>>()
        .expect("a watch");
    let flat = instance.inputs.flat(copied(&VIN));
    assert_eq!(
        instance.inputs.sampling(flat, rig.model(), Instant::ZERO),
        None
    );
    assert!(matches!(copied(&VIN.field), InputField::Polled(_)));
}

#[test]
fn bytes_that_break_the_cells_leave_the_kept_changes_unread() {
    let mut rig = Plain::new();
    rig.store(SLOW, true, 10);
    assert!(rig.m.decode_state(&[]).is_err());
}

#[test]
fn a_restore_lets_a_waiting_port_wait_again() {
    let mut rig = Plain::new();
    assert!(rig.store(CLK, Anchored::stopped(), 0).changed);
    rig.store(SLOW, true, 10);
    let sampled = rig.m.sampled_inputs();
    let mut other = Plain::new();
    other.m.sample_restored(&sampled);
    assert_eq!(other.m.sampled_inputs().waiting().collect::<Vec<_>>(), [1]);
}

#[test]
fn an_instance_takes_the_samplings_of_its_own_ports_only() {
    let mut rig = Plain::new();
    rig.store(TRG, Level::High, 10);
    rig.store(SLOW, true, 10);
    let sampled = rig.m.sampled_inputs();
    assert_eq!(sampled.placed().count(), 2, "trg's and slow's");
    let other = Plain::new();
    assert!(other.m.fits_sampled(&sampled), "a model of its type");
    let waits = |port| crate::SampledInputs::of((Vec::new(), &[port]));
    assert!(other.m.fits_sampled(&waits(1)), "slow samples on a clock");
    assert!(!other.m.fits_sampled(&waits(0)), "trg on the root clock");
    assert!(!other.m.fits_sampled(&waits(2)), "vin is polled");
    assert!(!other.m.fits_sampled(&waits(10)), "no port 10");
}

#[test]
fn a_port_table_shows_its_input_names() {
    let table = format!("{:?}", <Watch<false> as ModelDef>::PORTS);
    assert_eq!(
        table,
        r#"["trg", "slow", "vin", "quiet", "lines", "clk", "tick", "gated", "falls"]"#
    );
}

#[test]
fn each_port_of_a_group_keeps_its_own_change_and_reacts_with_its_index() {
    let mut rig = Plain::new();
    assert!(rig.store(line(2), true, 10).timer);
    assert!(rig.store(line(1), true, 10).timer, "another port asks too");
    assert!(!rig.store(line(2), false, 10).timer);
    assert!(!rig.store(line(2), true, 10).timer);
    assert_eq!(rig.run_to(100), [11, 11]);
    assert_eq!(rig.log(), [(11, 0, 1), (12, 0, 1)], "by flat port");
    assert!(*rig.model().lines[Line::try_from(2).unwrap()]);
}

#[test]
fn the_store_and_the_handles_show_their_state() {
    let mut kept = Kept::<Sampled<u8>>::default();
    let mut field = Sampled::default();
    let (port, _) = kept.at(0, &mut field);
    assert!(port.keep(0, 3));
    assert_eq!(
        format!("{kept:?}"),
        "{(): KeptPort { waits: true, joining: false, .. }}"
    );
    assert_eq!(
        format!("{QUIET:?}"),
        "ModelInput { input: 3, index: 0, field: Sampled }"
    );
    assert_eq!(
        format!("{:?}", VIN.field),
        "Polled",
        "a port of the same type"
    );
}

#[test]
fn samplings_of_one_instant_take_the_place_of_their_reaction_not_of_their_port() {
    let key = |port: ModelInput<Watch<false>, _>| {
        let mut rig = Plain::new();
        rig.store(port, true, 10);
        rig.m.next_timer().expect("a sampling").1
    };
    let quiet = {
        let mut rig = Plain::new();
        rig.store(QUIET, 1, 10);
        rig.m.next_timer().expect("a sampling").1
    };
    assert!(
        key(line(1)) < quiet,
        "the line's reaction is third; the earlier port has none"
    );
    assert!(key(SLOW) < key(line(1)), "then by place");
    assert_eq!(
        super::positions::<Watch<false>>(),
        [
            (crate::timer::places(&[0]), 1),
            (crate::timer::places(&[1]), 1),
            (vec![crate::timer::AFTER_REACTIONS], 1),
            (vec![crate::timer::AFTER_REACTIONS], 1),
            (crate::timer::places(&[2]), 2),
            (vec![crate::timer::AFTER_REACTIONS], 1),
            (crate::timer::places(&[3]), 1),
            (crate::timer::places(&[4]), 1),
            (crate::timer::places(&[5]), 1)
        ],
        "per input, with its count of ports"
    );
}

/// The 1 MHz clock continued at `ps` as `form`: what a source's commit hands the clock input then.
fn continued(form: Clock, from: Anchored<Clock>, ps: u64) -> Anchored<Clock> {
    use crate::time::Continuous;
    let at = Instant::from_ps(ps);
    Anchored::continued(form, &from.carried(at), at)
}

/// The 1 MHz clock gated off at `off` and on again at `on`: the clock the input holds after each.
fn gated(off: u64, on: u64) -> (Anchored<Clock>, Anchored<Clock>) {
    use crate::time::ClockEnable;
    let form = Clock::root().divide(1_000_000);
    let stopped = continued(form.gate(ClockEnable::Disabled), mhz(), off);
    (stopped, continued(form, stopped, on))
}

#[test]
fn a_rise_and_a_fall_on_a_clock_input_are_seen_at_its_first_edge_after_them() {
    let mut rig = Plain::new();
    rig.store(TICK, Level::High, 5 * US + 300_000);
    assert_eq!(rig.run_to(7 * US), [6 * US]);
    rig.store(TICK, Level::Low, 9 * US + 500_000);
    assert_eq!(rig.run_to(11 * US), [10 * US]);
    assert_eq!(rig.log(), [(3, 0, 1), (3, 1, 0)]);
}

#[test]
fn a_pulse_between_two_edges_of_a_clock_input_is_lost() {
    let mut rig = Plain::new();
    rig.store(TICK, Level::High, 5 * US + 300_000);
    rig.store(TICK, Level::Low, 5 * US + 600_000);
    assert_eq!(rig.run_to(10 * US), [6 * US], "the sampling runs");
    assert_eq!(rig.log(), [], "and sees no change");
}

#[test]
fn a_level_changed_while_the_clock_input_stands_is_seen_at_the_kth_edge_after_the_restart() {
    let (stopped, restarted) = gated(5 * US + 100_000, 8 * US + 400_000);
    let mut rig = Plain::new();
    assert!(rig.store(CLK, stopped, 5 * US + 100_000).changed);
    assert!(!rig.store(TICK, Level::High, 5 * US + 300_000).timer);
    assert!(!rig.store(SLOW, true, 5 * US + 300_000).timer);
    assert_eq!(
        rig.run_to(20 * US),
        Vec::<u64>::new(),
        "nothing while the clock stands"
    );
    assert!(rig.store(CLK, restarted, 8 * US + 400_000).changed);
    assert_eq!(rig.run_to(20 * US), [9 * US, 10 * US], "k = 1, then k = 2");
    assert_eq!(rig.log(), [(3, 0, 1), (1, 0, 1)], "one reaction each");
}

#[test]
fn a_pulse_while_the_clock_input_stands_is_lost() {
    let (stopped, restarted) = gated(5 * US + 100_000, 8 * US + 400_000);
    let mut rig = Plain::new();
    rig.store(CLK, stopped, 5 * US + 100_000);
    rig.store(TICK, Level::High, 5 * US + 300_000);
    rig.store(TICK, Level::Low, 5 * US + 600_000);
    rig.store(CLK, restarted, 8 * US + 400_000);
    rig.run_to(20 * US);
    assert_eq!(
        (*rig.model().tick, rig.log()),
        (Level::Low, vec![]),
        "unchanged at the restart"
    );
}

#[test]
fn a_gate_between_the_change_and_the_edge_delays_the_sampling_to_the_kth_edge_after_the_restart() {
    let (stopped, restarted) = gated(5 * US + 500_000, 8 * US + 400_000);
    let mut rig = Plain::new();
    rig.store(TICK, Level::High, 5 * US + 300_000);
    rig.store(SLOW, true, 5 * US + 300_000);
    rig.store(TRG, Level::High, 5 * US + 300_000);
    assert_eq!(
        rig.run_to(5 * US + 400_000),
        [5 * US + 300_001],
        "the root clock's input stays watched"
    );
    rig.store(CLK, stopped, 5 * US + 500_000);
    assert_eq!(rig.run_to(8 * US), Vec::<u64>::new(), "both wait");
    rig.store(CLK, restarted, 8 * US + 400_000);
    assert_eq!(rig.run_to(20 * US), [9 * US, 10 * US]);
    assert_eq!(rig.log(), [(0, 0, 1), (3, 0, 1), (1, 0, 1)]);
}

#[test]
fn the_sampling_follows_a_rate_change_of_its_clock_between_the_change_and_the_edge() {
    let halved = continued(Clock::root().divide(2_000_000), mhz(), 5 * US + 500_000);
    let mut rig = Plain::new();
    rig.store(TICK, Level::High, 5 * US + 300_000);
    rig.store(CLK, halved, 5 * US + 500_000);
    let edge = super::edge_of(&halved, 6).expect("a running clock");
    assert!(
        edge.as_ps() > 6 * US,
        "edge 6 of the halved clock: {edge:?}"
    );
    assert_eq!(rig.run_to(20 * US), [edge.as_ps()]);
    assert_eq!(rig.log(), [(3, 0, 1)]);
}

#[test]
fn a_clock_join_moves_the_samplings_and_an_equal_clock_moves_nothing() {
    let (stopped, _) = gated(5 * US + 500_000, 8 * US + 400_000);
    let mut rig = Plain::new();
    rig.store(TICK, Level::High, 5 * US + 300_000);
    assert!(
        !rig.store(CLK, mhz(), 5 * US + 400_000).changed,
        "the same clock"
    );
    assert_eq!(rig.m.next_timer().map(|(at, _)| at.as_ps()), Some(6 * US));
    rig.join(CLK, stopped, 5 * US + 500_000);
    assert_eq!(
        rig.m.next_timer(),
        None,
        "the sampling waits for the restart"
    );
    assert_eq!(rig.m.sampled_inputs().waiting().collect::<Vec<_>>(), [7]);
}

const GATED: ModelInput<Watch<false>, u8> = ModelInput {
    input: 7,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.gated.at(p, &mut m.gated)),
};
const FALLS: ModelInput<Watch<false>, Level> = ModelInput {
    input: 8,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.falls.at(p, &mut m.falls)),
};

#[test]
fn a_false_guard_of_method_calls_only_watches_nothing_and_reads_the_sources_value() {
    let mut rig = Plain::new();
    let stored = rig.store(GATED, 3, 10);
    assert_eq!(
        (stored.changed, stored.timer),
        (true, false),
        "no sampling: the field takes the value"
    );
    assert_eq!(rig.m.next_timer(), None, "no sampling entry");
    assert_eq!(*rig.model().gated, 3, "the source's current value");
    assert!(!rig.store(GATED, 3, 20).changed, "an equal value");
    rig.join(GATED, 4, 30);
    assert_eq!(
        (*rig.model().gated, rig.m.next_timer()),
        (4, None),
        "a join of an unwatched port"
    );
    assert_eq!(rig.run_to(1_000), Vec::<u64>::new());
    assert_eq!(rig.log(), []);
}

#[test]
fn a_guard_turning_true_joins_and_a_later_change_reacts() {
    let mut rig = Plain::new();
    rig.store(GATED, 3, 10);
    rig.store(VIN, 1, 20);
    assert_eq!(*rig.model().gated, 3, "the join's value");
    assert_eq!(rig.run_to(100), [21], "the join's sampling");
    assert_eq!(rig.log(), [], "no reaction for the join");
    rig.store(GATED, 5, 200);
    rig.run_to(300);
    assert_eq!(rig.log(), [(4, 3, 5)], "a change after the join reacts");
}

#[test]
fn a_guard_turning_false_drops_the_sampling_and_takes_the_kept_value() {
    let mut rig = Plain::new();
    rig.store(VIN, 1, 0);
    rig.run_to(10);
    assert!(rig.store(GATED, 6, 20).timer, "watched: a sampling");
    rig.store(VIN, 0, 20);
    assert_eq!(rig.m.next_timer(), None, "the sampling dropped");
    assert_eq!(
        (*rig.model().gated, rig.log()),
        (6, vec![]),
        "the source's value, no reaction"
    );
    rig.store(VIN, 2, 30);
    rig.store(VIN, 0, 30);
    assert_eq!(
        rig.m.next_timer(),
        None,
        "a join left again before its sampling"
    );
    rig.store(VIN, 3, 40);
    rig.store(VIN, 4, 41);
    assert_eq!(
        rig.run_to(100),
        [41],
        "a guard that stays true changes nothing"
    );
}

#[test]
fn a_filter_keeps_its_input_watched_and_reacts_to_the_passing_changes_only() {
    let mut rig = Plain::new();
    assert!(
        rig.store(FALLS, Level::High, 10).timer,
        "every change is sampled"
    );
    assert_eq!(rig.run_to(100), [11]);
    assert_eq!(*rig.model().falls, Level::High, "delivered");
    rig.store(FALLS, Level::Low, 200);
    rig.run_to(300);
    assert_eq!(
        rig.log(),
        [(5, 1, 0)],
        "the rise filtered out, the fall passes"
    );
}

#[test]
fn an_edge_before_the_anchor_never_comes() {
    use crate::time::Continuous;
    let first = crate::Anchored::first(crate::Clock::root());
    let at = crate::Instant::from_ps(10);
    // Halved at 10 ps, at the root clock's edge 10: its edges count on from there, one per 2 ps.
    let later = crate::Anchored::continued(crate::Clock::root().divide(2), &first.carried(at), at);
    assert_eq!(
        super::edge_of(&later, 12),
        Some(crate::Instant::from_ps(14))
    );
    assert_eq!(
        super::edge_of(&later, 3),
        None,
        "edge 3 came before the anchor at edge 10"
    );
}

#[test]
fn a_kept_port_snapshots_its_last_change_for_a_reaction_still_to_run() {
    let mut kept = Kept::<Sampled<Level>>::default();
    kept.ports[0].1.change = Change::new(Level::Low, Level::High);
    let mut bytes = Vec::new();
    kept.save(&mut bytes);
    let mut back = Kept::<Sampled<Level>>::default();
    back.load(&mut bytes.as_slice(), true)
        .expect("the slot's bytes");
    assert_eq!(*back.change(0), Change::new(Level::Low, Level::High));
}

/// The field of an input: one level cell.
#[derive(Debug)]
struct Field(State<Level>);

impl crate::track::CellsSeal for Field {}

impl crate::Cells for Field {
    fn visit_cells(&mut self, v: &mut crate::CellVisitor<'_>) {
        self.0.visit_cells(v);
    }
}

/// A field that takes the value it holds is not written, so what reads it stays green; another value is written.
#[test]
fn a_field_that_takes_its_own_value_is_not_written() {
    let mut t = crate::instance::Tracked::new(
        crate::SlotId::new(1).row(),
        Field(State::new(Level::Low)),
        0,
    );
    t.test_memos(1);
    let _ = t.evaluate(Instant::ZERO, 0, |m| u32::from(*m.0 == Level::High));
    let took = t.with_operation(Instant::ZERO, |m, _| super::take(&mut m.0, Level::Low));
    assert!(!took, "no change");
    assert!(!t.is_red(Instant::ZERO, 0), "the reader stays green");
    let took = t.with_operation(Instant::ZERO, |m, _| super::take(&mut m.0, Level::High));
    assert!(
        took && t.is_red(Instant::ZERO, 0),
        "a change: the reader goes red"
    );
}
