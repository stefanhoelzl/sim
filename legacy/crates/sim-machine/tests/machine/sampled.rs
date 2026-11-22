//! Sampled inputs (ports.md "Sampled inputs", "Joining").
//!
//! A watched input keeps a change and takes it at the `k`-th edge of its sampling clock, counted from the first edge
//! after the change on the clock's anchored edges; a pulse between two edges is lost; while the sampling clock is
//! stopped nothing is sampled; the build joins every input with no reaction. At 1 MHz the edges are at every whole
//! microsecond.

use sim_machine::{Handle, Machine, Memory};
use sim_periph::time::{Step, Timeline, TimelineExt};
use sim_periph::{Instant, Level, SimDuration};

use crate::desc::TestBoard;
use crate::support::{FLASH, load_spin};

use first::First;
use second::Second;
use source::Source;

/// One microsecond, an edge of the 1 MHz clock.
const US: u64 = 1_000_000;

/// True from `ps` on; never with no instant.
fn from(ps: Option<u64>) -> impl Timeline<Value = bool> {
    match ps {
        Some(ps) => Step::now(false).then_at(Instant::from_ps(ps), true).left(),
        None => Step::now(false).right(),
    }
}

/// The plan of a [`Source`]: the instants (ps) it changes its level at (from its level at reset), and the instants
/// its clock output is gated off and on again and halves its rate.
#[derive(Clone, Debug, Default)]
pub(crate) struct Plan {
    changes: Vec<u64>,
    gate: Option<(u64, u64)>,
    slow: Option<u64>,
    high_at_reset: bool,
}

/// Toggles `level` at each of its changes, gates its clock output off from `off` to `on`, and halves its rate from
/// `slow` on.
#[sim_regs_macro::model]
pub mod source {
    use sim_periph::time::ClockEnable;
    use sim_periph::{Clock, Level, Polled, State};

    use super::{Plan, from};

    /// The source's description: its plan.
    pub struct Source {
        #[default(Vec::new())]
        changes: Vec<u64>,
        #[default(None)]
        gate: Option<(u64, u64)>,
        #[default(None)]
        slow: Option<u64>,
        #[default(false)]
        high_at_reset: bool,
    }

    struct Model {
        #[default(*self.high_at_reset)]
        high: State<bool>,
        /// The index of the next change.
        next: State<usize>,
        gated: State<bool>,
        halved: State<bool>,
        pub input: Polled<Clock>,
    }

    impl Model {
        #[on(from(self.changes.get(*self.next).copied()))]
        fn toggle(&mut self) {
            *self.high = !*self.high;
            *self.next += 1;
        }

        #[on(from(self.gate.map(|g| g.0)))]
        fn off(&mut self) {
            *self.gated = true;
        }

        #[on(from(self.gate.map(|g| g.1)))]
        fn on(&mut self) {
            *self.gated = false;
        }

        #[on(from(*self.slow))]
        fn slow(&mut self) {
            *self.halved = true;
        }

        /// High or low as the plan says.
        #[must_use]
        pub fn level(&self) -> Level {
            Level::from(*self.high)
        }

        /// The input clock, gated off between the plan's gate instants, halved from its slow instant on.
        #[continuous]
        pub fn clock(&self) -> Clock {
            let clock = Clock::from(*self.input).gate(ClockEnable::from(!*self.gated));
            if *self.halved { clock.divide(2) } else { clock }
        }
    }

    impl Source {
        /// Following `plan`.
        pub(crate) fn of(plan: &Plan) -> Self {
            Self::builder()
                .changes(plan.changes.clone())
                .gate(plan.gate)
                .slow(plan.slow)
                .high_at_reset(plan.high_at_reset)
                .build()
        }
    }
}

/// Logs the instants its level input sampled on `clock` at its first edge reacts at, with the level, and those of
/// `root`, sampled on the root clock.
#[sim_regs_macro::model]
pub mod first {
    use sim_periph::time::Stamp;
    use sim_periph::{Clock, Level, Polled, Sampled, State};

    /// The first-edge sampler's description.
    pub struct First {}

    struct Model {
        pub clock: Polled<Clock>,
        #[sampled(clock = *self.clock)]
        pub level: Sampled<Level>,
        pub root: Sampled<Level>,
        log: State<Vec<(u64, bool)>>,
        roots: State<Vec<u64>>,
        /// The instant of the last reaction.
        at: Stamp,
    }

    impl Model {
        #[on(level)]
        fn level(&mut self) {
            self.at.record();
            let seen = (self.at.expect("recorded").as_ps(), self.level.is_high());
            self.log.push(seen);
        }

        #[on(root)]
        fn root(&mut self) {
            self.at.record();
            self.roots.push(self.at.expect("recorded").as_ps());
        }
    }

    impl Model {
        /// `(ps, level)` per reaction of `level`.
        pub(crate) fn log(&self) -> &[(u64, bool)] {
            &self.log
        }

        /// The instants (ps) of the reactions of `root`.
        pub(crate) fn roots(&self) -> &[u64] {
            &self.roots
        }

        /// The last sampled value of `level`.
        pub(crate) fn sampled(&self) -> Level {
            *self.level
        }
    }
}

/// [`First`] at the second edge: a change captured at the first edge after it is delivered at the second.
#[sim_regs_macro::model]
pub mod second {
    use sim_periph::time::Stamp;
    use sim_periph::{Clock, Level, Polled, Sampled, State};

    /// The second-edge sampler's description.
    pub struct Second {}

    struct Model {
        pub clock: Polled<Clock>,
        #[sampled(clock = *self.clock, edges = 2)]
        pub level: Sampled<Level>,
        log: State<Vec<(u64, bool)>>,
        /// The instant of the last change.
        at: Stamp,
    }

    impl Model {
        #[on(level)]
        fn level(&mut self) {
            self.at.record();
            let seen = (self.at.expect("recorded").as_ps(), self.level.is_high());
            self.log.push(seen);
        }
    }

    impl Model {
        /// `(ps, level)` per reaction of `level`.
        pub(crate) fn log(&self) -> &[(u64, bool)] {
            &self.log
        }

        /// The last sampled value of `level`.
        pub(crate) fn sampled(&self) -> Level {
            *self.level
        }
    }
}

/// What a run of 20 us records: the first-edge sampler's log, its root-sampled reactions, the second-edge sampler's
/// log, and the levels both read at `peek` (ps).
struct Seen {
    first: Vec<(u64, bool)>,
    roots: Vec<u64>,
    second: Vec<(u64, bool)>,
    read: Option<(Level, Level)>,
}

/// The machine of `plan`: a source, the two samplers, and a core running `b .` from flash.
fn machine(plan: &Plan) -> (Machine, Handle<First>, Handle<Second>) {
    let (mut d, hclk) = TestBoard::clocked(US);
    let source = d.part("source", Source::of(plan));
    let first = d.part("first", First::default());
    let second = d.part("second", Second::default());
    hclk.clock().to(source.input());
    source.clock().to(first.clock());
    source.clock().to(second.clock());
    source.level().to(first.level());
    source.level().to(first.root());
    source.level().to(second.level());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    let mut m = d.build().unwrap();
    load_spin(&mut m);
    let (first, second) = (first.handle(&m), second.handle(&m));
    (m, first, second)
}

fn run(plan: &Plan, peek: Option<u64>) -> Seen {
    let (mut m, first, second) = machine(plan);
    let mut read = None;
    if let Some(peek) = peek {
        m.run_for(SimDuration::from_ps(peek)).unwrap();
        read = Some((m.model(first).sampled(), m.model(second).sampled()));
    }
    m.run_for(SimDuration::from_ps(20 * US - m.now().as_ps()))
        .unwrap();
    Seen {
        first: m.model(first).log().to_vec(),
        roots: m.model(first).roots().to_vec(),
        second: m.model(second).log().to_vec(),
        read,
    }
}

fn changes(changes: &[u64]) -> Plan {
    Plan {
        changes: changes.to_vec(),
        ..Plan::default()
    }
}

#[test]
fn a_change_is_captured_at_the_first_edge_and_delivered_at_the_kth() {
    let seen = run(
        &changes(&[5 * US + 300_000, 9 * US + 500_000]),
        Some(6 * US + 500_000),
    );
    assert_eq!(seen.first, [(6 * US, true), (10 * US, false)], "k = 1");
    assert_eq!(seen.second, [(7 * US, true), (11 * US, false)], "k = 2");
    assert_eq!(
        seen.read,
        Some((Level::High, Level::Low)),
        "between the first and the second edge the second sampler reads the last delivered value"
    );
    assert_eq!(
        seen.roots,
        [5 * US + 300_001, 9 * US + 500_001],
        "the root clock's first edge, one picosecond later"
    );
}

#[test]
fn a_pulse_that_covers_an_edge_is_caught_and_one_between_two_edges_is_lost() {
    let seen = run(&changes(&[5 * US + 300_000, 6 * US + 200_000]), None);
    assert_eq!(seen.first, [(6 * US, true), (7 * US, false)]);
    let seen = run(&changes(&[5 * US + 300_000, 5 * US + 600_000]), None);
    assert_eq!(
        (seen.first, seen.second),
        (vec![], vec![]),
        "no reaction: the sampled value did not change"
    );
}

#[test]
fn changes_before_the_sampling_ask_for_one_and_deliver_the_net_change() {
    let plan = changes(&[5 * US + 300_000, 5 * US + 600_000, 5 * US + 800_000]);
    let seen = run(&plan, None);
    assert_eq!(seen.first, [(6 * US, true)], "one sampling, one reaction");
    assert_eq!(
        seen.roots.len(),
        3,
        "the root-sampled input sees each change"
    );
}

#[test]
fn the_sampling_follows_a_rate_change_of_its_clock_between_the_change_and_the_edge() {
    // A rise at 5.3 us waits for edge 6 of the clock; at 5.5 us the clock halves, so edge 6 of the anchored clock
    // (which counts on from its 5 edges, at 5 us) comes one halved period after edge 5, at 7 us, not at 6 us: the
    // sampling moves with it.
    let plan = Plan {
        slow: Some(5 * US + 500_000),
        ..changes(&[5 * US + 300_000])
    };
    let seen = run(&plan, None);
    assert_eq!(seen.first, [(7 * US, true)], "the edge of the halved clock");
}

#[test]
fn a_gate_between_the_change_and_the_edge_delays_the_sampling_to_the_kth_edge_after_the_restart() {
    let plan = Plan {
        gate: Some((5 * US + 500_000, 8 * US + 400_000)),
        ..changes(&[5 * US + 300_000])
    };
    let seen = run(&plan, None);
    assert_eq!(
        seen.first,
        [(9 * US, true)],
        "k = 1: the first edge after the restart"
    );
    assert_eq!(seen.second, [(10 * US, true)], "k = 2");
    assert_eq!(
        seen.roots,
        [5 * US + 300_001],
        "an input on the root clock stays watched"
    );
}

#[test]
fn a_pulse_while_the_sampling_clock_stands_is_lost_and_a_level_is_seen_after_the_restart() {
    let gate = Some((5 * US + 100_000, 8 * US + 400_000));
    let pulse = Plan {
        gate,
        ..changes(&[5 * US + 300_000, 5 * US + 600_000])
    };
    let seen = run(&pulse, Some(10 * US));
    assert_eq!(seen.first, [], "no reaction");
    assert_eq!(
        seen.read,
        Some((Level::Low, Level::Low)),
        "unchanged at the restart"
    );
    let level = Plan {
        gate,
        ..changes(&[5 * US + 300_000])
    };
    assert_eq!(run(&level, None).first, [(9 * US, true)], "one reaction");
}

#[test]
fn the_build_joins_every_input_with_no_reaction() {
    // ports.md "Joining": the `#[model]` form joins with no reaction.
    let plan = Plan {
        high_at_reset: true,
        ..changes(&[6 * US + 300_000])
    };
    let seen = run(&plan, Some(1));
    assert_eq!(
        seen.read,
        Some((Level::High, Level::High)),
        "the source's value at the join"
    );
    assert_eq!(
        seen.first,
        [(7 * US, false)],
        "no reaction to the join, then the later change"
    );
    assert_eq!(seen.roots, [6 * US + 300_001]);
}

#[test]
fn a_snapshot_between_a_change_and_its_sampling_restores_to_the_same_run() {
    let plan = changes(&[5 * US + 300_000, 9 * US + 500_000]);
    let (mut m, first, second) = machine(&plan);
    m.run_for(SimDuration::from_ps(5 * US + 500_000)).unwrap();
    let snapshot = m.snapshot().unwrap();
    let (mut restored, ..) = machine(&plan);
    restored.restore(&snapshot).unwrap();
    for machine in [&mut m, &mut restored] {
        machine.run_for(SimDuration::from_ps(10 * US)).unwrap();
    }
    assert_eq!(
        restored.model(first).log(),
        [(6 * US, true), (10 * US, false)]
    );
    assert_eq!(restored.model(first).log(), m.model(first).log());
    assert_eq!(restored.model(second).log(), m.model(second).log());
}

/// The machine of `plan` run to `at` (ps), and a fresh one restored from its snapshot there, both run on to 20 us:
/// the first-edge and second-edge samplers' logs of the restored one, which match the original's.
fn restored_at(plan: &Plan, at: u64) -> [Vec<(u64, bool)>; 2] {
    let (mut m, first, second) = machine(plan);
    m.run_for(SimDuration::from_ps(at)).unwrap();
    let snapshot = m.snapshot().unwrap();
    let (mut restored, ..) = machine(plan);
    restored.restore(&snapshot).unwrap();
    for machine in [&mut m, &mut restored] {
        machine.run_for(SimDuration::from_ps(20 * US - at)).unwrap();
    }
    assert_eq!(restored.model(first).log(), m.model(first).log());
    assert_eq!(restored.model(second).log(), m.model(second).log());
    [
        restored.model(first).log().to_vec(),
        restored.model(second).log().to_vec(),
    ]
}

#[test]
fn a_restored_sampling_follows_a_rate_change_of_its_clock() {
    // The rise at 5.3 us waits for edge 6 at the snapshot (5.4 us); the clock halves at 5.5 us, after the restore.
    let plan = Plan {
        slow: Some(5 * US + 500_000),
        ..changes(&[5 * US + 300_000])
    };
    let [first, _] = restored_at(&plan, 5 * US + 400_000);
    assert_eq!(
        first,
        [(7 * US, true)],
        "the edge of the halved clock, as without the restore"
    );
}

#[test]
fn a_sampling_that_waits_for_a_stopped_clock_at_the_snapshot_waits_after_the_restore() {
    // The rise at 5.3 us meets the clock gated off from 5.1 us; the snapshot at 6 us holds the waiting sampling, and
    // the restart at 8.4 us places it at the k-th edge after it.
    let plan = Plan {
        gate: Some((5 * US + 100_000, 8 * US + 400_000)),
        ..changes(&[5 * US + 300_000])
    };
    assert_eq!(
        restored_at(&plan, 6 * US),
        [vec![(9 * US, true)], vec![(10 * US, true)]]
    );
}
