//! A trigger at the instant a sampled input's change arrives, before the input's reaction.
//!
//! ports.md "Sampled inputs": the delivery of the instant comes ahead of the trigger, so its action reads the value
//! delivered at its instant, and in the steady state that delivery allocates nothing.

use sim_machine::Harness;
use sim_periph::SimDuration;
use sim_periph::access::Request;
use sim_periph::model::Reply;

use ahead::Ahead;
use toggler::Toggler;

/// The time between two flips of [`Toggler`] (ps).
const PERIOD: u64 = 10_000;

/// The registers of `Ahead`: `SEEN` (1: the trigger's last action read `x` high), `LOOKS` (its actions),
/// `REACTS` (the reactions to `x`).
macro_rules! ahead_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SEEN @ 0x0 reset 0x0 { V @ 0:32 ro; }
            LOOKS @ 0x4 reset 0x0 { N @ 0:32 ro; }
            REACTS @ 0x8 reset 0x0 { N @ 0:32 ro; }
        } }
    };
}

/// A level that flips at every multiple of [`PERIOD`], by a trigger of its own: high after an odd number of flips.
#[sim_regs_macro::model]
pub mod toggler {
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{Instant, Level, State};

    /// The toggler's description.
    pub struct Toggler {}

    struct Model {
        /// The flips so far.
        flips: State<u64>,
    }

    impl Model {
        /// True from the instant of the next flip on.
        fn next_flip(&self) -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps((*self.flips + 1) * super::PERIOD), true)
        }

        #[on(self.next_flip())]
        fn flip(&mut self) {
            *self.flips += 1;
        }

        /// High after an odd number of flips.
        #[must_use]
        pub fn level(&self) -> Level {
            Level::from(!self.flips.is_multiple_of(2))
        }
    }
}

/// A trigger at place 0 that looks at `x` 1 ps after each multiple of [`PERIOD`], the instant a change of `x` at
/// the multiple arrives, and a reaction to `x` at place 1.
#[sim_regs_macro::model(regs = ahead_regs)]
pub mod ahead {
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{Instant, Level, Sampled, State};

    /// The looker's description.
    pub struct Ahead {}

    struct Model {
        pub x: Sampled<Level>,
        seen: State<u32>,
        looks: State<u64>,
        reacts: State<u32>,
    }

    impl Model {
        /// True from the instant of the next look on.
        fn next_look(&self) -> impl Timeline<Value = bool> {
            let at = (*self.looks + 1) * super::PERIOD + 1;
            Step::now(false).then_at(Instant::from_ps(at), true)
        }

        #[on(self.next_look())]
        fn look(&mut self) {
            *self.looks += 1;
            *self.seen = u32::from(*self.x == Level::High);
        }

        #[on(x)]
        fn changed(&mut self) {
            *self.reacts += 1;
        }

        #[read(SEEN.V)]
        fn seen(&self) -> u32 {
            *self.seen
        }

        #[read(LOOKS.N)]
        fn looks(&self) -> u32 {
            u32::try_from(*self.looks).unwrap_or(u32::MAX)
        }

        #[read(REACTS.N)]
        fn reacts(&self) -> u32 {
            *self.reacts
        }
    }
}

const SEEN: u32 = 0x0;
const LOOKS: u32 = 0x4;
const REACTS: u32 = 0x8;

/// A toggler wired to the looker's `x`.
fn testbed() -> Harness {
    let (toggler, ahead) = (Toggler::default(), Ahead::default());
    toggler.level().to(ahead.x());
    Harness::default()
        .join(toggler)
        .at(0, ahead)
        .build()
        .expect("the harness builds")
}

#[test]
fn a_trigger_ahead_of_an_inputs_reaction_reads_the_value_delivered_at_its_instant() {
    let mut h = testbed();
    let period = SimDuration::from_ps(PERIOD);
    h.advance(SimDuration::from_ps(1));
    for n in 1..=4_u32 {
        h.advance(period);
        assert_eq!(h.access(Request::read(LOOKS)), Reply::ok(n), "look {n} ran");
        assert_eq!(
            h.access(Request::read(SEEN)),
            Reply::ok(n % 2),
            "look {n} reads the level of flip {n}, delivered at its instant"
        );
        assert_eq!(
            h.access(Request::read(REACTS)),
            Reply::ok(n),
            "and the reaction to it runs"
        );
    }
}

/// Each period holds a flip, its delivery at a look ahead of the reaction, the look, and the reaction: none of
/// them allocates.
#[test]
fn the_delivery_ahead_of_a_trigger_does_not_allocate_in_the_steady_state() {
    let mut h = testbed();
    let period = SimDuration::from_ps(PERIOD);
    h.advance(SimDuration::from_ps(1));
    for _ in 0..4 {
        h.advance(period);
    }
    for i in 4..104 {
        let ran = allocation_counter::measure(|| h.advance(period));
        assert_eq!(ran.count_total, 0, "period {i}");
    }
    assert_eq!(h.access(Request::read(LOOKS)), Reply::ok(104));
    assert_eq!(h.access(Request::read(REACTS)), Reply::ok(104));
    assert_eq!(
        h.access(Request::read(SEEN)),
        Reply::ok(0),
        "flip 104 is low"
    );
}
