//! The signal path inside one instant (instants.md "The order of actions in one instant", "The commit";
//! power-and-reset.md; core-machine.md "The run loop"): one instant end per timestamp in the run loop (the core's
//! `on_event` at the time of the instant joins it, also at the end of a run), self-wires, the reset-time input values
//! and the commit phase that stores every committed input before any reaction runs.
//!
//! The test models are `#[model]` modules.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_periph::time::{Step, Timeline};
use sim_periph::{Freq, Instant, Level, SimDuration};
use sim_periph_generic::FixedClock;

use crate::{BusMatrix, Composite, Exit, Machine, Memory, MemoryBlock};

use at::At;
use both::Both;
use echo::Echo;
use held::Held;
use late::Late;
use rise::Rise;
use sampler::Sampler;
use self_loop::SelfLoop;
use stamp::Stamp;

/// A Cortex-M33 at 1 MHz with 4 KiB of empty flash (it locks up within its first 13 us) and `parts`, on a matrix
/// that attaches both of the core's ports.
#[derive(Composite)]
struct Chip<P: 'static> {
    hclk: FixedClock,
    cpu: CortexM,
    matrix: BusMatrix,
    flash: MemoryBlock,
    parts: P,
}

fn chip<P: 'static>(parts: P) -> Chip<P> {
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::CAhb));
    matrix.input(cpu.port(CorePort::SAhb));
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    hclk.clock().to(cpu.processor_clock());
    matrix.output(0x0800_0000..0x0800_1000).to(&flash);
    Chip {
        hclk,
        cpu,
        matrix,
        flash,
        parts,
    }
}

fn ns(n: u64) -> Instant {
    Instant::from_ps(n * 1_000)
}

/// The timer of a test model: false, then true from `at` on, so a reaction to it runs once, at `at`.
fn timer(at: Instant) -> impl Timeline<Value = bool> {
    Step::now(false).then_at(at, true)
}

// ---------------------------------------------------------------- self-wires

/// Pushes 1 and 2 into `high` at 1 ns; its reaction to the item 1 on `high_back` (a self-wire) pushes 10 into `low`,
/// a stream declared before `high`. `seen` lists what its two stream inputs got, as `(input, item)`.
#[sim_regs_macro::model]
pub mod echo {
    use sim_periph::{Sampled, State, Stream};

    /// The echo's description.
    pub struct Echo {}

    struct Model {
        pub low: Stream<u16>,
        pub high: Stream<u16>,
        pub low_back: Sampled<Stream<u16>>,
        pub high_back: Sampled<Stream<u16>>,
        seen: State<Vec<(char, u16)>>,
    }

    impl Model {
        #[on(super::timer(super::ns(1)))]
        fn go(&mut self) {
            self.high.push(1);
            self.high.push(2);
        }

        #[on(low_back)]
        fn low_back(&mut self, items: &[u16]) {
            for &item in items {
                self.seen.push(('l', item));
            }
        }

        #[on(high_back)]
        fn high_back(&mut self, items: &[u16]) {
            for &item in items {
                self.seen.push(('h', item));
                if item == 1 {
                    self.low.push(10);
                }
            }
        }
    }

    impl Model {
        /// What the stream inputs got, as `(input, item)`.
        pub(crate) fn seen(&self) -> Vec<(char, u16)> {
            self.seen.to_vec()
        }
    }
}

/// A follower whose value output is meant for its own input: it raises it at 1 ns.
#[sim_regs_macro::model]
pub mod self_loop {
    use sim_periph::time::Stamp;
    use sim_periph::{Level, Sampled, State};

    /// The loop's description.
    pub struct SelfLoop {}

    struct Model {
        level: State<bool>,
        pub inp: Sampled<Level>,
        /// What the reaction to `inp` saw, with the instant (ps).
        seen: State<Vec<(u64, Level)>>,
        /// The instant of the last reaction.
        at: Stamp,
    }

    impl Model {
        #[on(super::timer(super::ns(1)))]
        fn go(&mut self) {
            *self.level = true;
        }

        #[on(inp)]
        fn sampled(&mut self) {
            self.at.record();
            self.seen
                .push((self.at.expect("recorded").as_ps(), *self.inp));
        }

        /// The output meant for `inp`.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn out(&self) -> Level {
            Level::from(*self.level)
        }
    }

    impl Model {
        /// What the reaction to `inp` saw, with the instant (ps).
        pub(crate) fn seen(&self) -> Vec<(u64, Level)> {
            self.seen.to_vec()
        }

        /// The last sampled value of `inp`.
        pub(crate) fn level_in(&self) -> Level {
            *self.inp
        }
    }
}

/// Self-wires (model.md "The order of actions in one instant"): a stream a model sends to its own stream input reaches
/// it one sampling later, every item of the instant in push order, and the items the reaction pushes follow one
/// sampling after that: no item twice, none lost.
#[test]
fn a_self_wired_stream_output_delivers_every_item_once_one_sampling_later() {
    let echo = Echo::default();
    echo.low().to(echo.low_back());
    echo.high().to(echo.high_back());
    let mut m = Machine::build(&chip(echo)).unwrap();
    m.run_for(SimDuration::from_ps(2_000)).unwrap();
    let echo = m.find::<Echo>("parts").unwrap();
    assert_eq!(m.model(echo).seen(), [('h', 1), ('h', 2), ('l', 10)]);
}

/// Self-wires: a value output wired to its own input is a wire like any other: the commit that commits it hands it to
/// the input, which keeps it for its sampling one picosecond later, where its reaction runs (ports.md "Sampled
/// inputs"); a follower settles. The self-wired inverter is a test of `join_tests`: it builds and oscillates.
#[test]
fn a_self_wired_value_output_reaches_its_input_at_the_commit_and_reacts_one_sampling_later() {
    let follower = SelfLoop::default();
    follower.out().to(follower.inp());
    let mut m = Machine::build(&chip(follower)).unwrap();
    let h = m.find::<SelfLoop>("parts").unwrap();
    m.run_for(SimDuration::from_ps(2_000)).unwrap();
    assert_eq!(
        m.model(h).seen(),
        [(1_001, Level::High)],
        "once, one sampling after the timer"
    );
    assert_eq!(m.model(h).level_in(), Level::High);
}

// ---------------------------------------------------------------- reset-time input values

/// Holds `out` at `level`.
#[sim_regs_macro::model]
pub mod held {
    use sim_periph::Level;

    /// The held level's description.
    pub struct Held {
        level: Level,
    }

    struct Model {}

    impl Model {
        /// The held level.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn out(&self) -> Level {
            *self.level
        }
    }
}

/// Reads its input in a timer at 1 ps.
#[sim_regs_macro::model]
pub mod sampler {
    use sim_periph::{Instant, Level, Sampled, State};

    /// The sampler's description.
    pub struct Sampler {}

    struct Model {
        pub inp: Sampled<Level>,
        seen: State<Option<Level>>,
    }

    impl Model {
        #[on(super::timer(Instant::from_ps(1)))]
        fn first(&mut self) {
            *self.seen = Some(*self.inp);
        }
    }

    impl Model {
        /// What the timer read.
        pub(crate) fn seen(&self) -> Option<Level> {
            *self.seen
        }
    }
}

#[derive(Composite)]
struct HeldAndSampler {
    held: Held,
    sampler: Sampler,
}

/// power-and-reset.md: at power-on every connected input holds its connected value (the sender's initial
/// value), not the kind's default. Nothing fires at `Instant::ZERO` (the values there are the start state), so
/// the trigger that samples it is the first instant after it.
#[test]
fn the_first_timer_after_power_on_sees_the_connected_value_of_an_input() {
    let held = Held::builder().level(Level::High).build();
    let sampler = Sampler::default();
    held.out().to(sampler.inp());
    let mut m = Machine::build(&chip(HeldAndSampler { held, sampler })).unwrap();
    m.run_for(SimDuration::from_ps(2)).unwrap();
    let h = m.find::<Sampler>("parts.sampler").unwrap();
    assert_eq!(m.model(h).seen(), Some(Level::High));
}

// ---------------------------------------------------------------- one commit phase, every input stored first

/// Raises `out` at 1 ns.
#[sim_regs_macro::model]
pub mod rise {
    use sim_periph::{Level, State};

    /// The rise's description.
    pub struct Rise {}

    struct Model {
        level: State<bool>,
    }

    impl Model {
        #[on(super::timer(super::ns(1)))]
        fn go(&mut self) {
            *self.level = true;
        }

        /// The level, raised at 1 ns.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn out(&self) -> Level {
            Level::from(*self.level)
        }
    }
}

/// Two sampled inputs whose reactions record both inputs as they see them.
#[sim_regs_macro::model]
pub mod both {
    use sim_periph::{Level, Sampled, State};

    /// The description of the two inputs.
    pub struct Both {}

    struct Model {
        pub a: Sampled<Level>,
        pub b: Sampled<Level>,
        seen: State<Vec<(char, Level, Level)>>,
    }

    impl Model {
        #[on(a)]
        fn a_changed(&mut self) {
            self.seen.push(('a', *self.a, *self.b));
        }

        #[on(b)]
        fn b_changed(&mut self) {
            self.seen.push(('b', *self.a, *self.b));
        }
    }

    impl Model {
        /// What the reactions saw: the input, then `a` and `b`.
        pub(crate) fn seen(&self) -> Vec<(char, Level, Level)> {
            self.seen.to_vec()
        }

        /// The last sampled values of `a` and `b`.
        pub(crate) fn levels(&self) -> (Level, Level) {
            (*self.a, *self.b)
        }
    }
}

/// The target comes first, then the sender of `b`, then the sender of `a` (reverse slot order).
#[derive(Composite)]
struct Pair {
    both: Both,
    to_b: Rise,
    to_a: Rise,
}

/// A commit phase stores every committed input first, and the reactions run
/// one instant later in the source order of their `#[on]` methods (model.md "The order of actions in one instant"),
/// so each reaction sees all of the instant's settled input values, whatever the slot order of the senders; each
/// reaction still runs once per delivery.
#[test]
fn every_reaction_of_a_commit_phase_sees_all_its_inputs_settled() {
    let (both, to_b, to_a) = (Both::default(), Rise::default(), Rise::default());
    to_b.out().to(both.b());
    to_a.out().to(both.a());
    let mut m = Machine::build(&chip(Pair { both, to_b, to_a })).unwrap();
    m.run_for(SimDuration::from_ps(2_000)).unwrap();
    let h = m.find::<Both>("parts.both").unwrap();
    let high = Level::High;
    assert_eq!(m.model(h).seen(), [('a', high, high), ('b', high, high)]);
}

/// A commit's delivery to a `#[model]` input: a change keeps the value for the input's sampling and runs no handler;
/// a join takes it with no reaction (ports.md "Joining"). The samplings run at the next root edge in the source order
/// of their `#[on]` methods.
#[test]
fn a_change_waits_for_its_sampling_and_a_join_takes_the_value() {
    let both = Both::default();
    let (a, b) = (both.a().end(), both.b().end());
    let mut m = Machine::build(&chip(both)).unwrap();
    let h = m.find::<Both>("parts").unwrap();
    let slot = h.slot().index() as usize;
    let (now, high, low) = (m.now(), Level::High, Level::Low);
    m.with_cx(|sys, cx| {
        let host = &mut sys.host(cx);
        host.handle((slot, now), |s, env| s.join_input(b, high, env));
        for (port, level) in [(a, low), (a, high), (b, high)] {
            host.store((slot, now), |s, flips| {
                s.store_input(port, (level, now), flips)
            });
        }
    });
    assert_eq!(
        m.model(h).seen(),
        [],
        "the join reacted with nothing, the changes ran no handler"
    );
    assert_eq!(
        m.model(h).levels(),
        (low, high),
        "a waits for its sampling, b joined"
    );
    m.run_for(SimDuration::from_ps(1)).unwrap();
    assert_eq!(
        m.model(h).seen(),
        [('a', high, high)],
        "a sampled at the next root edge; b's equal change asked for nothing"
    );
}

// ---------------------------------------------------------------- one instant end per timestamp

/// The warning of a test model: it gives its instant end work (the warning's stamp at the instant's end), so the
/// instant is not skipped as clean.
#[derive(sim_regs_macro::ModelWarning)]
enum Beat {
    Beat,
}

/// Raises `irq` 1 ps before 20 us and warns [`Beat`] at 20 us.
#[sim_regs_macro::model]
pub mod late {
    use sim_periph::model::Effects;
    use sim_periph::{Instant, Level, State};

    /// The late line's description.
    pub struct Late {}

    struct Model {
        level: State<bool>,
    }

    impl Model {
        #[on(super::timer(Instant::from_ps(20_000_000 - 1)))]
        fn go(&mut self) {
            *self.level = true;
        }

        #[on(super::timer(Instant::from_ps(20_000_000)))]
        #[expect(
            clippy::unused_self,
            reason = "a reaction is a method of `Model` (ports.md \"Reactions\"); this one only warns"
        )]
        fn beat(&mut self, fx: &mut Effects) {
            fx.warn(super::Beat::Beat);
        }

        /// The line, raised 1 ps before 20 us.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn irq(&self) -> Level {
            Level::from(*self.level)
        }
    }
}

/// A machine whose core is locked up by 13 us and whose interrupt line 0 rises 1 ps before 20 us; the line is a noted
/// input of the core, so the commit stores its change and the core takes it in its `on_event` at
/// 20 us, a cycle boundary; the model's warning at 20 us gives that instant end work.
fn late_irq() -> Machine {
    let c = chip(Late::default());
    c.parts.irq().to(c.cpu.irq(0));
    Machine::build(&c).unwrap()
}

/// Whether an instant is open, and the touched slots.
fn open_instant(m: &Machine) -> (bool, Vec<usize>) {
    let touched = &m.sys.sh.state.book.touched;
    (m.sys.is_open(), touched.iter().collect())
}

/// core-machine.md "The run loop": one instant end per timestamp in the run loop. The instant of the line's change ends
/// before the next one; the instant at 20 us stays open after it settled, the core's `on_event` at 20 us joins it,
/// and the next step ends it.
#[test]
fn the_cores_on_event_joins_the_instant_of_its_time() {
    let mut m = late_irq();
    let first = m.run_for(SimDuration::from_ps(19_000_000)).unwrap();
    assert_eq!(first, Exit::TimeReached);
    let end = ns(30_000);
    let slot = m.find::<Late>("parts").unwrap().slot().index() as usize;
    // Each step: its exit, whether an instant is open, the touched slots, whether the core has an `on_event` due.
    let mut step = || {
        let exit = m.exec.slice(&mut m.sys, end).unwrap();
        let (open, touched) = open_instant(&m);
        (exit, open, touched, m.sys.sh.state.book.changed)
    };
    let steps: Vec<_> = (0..4).map(|_| step()).collect();
    // The commit at 20 us - 1 ps stores the line's change in the core's input and makes the core's `on_event` due; no
    // store touches slot 0. The core's `on_event` at 20 us takes the change and touches it.
    assert_eq!(
        steps,
        [
            (None, true, vec![slot], true),
            (None, true, vec![slot], true),
            (None, true, vec![0, slot], false),
            (Some(Exit::Lockup), false, vec![], false),
        ],
        "the line's change is noted in the core's input; at 20 us the core's on_event joins, then it ends"
    );
    assert_eq!(m.now(), ns(20_000));
}

/// core-machine.md "The run loop": the core's `on_event` at the end of a run comes in that run (it joins the instant at
/// the end), so a run split there ends the same instants as the whole run: none stays open, and the core took the
/// change it was due for.
#[test]
fn a_run_ending_at_the_cores_position_gives_the_core_its_on_event() {
    let mut m = late_irq();
    m.run_for(SimDuration::from_ps(19_000_000)).unwrap();
    assert_eq!(
        m.run_for(SimDuration::from_ps(1_000_000)).unwrap(),
        Exit::TimeReached
    );
    assert_eq!(m.now(), ns(20_000));
    assert!(
        !m.sys.sh.state.book.changed,
        "on_event took the line change"
    );
    assert!(!m.sys.is_open() && m.sys.sh.state.book.touched.is_empty());
    let mut whole = late_irq();
    whole.run_for(SimDuration::from_ps(20_000_000)).unwrap();
    assert_eq!(whole.sys.cpu_time(), m.sys.cpu_time());
}

// ---------------------------------------------------------------- the instant of a run's slow paths

/// The register list of a [`Stamp`]: `SET` (0x0), a write records its instant.
macro_rules! set_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SET @ 0x0 reset 0x0 { V @ 0:1 rw; }
        } }
    };
}

/// Records the instant of a write of its register and warns [`Beat`].
#[sim_regs_macro::model(regs = set_regs)]
pub mod stamp {
    use sim_periph::Instant;
    use sim_periph::model::Effects;
    use sim_periph::time;

    use super::Beat;

    /// The stamp's description.
    pub struct Stamp {}

    struct Model {
        written: time::Stamp,
    }

    impl Model {
        #[write(SET.V)]
        fn set(&mut self, fx: &mut Effects) {
            self.written.record();
            fx.warn(Beat::Beat);
        }
    }

    impl Model {
        /// The instant of the last write of `SET`.
        pub(crate) fn written(&self) -> Option<Instant> {
            *self.written
        }
    }
}

/// A trigger at `due` (if any) that counts its firings.
#[sim_regs_macro::model]
pub mod at {
    use sim_periph::time::{Step, Timeline, TimelineExt};
    use sim_periph::{Instant, State};

    /// The trigger's description.
    pub struct At {
        /// When it fires, after `Instant::ZERO`.
        #[default(None)]
        due: Option<Instant>,
    }

    struct Model {
        fired: State<u32>,
    }

    impl Model {
        /// True from `due` on.
        fn due_at(&self) -> impl Timeline<Value = bool> {
            match *self.due {
                Some(at) => super::timer(at).left(),
                None => Step::now(false).right(),
            }
        }

        #[on(self.due_at())]
        fn fire(&mut self) {
            *self.fired += 1;
        }
    }

    impl Model {
        /// How often it fired.
        pub(crate) fn fired(&self) -> u32 {
            *self.fired
        }
    }
}

#[derive(Composite)]
struct Stamped {
    stamp: Stamp,
    at: At,
}

/// The window of [`Stamp`].
const DEV: u32 = 0x4000_0000;

/// The machine of [`chip`] with a [`Stamp`] at [`DEV`] and an [`At`] due at `due` (if any), running
/// `movs r0, #0x40; lsls r0, r0, #24; movs r1, #1`, eight NOPs, `str r1, [r0]`, `b .`.
fn stamped(due: Option<Instant>) -> Machine {
    let c = chip(Stamped {
        stamp: Stamp::default(),
        at: At::builder().due(due).build(),
    });
    c.matrix.output(DEV..DEV + 0x400).to(&c.parts.stamp);
    let mut m = Machine::build(&c).unwrap();
    let entry = 0x0800_0011_u32;
    let mut code = vec![0x2040_u16, 0x0600, 0x2101];
    code.extend([0xBF00; 8]);
    code.extend([0x6001, 0xE7FE]);
    let vectors = [0x2001_0000, entry, entry, entry].map(u32::to_le_bytes);
    let image: Vec<u8> = (vectors.concat().into_iter())
        .chain(code.iter().flat_map(|h| h.to_le_bytes()))
        .collect();
    assert!(m.write_memory(0x0800_0000, &image));
    m
}

/// core-machine.md "The run loop": one instant end per timestamp. The events due at the time of a run's last
/// slow-path access, which the instant of its slow paths leaves for after the core's accesses (`Fires::BeforeNow`),
/// join that instant: after the run step the instant at `t` is open with the store's slot touched, and the step
/// that fires the trigger at `t` adds its slot to the same instant.
#[test]
fn the_events_at_a_runs_last_access_join_the_instant_of_its_slow_paths() {
    let mut m = stamped(None);
    m.run_for(SimDuration::from_ps(100_000_000)).unwrap();
    let stamp = m.find::<Stamp>("parts.stamp").unwrap();
    let t = m.model(stamp).written().unwrap();
    let mut m = stamped(Some(t));
    let at = m.find::<At>("parts.at").unwrap();
    let slots = (stamp.slot().index() as usize, at.slot().index() as usize);
    let step = |m: &mut Machine| m.exec.slice(&mut m.sys, ns(100_000)).unwrap();
    while m.model(stamp).written().is_none() {
        assert_eq!(step(&mut m), None);
    }
    assert_eq!(
        (m.model(stamp).written(), m.now()),
        (Some(t), t),
        "the run's instant"
    );
    assert_eq!(m.model(at).fired(), 0, "left for after the core's accesses");
    assert_eq!(open_instant(&m), (true, vec![slots.0]), "open");
    assert_eq!(step(&mut m), None, "the trigger at t");
    assert_eq!(m.model(at).fired(), 1);
    assert_eq!(
        open_instant(&m),
        (true, vec![slots.0, slots.1]),
        "joined: one instant at t"
    );
}
