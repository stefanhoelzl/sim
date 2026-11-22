//! The `#[on(timeline)]` triggers of an instance of a hand-written [`ModelDef`] (`#[model]` generates these items): the
//! commit schedules each at its timeline's next change, its entry runs its action there at its place in source
//! order, a change an earlier action of the instant causes runs it once, after that action (model.md "The order of
//! actions in one instant"), the open of an instant decides an entry on the state before it, a false guard watches
//! nothing, a restore schedules every trigger again, and nothing fires at instant 0, where every action belongs to
//! the start state (a `#[model]` model with registers, for a write at 0).

use std::num::NonZeroU32;
use std::rc::Rc;

use sim_types::Level;
use sim_types::track::Row;

use crate::describe::PartState;
use crate::model::{
    CellReader, Description, Dispatch, Effects, GuardKind, InputDef, InputKind, ModelCellVisitor,
    ModelDef, PortTable, ReactionCall, ReactionDef, ReactionSource, Watch,
};
use crate::slot::Instance;
use crate::time::anchors::AnchorCommit;
use crate::{
    Anchored, Bus, CatchUpRequest, Clock, Deferral, Env, Fire, Instant, MappedMemory, Mmio,
    SimDuration, Size, Stamp, StandInHost, State, Step,
};

use super::{InputField, InputStore, Kept, KeptReader, KeptVisitor, ModelInput, Sampled};

/// The instant the stamps of the tests record their events at.
const T: u64 = 5_000;

/// The description of [`Pair`]: the instants its stamps hold at creation, and what its actions do.
struct PairPart {
    part: Rc<PartState>,
    early: Option<u64>,
    late: Option<u64>,
    enabled: bool,
    late_kicks: bool,
    early_moves: Option<u64>,
}

impl Default for PairPart {
    fn default() -> Self {
        Self {
            part: PartState::new(),
            early: None,
            late: None,
            enabled: true,
            late_kicks: false,
            early_moves: None,
        }
    }
}

/// A stamp holding `at`, if any.
fn stamp(at: Option<u64>) -> Stamp {
    let mut stamp = Stamp::default();
    if let Some(at) = at {
        stamp.record_after(SimDuration::from_ps(at));
    }
    stamp
}

impl Description for PairPart {
    type Model = Pair;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Pair";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Pair {
        Pair {
            trg: Sampled::default(),
            early_at: stamp(self.early),
            late_at: stamp(self.late),
            enabled: State::new(self.enabled),
            late_kicks: State::new(self.late_kicks),
            early_moves: State::new(self.early_moves),
            wrote: State::new(0),
            log: State::new(Vec::new()),
            now: Stamp::default(),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

/// Two triggers in source order, `early` on `early_at`'s event (while `enabled`) and `late` on `late_at`'s, then
/// the reaction to `trg` (sampled on the root clock). `late` counts in `wrote` and records `early_at` at its
/// instant if `late_kicks`; `early` records `late_at` `early_moves` ps later, if set; the reaction to `trg`
/// records `early_at` at its instant. `log` holds `(ps, action, wrote as the action saw it)`.
struct Pair {
    trg: Sampled<Level>,
    early_at: Stamp,
    late_at: Stamp,
    enabled: State<bool>,
    late_kicks: State<bool>,
    early_moves: State<Option<u64>>,
    wrote: State<u32>,
    log: State<Vec<(u64, char, u32)>>,
    /// The instant of the last logged action.
    now: Stamp,
}

impl Pair {
    /// Logs action `action` at the running action's instant.
    fn log(&mut self, action: char) {
        self.now.record();
        let at = self.now.expect("recorded").as_ps();
        let wrote = *self.wrote;
        self.log.push((at, action, wrote));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Early,
    Late,
    Trg,
}

/// The kept changes of [`Pair`]'s sampled input.
#[derive(Default)]
struct Kepts {
    trg: Kept<Sampled<Level>>,
}

impl InputStore<Pair> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut Pair, v: &mut V) {
        v.slot(0, &mut self.trg, &mut m.trg);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.slot(&self.trg);
    }
}

const TRG: ModelInput<Pair, Level> = ModelInput {
    input: 0,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.trg.at(p, &mut m.trg)),
};

impl ModelDef for Pair {
    type Description = PairPart;
    type Reset = ();
    type Reaction = On;
    type Output = ();
    type Inputs = Kepts;
    type Outputs = ();
    const REGISTERS: Option<MappedMemory<Self>> = None;
    const PORTS: PortTable<Self> = PortTable {
        inputs: &[InputDef {
            survives: &[],
            name: "trg",
            count: 1,
            kind: InputKind::Sampled {
                clock: None,
                edges: NonZeroU32::MIN,
            },
        }],
        outputs: &[],
        streams: &[],
        reactions: &[
            ReactionDef {
                source: ReactionSource::Timeline,
                which: On::Early,
                guard: GuardKind::Guard,
            },
            ReactionDef {
                source: ReactionSource::Timeline,
                which: On::Late,
                guard: GuardKind::None,
            },
            ReactionDef {
                source: ReactionSource::Input(0),
                which: On::Trg,
                guard: GuardKind::None,
            },
        ],
    };

    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, On, C>, _: &mut Effects<'_>) {
        match call.which {
            On::Early => {
                self.log('e');
                if let Some(after) = *self.early_moves {
                    self.late_at.record_after(SimDuration::from_ps(after));
                }
            }
            On::Late => {
                *self.wrote += 1;
                self.log('l');
                if *self.late_kicks {
                    self.early_at.record();
                }
            }
            On::Trg => {
                self.log('r');
                self.early_at.record();
            }
        }
    }

    fn trigger(&self, which: On, at: Instant) -> Option<Watch> {
        match which {
            On::Early => (*self.enabled).then(|| Watch::of(&Step::events(&self.early_at), at)),
            On::Late => Some(Watch::of(&Step::events(&self.late_at), at)),
            On::Trg => None,
        }
    }

    fn reset_cells(&mut self, (): ()) {}

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(self.trg.cell());
        v.stamp(&mut self.early_at);
        v.stamp(&mut self.late_at);
        v.cell(&mut self.enabled);
        v.cell(&mut self.late_kicks);
        v.cell(&mut self.early_moves);
        v.cell(&mut self.wrote);
        v.cell(&mut self.log);
        v.stamp(&mut self.now);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(self.trg.cell_ref());
        v.stamp(&self.early_at);
        v.stamp(&self.late_at);
        v.cell(&self.enabled);
        v.cell(&self.late_kicks);
        v.cell(&self.early_moves);
        v.cell(&self.wrote);
        v.cell(&self.log);
        v.stamp(&self.now);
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

/// A started instance of a [`Pair`], and what its entries returned.
struct Rig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
    fired: Vec<Fire>,
}

impl Rig {
    fn new(part: &PairPart) -> Self {
        let row = Row::try_from(1).expect("a row");
        let mut rig = Self {
            m: super::instance_of::<Pair, StandInHost>(row, part.create()),
            host: StandInHost::default(),
            fired: Vec::new(),
        };
        rig.m.start(&mut env(&mut rig.host, 0));
        rig.settle(0);
        rig
    }

    fn model(&self) -> &Pair {
        (&*self.m as &dyn std::any::Any)
            .downcast_ref::<super::InstanceOf<Pair>>()
            .expect("a pair")
            .model()
    }

    /// The owner's instant `ps`: every entry due fires, then the commit, until the commit moves no entry.
    fn settle(&mut self, ps: u64) {
        loop {
            self.fire_due(ps);
            if !self
                .m
                .commit_clocks(&mut |_, _| {}, &mut StandInHost::default())
                .moved
            {
                break;
            }
        }
    }

    /// Every entry due at `ps` fires.
    fn fire_due(&mut self, ps: u64) {
        loop {
            let fired = self.m.fire_timer(&mut env(&mut self.host, ps));
            if fired == Fire::Nothing {
                break;
            }
            self.fired.push(fired);
        }
    }

    /// Every instant with an entry up to `ps`.
    fn run_to(&mut self, ps: u64) {
        while let Some((at, _)) = self.m.next_timer().filter(|(at, _)| at.as_ps() <= ps) {
            self.settle(at.as_ps());
        }
    }

    /// The instant of the next entry.
    fn next(&mut self) -> Option<u64> {
        self.m.next_timer().map(|(at, _)| at.as_ps())
    }

    /// A rise of `trg` at `ps`, sampled at `ps + 1`.
    fn rise(&mut self, ps: u64) {
        self.set(Level::High, ps);
    }

    /// A change of `trg` to `level` at `ps`, sampled at `ps + 1`.
    fn set(&mut self, level: Level, ps: u64) {
        let stored = (self.m).store_input(TRG, (level, Instant::from_ps(ps)), &mut self.host);
        assert!(stored.timer, "a sampling asked");
    }

    fn log(&self) -> Vec<(u64, char, u32)> {
        self.model().log.to_vec()
    }
}

/// The handler environment of `host` at `ps`.
fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

#[test]
fn the_commit_schedules_a_trigger_at_its_timelines_change_and_its_entry_runs_its_action_there() {
    let mut rig = Rig::new(&PairPart {
        late: Some(T),
        ..PairPart::default()
    });
    assert_eq!(rig.next(), Some(T), "scheduled at the start's commit");
    assert!(!rig.m.has_clock_work(), "green until its change");
    rig.run_to(T - 1);
    assert_eq!(rig.log(), []);
    rig.run_to(T);
    assert_eq!(rig.log(), [(T, 'l', 1)]);
    assert_eq!(rig.fired, [Fire::Trigger(1)], "trigger 1 in source order");
    assert_eq!(rig.next(), None, "the stamp's step changes no more");
}

#[test]
fn a_trigger_whose_timeline_a_later_action_changes_at_its_instant_runs_once_after_it() {
    let mut rig = Rig::new(&PairPart {
        late: Some(T),
        late_kicks: true,
        ..PairPart::default()
    });
    rig.run_to(2 * T);
    assert_eq!(
        rig.log(),
        [(T, 'l', 1), (T, 'e', 1)],
        "late first (its change was due when the instant began), then early once, at the same instant, seeing \
         late's write"
    );
    assert_eq!(rig.fired, [Fire::Trigger(1), Fire::Trigger(0)]);
}

#[test]
fn a_trigger_that_ran_at_its_change_does_not_run_again_for_a_later_action_of_the_instant() {
    let mut rig = Rig::new(&PairPart {
        early: Some(T),
        late: Some(T),
        late_kicks: true,
        ..PairPart::default()
    });
    rig.run_to(2 * T);
    assert_eq!(
        rig.log(),
        [(T, 'e', 0), (T, 'l', 1)],
        "early by its schedule, in source order; late's record of early's stamp runs nothing more"
    );
}

#[test]
fn an_input_reaction_that_changes_an_earlier_triggers_timeline_runs_it_once_after_it() {
    let mut rig = Rig::new(&PairPart::default());
    assert_eq!(rig.next(), None, "no stamp holds an event");
    rig.rise(T - 1);
    rig.run_to(T);
    assert_eq!(
        rig.log(),
        [(T, 'r', 0), (T, 'e', 0)],
        "the trigger at place 0 after the reaction at place 2"
    );
    assert_eq!(rig.fired, [Fire::Framework, Fire::Trigger(0)]);
}

#[test]
fn a_changed_trigger_turns_its_memo_red_for_the_commit() {
    let mut rig = Rig::new(&PairPart::default());
    assert!(!rig.m.has_clock_work());
    rig.rise(T - 1);
    assert_eq!(
        rig.m.fire_timer(&mut env(&mut rig.host, T)),
        Fire::Framework
    );
    assert!(rig.m.has_clock_work(), "early's stamp was recorded");
    assert!(
        rig.m
            .commit_clocks(&mut |_, _| {}, &mut StandInHost::default())
            .moved
    );
    assert_eq!(rig.next(), Some(T), "due at once");
}

#[test]
fn an_entry_due_at_an_instant_is_decided_on_the_state_before_it() {
    let mut rig = Rig::new(&PairPart {
        early: Some(T),
        late: Some(T),
        early_moves: Some(100),
        ..PairPart::default()
    });
    rig.run_to(3 * T);
    assert_eq!(
        rig.log(),
        [(T, 'e', 0), (T, 'l', 1), (T + 100, 'l', 2)],
        "late was decided at the open of T: early's move of its stamp leaves that change, and adds the next"
    );
}

#[test]
fn a_false_guard_watches_nothing() {
    let mut rig = Rig::new(&PairPart {
        early: Some(T),
        enabled: false,
        ..PairPart::default()
    });
    assert_eq!(rig.next(), None, "no entry while the guard is false");
    rig.run_to(2 * T);
    assert_eq!(rig.log(), []);
}

#[test]
fn a_restore_schedules_every_trigger_again_and_runs_the_same() {
    let part = PairPart {
        late: Some(T),
        late_kicks: true,
        ..PairPart::default()
    };
    let mut first = Rig::new(&part);
    let (bytes, sampled) = (first.m.save_state(), first.m.sampled_inputs());
    first.rise(10);
    first.run_to(2 * T);
    let run = first.log();
    assert_eq!(
        run,
        [(11, 'r', 0), (11, 'e', 0), (T, 'l', 1), (T, 'e', 1)],
        "the rise sampled at 11 runs `trg` then `early`, and `late` at T runs before `early`"
    );

    let mut fresh = Rig::new(&PairPart::default());
    restore(&mut fresh, &bytes, &sampled);
    assert_eq!(fresh.next(), Some(T), "the trigger placed again");
    fresh.rise(10);
    fresh.run_to(2 * T);
    assert_eq!(fresh.log(), run, "a fresh instance runs the same");

    first.set(Level::Low, 10);
    restore(&mut first, &bytes, &sampled);
    assert_eq!(
        first.next(),
        Some(T),
        "the live instance's sampling in flight is gone with its queue"
    );
    first.rise(10);
    first.run_to(2 * T);
    assert_eq!(first.log(), run, "the live instance runs the same again");
}

#[test]
fn a_restore_at_a_triggers_change_places_the_next_one_after_it() {
    let part = PairPart {
        late: Some(T),
        ..PairPart::default()
    };
    let mut rig = Rig::new(&part);
    rig.run_to(T);
    let (bytes, sampled) = (rig.m.save_state(), rig.m.sampled_inputs());
    let mut fresh = Rig::new(&PairPart::default());
    let state = &mut fresh.m.decode_state(&bytes).expect("a pair's state");
    assert!(fresh.m.restore_state(
        &mut **state,
        Instant::from_ps(T),
        &mut StandInHost::default()
    ));
    fresh.m.sample_restored(&sampled);
    assert_eq!(
        fresh.next(),
        None,
        "the change at T ran before the snapshot"
    );
}

/// Restores `bytes` and `sampled` into `rig` at instant 0.
fn restore(rig: &mut Rig, bytes: &[u8], sampled: &crate::SampledInputs) {
    let mut state = rig.m.decode_state(bytes).expect("a pair's state");
    assert!(
        rig.m
            .restore_state(&mut *state, Instant::ZERO, &mut StandInHost::default())
    );
    rig.m.sample_restored(sampled);
    rig.fired.clear();
}

#[test]
fn the_triggers_are_the_timeline_reactions_at_their_places_in_source_order() {
    assert_eq!(super::inputs::triggers::<Pair>(), 2);
    assert_eq!(
        super::inputs::trigger_positions::<Pair>(),
        crate::timer::places(&[0, 1])
    );
    assert_eq!(super::inputs::trigger_of::<Pair>(1), Some(On::Late));
    assert_eq!(super::inputs::trigger_of::<Pair>(2), None, "past the last");
}

#[test]
fn the_start_state_fires_nothing_at_zero() {
    let mut rig = Rig::new(&PairPart {
        early: Some(0),
        late: Some(0),
        ..PairPart::default()
    });
    assert_eq!(rig.next(), None, "both stamps hold 0 from the build");
    rig.run_to(2 * T);
    assert_eq!(rig.log(), [], "the values at 0 are the start state");
    assert_eq!(rig.fired, []);
}

/// `EVT`, `LAT` and `THEN`: a write records the stamp of its trigger at its own instant (timelines.md "Triggers on
/// timelines").
macro_rules! zero_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            EVT @ 0x00 reset 0x0 { V @ 0:1 rw; }
            LAT @ 0x04 reset 0x0 { V @ 0:1 rw; }
            THEN @ 0x08 reset 0x0 { V @ 0:1 rw; }
        } }
    };
}

/// Three triggers, each on a timeline that a write of its register makes change at the write's instant: `events`
/// on `Step::events` of the stamp `EVT` records, `latched` on a latch that the stamp `LAT` records sets, and `then`
/// on a step that turns true at the instant `THEN` records (a `then_at(ZERO, ..)` for a write at 0). Each action
/// logs (instant in ps, its letter).
#[sim_regs_macro::model(regs = zero_regs)]
mod zero {
    use crate::time::{Latch, LatchSource, Stamp, Step};
    use crate::{Instant, State};

    /// The description of the model.
    pub struct Zero {}

    struct Model {
        evt_at: Stamp,
        set_at: Stamp,
        cleared: Stamp,
        then_at: Stamp,
        log: State<Vec<(u64, char)>>,
        now: Stamp,
    }

    impl Model {
        #[continuous]
        fn flag(&self) -> Latch<impl LatchSource> {
            Latch::since(Step::events(&self.set_at), &self.cleared)
        }

        fn note(&mut self, letter: char) {
            self.now.record();
            let at = self.now.map_or(u64::MAX, Instant::as_ps);
            self.log.push((at, letter));
        }

        #[on(Step::events(&self.evt_at))]
        fn events(&mut self) {
            self.note('e');
        }

        #[on(self.flag())]
        fn latched(&mut self) {
            self.note('l');
        }

        // `Instant::MAX`: a step that never turns true while `THEN` was not written.
        #[on(Step::now(false).then_at(self.then_at.unwrap_or(Instant::MAX), true))]
        fn then(&mut self) {
            self.note('t');
        }

        #[write(EVT)]
        fn write_evt(&mut self) {
            self.evt_at.record();
        }

        #[write(LAT)]
        fn write_lat(&mut self) {
            self.set_at.record();
        }

        #[write(THEN)]
        fn write_then(&mut self) {
            self.then_at.record();
        }
    }

    /// The actions' log.
    pub(super) fn log(model: &Model) -> Vec<(u64, char)> {
        model.log.to_vec()
    }
}

/// The model of [`zero::Zero`].
type ZeroModel = <zero::Zero as Description>::Model;

/// A started [`ZeroModel`] in its owner, which runs every handler's commits as the machine does.
struct ZeroRig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl ZeroRig {
    fn new() -> Self {
        let row = Row::try_from(1).expect("a row");
        let model = zero::Zero::default().create();
        let mut rig = Self {
            m: super::instance_of::<ZeroModel, StandInHost>(row, model),
            host: StandInHost::default(),
        };
        rig.m.start(&mut env(&mut rig.host, 0));
        rig.quiet();
        rig
    }

    /// The commit phase, the commit of clocks, and the end of the instant after a handler.
    fn quiet(&mut self) {
        let flips = &mut StandInHost::default();
        let _ = self.m.commit(flips);
        let _ = self.m.commit_clocks(&mut |_, _| {}, flips);
        self.m.end_instant(flips);
    }

    /// Every entry due up to `ps`, each at its own instant and followed by its commits.
    fn run_to(&mut self, ps: u64) {
        while let Some((at, _)) = self.m.next_timer().filter(|(at, _)| at.as_ps() <= ps) {
            let _ = self.m.fire_timer(&mut env(&mut self.host, at.as_ps()));
            self.quiet();
        }
    }

    /// A word write of 1 at `offset` at `ps`, after what is due by then.
    fn write(&mut self, ps: u64, offset: u32) {
        self.run_to(ps);
        let regs = ZeroModel::REGISTERS.expect("a register table");
        let at = (regs.locate)(offset, Size::Word)
            .expect("a register")
            .expect("a register");
        let access = Mmio::new(offset, Size::Word, Instant::from_ps(ps));
        let written = self.m.write(at, access, 1, &mut env(&mut self.host, ps));
        assert_eq!(written, Ok(()));
        self.quiet();
    }

    fn log(&self) -> Vec<(u64, char)> {
        let instance = (&*self.m as &dyn std::any::Any)
            .downcast_ref::<super::InstanceOf<ZeroModel>>()
            .expect("a zero");
        zero::log(instance.model())
    }
}

#[test]
fn an_action_at_instant_zero_fires_nothing_it_causes_at_zero() {
    for (offset, letter) in [(0x00, 'e'), (0x04, 'l'), (0x08, 't')] {
        let mut at_zero = ZeroRig::new();
        at_zero.write(0, offset);
        at_zero.run_to(T);
        assert_eq!(
            at_zero.log(),
            [],
            "`{letter}`: every action at 0 belongs to the start state"
        );

        let mut at_one = ZeroRig::new();
        at_one.write(1, offset);
        at_one.run_to(T);
        assert_eq!(
            at_one.log(),
            [(1, letter)],
            "`{letter}`: the same write at 1 ps runs it at 1 ps, after the write"
        );
    }
}
