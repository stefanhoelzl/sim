//! Per-cost unit workloads: the host cost of one evaluation of a wired value output, and of one wired `Level`
//! delivery.
//!
//! Each workload runs at two tick counts, so a callgrind run of each test
//! (`./x profile --test machine:cost_workloads::<test>`) gives the cost per event as the difference of the two
//! counts over the difference of the events: build and start cancel. The core's processor clock is gated off, so
//! it never executes and the time is the models' alone.
//!
//! - The fan: each tick changes the cell 100 value outputs read, so each tick evaluates all 100 at the commit
//!   (their recording and read-set check) and pushes the changed values to the 100 polled inputs they're wired to.
//! - The toggle: each tick flips a `Level` output wired to a sampled input, so each tick is one typed delivery and
//!   one reaction.

use sim_machine::{Composite, Machine};
use sim_periph::SimDuration;

use crate::desc::TestBoard;
use crate::models::clock_gate::ClockGate;

/// The time between two ticks.
const PERIOD_PS: u64 = 1_000;
/// The processor clock's gate, never opened.
const GATE: u32 = 0x4000_0800;

/// A source of 100 value outputs, `lane(n)` = `ticks + n`, and of the level `irq` (high on odd ticks); `ticks`
/// counts up every [`PERIOD_PS`].
#[sim_regs_macro::model]
pub mod source {
    use sim_periph::{Instant, Level, PortNumber, State, Step, Timeline};

    /// A lane of the fan.
    pub type Lane = PortNumber<0, 99>;

    /// The source's description.
    pub struct Source {}

    struct Model {
        ticks: State<u32>,
    }

    impl Model {
        /// The tick count plus the lane's number.
        #[must_use]
        pub fn lane(&self, n: Lane) -> u32 {
            *self.ticks + u32::try_from(n.number()).unwrap_or(u32::MAX)
        }

        /// High on odd ticks.
        #[must_use]
        pub fn irq(&self) -> Level {
            Level::from(*self.ticks % 2 == 1)
        }

        /// The tick count, one more at the next multiple of the period.
        fn due(&self) -> impl Timeline<Value = u32> {
            let next = *self.ticks + 1;
            let at = Instant::from_ps(u64::from(next) * crate::cost_workloads::PERIOD_PS);
            Step::now(*self.ticks).then_at(at, next)
        }

        #[on(self.due())]
        fn tick(&mut self) {
            *self.ticks += 1;
        }
    }
}

/// The receivers: 100 polled inputs, and a sampled level whose reaction counts its changes.
#[sim_regs_macro::model]
pub mod sink {
    use sim_periph::{Each, Level, Polled, Sampled, State};

    use super::source::Lane;

    /// The sink's description.
    pub struct Sink {}

    struct Model {
        pub vin: Each<Lane, Polled<u32>>,
        pub irq: Sampled<Level>,
        changes: State<u32>,
    }

    impl Model {
        #[on(irq)]
        fn took(&mut self) {
            *self.changes += 1;
        }
    }

    /// What the sink saw.
    pub mod seen {
        use sim_machine::Machine;

        use super::super::source::Lane;
        use super::Sink;

        /// The values of the polled inputs, by lane.
        ///
        /// # Panics
        /// If `m` has no sink at `w.dst`.
        #[must_use]
        pub fn lanes(m: &Machine) -> Vec<u32> {
            let sink = m.model(m.find::<Sink>("w.dst").unwrap());
            (0..100)
                .map(|n| *sink.vin[Lane::try_from(n).unwrap()])
                .collect()
        }

        /// The reactions to `irq`.
        ///
        /// # Panics
        /// If `m` has no sink at `w.dst`.
        #[must_use]
        pub fn changes(m: &Machine) -> u32 {
            *m.model(m.find::<Sink>("w.dst").unwrap()).changes
        }
    }
}

use sink::seen;

/// A source and a sink.
#[derive(Composite)]
struct Workload {
    src: source::Source,
    dst: sink::Sink,
}

/// Which of the source's outputs a workload wires.
#[derive(Clone, Copy)]
enum Wired {
    /// The 100 lanes to the polled inputs.
    Fan,
    /// The level to the sampled input.
    Toggle,
}

/// The machine of the workload `wired`, run for `ticks` ticks.
fn run(wired: Wired, ticks: u32) -> Machine {
    let w = Workload {
        src: source::Source::default(),
        dst: sink::Sink::default(),
    };
    match wired {
        Wired::Fan => (0..100).for_each(|n| w.src.lane(n).to(w.dst.vin(n))),
        Wired::Toggle => w.src.irq().to(w.dst.irq()),
    }
    let mut d = TestBoard::new();
    let gate = d.mapped("gate", ClockGate::default(), GATE, 0x400);
    gate.out().to(d.cpu.processor_clock());
    d.add("w", w);
    let mut m = d.build().unwrap();
    let ps = u64::from(ticks) * PERIOD_PS + PERIOD_PS / 2;
    m.run_for(SimDuration::from_ps(ps)).unwrap();
    m
}

/// The fan after `ticks` ticks: every polled input holds its lane's latest value.
fn fan(ticks: u32) {
    let m = run(Wired::Fan, ticks);
    let expected: Vec<u32> = (0..100).map(|n| ticks + n).collect();
    assert_eq!(seen::lanes(&m), expected);
    assert_eq!(seen::changes(&m), 0, "the level isn't wired");
}

/// The toggle after `ticks` ticks: one reaction per tick.
fn toggle(ticks: u32) {
    let m = run(Wired::Toggle, ticks);
    assert_eq!(seen::changes(&m), ticks);
    assert_eq!(seen::lanes(&m), [0; 100], "the lanes aren't wired");
}

#[test]
fn evaluations_at_100_ticks() {
    fan(100);
}

#[test]
fn evaluations_at_200_ticks() {
    fan(200);
}

#[test]
fn deliveries_at_1000_ticks() {
    toggle(1_000);
}

#[test]
fn deliveries_at_2000_ticks() {
    toggle(2_000);
}
