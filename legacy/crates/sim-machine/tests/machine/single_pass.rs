//! The single pass of an instant (instants.md "The order of actions in one instant").
//!
//! Each model's actions run once per instant, a trigger whose timeline an action of the instant changes after the
//! trigger's place runs once, after that action, and a change reaches another model one instant later, so a loop of
//! models advances time by one instant per hop and ends without a round bound.

use sim_machine::Memory;
use sim_periph::time::{Step, Timeline};
use sim_periph::{Instant, SimDuration};

use crate::desc::TestBoard;
use crate::support::{FLASH, load_spin};

use hop::Hop;
use pair::Pair;
use watcher::Watcher;

const T: u64 = 5_000_000;

/// True from `T` on: the instant the first trigger of each test fires.
fn at_t() -> impl Timeline<Value = bool> {
    Step::now(false).then_at(Instant::from_ps(T), true)
}

/// Two triggers in source order `early`, `late`; `late` fires at `T` and records `early`'s stamp at its own
/// instant. `log` holds `(ps, trigger, value of `wrote` it saw)`.
#[sim_regs_macro::model]
pub mod pair {
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{Level, State};

    use super::at_t;

    /// The pair's description.
    pub struct Pair {}

    struct Model {
        early_at: Stamp,
        wrote: State<u32>,
        log: State<Vec<(u64, char, u32)>>,
        /// The instant of the last reaction.
        at: Stamp,
        high: State<bool>,
    }

    impl Model {
        #[on(Step::events(&self.early_at))]
        fn early(&mut self) {
            let seen = *self.wrote;
            self.at.record();
            self.log
                .push((self.at.expect("recorded").as_ps(), 'e', seen));
            *self.high = true;
        }

        #[on(at_t())]
        fn late(&mut self) {
            *self.wrote += 1;
            let seen = *self.wrote;
            self.at.record();
            self.log
                .push((self.at.expect("recorded").as_ps(), 'l', seen));
            self.early_at.record();
        }

        /// High from `early` on.
        #[must_use]
        pub fn irq(&self) -> Level {
            Level::from(*self.high)
        }
    }

    impl Model {
        /// `(ps, trigger, value of wrote it saw)` per run of a trigger.
        pub(crate) fn log(&self) -> &[(u64, char, u32)] {
            &self.log
        }
    }
}

/// Logs the instants its level input reacts at.
#[sim_regs_macro::model]
mod watcher {
    use sim_periph::time::Stamp;
    use sim_periph::{Level, Sampled, State};

    /// The watcher's description.
    pub struct Watcher {}

    struct Model {
        pub irq: Sampled<Level>,
        log: State<Vec<u64>>,
        /// The instant of the last reaction.
        at: Stamp,
    }

    impl Model {
        #[on(irq)]
        fn irq(&mut self) {
            self.at.record();
            self.log.push(self.at.expect("recorded").as_ps());
        }
    }

    impl Model {
        /// The instants (ps) it reacted at.
        pub(crate) fn log(&self) -> &[u64] {
            &self.log
        }
    }
}

#[test]
fn a_trigger_whose_timeline_a_later_action_changes_at_its_instant_runs_once_after_it() {
    let (mut d, _hclk) = TestBoard::clocked(1_000_000);
    let pair = d.part("pair", Pair::default());
    let watcher = d.part("watcher", Watcher::default());
    pair.irq().to(watcher.irq());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    let mut m = d.build().unwrap();
    load_spin(&mut m);
    let (pair, watcher) = (pair.handle(&m), watcher.handle(&m));
    m.run_for(SimDuration::from_ps(2 * T)).unwrap();
    assert_eq!(
        m.model(pair).log(),
        [(T, 'l', 1), (T, 'e', 1)],
        "late first (its change was due when the pass began), then early once, at the same instant, seeing \
         late's write"
    );
    assert_eq!(
        m.model(watcher).log(),
        [T + 1],
        "the consumer reacts one instant later"
    );
}

/// One hop of a loop of two models: starts high at `T` if it `starts`; each change of its input toggles its
/// output, `budget` times. `hops`: the instants (ps) of its reactions.
#[sim_regs_macro::model]
pub mod hop {
    use sim_periph::time::Stamp;
    use sim_periph::{Level, Sampled, State};

    use super::at_t;

    /// The hop's description.
    pub struct Hop {
        /// The toggles it makes.
        #[default(0)]
        budget: u32,
        /// It goes high at `T`.
        #[default(false)]
        starts: bool,
    }

    struct Model {
        pub inp: Sampled<Level>,
        high: State<bool>,
        #[default(*self.budget)]
        left: State<u32>,
        hops: State<Vec<u64>>,
        /// The instant of the last reaction.
        at: Stamp,
    }

    impl Model {
        #[on(at_t(), when = *self.starts)]
        fn start(&mut self) {
            *self.high = true;
        }

        #[on(inp)]
        fn inp(&mut self) {
            self.at.record();
            self.hops.push(self.at.expect("recorded").as_ps());
            if *self.left > 0 {
                *self.left -= 1;
                *self.high = !*self.high;
            }
        }

        /// The output it toggles.
        #[must_use]
        pub fn out(&self) -> Level {
            Level::from(*self.high)
        }
    }

    impl Model {
        /// The instants (ps) of its reactions.
        pub(crate) fn hops(&self) -> &[u64] {
            &self.hops
        }

        /// The toggles it has left.
        pub(crate) fn left(&self) -> u32 {
            *self.left
        }
    }

    impl Hop {
        /// Toggles `budget` times; goes high at `T` if `starts`.
        pub(crate) fn new(budget: u32, starts: bool) -> Self {
            Self::builder().budget(budget).starts(starts).build()
        }
    }
}

/// A loop of two models through their sampled inputs: each change reaches the other one instant later, so the loop
/// advances 1 ps per hop and ends when the budgets are spent, with no round bound and no oscillation.
#[test]
fn a_loop_of_two_models_advances_one_instant_per_hop_and_ends() {
    let (mut d, _hclk) = TestBoard::clocked(1_000_000);
    let a = d.part("a", Hop::new(3, true));
    let b = d.part("b", Hop::new(3, false));
    a.out().to(b.inp());
    b.out().to(a.inp());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    let mut m = d.build().unwrap();
    load_spin(&mut m);
    m.run_for(SimDuration::from_ps(2 * T)).unwrap();
    let (a, b) = (a.handle(&m), b.handle(&m));
    assert_eq!(
        m.model(b).hops(),
        [T + 1, T + 3, T + 5, T + 7],
        "a's start, then a's toggles"
    );
    assert_eq!(m.model(a).hops(), [T + 2, T + 4, T + 6], "b's toggles");
    assert_eq!((m.model(a).left(), m.model(b).left()), (0, 0));
}
