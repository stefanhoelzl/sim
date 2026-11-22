//! A lazy pin on a machine (machine-description.md "Pin nets").
//!
//! A lone pin whose input half is polled and that has no tap costs no commit per change of its drive; a tap added
//! mid-run resolves it and sees each change from then on; `Machine::pin_level` walks the drive without resolving it,
//! and a register read of its part resolves it.

use sim_machine::{Machine, PinRecorder, Recorder};
use sim_periph::{DigitalLevel, Drive, Instant, Level, Resolved, SimDuration};
use sim_profile::{Counter, RunCounts};

use crate::desc::TestBoard;
use crate::models::clock_gate;
use blinker::Blinker;

/// The window of the processor clock's gate (closed: the core has no clock).
const GATE: u32 = 0x4000_0800;
/// The period of a [`Blinker`].
const PERIOD_NS: u64 = 100;

/// Toggles the strong drive of its lone pin `io` every [`PERIOD_NS`] from [`PERIOD_NS`] on, `left` times.
#[sim_regs_macro::model]
pub mod blinker {
    use sim_periph::time::{Step, Timeline, TimelineExt};
    use sim_periph::{Drive, Instant, Level, Pin, Polled, State};

    use super::PERIOD_NS;

    /// The blinker's description.
    pub struct Blinker {
        /// How many times it toggles.
        #[default(0)]
        left: u32,
    }

    struct Model {
        pub io: Pin<Polled<Level>>,
        fired: State<u32>,
        high: State<bool>,
    }

    impl Model {
        /// True from the next toggle on; never once it toggled `left` times.
        fn tick_due(&self) -> impl Timeline<Value = bool> {
            if *self.fired < *self.left {
                let at = (u64::from(*self.fired) + 1) * PERIOD_NS * 1_000;
                Step::now(false).then_at(Instant::from_ps(at), true).left()
            } else {
                Step::now(false).right()
            }
        }

        #[on(self.tick_due())]
        fn tick(&mut self) {
            *self.high = !*self.high;
            *self.fired += 1;
        }

        /// Strong high after an odd number of toggles, else strong low.
        #[must_use]
        pub fn io(&self) -> Drive {
            Drive::Strong(Level::from(*self.high))
        }
    }

    impl Blinker {
        /// Toggling `left` times.
        pub(crate) fn of(left: u32) -> Self {
            Self::builder().left(left).build()
        }
    }
}

/// A counting machine whose core has no clock, with a blinker `blink` that toggles `n` times.
fn machine(n: u32) -> Machine {
    let mut d = TestBoard::new();
    d.profiler(Recorder::counting());
    let hclk = d.clock("hclk", 100_000_000);
    let gate = d.mapped("gate", clock_gate::ClockGate::default(), GATE, 0x400);
    hclk.clock().to(gate.input());
    gate.out().to(d.cpu.processor_clock());
    let _ = d.part("blink", Blinker::of(n));
    d.build().unwrap()
}

/// `m` run for `ticks` periods.
fn run(m: &mut Machine, ticks: u64) {
    m.run_for(SimDuration::from_ps(PERIOD_NS * ticks * 1_000))
        .unwrap();
}

/// What counter `c` grew by in `m` since `before`.
fn grew(m: &mut Machine, before: &RunCounts, c: Counter) -> u64 {
    m.profiler().counts().since(before)[c]
}

const fn level(level: Level) -> Resolved {
    Resolved::new(DigitalLevel::Clean(level))
}

#[test]
fn an_unobserved_lazy_pin_costs_no_commit_per_drive_change() {
    let mut m = machine(10);
    run(&mut m, 1);
    let before = m.profiler().counts();
    run(&mut m, 10);
    assert_eq!(
        grew(&mut m, &before, Counter::Timers),
        9,
        "the toggles only"
    );
    assert_eq!(
        grew(&mut m, &before, Counter::Commits),
        0,
        "the drive is never evaluated"
    );
    assert_eq!(
        m.pin_level::<Drive>("blink.io"),
        Ok(level(Level::Low)),
        "a host's read walks the drive: ten toggles"
    );
}

#[test]
fn a_tapped_lone_pin_commits_each_drive_change() {
    let mut m = machine(10);
    let _ = m
        .add_pin_tap("blink.io", PinRecorder::<Drive>::new())
        .unwrap();
    run(&mut m, 1);
    let before = m.profiler().counts();
    run(&mut m, 10);
    assert_eq!(
        grew(&mut m, &before, Counter::Commits),
        9,
        "one commit per toggle"
    );
}

#[test]
fn a_tap_added_mid_run_sees_each_change_from_then_on() {
    let mut m = machine(6);
    run(&mut m, 3);
    assert_eq!(
        m.pin_level::<Drive>("blink.io"),
        Ok(level(Level::High)),
        "three toggles"
    );
    let tap = m
        .add_pin_tap("blink.io", PinRecorder::<Drive>::new())
        .unwrap();
    run(&mut m, 4);
    assert_eq!(
        m.pin_level::<Drive>("blink.io"),
        Ok(level(Level::Low)),
        "the tapped pin's level"
    );
    let at = |n: u64| Instant::from_ps(n * PERIOD_NS * 1_000);
    let edges = m.pin_tap::<PinRecorder<Drive>>(tap).unwrap().edges();
    assert_eq!(
        edges,
        [
            (at(4), level(Level::Low)),
            (at(5), level(Level::High)),
            (at(6), level(Level::Low)),
        ]
    );
    assert!(m.remove_pin_tap(tap));
    let before = m.profiler().counts();
    run(&mut m, 2);
    assert_eq!(
        grew(&mut m, &before, Counter::Commits),
        0,
        "lazy again without its tap"
    );
}
