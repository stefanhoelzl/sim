//! The order of actions in one instant (instants.md "The order of actions in one instant").
//!
//! The core's accesses at an instant run before the hardware actions due then; among those, the slots that master
//! the bus come first, then the others, each group in slot order; one model's actions run in the source order of
//! their `#[on]` methods, each seeing the writes of the earlier ones.

use sim_machine::{Machine, Memory};
use sim_periph::time::{Step, Timeline, TimelineExt};
use sim_periph::{Instant, SimDuration};
use sim_periph_generic::FixedClock;

use crate::desc::{Held, TestBoard};
use crate::models::latch::Latch;
use crate::support::{DEV, FLASH, us};

/// The core's clock (1 MHz: one cycle per microsecond).
const HZ: u64 = 1_000_000;

/// `movs r0, #0x40; lsls r0, r0, #24`: `r0` = [`DEV`].
const DEV_IN_R0: [u16; 2] = [0x2040, 0x0600];
/// `str r1, [r0]`.
pub(crate) const STORE: u16 = 0x6001;
/// `ldr r1, [r0]`.
const LOAD: u16 = 0x6801;

/// A core program: `r0` = [`DEV`], `r1` = `value`, eight NOPs, `op` (an access to [`DEV`]), then `b .`.
pub(crate) fn image(value: u8, op: u16) -> Vec<u8> {
    let entry = FLASH + 0x11;
    let mut code: Vec<u16> = DEV_IN_R0.to_vec();
    code.push(0x2100 | u16::from(value)); // movs r1, #value
    code.extend([0xBF00; 8]);
    code.extend([op, 0xE7FE]);
    let vectors = [0x2001_0000, entry, entry, entry];
    let words = vectors.iter().flat_map(|w: &u32| w.to_le_bytes());
    words
        .chain(code.iter().flat_map(|h| h.to_le_bytes()))
        .collect()
}

/// A machine whose core at [`HZ`] runs `program`, its parts added by `parts` (the first mapped one at [`DEV`]).
pub(crate) fn machine(
    program: &[u8],
    parts: impl FnOnce(&mut TestBoard, &Held<FixedClock>),
) -> Machine {
    let (mut d, hclk) = TestBoard::clocked(HZ);
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    parts(&mut d, &hclk);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, program));
    m
}

/// True from `at` on, or never: a one-shot hardware event.
pub(crate) fn once(at: Option<Instant>) -> impl Timeline<Value = bool> {
    match at {
        Some(at) => Step::now(false).then_at(at, true).left(),
        None => Step::now(false).right(),
    }
}

/// Records the instant of the first access to its register (a read answers 0).
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod first_access {
    use sim_periph::Instant;
    use sim_periph::time::Stamp;

    /// The recorder's description.
    pub struct FirstAccess {}

    struct Model {
        at: Stamp,
    }

    impl Model {
        #[read(REG.V)]
        fn read(&mut self) -> u32 {
            self.first();
            0
        }

        #[write(REG.V)]
        fn written(&mut self) {
            self.first();
        }
    }

    impl Model {
        /// Records the first access.
        fn first(&mut self) {
            if self.at.is_none() {
                self.at.record();
            }
        }

        /// The instant of the first access.
        pub(crate) fn at(&self) -> Option<Instant> {
            *self.at
        }
    }
}

/// The instant of the core's access `op` in [`image`] (the core's timing does not depend on the model it reaches).
pub(crate) fn access_at(op: u16) -> Instant {
    let mut stamp = None;
    let mut m = machine(&image(1, op), |d, _| {
        stamp = Some(d.mapped("stamp", first_access::FirstAccess::default(), DEV, 4));
    });
    let stamp = stamp.unwrap().handle(&m);
    m.run_for(us(100)).unwrap();
    m.model(stamp).at().unwrap()
}

/// A receive data register with room for one item: hardware pushes item 2 at `arrive` (a full register overruns and
/// drops it), a read pops the item (0 if empty). It holds item 1 at the start.
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod rx {
    use sim_periph::time::Stamp;
    use sim_periph::{Instant, State};

    use super::once;

    /// The register's description.
    pub struct Rx {
        /// When item 2 arrives.
        #[default(None)]
        arrive: Option<Instant>,
    }

    struct Model {
        #[default(Some(1))]
        rdr: State<Option<u32>>,
        overrun: State<bool>,
        popped: State<Vec<(u32, Instant)>>,
        /// The instant of the last pop.
        at: Stamp,
    }

    impl Model {
        #[on(once(*self.arrive))]
        fn arrive(&mut self) {
            if self.rdr.is_some() {
                *self.overrun = true;
            } else {
                *self.rdr = Some(2);
            }
        }

        #[read(REG.V)]
        fn pop(&mut self) -> u32 {
            let item = self.rdr.take().unwrap_or(0);
            self.at.record();
            self.popped.push((item, self.at.expect("recorded")));
            item
        }
    }

    impl Model {
        /// The items popped, each with its instant.
        pub(crate) fn popped(&self) -> &[(u32, Instant)] {
            &self.popped
        }

        /// The item held, and whether one overran.
        pub(crate) fn held(&self) -> (Option<u32>, bool) {
            (*self.rdr, *self.overrun)
        }
    }
}

/// A counter (`TIM`'s `CNT`) with a slave-mode reset at `reset` (to 0) and a writable count. It counts 9 at the
/// start.
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod count {
    use sim_periph::time::Stamp;
    use sim_periph::{FieldWrite, Instant, State};

    use super::once;

    /// The counter's description.
    pub struct Count {
        /// When the slave-mode reset comes.
        #[default(None)]
        reset: Option<Instant>,
    }

    struct Model {
        #[default(9)]
        cnt: State<u32>,
        written_at: Stamp,
    }

    impl Model {
        #[on(once(*self.reset))]
        fn slave_reset(&mut self) {
            *self.cnt = 0;
        }

        #[read(REG.V)]
        fn count_read(&self) -> u32 {
            *self.cnt
        }

        #[write(REG.V)]
        fn count_written(&mut self, req: FieldWrite<CountReg, u32>) {
            *self.cnt = req.written();
            self.written_at.record();
        }
    }

    impl Model {
        /// The count.
        pub(crate) fn cnt(&self) -> u32 {
            *self.cnt
        }

        /// The instant of the last write.
        pub(crate) fn written_at(&self) -> Option<Instant> {
            *self.written_at
        }
    }
}

/// The period, in edges, of the bus-master models' triggers on a clock.
const TICK: u64 = 4;

/// Where an action of [`target::Target`] or [`beat::Beat`] is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Due {
    /// Never.
    Never,
    /// Once, at this instant.
    At(Instant),
    /// At every [`TICK`]-th edge count of the clock input, from its edge [`TICK`] on.
    Input,
    /// At every [`TICK`]-th edge count of the model's own clock (at [`HZ`]; off for every other due), from its
    /// edge [`TICK`] on.
    Own,
}

impl Due {
    /// The instant of a one-shot action.
    const fn at(self) -> Option<Instant> {
        match self {
            Self::At(at) => Some(at),
            _ => None,
        }
    }

    /// The edge count of the first match on a clock.
    fn first_tick(self) -> Option<u64> {
        matches!(self, Self::Input | Self::Own).then_some(TICK)
    }

    /// Whether the model's own clock runs.
    fn own(self) -> sim_periph::ClockEnable {
        sim_periph::ClockEnable::from(matches!(self, Self::Own))
    }
}

/// A bus master's target: its register holds `value` (each write's instant in `writes`); its own action records the
/// value it sees then, with its instant.
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod target {
    use sim_periph::time::{Anchored, Stamp};
    use sim_periph::{Clock, FieldWrite, Instant, Polled, State};

    use super::{Due, HZ, TICK, once};
    use crate::models::{due, hz};

    /// The target's description.
    pub struct Target {
        /// When its own action is due.
        #[default(Due::Never)]
        due: Due,
    }

    struct Model {
        value: State<u32>,
        writes: State<Vec<Instant>>,
        seen: State<Vec<(u32, Instant)>>,
        /// The instant of the last write or own action.
        last_at: Stamp,
        pub clk: Polled<Clock>,
        /// The edge count of the clock of `due` at which the trigger matches next.
        #[default(self.due.first_tick())]
        tick_at: State<Option<u64>>,
    }

    impl Model {
        #[on(once(self.due.at()))]
        fn at(&mut self) {
            self.see();
        }

        #[on(due(self.tick_clock(), *self.tick_at))]
        fn tick(&mut self) {
            self.see();
            *self.tick_at = self.tick_at.map(|n| n + TICK);
        }

        #[continuous]
        fn osc(&self) -> Clock {
            hz(HZ).gate(self.due.own())
        }

        #[read(REG.V)]
        fn value_read(&self) -> u32 {
            *self.value
        }

        #[write(REG.V)]
        fn written(&mut self, req: FieldWrite<TargetReg, u32>) {
            *self.value = req.written();
            self.last_at.record();
            self.writes.push(self.last_at.expect("recorded"));
        }
    }

    impl Model {
        /// The clock the trigger counts on: the own clock or the clock input.
        fn tick_clock(&self) -> Anchored<Clock> {
            match *self.due {
                Due::Own => self.osc(),
                _ => *self.clk,
            }
        }

        /// Records what the target sees now.
        fn see(&mut self) {
            let value = *self.value;
            self.last_at.record();
            self.seen.push((value, self.last_at.expect("recorded")));
        }

        /// What its own actions saw, each with its instant.
        pub(crate) fn seen(&self) -> Vec<(u32, Instant)> {
            self.seen.to_vec()
        }

        /// The instants of the writes to it.
        pub(crate) fn writes(&self) -> Vec<Instant> {
            self.writes.to_vec()
        }
    }
}

/// A bus master: each beat reads the target's register ([`DEV`]) into `saw`, with its instant, then writes its beat
/// number there.
#[sim_regs_macro::model]
pub mod beat {
    use sim_periph::model::Effects;
    use sim_periph::time::Anchored;
    use sim_periph::{
        Bus, Clock, Instant, MasterAccess, Polled, Size, State, access::NeutralAttrs,
    };
    use sim_types::Addr;

    use super::{DEV, Due, HZ, TICK, once};
    use crate::models::{due, hz};

    /// The master's description.
    pub struct Beat {
        /// When it beats.
        #[default(Due::Never)]
        due: Due,
    }

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        beats: State<u32>,
        saw: State<Vec<(u32, Instant)>>,
        pub clk: Polled<Clock>,
        /// The edge count of the clock of `due` at which the trigger matches next.
        #[default(self.due.first_tick())]
        tick_at: State<Option<u64>>,
    }

    impl Model {
        #[on(once(self.due.at()))]
        fn at(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            self.beat(fx.instant(), bus);
        }

        #[on(due(self.tick_clock(), *self.tick_at))]
        fn tick(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            self.beat(fx.instant(), bus);
            *self.tick_at = self.tick_at.map(|n| n + TICK);
        }

        #[continuous]
        fn osc(&self) -> Clock {
            hz(HZ).gate(self.due.own())
        }
    }

    impl Model {
        /// The clock the trigger counts on: the own clock or the clock input.
        fn tick_clock(&self) -> Anchored<Clock> {
            match *self.due {
                Due::Own => self.osc(),
                _ => *self.clk,
            }
        }

        fn beat(&mut self, now: Instant, bus: &mut dyn Bus) {
            let access = MasterAccess {
                addr: Addr::new(DEV),
                size: Size::Word,
                now,
                attrs: NeutralAttrs::PRIVILEGED,
            };
            self.saw.push((bus.on(()).read(access).unwrap(), now));
            *self.beats += 1;
            bus.on(()).write(access, *self.beats).unwrap();
        }

        /// What each beat read, with its instant.
        pub(crate) fn saw(&self) -> Vec<(u32, Instant)> {
            self.saw.to_vec()
        }
    }
}

/// A target registered before its master (so the target has the lower slot), both due by their `due`, on a core
/// running `program`, clocked by the core's clock; run for 20 us.
fn master_and_target(program: &[u8], target: Due, beat: Due) -> Seen {
    let mut placed = None;
    let mut m = machine(program, |d, hclk| {
        let t = target::Target::builder().due(target).build();
        let t = d.mapped("target", t, DEV, 4);
        let b = d.part("beat", beat::Beat::builder().due(beat).build());
        d.bus.input(b.port(()));
        hclk.clock().to(t.clk());
        hclk.clock().to(b.clk());
        placed = Some((t, b));
    });
    let (t, b) = placed.unwrap();
    let (t, b) = (t.handle(&m), b.handle(&m));
    m.run_for(us(20)).unwrap();
    Seen {
        target: m.model(t).seen(),
        writes: m.model(t).writes(),
        beats: m.model(b).saw(),
    }
}

/// What [`master_and_target`] records: the target's own actions and the instants of the writes to it, and the
/// master's beats, each value with its instant.
struct Seen {
    target: Vec<(u32, Instant)>,
    writes: Vec<Instant>,
    beats: Vec<(u32, Instant)>,
}

impl Seen {
    /// The values of the first two actions of the target and of the master, and whether each pair fell at one
    /// instant.
    fn first_two(&self) -> ([u32; 2], [u32; 2], bool) {
        let (t, b) = (&self.target[..2], &self.beats[..2]);
        let together = t.iter().zip(b).all(|(t, b)| t.1 == b.1);
        ([t[0].0, t[1].0], [b[0].0, b[1].0], together)
    }
}

/// The core spinning: `b .` after the set-up, no access.
fn spinning() -> Vec<u8> {
    image(0, 0xBF00)
}

#[test]
fn a_flag_hardware_sets_while_the_core_clears_it_stays_set() {
    let t = access_at(STORE);
    let mut latch = None;
    let mut m = machine(&image(1, STORE), |d, _| {
        latch = Some(d.mapped("latch", Latch::set_at(t), DEV, 4));
    });
    let latch = latch.unwrap().handle(&m);
    m.run_for(us(100)).unwrap();
    let latch = m.model(latch);
    assert_eq!(
        latch.cleared_at(),
        Some(t),
        "the clear at the instant the hardware sets it"
    );
    assert!(
        latch.flag(),
        "the hardware action runs after the clearing write"
    );
}

#[test]
fn a_read_at_an_items_arrival_takes_the_old_item_and_the_new_one_stays() {
    let t = access_at(LOAD);
    let mut rx = None;
    let mut m = machine(&image(1, LOAD), |d, _| {
        let model = rx::Rx::builder().arrive(Some(t)).build();
        rx = Some(d.mapped("rx", model, DEV, 4));
    });
    let rx = rx.unwrap().handle(&m);
    m.run_for(us(100)).unwrap();
    let rx = m.model(rx);
    assert_eq!(rx.popped(), [(1, t)], "the read pops first");
    assert_eq!(rx.held(), (Some(2), false), "the new item stays");
}

#[test]
fn a_reset_and_a_count_write_at_one_instant_leave_the_resets_value() {
    let t = access_at(STORE);
    let mut count = None;
    let mut m = machine(&image(5, STORE), |d, _| {
        let model = count::Count::builder().reset(Some(t)).build();
        count = Some(d.mapped("count", model, DEV, 4));
    });
    let count = count.unwrap().handle(&m);
    m.run_for(us(100)).unwrap();
    let count = m.model(count);
    assert_eq!(count.written_at(), Some(t));
    assert_eq!(count.cnt(), 0, "the reset runs after the write");
}

#[test]
fn a_masters_beat_runs_before_the_targets_own_action_of_its_instant() {
    let t = Instant::from_ps(10_000_000);
    let seen = master_and_target(&spinning(), Due::At(t), Due::At(t));
    assert_eq!(
        seen.beats,
        [(0, t)],
        "the beat first, though the target has the lower slot"
    );
    assert_eq!(
        seen.target,
        [(1, t)],
        "the target's action sees the beat's write"
    );
}

#[test]
fn the_cores_access_runs_before_a_masters_beat_of_its_instant_and_the_beat_sees_it() {
    let t = access_at(STORE);
    let seen = master_and_target(&image(3, STORE), Due::Never, Due::At(t));
    assert_eq!(
        seen.writes,
        [t, t],
        "the core's store at t, then the beat's"
    );
    assert_eq!(
        seen.beats,
        [(3, t)],
        "the beat reads what the core wrote at its instant"
    );
    assert_eq!(seen.target, []);
}

#[test]
fn a_masters_trigger_on_a_shared_clock_fires_first_at_every_match() {
    let (target, beats, together) =
        master_and_target(&spinning(), Due::Input, Due::Input).first_two();
    assert!(together, "the two models' matches fall at one instant each");
    assert_eq!(
        target,
        [1, 2],
        "at each match the target sees the beat of that match"
    );
    assert_eq!(beats, [0, 1]);
}

#[test]
fn a_masters_trigger_on_its_own_clock_fires_first_at_every_match() {
    let (target, beats, together) = master_and_target(&spinning(), Due::Own, Due::Own).first_two();
    assert!(together, "the two models' matches fall at one instant each");
    assert_eq!(
        target,
        [1, 2],
        "the machine orders the triggers by key: the master's first"
    );
    assert_eq!(beats, [0, 1]);
}

/// Two actions of one model at one instant `at`, their timelines written in the reverse of their method order:
/// `first` writes `x`, `second` records the `x` it sees.
#[sim_regs_macro::model]
pub mod pair {
    use sim_periph::time::Timeline;
    use sim_periph::{Instant, State};

    use super::once;

    /// The pair's description.
    pub struct Pair {
        /// When both are due.
        #[default(None)]
        at: Option<Instant>,
    }

    struct Model {
        x: State<u32>,
        log: State<Vec<(char, u32)>>,
    }

    impl Model {
        /// When `second` is due.
        fn second_due(&self) -> impl Timeline<Value = bool> {
            once(*self.at)
        }

        /// When `first` is due.
        fn first_due(&self) -> impl Timeline<Value = bool> {
            once(*self.at)
        }

        #[on(self.first_due())]
        fn first(&mut self) {
            *self.x = 1;
            let x = *self.x;
            self.log.push(('1', x));
        }

        #[on(self.second_due())]
        fn second(&mut self) {
            let x = *self.x;
            self.log.push(('2', x));
        }
    }

    impl Model {
        /// What ran, with the `x` it saw.
        pub(crate) fn log(&self) -> &[(char, u32)] {
            &self.log
        }
    }
}

#[test]
fn two_triggers_of_one_model_at_one_instant_run_in_method_order() {
    let at = Instant::from_ps(5_000_000);
    let pair = pair::Pair::builder().at(Some(at)).build();
    let mut placed = None;
    let mut m = machine(&spinning(), |d, _| placed = Some(d.part("pair", pair)));
    let pair = placed.unwrap().handle(&m);
    m.run_for(us(10)).unwrap();
    assert_eq!(
        m.model(pair).log(),
        [('1', 1), ('2', 1)],
        "method order; the second sees the first's write"
    );
}

/// A model whose `#[on]` methods in source order are a trigger, an input reaction and a trigger, all at `at`, mapped
/// at [`DEV`]: a write to its register logs as well. `log`: what ran, in order.
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod mixed {
    use sim_periph::{Instant, Level, Sampled, State};

    use super::once;

    /// The model's description.
    pub struct Mixed {
        /// When its triggers are due.
        #[default(None)]
        at: Option<Instant>,
    }

    struct Model {
        pub inp: Sampled<Level>,
        log: State<Vec<char>>,
    }

    impl Model {
        #[on(once(*self.at))]
        fn early(&mut self) {
            self.log.push('e');
        }

        #[on(inp)]
        fn inp(&mut self) {
            self.log.push('i');
        }

        #[on(once(*self.at))]
        fn late(&mut self) {
            self.log.push('l');
        }

        #[write(REG.V)]
        fn written(&mut self) {
            self.log.push('w');
        }
    }

    impl Model {
        /// What ran, in order.
        pub(crate) fn log(&self) -> &[char] {
            &self.log
        }
    }
}

/// Raises its output at `at`.
#[sim_regs_macro::model]
pub mod raise {
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{Instant, Level};

    /// The model's description.
    pub struct Raise {
        /// When the output goes high.
        #[default(Instant::MAX)]
        at: Instant,
    }

    struct Model {}

    impl Model {
        /// Low, then high from `at` on.
        #[must_use]
        pub fn out(&self) -> impl Timeline<Value = Level> {
            Step::now(Level::Low).then_at(*self.at, Level::High)
        }
    }
}

/// model.md "The order of actions in one instant": the core's access at an instant comes first, then the model's
/// actions due then, each once, in the source order of their `#[on]` methods: a trigger, the reaction to an input
/// sampled then, and another trigger, whatever put each on the agenda.
#[test]
fn the_cores_access_comes_first_then_a_models_actions_run_once_each_in_source_order() {
    let t = access_at(STORE);
    let mixed = mixed::Mixed::builder().at(Some(t)).build();
    let raise = raise::Raise::builder()
        .at(t - SimDuration::from_ps(1))
        .build();
    let mut placed = None;
    let mut m = machine(&image(1, STORE), |d, _| {
        let mixed = d.mapped("mixed", mixed, DEV, 4);
        let raise = d.part("raise", raise);
        raise.out().to(mixed.inp());
        placed = Some(mixed);
    });
    let mixed = placed.unwrap().handle(&m);
    m.run_for(us(100)).unwrap();
    assert_eq!(m.model(mixed).log(), ['w', 'e', 'i', 'l']);
}
