//! An instance of a hand-written [`ModelDef`] with a `#[continuous]` clock output, a gated register window's bus
//! clock, a deferral, and a reaction without a `when` guard (`#[model]` generates these items).

use std::num::NonZeroU32;
use std::rc::Rc;

use sim_types::Level;
use sim_types::track::Row;

use crate::describe::PartState;
use crate::model::{
    CellReader, Description, Dispatch, Effects, GuardKind, InputDef, InputKind, ModelCellVisitor,
    ModelDef, PortTable, ReactionCall, ReactionDef,
};
use crate::slot::Instance;
use crate::time::Continuous;
use crate::time::anchors::{AnchorCommit, AnchorSlot, AnchorSlots, Anchorable, anchored};
use crate::{
    Anchored, Bus, CatchUpRequest, Clock, Covered, Deferral, Env, Instant, MappedMemory,
    StandInHost, State,
};

use super::{InputField, InputStore, Kept, KeptReader, KeptVisitor, ModelInput, Sampled};
use crate::model::Polled;

/// The description of [`Osc`].
struct OscPart {
    part: Rc<PartState>,
}

impl Description for OscPart {
    type Model = Osc;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Osc";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Osc {
        Osc {
            trg: Sampled::default(),
            bclk: Polled::default(),
            div: State::new(1_000),
            reactions: State::new(0),
            catch_ups: State::new(0),
            deferral: Deferral::new(),
            anchors: OscAnchors::default(),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

/// `tick` a guarded reaction to a timeline of its own, before `trg` in source order (no entry runs it here);
/// `trg` sampled on the root clock: its reaction doubles `div`, counts, and covers a range; `bclk` a polled clock
/// input; `clk` (a `#[continuous]` clock output) is the root clock divided by `div`.
struct Osc {
    trg: Sampled<Level>,
    bclk: Polled<Clock>,
    div: State<u32>,
    reactions: State<u32>,
    catch_ups: State<u32>,
    deferral: Deferral,
    anchors: OscAnchors,
}

/// The slot of [`Osc`]'s `#[continuous]` method.
#[derive(Default, Debug, serde::Serialize, serde::Deserialize)]
struct OscAnchors {
    clk: AnchorSlot<<Clock as Continuous>::Carried, <Clock as Anchorable>::Pending>,
}

impl AnchorSlots for OscAnchors {
    fn visit(&mut self, v: &mut crate::CellVisitor<'_>) {
        crate::Cells::visit_cells(&mut self.clk, v);
    }
}

impl Osc {
    /// The `#[continuous]` method.
    fn clk(&self) -> Anchored<Clock> {
        anchored(&self.anchors.clk, 0, || Clock::root().divide(*self.div))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Tick,
    Trg,
}

/// The kept changes of [`Osc`]'s sampled input.
#[derive(Default)]
struct Kepts {
    trg: Kept<Sampled<Level>>,
}

impl InputStore<Osc> for Kepts {
    fn visit<V: KeptVisitor>(&mut self, m: &mut Osc, v: &mut V) {
        v.slot(0, &mut self.trg, &mut m.trg);
    }

    fn read<V: KeptReader>(&self, v: &mut V) {
        v.slot(&self.trg);
    }
}

const TRG: ModelInput<Osc, Level> = ModelInput {
    input: 0,
    index: 0,
    field: InputField::Sampled(|i: &mut Kepts, m, p| i.trg.at(p, &mut m.trg)),
};

impl ModelDef for Osc {
    type Description = OscPart;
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
                name: "bclk",
                count: 1,
                kind: InputKind::Polled,
            },
        ],
        outputs: &[],
        streams: &[],
        reactions: &[
            ReactionDef {
                source: crate::model::ReactionSource::Timeline,
                which: On::Tick,
                guard: GuardKind::Guard,
            },
            ReactionDef {
                source: crate::model::ReactionSource::Input(0),
                which: On::Trg,
                guard: GuardKind::None,
            },
        ],
    };

    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, On, C>, _: &mut Effects<'_>) {
        if call.which == On::Trg {
            *self.div *= 2;
            *self.reactions += 1;
            self.deferral.cover([Covered::source(0..4)]);
        }
    }

    fn reset_cells(&mut self, (): ()) {}

    fn restart_anchors(&mut self, (): ()) {
        crate::time::anchors::restart_anchor(&mut self.anchors.clk);
    }

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(self.trg.cell());
        v.cell(self.bclk.cell());
        v.cell(&mut self.div);
        v.cell(&mut self.reactions);
        v.cell(&mut self.catch_ups);
        v.deferral(&mut self.deferral);
        v.anchors(&mut self.anchors);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(self.trg.cell_ref());
        v.cell(self.bclk.cell_ref());
        v.cell(&self.div);
        v.cell(&self.reactions);
        v.cell(&self.catch_ups);
        v.deferral(&self.deferral);
        v.anchors(&self.anchors);
    }

    type Anchors = OscAnchors;
    const CONTINUOUS: usize = 1;

    fn commit_anchors(&mut self, commit: &mut AnchorCommit<'_>) {
        let carried = commit.evaluate(0, || self.clk());
        commit.store(0, &mut self.anchors.clk, carried);
    }

    const CLOCK_OUTPUTS: &'static [Option<usize>] = &[Some(0)];

    fn continuous_clock(&self, index: usize) -> Option<Anchored<Clock>> {
        (index == 0).then(|| self.clk())
    }

    fn visit_clocks(&self, mut visit: impl FnMut(usize, &Anchored<Clock>)) {
        visit(1, &self.bclk);
    }

    fn deferral(&mut self) -> Option<&mut Deferral> {
        Some(&mut self.deferral)
    }

    fn on_catch_up(&mut self, req: CatchUpRequest, _: &mut dyn Bus) {
        *self.catch_ups += 1;
        if req.exact {
            self.deferral.clear();
        }
    }
}

/// A started instance of an [`Osc`] with a host that grants every range.
struct Rig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl Rig {
    fn new() -> Self {
        let row = Row::try_from(1).expect("a row");
        let model = OscPart {
            part: PartState::new(),
        }
        .create();
        let mut rig = Self {
            m: super::instance_of::<Osc, StandInHost>(row, model),
            host: StandInHost {
                deferral: true,
                ..StandInHost::default()
            },
        };
        rig.m.start(&mut env(&mut rig.host, 0));
        rig
    }

    fn model(&self) -> &Osc {
        (&*self.m as &dyn std::any::Any)
            .downcast_ref::<super::InstanceOf<Osc>>()
            .expect("an osc")
            .model()
    }

    /// A rise of `trg` at `ps`, sampled (and reacted to) one picosecond later.
    fn trigger(&mut self, ps: u64) {
        let now = Instant::from_ps(ps);
        let stored = self.m.store_input(TRG, (Level::High, now), &mut self.host);
        assert!(stored.timer, "a sampling asked");
        let at = &mut env(&mut self.host, ps + 1);
        assert_eq!(self.m.fire_timer(at), crate::Fire::Framework);
        let low = self.m.store_input(TRG, (Level::Low, now), &mut self.host);
        assert!(low.timer);
        let at = &mut env(&mut self.host, ps + 2);
        assert_eq!(self.m.fire_timer(at), crate::Fire::Framework);
    }

    /// The clock outputs the commit hands, as (port, frequency in Hz).
    fn commit_clocks(&mut self) -> Vec<(usize, u64)> {
        let mut handed = Vec::new();
        let mut sink = |port, clock: Anchored<Clock>| {
            handed.push((port, clock.freq().map_or(0, |f| f.num() / f.den())));
        };
        self.m.commit_clocks(&mut sink, &mut StandInHost::default());
        handed
    }
}

#[test]
fn a_red_anchor_commits_and_its_clock_output_goes_to_its_consumer_once_per_change() {
    let mut rig = Rig::new();
    assert!(rig.m.has_clock_work());
    assert_eq!(
        rig.commit_clocks(),
        [(0, 1_000_000_000)],
        "the first commit"
    );
    assert_eq!(rig.commit_clocks(), [], "green: nothing handed again");
    rig.trigger(10);
    assert_eq!(
        *rig.model().reactions,
        2,
        "no guard: the reaction runs at the rise and at the fall"
    );
    assert_eq!(rig.commit_clocks(), [(0, 250_000_000)], "div doubled twice");
}

/// A model has clock outputs where an entry of `CLOCK_OUTPUTS` is a port, not where the list has entries.
#[test]
fn a_model_has_clock_outputs_where_one_entry_is_a_port() {
    let outputs = super::has_clock_outputs;
    assert!(outputs(<Osc as ModelDef>::CLOCK_OUTPUTS));
    assert!(outputs(&[None, Some(3)]));
    assert!(!outputs(&[None, None]), "continuous methods, no output");
    assert!(!outputs(&[]));
}

#[test]
fn a_clock_output_nothing_consumes_is_not_handed() {
    let mut rig = Rig::new();
    rig.m.consume(&mut |port| port != 0);
    assert_eq!(rig.commit_clocks(), [], "port 0 is not consumed");
    rig.m.consume(&mut |_| true);
    assert_eq!(rig.commit_clocks(), [(0, 1_000_000_000)]);
}

#[test]
fn a_handler_that_covers_ranges_has_its_host_decide_them() {
    let mut rig = Rig::new();
    assert!(!rig.model().deferral.any_granted());
    rig.trigger(10);
    assert!(
        rig.model().deferral.any_granted(),
        "the host granted the range"
    );
    rig.m.catch_up(false, &mut env(&mut rig.host, 20));
    assert_eq!(*rig.model().catch_ups, 1, "a light catch-up");
    assert!(
        rig.model().deferral.any_granted(),
        "a light catch-up collects nothing"
    );
    rig.m.catch_up(true, &mut env(&mut rig.host, 30));
    assert_eq!(*rig.model().catch_ups, 2);
    assert!(
        rig.model().deferral.covered().is_empty(),
        "exact: uncovered"
    );
}

#[test]
fn a_relink_after_a_restore_has_the_host_decide_the_ranges_again() {
    let mut rig = Rig::new();
    rig.trigger(10);
    rig.host.deferral = false;
    let mut host = StandInHost::default();
    rig.m.relink(&mut host);
    assert!(!rig.model().deferral.any_granted(), "refused this time");
}

/// snapshots.md "Restoring": a deferred writer's ranges are snapshot state (deferral.rs), so a restored writer holds
/// the saved ranges and its relink has the host decide them.
#[test]
fn a_restored_writer_holds_the_saved_ranges_and_its_relink_decides_them() {
    let mut rig = Rig::new();
    rig.trigger(10);
    let bytes = rig.m.save_state();
    let mut other = Rig::new();
    assert!(
        other.model().deferral.covered().is_empty(),
        "nothing covered"
    );
    let saved = &mut *other.m.decode_state(&bytes).expect("the bytes read back");
    let at = Instant::from_ps(20);
    assert!(other.m.restore_state(saved, at, &mut other.host));
    assert_eq!(
        other.model().deferral.covered(),
        [Covered::source(0..4)],
        "the saved ranges"
    );
    let mut refusing = StandInHost::default();
    other.m.relink(&mut refusing);
    assert!(
        !other.model().deferral.any_granted(),
        "decided again: refused"
    );
    other.m.relink(&mut other.host);
    assert!(other.model().deferral.granted(0, 4, false), "granted");
}

/// The handler environment of `host` at `ps`.
fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

#[test]
fn a_timeline_reaction_takes_its_place_in_source_order_and_no_input_guard() {
    assert_eq!(
        super::inputs::positions::<Osc>(),
        [
            (crate::timer::places(&[1]), 1),
            (vec![crate::timer::AFTER_REACTIONS], 1)
        ],
        "trg samples second"
    );
    let mut rig = Rig::new();
    rig.trigger(10);
    assert_eq!(
        *rig.model().reactions,
        2,
        "the timeline's guard watches no input"
    );
}

#[test]
fn a_model_without_value_outputs_hands_nothing_by_default() {
    use crate::Timeline;
    use crate::model::{OutputItem, OutputSink, OutputSlot};
    struct Count(usize);
    impl OutputSink for Count {
        fn put<V: OutputItem>(&mut self, _: &mut OutputSlot<V>, _: V) {
            self.0 += 1;
        }
        fn put_timeline<T: Timeline<Value: OutputItem>>(
            &mut self,
            _: &mut OutputSlot<T::Value>,
            _: T,
        ) {
            self.0 += 1;
        }
    }
    let rig = Rig::new();
    let mut count = Count(0);
    rig.model().output((), 0, &mut (), &mut count);
    assert_eq!(count.0, 0);
    let mut slot = OutputSlot::new(1);
    count.put(&mut slot, 1_u8);
    count.put_timeline(&mut slot, crate::time::Step::now(1_u8));
    assert_eq!(count.0, 2, "the sink itself counts");
}

/// A model with one register and an access check that refuses unprivileged writes.
mod checked {
    use std::rc::Rc;

    use crate::describe::PartState;
    use crate::model::{
        CellReader, Description, Dispatch, Effects, ModelCellVisitor, ModelDef, ReactionCall,
    };
    use crate::regs::{Access, RegDesc, locate_word};
    use crate::slot::Instance;
    use crate::time::anchors::AnchorCommit;
    use crate::{
        Anchored, Attrs, Bus, BusError, CatchUpRequest, Clock, Deferral, Env, Instant,
        MappedMemory, Mmio, Size, StandInHost,
    };

    struct Part {
        part: Rc<PartState>,
    }

    impl Description for Part {
        type Model = Checked;
        type Params = ();
        type Drives = ();
        const NAME: &'static str = "Checked";

        fn part(&self) -> &Rc<PartState> {
            &self.part
        }

        fn params(&self) -> &() {
            &()
        }

        fn create(&self) -> Checked {
            Checked
        }

        fn extent(&self) -> Option<u32> {
            None
        }
    }

    struct Checked;

    /// Refuses an unprivileged write.
    fn check(_: &Checked, _: Option<Access>, attrs: Attrs, write: bool) -> Result<(), BusError> {
        if write && attrs == Attrs::UNPRIVILEGED {
            Err(BusError::Denied)
        } else {
            Ok(())
        }
    }

    impl ModelDef for Checked {
        type Description = Part;
        type Reset = ();
        type Reaction = ();
        type Output = ();
        type Inputs = ();
        type Outputs = ();
        const REGISTERS: Option<MappedMemory<Self>> = Some(MappedMemory::new(
            4,
            locate_word,
            Some(check),
            (
                |_, _, _, _, _| Ok(0),
                // Every read is impure, so the instance calls the read.
                |_, _, _, _| None,
                |_, _, _, _, _| Ok(()),
                |_, _, _| Some(0),
            ),
            |_| -> &'static [RegDesc] { &[] },
        ));

        fn react<C: ReactionCall<Self>>(&mut self, _: Dispatch<'_, (), C>, _: &mut Effects<'_>) {}

        fn reset_cells(&mut self, (): ()) {}

        fn visit_cells<V: ModelCellVisitor>(&mut self, _: &mut V) {}

        fn save_cells<V: CellReader>(&self, _: &mut V) {}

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

    #[test]
    fn the_access_check_of_the_register_table_decides_an_access() {
        let model = Part {
            part: PartState::new(),
        }
        .create();
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let mut m: Box<dyn Instance<StandInHost>> =
            crate::instance_of::<Checked, StandInHost>(row, model);
        let mut host = StandInHost::default();
        let now = Instant::ZERO;
        m.start(&mut Env {
            now,
            host: &mut host,
        });
        assert_eq!(
            m.access_check(None, Attrs::UNPRIVILEGED, true),
            Err(BusError::Denied)
        );
        assert_eq!(m.access_check(None, Attrs::UNPRIVILEGED, false), Ok(()));
        assert_eq!(m.access_check(None, Attrs::DEBUG, true), Ok(()));
        let table = Checked::REGISTERS.expect("a table");
        let at = (table.locate)(0, Size::Word)
            .expect("the register")
            .expect("an access");
        let mmio = Mmio::new(0, Size::Word, now);
        let env = &mut Env {
            now,
            host: &mut host,
        };
        assert_eq!(m.read(at, mmio, env).value, Ok(0));
        assert_eq!(m.write(at, mmio, 1, env), Ok(()));
        assert_eq!((table.peek)(&Checked, at, mmio), Some(0));
        assert_eq!((table.descs)(&Checked), &[] as &[RegDesc]);
    }

    #[test]
    fn the_window_layer_of_a_model_with_registers_decodes_by_its_table() {
        let layer = crate::PolicyLayer::of_model::<Checked>();
        let at =
            (Checked::REGISTERS.expect("a table").locate)(0, Size::Word).expect("the register");
        assert_eq!(layer.route(0, Size::Word), at);
    }
}

#[test]
fn a_snapshot_holds_the_anchor_so_a_restored_clock_continues_its_count() {
    use crate::Timeline;
    let mut rig = Rig::new();
    assert_eq!(rig.commit_clocks(), [(0, 1_000_000_000)], "anchored at 0");
    rig.trigger(1_000_000);
    assert_eq!(rig.commit_clocks(), [(0, 250_000_000)], "continued at 1 us");
    let (bytes, sampled) = (rig.m.save_state(), rig.m.sampled_inputs());
    let mut fresh = Rig::new();
    let state = &mut fresh.m.decode_state(&bytes).expect("an osc's state");
    let now = Instant::from_ps(1_000_002);
    assert!(
        fresh
            .m
            .restore_state(&mut **state, now, &mut StandInHost::default())
    );
    fresh.m.sample_restored(&sampled);
    assert_eq!(fresh.commit_clocks(), [], "the clock counts as handed over");
    let at = Instant::from_ps(2_000_000);
    let count = rig.model().clk().value_at(at);
    assert!(
        (1_200..1_300).contains(&count),
        "1 000 edges of 1 ns, then about 250 of 4 ns: {count}"
    );
    assert_eq!(
        fresh.model().clk().value_at(at),
        count,
        "the restored anchor continues the count; anchored afresh it would count about 250"
    );
}

#[test]
fn the_anchor_slots_are_placed_so_a_queued_restart_turns_the_method_red() {
    let mut rig = Rig::new();
    assert_eq!(rig.commit_clocks().len(), 1, "anchored at 0");
    let now = Instant::from_ps(5);
    let osc = (&mut *rig.m as &mut dyn std::any::Any)
        .downcast_mut::<super::InstanceOf<Osc>>()
        .expect("an osc");
    let clk = crate::track::MemoId::new(0);
    assert!(!osc.tracked.memo_red(clk, now), "green after the commit");
    osc.tracked.with_operation(now, |m, _| {
        crate::time::anchors::anchor_mut(&mut m.0.anchors.clk).restart();
    });
    osc.tracked.settle();
    assert!(
        osc.tracked.memo_red(clk, now),
        "the queued restart's cell is placed, and the method read it"
    );
}

/// Each handler's collect starts a refresh epoch, so a `#[continuous]` method that only the commit evaluates starts
/// its red streak again in each epoch it stays green in: recorded at every change of its form, it stays memoized,
/// green after each commit, and never turns direct (which would recompute it at every commit).
#[test]
fn a_continuous_method_red_at_each_change_stays_memoized_across_the_collects() {
    let mut rig = Rig::new();
    assert_eq!(rig.commit_clocks().len(), 1, "anchored at 0");
    let clk = crate::track::MemoId::new(0);
    for n in 1..=8 {
        rig.trigger(10 * n);
        assert_eq!(rig.commit_clocks().len(), 1, "change {n}: div doubled");
        let now = Instant::from_ps(10 * n + 2);
        let osc = (&*rig.m as &dyn std::any::Any)
            .downcast_ref::<super::InstanceOf<Osc>>()
            .expect("an osc");
        assert!(
            !osc.tracked.memo_red(clk, now),
            "change {n}: green after its commit, not direct"
        );
    }
}

/// What the generated `self.reset()` runs of the anchors, in an action at 1 000 002 ps: `restart_anchors`.
#[test]
fn a_restart_of_the_anchors_at_a_reset_counts_the_clock_from_the_reset() {
    use crate::Timeline;
    let mut rig = Rig::new();
    assert_eq!(rig.commit_clocks(), [(0, 1_000_000_000)], "anchored at 0");
    rig.trigger(1_000_000);
    assert_eq!(rig.commit_clocks(), [(0, 250_000_000)]);
    let at = Instant::from_ps(2_000_000);
    let before = rig.model().clk().value_at(at);
    let osc = (&mut *rig.m as &mut dyn std::any::Any)
        .downcast_mut::<super::InstanceOf<Osc>>()
        .expect("an osc");
    let reset = Instant::from_ps(1_000_002);
    osc.tracked
        .with_operation(reset, |m, _| m.0.restart_anchors(()));
    osc.tracked.settle();
    assert_eq!(
        rig.commit_clocks(),
        [(0, 250_000_000)],
        "anchored afresh at the reset: another timeline, handed again"
    );
    let count = rig.model().clk().value_at(at);
    assert_eq!(
        count, 249,
        "249 whole edges of 4 ns from the reset at 1 000 002 ps to 2 000 000 ps, not {before}"
    );
}

#[test]
fn a_trigger_s_when_guard_makes_no_model_evaluate_its_guards() {
    assert!(
        !super::inputs::guarded::<Osc>(),
        "`tick`'s guard is a trigger's: its entry decides it"
    );
}
