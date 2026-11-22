//! The rules of `#[on(timeline)]` triggers on a `#[model]` model in an [`InstanceOf`] (timelines.md "Triggers on
//! timelines"). The commit schedules a watched trigger at its timeline's next change, the open of that instant
//! decides it on the state before the instant, a change the handlers of an instant cause runs later in that
//! instant, and a restore places every next change strictly after its instant.
//!
//! The test model is TIM-shaped: a counter `cnt` (an edge every 10 ps, wrap at the active ARR) with the preload
//! trigger `apply_preload`, the update flag `uif_flag`, a stamp `kick_at` that a trigger watches, a mapped trigger
//! whose value never changes (`same`), a compare trigger with its change (`at_cmp`), a trigger whose timeline
//! reports changes that change nothing before a real one (`cmp_or_wrap`), and a SysTick-shaped down counter `down`
//! whose reach of 0 pends while TICKINT is set (`pend`). Its timeline outputs are `irq` (UIF while UIE is set) and
//! `at_five` (the counter at 5). Its CNT read returns the anchored counter (a formula slot) and its SR read a
//! timeline (a value with expiry), each counting its calls.
//!
//! A [`Rig`] owns one instance as the machine does: after each handler it runs the commit phase, the commit of
//! clocks, and the end of the instant, and a run to an instant fires every entry due up to it at its own instant.
#![expect(
    clippy::disallowed_types,
    reason = "test probe: counts how often the framework runs the CNT and SR read methods (a test model)"
)]

use crate::host::Booking;
use crate::model::{Description, ModelDef, ModelOutput, ReactionSource};
use crate::time::check::check_timeline;
use crate::{
    BusError, EntryIndex, Env, Freq, GreenFormula, Instance, Instant, Level, Mmio, Size, SlotId,
    StandInHost, Timeline,
};

use crate::instance::InstanceOf;

/// `CR1`: CEN (bit 0) and ARPE (bit 1), both set at power-on. `PSC` is always a preload value, `ARR` one while ARPE
/// is set; `apply_preload` makes them active at the wrap while one differs. `CNT` reads and loads the counter.
/// `SR.UIF` (a 0 clears it). A `KICK` write of `d` records the stamp `kick_at` `d` ps after its instant. `WATCH`: bit
/// 0 watches `same`, bit 1 `at_cmp`, bit 2 sets UIE, bit 3 watches `cmp_or_wrap`. `CMP` is the compare value. A `CVR`
/// write loads 0 into `down`; `CSR.TICKINT` (bit 1) watches `pend`. `LOG` reads the actions' log (one digit per
/// action: 1 preload, 2 kick, 3 compare, 4 pend, 5 same, 6 compare or wrap, 9 a `LOG` write); `RDX` is a read with
/// effects that cancels the pending preload and records its instant, which a read of `RDX` after it returns.
macro_rules! upd_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR1 @ 0x00 reset 0x0 { V @ 0:2 rw; }
            PSC @ 0x04 reset 0x0 { V @ 0:16 rw; }
            ARR @ 0x08 reset 0x0 { V @ 0:16 rw; }
            CNT @ 0x0C reset 0x0 { V @ 0:16 rw; }
            SR @ 0x10 reset 0x0 { V @ 0:1 rw; }
            KICK @ 0x14 reset 0x0 { V @ 0:16 rw; }
            WATCH @ 0x18 reset 0x0 { V @ 0:4 rw; }
            CMP @ 0x1C reset 0x0 { V @ 0:16 rw; }
            CVR @ 0x20 reset 0x0 { V @ 0:24 rw; }
            CSR @ 0x24 reset 0x0 { V @ 0:2 rw; }
            LOG @ 0x28 reset 0x0 { V @ 0:32 rw; }
            RDX @ 0x2C reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// The TIM-shaped test model (the module's text).
#[sim_regs_macro::model(regs = upd_regs)]
mod upd {
    use std::cell::Cell;

    use crate::time::{
        Anchored, Change, Clock, ClockEnable, Counter, Direction, Latch, LatchSource, Stamp, Step,
        Timeline, TimelineExt,
    };
    use crate::{Level, SimDuration, State};

    /// The description of the TIM-shaped model.
    pub struct Upd {}

    struct Model {
        #[default(true)]
        cen: State<bool>,
        #[default(true)]
        arpe: State<bool>,
        psc_preload: State<u32>,
        psc_active: State<u32>,
        #[default(9)]
        arr_preload: State<u32>,
        #[default(9)]
        arr_active: State<u32>,
        uif_cleared: Stamp,
        kick_at: Stamp,
        watch_same: State<bool>,
        watch_cmp: State<bool>,
        uie: State<bool>,
        watch_cmp_or_wrap: State<bool>,
        #[default(3)]
        compare: State<u32>,
        tickint: State<bool>,
        rd: Stamp,
        actions: State<u32>,
        rises: State<u32>,
        cnt_reads: State<Cell<u32>>,
        sr_reads: State<Cell<u32>>,
        falls: State<u32>,
    }

    impl Model {
        #[continuous]
        fn ck_cnt(&self) -> Clock {
            Clock::root()
                .divide(10)
                .gate(ClockEnable::from(*self.cen))
                .divide(*self.psc_active + 1)
        }

        #[continuous]
        fn cnt(&self) -> Counter {
            Counter::on(self.ck_cnt()).wrap(*self.arr_active).width(16)
        }

        #[continuous]
        fn uif_flag(&self) -> Latch<impl LatchSource> {
            Latch::since(self.cnt().wraps(), &self.uif_cleared)
        }

        #[continuous]
        fn down(&self) -> Counter {
            Counter::on(Clock::root().divide(10))
                .wrap(4)
                .direction(Direction::Down)
                .width(24)
        }

        fn preload_pending(&self) -> bool {
            *self.arr_active != *self.arr_preload || *self.psc_active != *self.psc_preload
        }

        fn note(&mut self, digit: u32) {
            *self.actions = *self.actions * 10 + digit;
        }

        /// UIF while UIE is set, else low.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn irq(&self) -> impl Timeline<Value = Level> {
            let uie = *self.uie;
            self.uif_flag().map(move |uif| Level::from(uif && uie))
        }

        /// High while the counter is at 5.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn at_five(&self) -> impl Timeline<Value = Level> {
            self.cnt().reaches(5).map(Level::from)
        }

        #[on(self.cnt().wraps(), when = self.preload_pending())]
        fn apply_preload(&mut self) {
            *self.arr_active = *self.arr_preload;
            *self.psc_active = *self.psc_preload;
            self.note(1);
        }

        #[on(Step::events(&self.kick_at))]
        fn kicked(&mut self) {
            self.note(2);
        }

        #[on(
            self.cnt().wraps().map(|_| 0u8).zip(Step::events(&self.kick_at).map(|_| 0u8)),
            when = *self.watch_same
        )]
        fn same(&mut self) {
            self.note(5);
        }

        #[on(self.cnt().reaches(*self.compare), when = *self.watch_cmp)]
        fn at_cmp(&mut self, change: &Change<bool>) {
            if change.to() {
                *self.rises += 1;
            } else {
                *self.falls += 1;
            }
            self.note(3);
        }

        #[on(self.down().reaches(0), when = *self.tickint)]
        fn pend(&mut self, change: &Change<bool>) {
            if change.to() {
                self.note(4);
            }
        }

        /// A timeline with a reported change that changes nothing (each wrap) before a real one (the reach of CMP).
        #[on(
            self.cnt().reaches(*self.compare).zip(self.cnt().wraps().map(|_| 0u8)),
            when = *self.watch_cmp_or_wrap
        )]
        fn cmp_or_wrap(&mut self) {
            self.note(6);
        }

        #[write(CR1)]
        fn write_cr1(&mut self, req: UpdCr1Write) {
            let written = req.written().bits();
            *self.cen = written & 1 == 1;
            *self.arpe = written & 2 == 2;
        }

        #[write(PSC)]
        fn write_psc(&mut self, req: UpdPscWrite) {
            *self.psc_preload = req.written().bits();
        }

        #[write(ARR)]
        fn write_arr(&mut self, req: UpdArrWrite) {
            let written = req.written().bits();
            *self.arr_preload = written;
            if !*self.arpe {
                *self.arr_active = written;
            }
        }

        #[read(CNT)]
        fn read_cnt(&self) -> Anchored<Counter> {
            self.cnt_reads.set(self.cnt_reads.get() + 1);
            self.cnt()
        }

        #[write(CNT)]
        fn write_cnt(&mut self, req: UpdCntWrite) {
            self.cnt_mut().load(req.written().bits());
        }

        #[read(SR)]
        fn read_sr(&self) -> impl Timeline<Value = u32> {
            self.sr_reads.set(self.sr_reads.get() + 1);
            self.uif_flag().map(u32::from)
        }

        #[write(SR)]
        fn write_sr(&mut self, req: UpdSrWrite) {
            if req.written().bits() & 1 == 0 {
                self.uif_cleared.record();
            }
        }

        #[write(KICK)]
        fn write_kick(&mut self, req: UpdKickWrite) {
            self.kick_at
                .record_after(SimDuration::from_ps(u64::from(req.written().bits())));
        }

        #[write(WATCH)]
        fn write_watch(&mut self, req: UpdWatchWrite) {
            let written = req.written().bits();
            *self.watch_same = written & 1 == 1;
            *self.watch_cmp = written & 2 == 2;
            *self.uie = written & 4 == 4;
            *self.watch_cmp_or_wrap = written & 8 == 8;
        }

        #[write(CMP)]
        fn write_cmp(&mut self, req: UpdCmpWrite) {
            *self.compare = req.written().bits();
        }

        #[write(CVR)]
        fn write_cvr(&mut self) {
            self.down_mut().load(0);
        }

        #[write(CSR)]
        fn write_csr(&mut self, req: UpdCsrWrite) {
            *self.tickint = req.written().bits() & 2 == 2;
        }

        #[read(LOG)]
        fn read_log(&self) -> u32 {
            *self.actions
        }

        #[write(LOG)]
        fn write_log(&mut self) {
            self.note(9);
        }

        #[read(RDX)]
        fn read_rdx(&mut self) -> u32 {
            let at = self
                .rd
                .map_or(0, |at| u32::try_from(at.as_ps()).unwrap_or(u32::MAX));
            *self.arr_preload = *self.arr_active;
            self.rd.record();
            at
        }
    }

    /// How often `at_cmp` saw a rise and a fall.
    pub(super) fn rises_and_falls(model: &Model) -> (u32, u32) {
        (*model.rises, *model.falls)
    }

    /// How often the CNT and SR read methods ran.
    pub(super) fn calls(model: &Model) -> (u32, u32) {
        (model.cnt_reads.get(), model.sr_reads.get())
    }

    /// The anchored counter.
    pub(super) fn cnt(model: &Model) -> Anchored<Counter> {
        model.cnt()
    }

    /// The moment of the last clear of UIF (an SR write): its instant and its place in the order of the instant.
    pub(super) fn uif_cleared(model: &Model) -> Option<impl Ord + std::fmt::Debug + use<>> {
        model.uif_cleared.moment()
    }
}

/// The model of the TIM-shaped description.
type UpdModel = <upd::Upd as Description>::Model;

const ARR: u32 = 0x08;
const CNT: u32 = 0x0C;
const SR: u32 = 0x10;
const KICK: u32 = 0x14;
const WATCH: u32 = 0x18;
const CVR: u32 = 0x20;
const CSR: u32 = 0x24;
const LOG: u32 = 0x28;
const RDX: u32 = 0x2C;

/// The slot of every rig.
const SLOT: SlotId = SlotId::new(1);

const fn ps(v: u64) -> Instant {
    Instant::from_ps(v)
}

/// The handler environment of `host` at `now`.
const fn env(host: &mut StandInHost, now: Instant) -> Env<'_, StandInHost> {
    Env { now, host }
}

/// The decoded register access of a word access at `offset` of `M`.
fn at<M: ModelDef>(offset: u32) -> crate::regs::Access {
    (M::REGISTERS.expect("a register table").locate)(offset, Size::Word)
        .unwrap()
        .unwrap()
}

/// The storage index of the register at `offset` of `M`.
fn index_of<M: ModelDef>(offset: u32) -> usize {
    at::<M>(offset).index()
}

/// The memo of the read method of storage index `index` of `M`: after its `#[continuous]` methods and its triggers
/// (the memo layout of [`InstanceOf`]).
fn read_memo<M: ModelDef>(index: usize) -> crate::track::MemoId {
    let reactions = M::PORTS.reactions.iter();
    let triggers = reactions
        .filter(|r| r.source == ReactionSource::Timeline)
        .count();
    crate::track::MemoId::new(M::CONTINUOUS + triggers + index)
}

/// The flat port of value output `port` of `M`.
fn flat<M: ModelDef, V>(port: ModelOutput<M, V>) -> usize {
    let before = M::PORTS.outputs.iter().take(usize::from(port.output));
    before.map(|def| def.count).sum::<usize>() + port.index
}

/// The owner of one started instance of `M` in [`SLOT`] at the owner's time `now`, with what its commits delivered:
/// each change of a watched `Level` output, and each clock output handed over.
struct Rig<M: ModelDef> {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
    now: Instant,
    watched: Vec<ModelOutput<M, Level>>,
    levels: Vec<(Instant, usize, Level)>,
    clocks: Vec<(Instant, Option<Freq>)>,
}

impl<M: ModelDef + Send> Rig<M> {
    /// `model` started at 0, after its first instant, watching the `Level` outputs `watched`.
    fn new(model: M, watched: Vec<ModelOutput<M, Level>>) -> Self {
        let mut rig = Self {
            m: crate::instance_of::<M, StandInHost>(SLOT.row(), model),
            host: StandInHost::default(),
            now: Instant::ZERO,
            watched,
            levels: Vec::new(),
            clocks: Vec::new(),
        };
        rig.m.start(&mut env(&mut rig.host, Instant::ZERO));
        rig.quiet();
        rig
    }

    /// The instance.
    fn instance(&self) -> &InstanceOf<M> {
        (&*self.m as &dyn std::any::Any)
            .downcast_ref::<InstanceOf<M>>()
            .expect("an instance of the model")
    }

    /// The instance, for the tests' inspection seam of its tracking.
    fn instance_mut(&mut self) -> &mut InstanceOf<M> {
        (&mut *self.m as &mut dyn std::any::Any)
            .downcast_mut::<InstanceOf<M>>()
            .expect("an instance of the model")
    }

    /// The model.
    fn model(&self) -> &M {
        self.instance().model()
    }

    /// The entry of trigger `index`: its instant and whether it is decided to fire.
    fn entry(&mut self, index: usize) -> Option<(Instant, bool)> {
        self.instance_mut().tracked().timers().timeline_entry(index)
    }

    /// The commit phase, the commit of clocks, and the end of the instant after a handler, as the owner runs them:
    /// each listed change of a watched output and each clock handed over is recorded at `now`.
    fn quiet(&mut self) {
        let flips = &mut StandInHost::default();
        let listed: Vec<usize> = self.m.changes().iter().map(|s| s.port()).collect();
        let _ = self.m.commit(flips);
        let (now, clocks) = (self.now, &mut self.clocks);
        let _ = (self.m).commit_clocks(&mut |_, clock| clocks.push((now, clock.freq())), flips);
        self.m.end_instant(flips);
        for (k, &port) in self.watched.iter().enumerate() {
            if listed.contains(&flat(port)) {
                let level = *self.instance().output(port).expect("delivered");
                self.levels.push((now, k, level));
            }
        }
    }

    /// Fires every entry due up to `t` at its instant (one due before the owner's time at that time), each followed by
    /// its commit, then sets the time to `t`.
    fn run_to(&mut self, t: u64) {
        while let Some((at, _)) = self.m.next_timer().filter(|&(at, _)| at <= ps(t)) {
            self.now = self.now.max(at);
            let _ = self.m.fire_timer(&mut env(&mut self.host, self.now));
            self.quiet();
        }
        self.now = self.now.max(ps(t));
    }

    /// Runs what is due before `t`, then sets the time to `t` without running what is due at `t`: the bus accesses of
    /// `t` come first, as in the machine's instant.
    fn step_to(&mut self, t: u64) {
        self.run_to(t.saturating_sub(1));
        self.now = self.now.max(ps(t));
    }

    /// Sets the time to `t` without running what is due up to it, as for a core whose run went past its own entries:
    /// its next operation comes first.
    fn jump_to(&mut self, t: u64) {
        self.now = self.now.max(ps(t));
    }

    /// A word read at `offset` at the owner's time.
    fn read_now(&mut self, offset: u32) -> Result<u32, BusError> {
        let access = Mmio::new(offset, Size::Word, self.now);
        let served = (self.m).read(at::<M>(offset), access, &mut env(&mut self.host, self.now));
        self.quiet();
        served.value
    }

    /// A word write of `value` at `offset` at the owner's time.
    fn write_now(&mut self, offset: u32, value: u32) -> Result<(), BusError> {
        let access = Mmio::new(offset, Size::Word, self.now);
        let result = (self.m).write(
            at::<M>(offset),
            access,
            value,
            &mut env(&mut self.host, self.now),
        );
        self.quiet();
        result
    }

    /// A word read at `offset` at `t`, after what is due by then.
    fn read(&mut self, t: u64, offset: u32) -> u32 {
        self.run_to(t);
        self.read_now(offset).unwrap()
    }

    /// A word write of `value` at `offset` at `t`, after what is due by then.
    fn write(&mut self, t: u64, offset: u32, value: u32) {
        self.run_to(t);
        self.write_now(offset, value).unwrap();
    }

    /// The changes of watched output `k` its commits delivered, with their instants.
    fn history(&self, k: usize) -> Vec<(Instant, Level)> {
        (self.levels.iter())
            .filter(|&&(_, port, _)| port == k)
            .map(|&(at, _, level)| (at, level))
            .collect()
    }

    /// The model saved and restored at the owner's time into a new instance of its description's `built` model.
    fn restored(&self, built: M) -> Self {
        let saved = self.m.save_state();
        let mut back = Self::new(built, self.watched.clone());
        let flips = &mut StandInHost::default();
        let mut state = back.m.decode_state(&saved).unwrap();
        assert!(back.m.restore_state(&mut *state, self.now, flips));
        back.m.relink(&mut back.host);
        back.now = self.now;
        back
    }

    /// The model saved and restored in place at the owner's time.
    fn restore_in_place(&mut self) {
        let saved = self.m.save_state();
        self.restore_in_place_from(&saved);
    }

    /// The instance restored in place from `saved` at the owner's time.
    fn restore_in_place_from(&mut self, saved: &[u8]) {
        let flips = &mut StandInHost::default();
        let mut state = self.m.decode_state(saved).unwrap();
        assert!(self.m.restore_state(&mut *state, self.now, flips));
        self.m.relink(&mut self.host);
    }
}

/// The watched outputs of an `Upd` rig: `irq` (0) and `at_five` (1).
const IRQ: usize = 0;
const AT_FIVE: usize = 1;

/// The rig of a new `Upd`.
fn upd() -> Rig<UpdModel> {
    let watched = vec![UpdModel::__output_irq(), UpdModel::__output_at_five()];
    Rig::new(upd::Upd::default().create(), watched)
}

impl Rig<UpdModel> {
    /// The log of the actions as of `t` (after what is due by then).
    fn log(&mut self, t: u64) -> u32 {
        self.read(t, LOG)
    }

    /// How often the CNT and SR read methods ran.
    fn calls(&self) -> (u32, u32) {
        upd::calls(self.model())
    }

    /// The rig of the model saved and restored at the owner's time.
    fn back(&self) -> Self {
        self.restored(upd::Upd::default().create())
    }
}

#[test]
fn the_preload_applies_at_the_wrap_only_while_it_is_pending() {
    let mut h = upd();
    h.write(35, ARR, 4);
    assert_eq!(h.entry(0), Some((ps(100), false)), "the next wrap");
    assert_eq!(h.log(99), 0);
    assert_eq!(h.log(100), 1, "applied at the wrap");
    assert_eq!(h.entry(0), None, "nothing pending: unwatched");
    assert_eq!(h.read(145, CNT), 4);
    assert_eq!(h.read(150, CNT), 0, "the new ARR wraps at 4");
    assert_eq!(h.log(1_000), 1, "applied once");
}

#[test]
fn an_unwatched_timeline_and_a_free_running_counter_schedule_nothing() {
    let mut h = upd();
    // The outputs' next changes: `irq`'s at UIF's set at 100 (it changes no more after it), `at_five`'s.
    for (t, outputs) in [(0, 2), (100, 1), (200, 1), (1_005, 1)] {
        h.run_to(t);
        assert!(
            (0..7).all(|i| h.entry(i).is_none()),
            "no entry of the six triggers (nor past them) at {t}"
        );
        assert_eq!(
            h.instance_mut().tracked().timers().len(),
            outputs,
            "only the outputs' entries at {t}"
        );
    }
}

#[test]
fn a_change_a_write_causes_at_its_instant_runs_later_in_that_instant() {
    let mut h = upd();
    h.write(35, KICK, 0);
    assert_eq!(
        h.entry(1),
        Some((ps(35), true)),
        "decided at the write's instant"
    );
    assert_eq!(h.log(35), 2);
    h.write(50, KICK, 0);
    assert_eq!(
        h.log(50),
        22,
        "a second kick while the stamp held the first runs again"
    );
    assert_eq!(h.log(1_000), 22);
}

#[test]
fn a_trigger_that_ran_by_its_schedule_does_not_run_again_later_in_its_instant() {
    let mut h = upd();
    h.write(35, KICK, 10);
    assert_eq!(h.entry(1), Some((ps(45), false)), "scheduled at the stamp");
    assert_eq!(h.log(44), 0);
    assert_eq!(h.log(45), 2);
    assert_eq!(h.entry(1), None, "the stamp's step changes no more");
    assert_eq!(h.log(1_000), 2);
}

#[test]
fn nothing_fires_at_instant_zero() {
    let mut h = upd();
    h.write_now(KICK, 0).unwrap();
    assert_eq!(h.now, Instant::ZERO);
    assert_eq!(h.log(100), 0, "the values at ZERO are the start state");
}

#[test]
fn a_mapped_trigger_whose_value_stays_runs_nothing_scheduled_or_in_the_same_instant() {
    let mut h = upd();
    h.write(5, WATCH, 1);
    assert_eq!(h.entry(2), Some((ps(100), false)), "map reports the wrap");
    h.write(35, KICK, 0);
    h.write(40, KICK, 20);
    assert_eq!(h.log(1_000), 22, "only `kicked` ran");
}

#[test]
fn an_undecided_entry_moves_to_the_next_change_at_the_open() {
    let mut h = upd();
    h.write(5, WATCH, 1);
    h.step_to(100);
    h.write_now(LOG, 0).unwrap();
    assert_eq!(
        h.entry(2),
        Some((ps(200), false)),
        "re-keyed at the open of 100"
    );
    assert!(
        h.m.next_timer().is_some_and(|(at, _)| at > ps(100)),
        "nothing due at 100 any more"
    );
    assert_eq!(h.log(250), 9);
}

/// The first operation after a due entry comes at a later instant (a core's run hook after a run that went past
/// it): the open decides the entry on its change at its own instant, and its action still runs.
#[test]
fn an_entry_due_before_the_open_is_decided_at_its_own_change() {
    let mut h = upd();
    h.write(35, ARR, 4);
    h.jump_to(105);
    h.write_now(LOG, 0).unwrap();
    assert_eq!(h.entry(0), Some((ps(100), true)), "the wrap at 100");
    assert_eq!(h.log(105), 91, "the preload applied after the access");
}

/// An entry due before the open whose reported changes up to the open change nothing moves past the open; one whose
/// first real change lies between its entry and the open is decided at that change.
#[test]
fn an_entry_due_before_the_open_follows_its_reported_changes_up_to_it() {
    let mut h = upd();
    h.write(5, WATCH, 1);
    h.jump_to(250);
    h.write_now(LOG, 0).unwrap();
    assert_eq!(
        h.entry(2),
        Some((ps(300), false)),
        "100 and 200 change nothing"
    );
    let mut h = upd();
    h.write(45, WATCH, 8);
    assert_eq!(h.entry(5), Some((ps(100), false)), "the wrap first");
    h.jump_to(135);
    h.write_now(LOG, 0).unwrap();
    assert_eq!(h.entry(5), Some((ps(130), true)), "the reach of 3 at 130");
    assert_eq!(h.log(135), 96);
}

#[test]
fn a_guard_made_true_long_after_the_last_change_runs_nothing() {
    let mut h = upd();
    h.write(55, WATCH, 2);
    assert_eq!(
        h.log(129),
        0,
        "the reach of 3 at 30 and its end at 40 are past"
    );
    assert_eq!(h.log(130), 3);
    assert_eq!(upd::rises_and_falls(h.model()), (1, 0));
    assert_eq!(h.log(140), 33);
    assert_eq!(
        upd::rises_and_falls(h.model()),
        (1, 1),
        "the change's values"
    );
}

#[test]
fn a_load_that_makes_a_reach_true_at_once_runs_no_trigger() {
    let mut h = upd();
    h.write(0, WATCH, 2);
    assert_eq!(h.log(45), 33, "the rise at 30 and the fall at 40");
    h.write(55, CNT, 3);
    assert_eq!(h.log(59), 33, "no change at the load");
    assert_eq!(h.log(60), 333, "the count leaves 3 at the next edge");
    assert_eq!(upd::rises_and_falls(h.model()).1, 2);
}

#[test]
fn a_cnt_write_while_a_preload_is_pending_applies_nothing() {
    let mut h = upd();
    h.write(35, ARR, 4);
    h.write(55, CNT, 7);
    assert_eq!(h.log(79), 0, "no update event at the load");
    assert_eq!(h.read(79, SR), 0, "UIF");
    assert_eq!(h.log(80), 1, "the wrap after 8 and 9");
}

#[test]
fn a_cvr_write_with_tickint_set_pends_nothing() {
    let mut h = upd();
    h.write(5, CSR, 2);
    h.write(33, CVR, 0);
    assert_eq!(h.log(79), 0, "no pend at the load to 0");
    assert_eq!(h.log(80), 4, "the step into 0 at 80");
    let mut free = upd();
    free.write(5, CSR, 2);
    assert_eq!(free.log(50), 4, "without the load the step into 0 is at 50");
}

#[test]
fn triggers_of_one_instant_run_after_the_bus_access_in_method_order() {
    let mut h = upd();
    h.write(35, ARR, 4);
    h.write(35, KICK, 65);
    h.step_to(100);
    h.write_now(LOG, 0).unwrap();
    assert_eq!(h.log(100), 912, "the access, `apply_preload`, `kicked`");
}

#[test]
fn a_cnt_write_at_the_wrap_instant_still_runs_the_decided_preload_once() {
    let mut h = upd();
    h.write(35, ARR, 4);
    h.step_to(100);
    h.write_now(CNT, 2).unwrap();
    assert_eq!(
        h.entry(0),
        Some((ps(100), true)),
        "decided on the state before 100"
    );
    assert_eq!(
        h.m.next_timer().map(|(at, _)| at),
        Some(ps(100)),
        "a decided entry stays visible to the agenda"
    );
    assert_eq!(h.log(100), 1, "applied once");
    assert_eq!(h.read(100, SR), 1, "the wrap at 100 set UIF");
    assert_eq!(h.read(100, CNT), 2, "the load at 100");
    assert_eq!(h.read(125, CNT), 4);
    assert_eq!(h.read(130, CNT), 0, "the active ARR 4");
    assert_eq!(h.log(1_000), 1);
}

#[test]
fn a_pure_read_opens_nothing_and_the_first_write_opens_the_instant_once() {
    let mut h = upd();
    h.write(35, ARR, 4);
    h.step_to(100);
    let before = h.instance_mut().tracked().opened();
    assert!(before < Some(ps(100)));
    assert_eq!(h.read_now(SR).unwrap(), 1, "the wrap at 100");
    assert_eq!(
        h.instance_mut().tracked().opened(),
        before,
        "a pure read opens nothing"
    );
    assert_eq!(h.entry(0), Some((ps(100), false)));
    h.write_now(LOG, 0).unwrap();
    assert_eq!(h.instance_mut().tracked().opened(), Some(ps(100)));
    assert_eq!(h.entry(0), Some((ps(100), true)));
    h.write_now(LOG, 0).unwrap();
    assert_eq!(
        h.entry(0),
        Some((ps(100), true)),
        "the second write opens nothing"
    );
    assert_eq!(h.log(100), 991);
}

#[test]
fn a_read_with_effects_first_at_the_instant_decides_on_the_state_before_it() {
    let mut h = upd();
    h.write(35, ARR, 4);
    h.step_to(100);
    assert_eq!(h.read_now(RDX).unwrap(), 0, "no read before");
    assert_eq!(h.entry(0), Some((ps(100), true)), "pending before the read");
    assert_eq!(h.log(100), 1, "the decided preload ran");
    assert_eq!(h.read(105, RDX), 100, "the stamp holds the read's instant");
}

#[test]
fn a_restore_with_a_preload_pending_applies_it_at_the_same_wrap() {
    let mut run = upd();
    run.write(35, ARR, 4);
    run.run_to(50);
    let mut back = run.back();
    assert_eq!(
        back.entry(0),
        Some((ps(100), false)),
        "strictly after the restore"
    );
    for h in [&mut run, &mut back] {
        assert_eq!(h.log(100), 1);
        assert_eq!(h.read(150, CNT), 0);
    }
}

#[test]
fn a_restore_at_a_changes_instant_places_the_next_one_after_it() {
    let mut run = upd();
    run.write(35, KICK, 0);
    assert_eq!(run.log(35), 2, "the kick's change at 35 ran");
    let mut back = run.back();
    for (h, name) in [(&mut run, "run"), (&mut back, "restored")] {
        assert_eq!(h.entry(1), None, "{name}: nothing after the kick at 35");
        assert_eq!(h.log(1_000), 2, "{name}: the kick does not run again");
    }
}

/// A stamp a register write records at the instant of a restore, after an access of that instant that ran before
/// the snapshot, takes the place it takes in the run without the restore, restored into a fresh instance or in place
/// (snapshots.md "Guarantees"): the instance's place in the order of the instant is snapshot state, and the restore
/// takes none. Numbered from 0 after the restore, the second clear would take the first one's place.
#[test]
fn a_stamp_a_write_records_at_the_instant_of_a_restore_takes_its_place_without_the_restore() {
    let run = |restore: Option<bool>| {
        let mut h = upd();
        h.write(35, SR, 0);
        let first = upd::uif_cleared(h.model());
        match restore {
            Some(true) => h = h.back(),
            Some(false) => h.restore_in_place(),
            None => {}
        }
        h.write_now(SR, 0).unwrap();
        let second = upd::uif_cleared(h.model());
        assert!(first < second, "the second clear lies after the first");
        second
    };
    let unsplit = run(None);
    assert_eq!(run(Some(true)), unsplit, "restored into a fresh instance");
    assert_eq!(run(Some(false)), unsplit, "restored in place");
}

/// An in-place restore at the instant of its snapshot, after the instance ran further operations at that instant,
/// takes the snapshot's place: the operations after it continue from there, not from the later run's count.
#[test]
fn an_in_place_restore_takes_the_place_of_its_snapshot_not_the_later_run_s() {
    let mut h = upd();
    h.write(35, SR, 0);
    let saved = h.m.save_state();
    h.write_now(SR, 0).unwrap();
    let after_snapshot = upd::uif_cleared(h.model());
    h.write_now(SR, 0).unwrap();
    h.restore_in_place_from(&saved);
    h.write_now(SR, 0).unwrap();
    assert_eq!(
        upd::uif_cleared(h.model()),
        after_snapshot,
        "the place of the first write after the snapshot"
    );
}

/// A restore replaces the model in place, which counts no instant as opened, so the restore's own operations open
/// the restore instant again on the restored state, after the unsplit run opened it already (here with the kick's
/// change at 35). The snapshot is taken at a quiet point, so nothing is due at its instant: the second open
/// decides nothing, the restore then places every trigger after the instant, and the restored run gives what the
/// unsplit run gives (snapshots.md "Guarantees"), restored into a fresh instance or in place.
#[test]
fn the_second_open_of_the_restore_instant_changes_no_result() {
    let run = |restore: Option<bool>| {
        let mut h = upd();
        h.write(35, KICK, 0);
        assert_eq!(h.log(35), 2, "the kick's change at 35 ran");
        match restore {
            Some(true) => h = h.back(),
            Some(false) => h.restore_in_place(),
            None => {}
        }
        assert_eq!(h.instance_mut().tracked().opened(), Some(ps(35)));
        h.write_now(SR, 0).unwrap();
        h.write_now(KICK, 20).unwrap();
        let after = |h: &Rig<UpdModel>, k| -> Vec<_> {
            h.history(k)
                .into_iter()
                .filter(|&(at, _)| at > ps(35))
                .collect()
        };
        (
            h.log(1_000),
            after(&h, IRQ),
            after(&h, AT_FIVE),
            h.entry(0),
            h.entry(1),
            format!("{:?}", upd::uif_cleared(h.model())),
        )
    };
    let unsplit = run(None);
    assert_eq!(run(Some(true)), unsplit, "restored into a fresh instance");
    assert_eq!(run(Some(false)), unsplit, "restored in place");
}

#[test]
fn a_timeline_output_delivers_each_change_and_places_the_next_after_it() {
    let mut h = upd();
    let at_five = UpdModel::__output_at_five();
    assert_eq!(
        h.instance().output(at_five),
        Some(&Level::Low),
        "the build's"
    );
    h.run_to(170);
    assert_eq!(
        h.history(AT_FIVE),
        [
            (ps(50), Level::High),
            (ps(60), Level::Low),
            (ps(150), Level::High),
            (ps(160), Level::Low),
        ]
    );
}

#[test]
fn a_timeline_output_whose_mapped_value_stays_delivers_nothing() {
    let mut h = upd();
    check_timeline(&h.model().irq());
    h.run_to(250);
    let irq = UpdModel::__output_irq();
    assert_eq!(h.instance().output(irq), Some(&Level::Low), "the build's");
    assert_eq!(h.history(IRQ), [], "UIE 0: the sets of UIF change nothing");
    assert_eq!(h.log(250), 0);
    h.write(255, WATCH, 4);
    assert_eq!(
        h.history(IRQ).last(),
        Some(&(ps(255), Level::High)),
        "UIF was set at 100"
    );
    h.write(260, SR, 0);
    h.run_to(305);
    assert_eq!(
        h.history(IRQ),
        [
            (ps(255), Level::High),
            (ps(260), Level::Low),
            (ps(300), Level::High)
        ]
    );
}

#[test]
fn a_cnt_read_loop_runs_its_read_method_once_until_a_cell_the_counter_read_changes() {
    let mut h = upd();
    let times = [0, 5, 10, 95, 100, 105, 1_000, 1_234];
    let values: Vec<u32> = times.iter().map(|&t| h.read(t, CNT)).collect();
    assert_eq!(
        values,
        [0, 0, 1, 9, 0, 0, 0, 3],
        "the counter at each instant"
    );
    assert_eq!(
        h.calls().0,
        1,
        "served from the formula slot after the first read"
    );
    h.write(1_240, ARR, 2);
    assert_eq!(h.read(1_240, CNT), 4);
    assert_eq!(
        h.calls().0,
        1,
        "ARR is a preload value: no cell the counter reads"
    );
    h.write(1_245, CNT, 1);
    assert_eq!(h.read(1_250, CNT), 2, "the load");
    assert_eq!(h.calls().0, 2, "the load changed the counter's anchor");
}

#[test]
fn a_formula_reads_a_16_bit_counter_loaded_above_its_top_rolling_over_without_a_wrap() {
    let mut h = upd();
    h.write(35, CNT, 0xFFFE);
    assert_eq!(h.read(39, CNT), 0xFFFE);
    assert_eq!(h.read(40, CNT), 0xFFFF);
    assert_eq!(h.read(50, CNT), 0, "the roll-over");
    assert_eq!(h.read(50, SR), 0, "no wrap at the roll-over");
    assert_eq!(h.read(150, CNT), 0, "the wrap after 9");
    assert_eq!(h.read(150, SR), 1);
}

#[test]
fn a_formula_across_a_gate_off_holds_the_count() {
    let mut h = upd();
    h.write(35, 0x00, 2);
    let held: Vec<u32> = [35, 100, 1_000].iter().map(|&t| h.read(t, CNT)).collect();
    assert_eq!(held, [3, 3, 3]);
    assert_eq!(h.calls().0, 1, "one read method call after the CEN write");
}

#[test]
fn an_sr_read_memo_serves_until_the_next_wrap_and_evaluates_again_at_it() {
    let mut h = upd();
    assert_eq!(h.read(5, SR), 0);
    assert_eq!(h.read(99, SR), 0);
    assert_eq!(h.calls().1, 1, "green until UIF's set at 100");
    assert_eq!(h.read(100, SR), 1);
    assert_eq!(h.calls().1, 2, "red by its expiry at 100");
    assert_eq!(h.read(500, SR), 1);
    assert_eq!(h.calls().1, 2, "a set latch changes no more");
}

#[test]
fn a_restore_leaves_the_formula_slots_empty_and_the_next_read_refills_them() {
    let mut run = upd();
    assert_eq!(run.read(35, CNT), 3);
    let mut back = run.back();
    assert_eq!(back.calls().0, 1, "the count of the snapshot's copy");
    assert_eq!(back.read(45, CNT), 4);
    assert_eq!(
        back.calls().0,
        2,
        "the empty slot made the read run the read method"
    );
    assert_eq!(back.read(55, CNT), 5);
    assert_eq!(back.calls().0, 2);
}

#[test]
fn a_formula_served_inside_a_frame_gives_the_frame_the_counters_next_change() {
    let mut h = upd();
    assert_eq!(h.read(35, CNT), 3, "the slot filled");
    let place = sim_types::track::RowPlace::new(std::num::NonZeroU32::MIN, 256);
    let (value, _, recorded) =
        sim_types::track::frame(place, &mut Vec::new(), || h.read_now(CNT).unwrap());
    assert_eq!((value, h.calls().0), (3, 1), "served from the slot");
    assert_eq!(
        recorded.expiry.instant(),
        Some(ps(40)),
        "the counter's next edge"
    );
}

/// The register of [`osc::Osc`]: `DIV` sets the divider.
macro_rules! osc_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DIV @ 0x00 reset 0x0 { V @ 0:16 rw; }
        } }
    };
}

/// A FixedClock-shaped producer: its clock output `out` is the root clock divided by `DIV` (+ 1), a `#[continuous]`
/// `pub fn`.
#[sim_regs_macro::model(regs = osc_regs)]
mod osc {
    use crate::State;
    use crate::time::{Anchored, Clock};

    /// The description of the producer.
    pub struct Osc {}

    struct Model {
        divider: State<u32>,
    }

    impl Model {
        /// The root clock divided by `DIV` + 1.
        #[continuous]
        pub fn out(&self) -> Clock {
            Clock::root().divide(*self.divider + 1)
        }

        #[write(DIV)]
        fn write_div(&mut self, req: OscDivWrite) {
            *self.divider = req.written().bits();
        }
    }

    /// The anchored clock of `out`.
    pub(super) fn out(model: &Model) -> Anchored<Clock> {
        model.out()
    }
}

#[test]
fn an_output_continuous_clock_is_handed_over_at_its_first_commit_and_at_each_change() {
    let mut h = Rig::new(osc::Osc::default().create(), Vec::new());
    let freq = |hz: u64| Some(Freq::hz(hz).unwrap());
    assert_eq!(
        h.clocks,
        [(ps(0), freq(1_000_000_000_000))],
        "its first commit"
    );
    h.write(35, 0x00, 1);
    h.write(50, 0x00, 1);
    assert_eq!(
        h.clocks[1..],
        [(ps(35), freq(500_000_000_000))],
        "the change at 35, an equal clock at 50 hands nothing"
    );
    assert_eq!(
        osc::out(h.model()).value_at(ps(37)),
        36,
        "35 edges by 35, then one every 2 ps"
    );
}

#[test]
fn a_formula_read_without_memos_runs_its_read_method_at_the_recorders_instant() {
    let h = upd();
    let table = UpdModel::REGISTERS.expect("a register table");
    let access = Mmio::new(CNT, Size::Word, ps(35));
    let read = || {
        (table.read_pure)(
            h.model(),
            at::<UpdModel>(CNT),
            access,
            &mut crate::ReadMemos::off(),
        )
    };
    let values = sim_types::track::at(ps(35), 0, || [read(), read()]);
    assert_eq!(values, [Some(Ok(3)), Some(Ok(3))]);
    assert_eq!(h.calls().0, 2, "no slot: every read runs the read method");
}

/// The effects booked after a word write of `value` at `offset` at 0 of the `Upd` in `upd` through `host`: whether
/// the instance has outputs or clock work to commit.
fn booked_outputs(
    upd: &mut dyn Instance<Booking>,
    host: &mut Booking,
    offset: u32,
    value: u32,
) -> Option<bool> {
    let access = Mmio::new(offset, Size::Word, Instant::ZERO);
    (upd.write(at::<UpdModel>(offset), access, value, &mut host.env(0))).unwrap();
    host.booked.pop().map(|(_, effects)| effects.outputs)
}

/// The commit, the commit of clocks, and the end of the instant of `slot`.
fn quiet_slot<H: crate::Host>(slot: &mut dyn Instance<H>) {
    let flips = &mut StandInHost::default();
    let _ = slot.commit(flips);
    let _ = slot.commit_clocks(&mut |_, _| {}, flips);
    slot.end_instant(flips);
}

/// `model` in [`SLOT`] started at 0 through `host`, after its first instant.
fn started<M: ModelDef + Send>(model: M, host: &mut Booking) -> Box<dyn Instance<Booking>> {
    let mut slot = crate::instance_of::<M, Booking>(SLOT.row(), model);
    slot.start(&mut host.env(0));
    quiet_slot(&mut *slot);
    slot
}

#[test]
fn a_write_that_turns_a_timeline_trigger_red_ends_the_block_and_one_that_does_not_ends_none() {
    // The commit of the instant schedules the trigger's next change, so the owner reaches the instant's quiet
    // point before the core runs past it (a change one edge later is on the agenda in time).
    let mut host = Booking::default();
    let mut upd = started(upd::Upd::default().create(), &mut host);
    assert_eq!(
        booked_outputs(&mut *upd, &mut host, LOG, 1),
        Some(false),
        "LOG: no trigger reads it"
    );
    assert_eq!(
        booked_outputs(&mut *upd, &mut host, KICK, 5),
        Some(true),
        "KICK: `kicked` reads the stamp"
    );
}

/// The clock work of a touched instance, which the machine skips an instant without: a red trigger or a red anchor
/// has it, a write that leaves both green has none, and a producer of a `#[continuous]` clock output always has it
/// (its clock is handed over by comparison).
#[test]
fn an_instance_has_clock_work_while_a_trigger_or_an_anchor_is_red_and_a_clock_producer_always() {
    let mut host = Booking::default();
    let mut upd = started(upd::Upd::default().create(), &mut host);
    assert!(!upd.has_clock_work(), "committed");
    for (offset, value, work) in [(LOG, 1, false), (WATCH, 1, true), (CNT, 7, true)] {
        let access = Mmio::new(offset, Size::Word, ps(5));
        (upd.write(at::<UpdModel>(offset), access, value, &mut host.env(5))).unwrap();
        assert_eq!(upd.has_clock_work(), work, "after a write of {offset:#x}");
        quiet_slot(&mut *upd);
    }
    let osc = started(osc::Osc::default().create(), &mut host);
    assert!(osc.has_clock_work(), "a clock producer");
}

/// A write of `LOAD` loads the ticker's counter.
macro_rules! ticker_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            LOAD @ 0x0 reset 0x0 { V @ 0:4 rw; }
        } }
    };
}

/// A counter of the root clock divided by 10, wrapping at 9, whose reach of 5 counts `hits`; `LOAD` loads it.
#[sim_regs_macro::model(regs = ticker_regs)]
mod ticker {
    use crate::State;
    use crate::time::{Change, Clock, Counter};

    /// The description of the ticker.
    pub struct Ticker {}

    struct Model {
        hits: State<u32>,
    }

    impl Model {
        #[continuous]
        fn cnt(&self) -> Counter {
            Counter::on(Clock::root().divide(10)).wrap(9)
        }

        #[on(self.cnt().reaches(5))]
        fn hit(&mut self, change: &Change<bool>) {
            if change.to() {
                *self.hits += 1;
            }
        }

        #[write(LOAD)]
        fn load(&mut self, req: TickerLoadWrite) {
            self.cnt_mut().load(req.written().bits());
        }
    }

    /// The reaches of 5.
    pub(super) fn hits(model: &Model) -> u32 {
        *model.hits
    }
}

/// The model of the ticker.
type TickerModel = <ticker::Ticker as Description>::Model;

/// The hot paths of the time forms (coding-guidelines.md "Runtime hygiene"): once warmed, a load (a continuation at
/// the commit), the scheduling of the trigger it re-anchors, the open's expiry check of the due entry, and the
/// trigger's run allocate nothing.
#[test]
fn a_warmed_load_schedule_and_fire_allocates_nothing() {
    let mut host = StandInHost::default();
    let mut m = crate::instance_of::<TickerModel, StandInHost>(
        SLOT.row(),
        ticker::Ticker::default().create(),
    );
    m.start(&mut env(&mut host, Instant::ZERO));
    quiet_slot(&mut *m);
    let load = at::<TickerModel>(0);
    let step = |m: &mut Box<dyn Instance<StandInHost>>, host: &mut StandInHost, i: u64| {
        let t = i * 1_000;
        let access = Mmio::new(0, Size::Word, ps(t));
        m.write(load, access, 1, &mut env(host, ps(t))).unwrap();
        quiet_slot(&mut **m);
        while let Some(at) = m
            .next_timer()
            .map(|(at, _)| at)
            .filter(|&at| at < ps(t + 1_000))
        {
            assert!(m.fire_timer(&mut env(host, at)).ran());
            quiet_slot(&mut **m);
        }
    };
    for i in 1..5 {
        step(&mut m, &mut host, i);
    }
    let hits = |m: &dyn Instance<StandInHost>| {
        let slot = (m as &dyn std::any::Any)
            .downcast_ref::<InstanceOf<TickerModel>>()
            .expect("a ticker");
        ticker::hits(slot.model())
    };
    let before = hits(&*m);
    let info = allocation_counter::measure(|| {
        for i in 5..1_005 {
            step(&mut m, &mut host, i);
        }
    });
    assert_eq!(info.count_total, 0, "{info:?}");
    assert!(hits(&*m) > before, "the trigger ran");
}

/// The formula of `CNT`'s counter read method (a counter as a formula of `now`): none before its memo answered
/// `VIEW_GREENS` reads green since its recording; then its counter's record from the instant asked, the entry listed
/// on every cell the memo read, the memo credited nothing, as for a view; a `CNT` write turns it red, so none
/// again. A register without a formula slot has none.
#[test]
fn a_settled_green_counter_memo_gives_its_formula_and_lists_the_entry_on_its_cells() {
    let entry = EntryIndex::Image(7);
    let cnt = index_of::<UpdModel>(CNT);
    let mut h = upd();
    for t in 1..=crate::track::VIEW_GREENS {
        h.read(u64::from(t), CNT);
    }
    let now = ps(16);
    assert_eq!(
        h.m.formula_green(cnt, entry, now),
        GreenFormula::NotYet,
        "not settled: one recording and VIEW_GREENS - 1 green answers"
    );
    h.read(16, CNT);
    let green = h.m.formula_green(cnt, entry, now);
    let counter = upd::cnt(h.model());
    assert_eq!(green, GreenFormula::Formula(counter.formula(now).unwrap()));
    let tracked = h.instance_mut().tracked();
    assert_eq!(
        tracked.tables().1.greens(read_memo::<UpdModel>(cnt)),
        crate::track::VIEW_GREENS,
        "the formula credits the memo nothing"
    );
    assert!(!tracked.tables().0.mask_of(entry).is_empty(), "listed");
    h.write(20, CNT, 5);
    assert_eq!(
        h.m.formula_green(cnt, entry, ps(20)),
        GreenFormula::NotYet,
        "red after the load"
    );
    assert_eq!(
        h.m.formula_green(index_of::<UpdModel>(ARR), entry, ps(20)),
        GreenFormula::NotYet,
        "no formula slot"
    );
}

/// Counter reads of every kind the register image meets: `FRAC` counts a 48 MHz clock (edges at 62 500 / 3 ps),
/// `PRIV` reads the access's attributes (its memo is direct), `WHOLE` counts every 10 ps; `PLAIN` is storage.
/// `FIELD` reads `WHOLE`'s counter through the read method of its one field, which covers the word, and `PART`
/// through the read method of its 16-bit field `V`, beside its stored bit `F`; each counts its calls. `LEVEL` is a
/// view beside them, which reads 5.
macro_rules! cyc_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            FRAC @ 0x00 reset 0x0 { V @ 0:32 rw; }
            PRIV @ 0x04 reset 0x0 { V @ 0:32 rw; }
            WHOLE @ 0x08 reset 0x0 { V @ 0:32 rw; }
            PLAIN @ 0x0C reset 0x0 { V @ 0:32 rw; }
            FIELD @ 0x10 reset 0x0 { V @ 0:32 rw; }
            PART @ 0x14 reset 0x0 { V @ 0:16 rw; F @ 16 rw; }
            LEVEL @ 0x18 reset 0x0 { V @ 0:8 ro; }
        } }
    };
}

/// The counters of the register image's kinds of counter reads.
#[sim_regs_macro::model(regs = cyc_regs)]
mod cyc {
    use std::cell::Cell;

    use crate::State;
    use crate::time::{Anchored, Clock, Counter};

    /// The description of the counters.
    pub struct Cyc {}

    struct Model {
        field_reads: State<Cell<u32>>,
        part_reads: State<Cell<u32>>,
    }

    impl Model {
        #[continuous]
        fn frac(&self) -> Counter {
            Counter::on(Clock::root().ratio(3, 62_500))
        }

        #[continuous]
        fn whole(&self) -> Counter {
            Counter::on(Clock::root().divide(10))
        }

        #[read(FRAC)]
        fn read_frac(&self) -> Anchored<Counter> {
            self.frac()
        }

        #[read(PRIV)]
        fn read_priv(&self, req: CycPrivRequest) -> Anchored<Counter> {
            let _ = req.attrs();
            self.whole()
        }

        #[read(WHOLE)]
        fn read_whole(&self) -> Anchored<Counter> {
            self.whole()
        }

        #[read(FIELD.V)]
        fn read_field(&self) -> Anchored<Counter> {
            self.field_reads.set(self.field_reads.get() + 1);
            self.whole()
        }

        #[read(PART.V)]
        fn read_part(&self) -> Anchored<Counter> {
            self.part_reads.set(self.part_reads.get() + 1);
            self.whole()
        }

        #[read(LEVEL.V)]
        fn level(&self) -> u8 {
            5
        }
    }

    /// How often the `FIELD` and `PART` read methods ran.
    pub(super) fn calls(model: &Model) -> (u32, u32) {
        (model.field_reads.get(), model.part_reads.get())
    }

    /// The anchored counter of `WHOLE`.
    pub(super) fn whole(model: &Model) -> Anchored<Counter> {
        model.whole()
    }
}

/// The model of the counters.
type CycModel = <cyc::Cyc as Description>::Model;

/// Counter formulas on one model: no formula before the memo of `WHOLE`'s counter read method answered
/// `VIEW_GREENS` reads green, then its record from the instant asked, the entry listed on the memo's cells; none for
/// a counter whose clock has fractional-picosecond edges even when settled and green, none for a register without a
/// formula slot, and a direct memo says so.
#[test]
fn a_counter_memo_gives_a_formula_only_when_settled_whole_and_not_direct() {
    let entry = EntryIndex::Image(1);
    let mut h = Rig::new(cyc::Cyc::default().create(), Vec::new());
    let reads = |h: &mut Rig<CycModel>, from: u32, to: u32| {
        for t in from..to {
            h.run_to(u64::from(t));
            for offset in [0x0, 0x4, 0x8, 0xC] {
                h.read_now(offset).unwrap();
            }
        }
    };
    let greens = crate::track::VIEW_GREENS;
    reads(&mut h, 1, greens + 1);
    let whole = index_of::<CycModel>(0x8);
    let now = h.now;
    assert_eq!(
        h.m.formula_green(whole, entry, now),
        GreenFormula::NotYet,
        "not settled: one recording and VIEW_GREENS - 1 green answers"
    );
    reads(&mut h, greens + 1, greens + 2);
    let now = h.now;
    let record = cyc::whole(h.model()).formula(now).unwrap();
    assert_eq!(
        h.m.formula_green(whole, entry, now),
        GreenFormula::Formula(record)
    );
    let listed = h.instance_mut().tracked().tables().0.mask_of(entry).len();
    assert!(listed > 0, "listed on the memo's cells");
    let other = EntryIndex::Image(2);
    let cases = [
        (0x0, GreenFormula::NotYet, "48 MHz"),
        (0x4, GreenFormula::Direct, "direct"),
        (0xC, GreenFormula::NotYet, "no formula slot"),
    ];
    for (offset, expected, what) in cases {
        let index = index_of::<CycModel>(offset);
        let got = h.m.formula_green(index, other, now);
        assert_eq!(got, expected, "{what}");
    }
    assert_eq!(
        h.instance_mut().tracked().tables().0.mask_of(other),
        [],
        "listed on nothing"
    );
}

/// A word read of the register at `offset` of `model` at `now` with memos off: each read runs its read method.
fn read_off(model: &CycModel, offset: u32, now: Instant) -> Option<crate::Response> {
    let table = CycModel::REGISTERS.expect("a register table");
    sim_types::track::at(now, 0, || {
        let access = Mmio::new(offset, Size::Word, now);
        let memos = &mut crate::ReadMemos::off();
        (table.read_pure)(model, at::<CycModel>(offset), access, memos)
    })
}

/// Reads of `FIELD`, `PART` (its `F` set), and `LEVEL` of `h` at every 10 ps from 10 ps for `n` counts: a new count
/// each time, `PART` the count beside `F`, `LEVEL` 5; the last count.
fn cyc_reads(h: &mut Rig<CycModel>, n: u32) -> u32 {
    let mut last = None;
    for t in 1..=n {
        let field = h.read(u64::from(t) * 10, 0x10);
        assert_eq!(h.read_now(0x14).unwrap(), (1 << 16) | field, "at {t}");
        assert_eq!(h.read_now(0x18).unwrap(), 5, "the view at {t}");
        assert!(last < Some(field), "a new count at {t}");
        last = Some(field);
    }
    last.expect("a count")
}

/// A field read method that returns an anchored counter is a formula like a register's read method (time.md
/// "Timelines": `#[read(CNT.CNT)]` costs a formula, not a model call), on a field that covers its register's word
/// (`FIELD.V`) as on one narrower than the word (`PART.V`, beside the stored bit `F`): reads of each at every count
/// run its method once, the narrow one's value the count beside `F`, and each settled green memo gives the counter's
/// record in its field, `PART`'s with `F`. A write of `F` ends `PART`'s memo: the next read runs its method again and
/// gives the count without `F`. With memos off, a read of `PART` runs its method and gives the count beside `F`. The
/// view `LEVEL` beside them reads its method's value.
#[test]
fn a_counter_read_method_of_a_field_is_a_formula_in_its_field() {
    let mut h = Rig::new(cyc::Cyc::default().create(), Vec::new());
    h.write(0, 0x14, 1 << 16);
    let greens = crate::track::VIEW_GREENS;
    let last = cyc_reads(&mut h, greens + 1);
    assert_eq!(
        cyc::calls(h.model()),
        (1, 1),
        "FIELD and PART from their formula slots"
    );
    let now = h.now;
    let record = cyc::whole(h.model()).formula(now).unwrap();
    let (field, part) = (index_of::<CycModel>(0x10), index_of::<CycModel>(0x14));
    assert_eq!(
        h.m.formula_green(field, EntryIndex::Image(1), now),
        GreenFormula::Formula(record)
    );
    assert_eq!(
        h.m.formula_green(part, EntryIndex::Image(2), now),
        GreenFormula::Formula(record.in_field((0xFFFF, 0), 1 << 16)),
        "the count in V beside F"
    );
    let off = read_off(h.model(), 0x14, now);
    assert_eq!(
        off,
        Some(Ok((1 << 16) | last)),
        "memos off: the count beside F"
    );
    let later = u64::from(greens + 2) * 10;
    h.write(later, 0x14, 0);
    let count = h.read(later, 0x10);
    assert_eq!(h.read_now(0x14).unwrap(), count, "F written 0");
    assert_eq!(
        cyc::calls(h.model()),
        (1, 3),
        "PART's method again, after the read with memos off"
    );
}
