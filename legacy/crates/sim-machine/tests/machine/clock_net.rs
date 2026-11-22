//! A clock net takes the net change of the instant (ports.md "Clock ports").
//!
//! A sequence of producer forms within one model's pass of an instant that ends where it began neither continues
//! the anchored clock nor notifies the receivers; a real change takes effect at that instant, and a receiver whose
//! clock input reacts reacts once, 1 ps later: the input is a `Sampled<Clock>` on the root clock with `k = 1`
//! (ports.md "Sampled inputs"). One source per clock (timelines.md "One source per clock"): the anchored clock the
//! producer counts on and the one its clock net delivers are one, and a chain of producers takes effect hop by hop in
//! one instant. A static loop of clock nets does not build.

use sim_machine::{BuildError, Handle, Machine, Memory, Recorder};
use sim_periph::time::{Anchored, Clock, Timeline};
use sim_periph::{Freq, Instant, SimDuration};
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

use crate::desc::{Held, TestBoard};
use crate::profile_models::calls_of;
use crate::support::{DEV, FLASH, load_spin};

use fixed::Fixed;
use half::Half;
use loop_half::{Drives, LoopHalf};
use source::Source;
use spy::Spy;
use tally::Tally;

/// Write flag: the model takes the value back in the reaction to its own change through its input (a second
/// change, 1 ps later).
const BOUNCE: u32 = 0x100;

/// Write flag: the model flips its own input for [`SPIN`] hops (`flop` wired to `flip`), 1 ps each.
const OSCILLATE: u32 = 0x200;

/// The hops of the loop through the model's own input.
const SPIN: u32 = 10;

/// The period of the triggers of [`Source`], [`Spy`] and [`Half`], in edges of the clock.
const TICK: u64 = 4;

/// The instant of the write, inside the eleventh 100 MHz cycle.
const AT: u64 = 105_000;

/// Drives a clock net from its register (level in bits 1:0): 100 MHz, 50 MHz, or off (the 100 MHz clock gated off,
/// so off and on again is a gate: it resumes at the parent's next edge). With [`BOUNCE`] it reacts to its own change
/// (`armed` wired to `undo`) by restoring the previous level: the net is driven `A -> B -> A`, the way back 1 ps
/// later. With [`OSCILLATE`], `flop` is the inverse of `flip` for [`SPIN`] changes of `flip`, then follows it. Built
/// with an `away` level ([`Source::bouncing`]), two triggers of its own at [`AT`] drive it `A -> B -> A` in its pass
/// of that instant. A trigger on its own `out` matches every [`TICK`] edges of it (`ticks`: the instants, ps).
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod source {
    use sim_periph::model::Effects;
    use sim_periph::time::{ClockEnable, Stamp, Step, Timeline};
    use sim_periph::{Clock, FieldWrite, Instant, Level, Sampled, State};

    use super::{AT, BOUNCE, OSCILLATE, SPIN, TICK};
    use crate::models::{due, hz};

    /// The clock of level `i`.
    fn level(i: usize) -> sim_periph::time::Clock {
        match i {
            0 => hz(100_000_000),
            1 => hz(50_000_000),
            _ => hz(100_000_000).gate(ClockEnable::Disabled),
        }
    }

    /// True from [`AT`] on: the instant of the bounce of a source with an `away` level.
    fn bounce_at() -> impl Timeline<Value = bool> {
        Step::now(false).then_at(Instant::from_ps(AT), true)
    }

    /// The source's description.
    pub struct Source {
        /// The level it starts at.
        #[default(0)]
        start: usize,
        /// The level its triggers at [`AT`] go to and back from.
        #[default(None)]
        away: Option<usize>,
    }

    struct Model {
        #[default(*self.start)]
        level: State<usize>,
        #[default(*self.start)]
        restore: State<usize>,
        bounce: State<bool>,
        pub undo: Sampled<Level>,
        spin: State<u32>,
        pub flip: Sampled<Level>,
        /// The edge count of `out` at which the trigger matches next.
        #[default(TICK)]
        tick_at: State<u64>,
        ticks: State<Vec<u64>>,
        /// The instant of the last reaction.
        at: Stamp,
    }

    impl Model {
        /// The clock of the current level.
        #[continuous]
        pub fn out(&self) -> Clock {
            level(*self.level)
        }

        /// High while the bounce through `undo` is pending.
        #[must_use]
        pub fn armed(&self) -> Level {
            Level::from(*self.bounce)
        }

        /// The inverse of `flip` while spinning, then `flip`.
        #[must_use]
        pub fn flop(&self) -> Level {
            Level::from((*self.spin > 0) != self.flip.is_high())
        }

        #[on(flip)]
        fn flip(&mut self) {
            *self.spin = self.spin.saturating_sub(1);
        }

        #[on(due(self.out(), Some(*self.tick_at)))]
        fn tick(&mut self, fx: &mut Effects) {
            self.at.record();
            self.ticks.push(self.at.expect("recorded").as_ps());
            *self.tick_at = fx.value(&self.out()) + TICK;
        }

        #[on(undo)]
        fn undo(&mut self) {
            if self.undo.is_high() {
                *self.level = *self.restore;
                *self.bounce = false;
            }
        }

        #[on(bounce_at(), when = self.away.is_some())]
        fn go_away(&mut self) {
            *self.restore = *self.level;
            *self.level = self.away.unwrap_or(*self.level);
        }

        #[on(bounce_at(), when = self.away.is_some())]
        fn come_back(&mut self) {
            *self.level = *self.restore;
        }

        #[read(REG.V)]
        fn level_value(&self) -> u32 {
            u32::try_from(*self.level).unwrap_or(u32::MAX)
        }

        #[write(REG.V)]
        fn level_written(&mut self, req: FieldWrite<SourceReg, u32>) {
            let v = req.written();
            let level = usize::try_from(v & 3).unwrap_or(0).min(2);
            *self.restore = *self.level;
            *self.level = level;
            *self.bounce = v & BOUNCE != 0 && level != *self.restore;
            if v & OSCILLATE != 0 {
                *self.spin = SPIN;
            }
        }
    }

    impl Model {
        /// The instants (ps) its trigger on `out` matched.
        pub(crate) fn ticks(&self) -> &[u64] {
            &self.ticks
        }

        /// The hops of the loop through `flip` left.
        pub(crate) fn spin(&self) -> u32 {
            *self.spin
        }
    }

    impl Source {
        /// At level `start`.
        pub(crate) fn at_level(start: usize) -> Self {
            Self::builder().start(start).build()
        }

        /// At level `start`; at [`AT`] its triggers drive it to level `away` and back, in its pass of that instant.
        pub(crate) fn bouncing(start: usize, away: usize) -> Self {
            Self::builder().start(start).away(Some(away)).build()
        }
    }
}

/// A receiver of the clock net: logs the instants (ps) its clock input changed, a reaction, so the input is a
/// `Sampled<Clock>` (ports.md "Clock ports"). A trigger on the input matches at every [`TICK`]-th edge count of it
/// (`ticks`: the instants, ps).
#[sim_regs_macro::model]
pub mod spy {
    use sim_periph::time::{Anchored, Stamp};
    use sim_periph::{Clock, Sampled, State};

    use super::TICK;
    use crate::models::due;

    /// The spy's description.
    pub struct Spy {}

    struct Model {
        pub clk: Sampled<Clock>,
        log: State<Vec<u64>>,
        /// The edge count of `clk` at which the trigger matches next.
        #[default(TICK)]
        tick_at: State<u64>,
        ticks: State<Vec<u64>>,
        /// The instant of the last reaction.
        at: Stamp,
    }

    impl Model {
        #[on(clk)]
        fn clk(&mut self) {
            self.at.record();
            self.log.push(self.at.expect("recorded").as_ps());
        }

        #[on(due(*self.clk, Some(*self.tick_at)))]
        fn tick(&mut self) {
            self.at.record();
            self.ticks.push(self.at.expect("recorded").as_ps());
            *self.tick_at += TICK;
        }
    }

    impl Model {
        /// Its clock input.
        pub(crate) fn clock(&self) -> Anchored<Clock> {
            *self.clk
        }

        /// The instants (ps) it reacted to a change of its clock.
        pub(crate) fn log(&self) -> &[u64] {
            &self.log
        }

        /// The instants (ps) its trigger on `clk` matched.
        pub(crate) fn ticks(&self) -> &[u64] {
            &self.ticks
        }
    }
}

/// Halves the frequency of its clock input onto `out` (a prescaler; the input does not react, so it is a
/// `Polled<Clock>`). A trigger on its own `out` matches every [`TICK`] edges of it (`ticks`: the instants, ps).
#[sim_regs_macro::model]
pub mod half {
    use sim_periph::model::Effects;
    use sim_periph::time::Stamp;
    use sim_periph::{Clock, Polled, State};

    use super::TICK;
    use crate::models::due;

    /// The prescaler's description.
    pub struct Half {}

    struct Model {
        pub clk: Polled<Clock>,
        /// The edge count of `out` at which the trigger matches next.
        #[default(TICK)]
        tick_at: State<u64>,
        ticks: State<Vec<u64>>,
        /// The instant of the last reaction.
        at: Stamp,
    }

    impl Model {
        /// Half the input clock.
        #[continuous]
        pub fn out(&self) -> Clock {
            Clock::from(*self.clk).divide(2)
        }

        #[on(due(self.out(), Some(*self.tick_at)))]
        fn tick(&mut self, fx: &mut Effects) {
            self.at.record();
            self.ticks.push(self.at.expect("recorded").as_ps());
            *self.tick_at = fx.value(&self.out()) + TICK;
        }
    }

    impl Model {
        /// The instants (ps) its trigger on `out` matched.
        pub(crate) fn ticks(&self) -> &[u64] {
            &self.ticks
        }
    }
}

/// A consumer whose `#[continuous]` counter counts the edges of its clock input (timelines.md "One source per
/// clock": the consumer's `#[continuous]` methods that read a delivered clock continue at the delivery's instant).
#[sim_regs_macro::model]
pub mod tally {
    use sim_periph::time::{Anchored, Counter};
    use sim_periph::{Clock, Polled};

    /// The tally's description.
    pub struct Tally {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl Model {
        #[continuous]
        fn cnt(&self) -> Counter {
            Counter::on(*self.clk)
        }
    }

    impl Model {
        /// The edges of its clock input.
        pub(crate) fn count(&self) -> Anchored<Counter> {
            self.cnt()
        }
    }
}

/// One half of a two-model clock loop: its output clock runs as `drives` says.
#[sim_regs_macro::model]
pub mod loop_half {
    use sim_periph::time::ClockEnable;
    use sim_periph::{Clock, Polled};

    use crate::models::hz;

    /// What one half of a two-model clock loop drives: its input's state, its inverse, or always on.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Drives {
        /// On while its input runs.
        Follower,
        /// On while its input stands.
        Inverter,
        /// Always on.
        On,
    }

    /// The loop half's description.
    pub struct LoopHalf {
        drives: Drives,
    }

    struct Model {
        pub inp: Polled<Clock>,
    }

    impl Model {
        /// 1 MHz, gated as `drives` says.
        #[continuous]
        pub fn out(&self) -> Clock {
            let runs = self.inp.freq().is_some();
            let on = match *self.drives {
                Drives::Follower => runs,
                Drives::Inverter => !runs,
                Drives::On => true,
            };
            hz(1_000_000).gate(ClockEnable::from(on))
        }
    }

    impl LoopHalf {
        /// Driving as `drives` says.
        pub(crate) fn of(drives: Drives) -> Self {
            Self::builder().drives(drives).build()
        }
    }
}

/// A FixedClock-shaped producer: its clock output is the root clock at 100 MHz, at 50 MHz while its register
/// holds 1 (a `#[continuous]` output). A REG write of 2 records `kick` at the write's instant; the trigger on it
/// records it again at once and counts its runs.
#[sim_regs_macro::model(regs = crate::models::one_reg_regs)]
pub mod fixed {
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{Clock, FieldWrite, State};

    /// The producer's description.
    pub struct Fixed {}

    struct Model {
        slow: State<bool>,
        kick: Stamp,
        runs: State<u32>,
    }

    impl Model {
        /// The root clock at 100 MHz, or 50 MHz while slow.
        #[continuous]
        pub fn out(&self) -> Clock {
            let period = if *self.slow { 20_000 } else { 10_000 };
            Clock::root().divide(period)
        }

        #[on(Step::events(&self.kick))]
        fn again(&mut self) {
            self.kick.record();
            *self.runs += 1;
        }

        #[read(REG.V)]
        fn value(&self) -> u32 {
            u32::from(*self.slow)
        }

        #[write(REG.V)]
        fn written(&mut self, req: FieldWrite<FixedReg, u32>) {
            let v = req.written();
            match v {
                2 => self.kick.record(),
                v => *self.slow = v == 1,
            }
        }
    }

    impl Model {
        /// The runs of the trigger on `kick`.
        pub(crate) fn runs(&self) -> u32 {
            *self.runs
        }
    }
}

/// Writes `value` to the source at `at_ps`.
struct WriteAt {
    at_ps: u64,
    value: u32,
}

impl Probe for WriteAt {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        match ev {
            DebugEvent::Attached => t.wake_at(Instant::from_ps(self.at_ps)),
            DebugEvent::Wake => t.write(Addr::new(DEV), &self.value.to_le_bytes()).unwrap(),
            _ => {}
        }
        ProbeAction::Continue
    }
}

struct Testbed {
    m: Machine,
    source: Handle<Source>,
    spy: Handle<Spy>,
}

impl Testbed {
    /// The spy's clock input.
    fn clock(&self) -> Anchored<Clock> {
        self.m.model(self.spy).clock()
    }

    /// The instants (ps) the spy was notified.
    fn notified(&self) -> Vec<u64> {
        self.m.model(self.spy).log().to_vec()
    }
}

/// A core on the clock net of `source` (its `armed` wired to `undo`, `flop` to `flip`), which is written `write` at
/// [`AT`] if there is one; the board for the rest.
fn with_model(source: Source, write: Option<u32>) -> (TestBoard, Held<Source>) {
    let mut d = TestBoard::new();
    let source = d.mapped("source", source, DEV, 0x400);
    source.out().to(d.cpu.processor_clock());
    source.armed().to(source.undo());
    source.flop().to(source.flip());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    if let Some(value) = write {
        d.probe(WriteAt { at_ps: AT, value });
    }
    (d, source)
}

/// [`with_model`] of a source that starts at level `start` and is written `value` at [`AT`].
fn with_source(start: usize, value: u32) -> (TestBoard, Held<Source>) {
    with_model(Source::at_level(start), Some(value))
}

/// The machine of `d`, its core running `b .` from flash.
fn machine(d: TestBoard) -> Machine {
    let mut m = d.build().unwrap();
    load_spin(&mut m);
    m
}

/// A core and a spy on the source's clock net, which starts at level `start` and is written `value` at [`AT`].
fn testbed(start: usize, value: u32) -> Testbed {
    recorded(with_source(start, value), Recorder::off())
}

/// A core and a spy on the clock net of a source at level `start` whose triggers drive it to level `away` and
/// back at [`AT`] ([`Source::bouncing`]).
fn bouncing(start: usize, away: usize) -> Testbed {
    let model = with_model(Source::bouncing(start, away), None);
    recorded(model, Recorder::off())
}

/// The testbed of the source of `model` with a spy on its clock net, built with `recorder`.
fn recorded((mut d, source): (TestBoard, Held<Source>), recorder: Recorder) -> Testbed {
    d.profiler(recorder);
    let spy = d.part("spy", Spy::default());
    source.out().to(spy.clk());
    let m = machine(d);
    Testbed {
        source: source.handle(&m),
        spy: spy.handle(&m),
        m,
    }
}

/// Runs `r` to just before [`AT`] and then through it: the testbed, the spy's clock before, and the instants it was
/// notified from [`AT`] on.
fn run(mut r: Testbed) -> (Testbed, Anchored<Clock>, Vec<u64>) {
    r.m.run_for(SimDuration::from_ps(AT - 1)).unwrap();
    let (clock, earlier) = (r.clock(), r.notified().len());
    r.m.run_for(SimDuration::from_ps(1_000)).unwrap();
    let new = r.notified().split_off(earlier);
    (r, clock, new)
}

#[test]
fn a_to_b_to_a_in_one_pass_keeps_the_anchored_clock_and_does_not_notify() {
    let (r, before, new) = run(bouncing(0, 1));
    assert_eq!(r.clock(), before, "same anchor, same phase");
    assert_eq!(new, Vec::<u64>::new(), "no receiver was notified");
    // The bounce is inside the eleventh cycle: it still ends on the old grid.
    assert_eq!(r.clock().edge_instant(11), Ok(Instant::from_ps(110_000)));
}

#[test]
fn on_to_off_to_on_in_one_pass_does_not_stop_the_clock() {
    let (r, before, new) = run(bouncing(0, 2));
    assert_eq!(r.clock(), before);
    assert_eq!(new, Vec::<u64>::new());
    assert_eq!(r.clock().value_at(Instant::from_ps(AT + 1_000)), 10);
}

#[test]
fn off_to_on_to_off_in_one_pass_does_not_start_the_clock() {
    let (r, before, new) = run(bouncing(2, 0));
    assert_eq!(r.clock(), before);
    assert_eq!(r.clock().freq(), None);
    assert_eq!(new, Vec::<u64>::new());
}

/// A bounce through the model's own input is two changes 1 ps apart (the input samples on the root clock with
/// `k = 1`): the spy reacts to each, 1 ps after its commit.
#[test]
fn a_to_b_to_a_through_an_input_is_two_changes_one_instant_apart() {
    let (r, before, new) = run(testbed(0, 1 | BOUNCE));
    assert_eq!(new, [AT + 1, AT + 2], "B at the write, A 1 ps later");
    assert_eq!(r.clock().freq(), before.freq(), "back at 100 MHz");
    assert_ne!(r.clock(), before, "anchored again at the way back");
}

#[test]
fn a_real_change_takes_effect_at_its_instant_and_notifies_once() {
    let (r, before, new) = run(testbed(0, 1));
    assert_ne!(r.clock(), before);
    assert_eq!(new, [AT + 1], "the reaction 1 ps after the change");
    // A ratio change on the root at the write, from the 10 edges reached there: the next edge comes one 50 MHz
    // period later.
    assert_eq!(r.clock().value_at(Instant::from_ps(AT)), 10);
    assert_eq!(r.clock().edge_instant(11), Ok(Instant::from_ps(125_000)));
}

#[test]
fn off_to_on_in_one_instant_starts_the_clock_once() {
    let (r, _, new) = run(testbed(2, 0));
    assert_eq!(new, [AT + 1], "the reaction 1 ps after the change");
    assert_eq!(r.clock().freq(), Freq::hz(100_000_000).ok());
    // Off and on is a gate (timelines.md "Details and edge cases"): the clock resumes at the next edge of its
    // 100 MHz parent.
    assert_eq!(r.clock().edge_instant(1), Ok(Instant::from_ps(110_000)));
}

/// Runs `r` to 300 ns: the instants (ps) of the source's trigger on its own `out` and of the spy's on the clock
/// `out` delivers.
fn ticks(mut r: Testbed) -> (Vec<u64>, Vec<u64>) {
    r.m.run_for(SimDuration::from_ps(300_000)).unwrap();
    let own = r.m.model(r.source).ticks().to_vec();
    (own, r.m.model(r.spy).ticks().to_vec())
}

/// Every 4 cycles of 100 MHz from cycle 0 to 300 ns.
const GRID: [u64; 7] = [40_000, 80_000, 120_000, 160_000, 200_000, 240_000, 280_000];

#[test]
fn a_to_b_to_a_in_one_pass_keeps_the_producers_clock_on_the_receivers_grid() {
    let (own, spy) = ticks(bouncing(0, 1));
    assert_eq!(own, spy, "one cycle grid for one clock");
    assert_eq!(own, GRID, "through the bounce inside the eleventh cycle");
}

#[test]
fn on_to_off_to_on_in_one_pass_keeps_the_producers_clock_on_the_receivers_grid() {
    let (own, spy) = ticks(bouncing(0, 2));
    assert_eq!(own, spy, "one cycle grid for one clock");
    assert_eq!(own, GRID, "through the bounce inside the eleventh cycle");
}

#[test]
fn off_to_on_to_off_in_one_pass_starts_neither_the_producers_clock_nor_the_receivers() {
    let (own, spy) = ticks(bouncing(2, 0));
    assert_eq!(own, spy);
    assert_eq!(own, Vec::<u64>::new(), "the clock stayed off");
}

/// The rule for a ratio change (timelines.md "Anchors and continuation"): the way back through the input re-anchors
/// the 100 MHz clock with its origin at its instant, 1 ps after the write, so every later edge moves by 5 001 ps
/// (cycle 12 at 125 001 ps, not 120 000 ps).
#[test]
fn a_to_b_to_a_through_an_input_puts_the_clock_on_the_grid_of_the_way_back() {
    let (own, spy) = ticks(testbed(0, 1 | BOUNCE));
    assert_eq!(own, spy, "one cycle grid for one clock");
    let back = AT + 1;
    let after = [12, 16, 20, 24, 28].map(|cycle| back + (cycle - 10) * 10_000);
    assert_eq!(own[..2], GRID[..2], "before the write");
    assert_eq!(own[2..], after, "from the way back on");
    assert_eq!(own[2], 125_001);
}

#[test]
fn a_real_change_moves_the_producers_clock_and_the_receivers_alike() {
    let (own, spy) = ticks(testbed(0, 1));
    assert_eq!(own, spy, "one cycle grid for one clock");
    // 10 cycles of 100 MHz to the write, then 50 MHz: cycles 12 and 16 end 2 and 6 cycles of 20 ns later.
    assert_eq!(own, [40_000, 80_000, 145_000, 225_000]);
}

/// A loop of a value output through the model's own input takes one sampling (1 ps) per hop and ends where it
/// settles: no round bound, no oscillation; the clock change of the write takes effect at the write, as without the
/// loop.
#[test]
fn a_loop_through_the_models_own_input_advances_one_instant_per_hop_and_ends() {
    let mut r = testbed(0, 1 | OSCILLATE);
    let spin = |r: &Testbed| r.m.model(r.source).spin();
    r.m.run_for(SimDuration::from_ps(AT)).unwrap();
    assert_eq!(spin(&r), SPIN, "the write; the first hop is 1 ps later");
    r.m.run_for(SimDuration::from_ps(1)).unwrap();
    assert_eq!(spin(&r), SPIN - 1, "one hop");
    r.m.run_for(SimDuration::from_ps(u64::from(SPIN) - 2))
        .unwrap();
    assert_eq!(spin(&r), 1, "one hop per sampling");
    r.m.run_for(SimDuration::from_ps(300_000 - AT - u64::from(SPIN) + 1))
        .unwrap();
    assert_eq!(spin(&r), 0, "settled");
    let source = r.m.model(r.source);
    assert_eq!(source.out(), r.clock(), "one time base");
    assert_eq!(r.clock().freq(), Freq::hz(50_000_000).ok());
    let spy = r.m.model(r.spy);
    assert_eq!(spy.log(), [AT + 1], "the reaction 1 ps after the change");
    assert_eq!(source.ticks(), spy.ticks(), "one cycle grid for one clock");
    assert_eq!(source.ticks(), [40_000, 80_000, 145_000, 225_000]);
}

#[test]
fn a_chain_of_two_producers_takes_effect_in_one_instant_and_its_receiver_reacts_one_later() {
    let (mut d, source) = with_source(0, 1);
    let half = d.part("half", Half::default());
    let spy = d.part("spy", Spy::default());
    source.out().to(half.clk());
    half.out().to(spy.clk());
    let mut m = machine(d);
    m.run_for(SimDuration::from_ps(300_000)).unwrap();
    let (half, spy) = (m.model(half.handle(&m)), m.model(spy.handle(&m)));
    assert_eq!(
        spy.log(),
        [AT + 1],
        "both hops at the write's instant, the reaction 1 ps later"
    );
    assert_eq!(spy.clock().freq(), Freq::hz(25_000_000).ok());
    assert_eq!(half.out(), spy.clock(), "one time base");
    // 50 MHz to the write (5 cycles reached), then 25 MHz: cycle 8 ends 3 cycles of 40 ns later.
    assert_eq!(half.ticks(), [80_000, 225_000]);
    assert_eq!(half.ticks(), spy.ticks(), "one cycle grid for one clock");
}

/// Writes `value` to the source when the host asks (a host request is not an event of the agenda: the instant
/// of its write is skipped unless something is left for it).
struct WriteOnRequest {
    value: u32,
}

impl Probe for WriteOnRequest {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        if matches!(ev, DebugEvent::HostRequest(_)) {
            t.write(Addr::new(DEV), &self.value.to_le_bytes()).unwrap();
        }
        ProbeAction::Continue
    }
}

/// The instants (ps) of the trigger on the clock output of a source that drives no one (its `out` is wired to
/// nothing, so no change of it is delivered): the host writes `value` at about [`AT`].
fn lone_source_ticks(start: usize, value: u32) -> Vec<u64> {
    let (mut d, _) = TestBoard::clocked(100_000_000);
    let source = d.mapped("source", Source::at_level(start), DEV, 0x400);
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    let probe = d.probe(WriteOnRequest { value });
    let mut m = machine(d);
    let source = source.handle(&m);
    m.run_for(SimDuration::from_ps(AT - 1)).unwrap();
    m.host_request(probe, b"go");
    m.run_for(SimDuration::from_ps(300_000 - (AT - 1))).unwrap();
    m.model(source).ticks().to_vec()
}

/// The calls of the timer entry `entry` of the spy in the profile of `m`.
fn spy_calls(m: &mut Machine, entry: &str) -> i64 {
    let entry = format!("model:spy::{entry}");
    calls_of(m, &["guest:(time)", "timers", &entry])
}

/// profiling.md "Models, timers, and reconcile": the sampling of a changed clock input, 1 ps after the change, is a
/// timer entry of the receiver, and the trigger on its clock input fires as a clock timer of it.
#[test]
fn a_clock_input_samples_and_its_trigger_fires_as_timers_of_the_receiver() {
    let mut r = recorded(with_source(0, 1), Recorder::full());
    r.m.run_for(SimDuration::from_ps(AT)).unwrap();
    assert_eq!(
        spy_calls(&mut r.m, "timer"),
        1,
        "the build's delivery of the clock, sampled at 1 ps (a join: no reaction)"
    );
    r.m.run_for(SimDuration::from_ps(300_000 - AT)).unwrap();
    assert_eq!(
        spy_calls(&mut r.m, "timer"),
        2,
        "the write changed the clock once: one sampling more"
    );
    let ticks = i64::try_from(r.m.model(r.spy).ticks().len()).unwrap();
    assert_eq!(
        spy_calls(&mut r.m, "timer#0"),
        ticks,
        "one callback per match of the spy's trigger"
    );
}

/// A write to a model with a `#[continuous]` clock output is never taken for a clean instant: the commit of
/// clocks commits the clock from the model state even if nothing is delivered, so the trigger on it follows the
/// new rate.
#[test]
fn a_write_that_changes_a_clock_nobody_consumes_is_not_skipped() {
    let unchanged = lone_source_ticks(0, 0);
    assert_eq!(unchanged, GRID, "100 MHz all through");
    let changed = lone_source_ticks(0, 1);
    assert_ne!(changed, unchanged, "the write took effect");
}

/// A clock change reaches a consumer's counter in the same instant: at 100 MHz from 0 the count at [`AT`] is 10,
/// and from the change to 50 MHz there it counts on with the new period, its next edge at 125 ns.
#[test]
fn a_clock_change_reaches_a_consumers_counter_in_the_same_instant() {
    let (mut d, source) = with_source(0, 1);
    let tally = d.part("tally", Tally::default());
    source.out().to(tally.clk());
    let mut m = machine(d);
    let tally = tally.handle(&m);
    m.run_for(SimDuration::from_ps(AT + 1)).unwrap();
    let cnt = m.model(tally).count();
    let at = [AT, 124_999, 125_000, 145_000].map(|ps| cnt.value_at(Instant::from_ps(ps)));
    assert_eq!(
        at,
        [10, 10, 11, 12],
        "continued at the change, on the new period"
    );
}

/// A run split at the change and around it gives what one run gives: the triggers of the source and the spy, the
/// spy's notifications and its clock.
#[test]
fn a_run_split_across_a_clock_change_matches_one_run() {
    let end = 400_000;
    let mut one = testbed(0, 1);
    one.m.run_for(SimDuration::from_ps(end)).unwrap();
    let mut split = testbed(0, 1);
    let mut at = 0;
    for stop in [50_000, AT - 1, AT, AT + 1, 125_000, end] {
        split.m.run_for(SimDuration::from_ps(stop - at)).unwrap();
        at = stop;
    }
    let seen = |r: &Testbed| {
        let (s, p) = (r.m.model(r.source), r.m.model(r.spy));
        (
            s.ticks().to_vec(),
            p.ticks().to_vec(),
            r.notified(),
            r.clock(),
        )
    };
    assert_eq!(seen(&split), seen(&one));
}

/// Two models whose output clocks feed each other (the first also clocks the core): the machine, or the error of
/// its build (the first instant runs in the build).
fn clock_loop(drives: [Drives; 2]) -> Result<Machine, BuildError> {
    let mut d = TestBoard::new();
    let a = d.part("a", LoopHalf::of(drives[0]));
    let b = d.part("b", LoopHalf::of(drives[1]));
    a.out().to(b.inp());
    a.out().to(d.cpu.processor_clock());
    b.out().to(a.inp());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.build()
}

/// The clock nets are the connections that derive inside an instant (every other one lands 1 ps later), so a
/// static loop of them is a build error, whatever its models drive: no instant's pass would end for an inverter in
/// the loop, and the build does not run the models to see.
#[test]
fn a_two_model_clock_loop_is_a_build_error_whatever_it_drives() {
    use Drives::{Follower, Inverter, On};
    for drives in [[Follower, Follower], [On, Follower], [Inverter, Follower]] {
        match clock_loop(drives) {
            Err(error @ BuildError::DerivationCycle { .. }) => assert_eq!(
                error.to_string(),
                "the derivations form a cycle through a -> b",
                "{drives:?}"
            ),
            other => panic!("{drives:?}: {:?}", other.err()),
        }
    }
}

/// A core and a spy on a [`Fixed`] producer, which is written `value` at [`AT`].
fn fixed(value: u32) -> (Machine, Handle<Fixed>, Handle<Spy>) {
    let mut d = TestBoard::new();
    let fixed = d.mapped("fixed", Fixed::default(), DEV, 0x400);
    fixed.out().to(d.cpu.processor_clock());
    let spy = d.part("spy", Spy::default());
    fixed.out().to(spy.clk());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.probe(WriteAt { at_ps: AT, value });
    let m = machine(d);
    let (fixed, spy) = (fixed.handle(&m), spy.handle(&m));
    (m, fixed, spy)
}

#[test]
fn an_output_continuous_clock_reaches_its_consumers_at_the_commit_of_its_change() {
    let (mut m, _, spy) = fixed(1);
    m.run_for(SimDuration::from_ps(AT + 1_000)).unwrap();
    assert_eq!(
        m.model(spy).log(),
        [AT + 1],
        "the reaction 1 ps after the change"
    );
    let clock = m.model(spy).clock();
    let count = clock.value_at(Instant::from_ps(AT));
    assert_eq!(count, 10, "ten 100 MHz edges by the change");
    assert_eq!(
        clock.edge_instant(11),
        Ok(Instant::from_ps(120_000)),
        "the divide keeps its group: 5 000 root edges since 100 000 ps, 15 000 more"
    );
}

#[test]
fn a_timeline_trigger_that_records_its_own_change_again_at_its_instant_runs_once_there() {
    // The change at the instant is the one it ran for (timelines.md "Triggers on timelines"): a trigger runs at most
    // once per instant, so its own record does not run it again there.
    let (mut m, fixed, _) = fixed(2);
    m.run_for(SimDuration::from_ps(AT + 1_000)).unwrap();
    assert_eq!(m.model(fixed).runs(), 1);
}
