//! `Harness::next_due`: the instant of the next scheduled action of the harness's models, `None` when nothing is
//! due; a driven timeline of the test is no action of a model.

use sim_machine::{Harness, Memory};
use sim_periph::{Instant, SimDuration};

use ticker::Ticker;

/// A model that acts every `period` (ps), `count` times, and then schedules nothing; `go` is an input no action
/// reads.
#[sim_regs_macro::model]
pub mod ticker {
    use sim_periph::time::{Step, Timeline, TimelineExt};
    use sim_periph::{Instant, Polled, State};

    /// The ticker's description.
    pub struct Ticker {
        /// The time between two actions (ps).
        period: u64,
        /// How many actions it takes.
        count: u32,
    }

    struct Model {
        pub go: Polled<bool>,
        /// The actions taken so far.
        ticks: State<u32>,
    }

    impl Model {
        /// True from the instant of the next action on; never once all are taken.
        fn next_tick(&self) -> impl Timeline<Value = bool> {
            if *self.ticks < *self.count {
                let at = u64::from(*self.ticks + 1) * *self.period;
                Step::now(false).then_at(Instant::from_ps(at), true).left()
            } else {
                Step::now(false).right()
            }
        }

        #[on(self.next_tick())]
        fn tick(&mut self) {
            *self.ticks += 1;
        }
    }
}

fn ns(v: u64) -> Instant {
    Instant::from_ps(v * 1_000)
}

fn ticker(period_ns: u64, count: u32) -> Ticker {
    Ticker::builder()
        .period(period_ns * 1_000)
        .count(count)
        .build()
}

#[test]
fn a_harness_without_a_scheduled_action_has_nothing_due() {
    let h = Harness::default()
        .at(0x2000_0000, Memory::new(0x100))
        .join(ticker(10, 0))
        .build()
        .expect("the harness builds");
    assert_eq!(h.next_due(), None);
}

#[test]
fn the_next_due_action_is_the_earliest_of_all_models_and_none_after_the_last() {
    let mut h = Harness::default()
        .join(ticker(30, 1))
        .join(ticker(20, 2))
        .build()
        .expect("the harness builds");
    assert_eq!(
        h.next_due(),
        Some(ns(20)),
        "the second model's first action"
    );
    h.advance_to(ns(20));
    assert_eq!(h.next_due(), Some(ns(30)), "the first model's only action");
    h.advance_to(ns(30));
    assert_eq!(h.next_due(), Some(ns(40)), "the second model's last action");
    h.advance(SimDuration::from_ps(15_000));
    assert_eq!(h.next_due(), None, "both took all their actions");
}

#[test]
fn a_driven_timeline_is_no_action_of_a_model() {
    let t = ticker(10, 0);
    let go = t.go();
    let mut h = Harness::default()
        .join(t)
        .build()
        .expect("the harness builds");
    h.drive(
        &go,
        sim_periph::time::Step::now(false).then_at(ns(50), true),
    );
    assert_eq!(h.next_due(), None, "the change at 50 ns is the test's");
}
