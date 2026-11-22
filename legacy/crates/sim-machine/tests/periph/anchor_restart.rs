//! `ClockMut::restart` from a trigger takes effect at the trigger's instant (timelines.md "Anchors and
//! continuation").

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{Freq, Level, SimDuration};

use restarted::Restarted;

/// The register of `Restarted`: `AT`, the step of `steps` at whose reach the trigger restarts `ck`.
macro_rules! restarted_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            AT @ 0x0 reset 0x0 { EDGE @ 0:32 rw; }
        } }
    };
}

/// A clock of 10 ns edges divided by 2 (`ck`), restarted by a trigger on `steps().reaches(AT)`, `steps` counting
/// 5 ns edges, when the reach rises (the trigger also runs when it falls, one step later); `runs` counts the
/// trigger's runs.
#[sim_regs_macro::model(regs = restarted_regs)]
pub mod restarted {
    use sim_machine::Harness;
    use sim_periph::time::{Change, Clock, Counter, TimelineExt};
    use sim_periph::{Level, Polled, State, Timeline};

    /// The model's description.
    pub struct Restarted {}

    struct Model {
        pub kernel_clock: Polled<Clock>,
        runs: State<u32>,
    }

    impl Model {
        #[continuous]
        fn ck(&self) -> Clock {
            (*self.kernel_clock).divide(2)
        }

        #[continuous]
        fn steps(&self) -> Counter {
            Counter::on(Clock::root().divide(5_000))
        }

        #[on(self.steps().reaches(*self.at.edge))]
        fn restart(&mut self, change: &Change<bool>) {
            *self.runs += 1;
            if change.to() {
                self.ck_mut().restart();
            }
        }

        /// High from the second edge of `ck` on.
        pub fn second(&self) -> impl Timeline<Value = Level> {
            self.ck().map(|n| Level::from(n >= 2))
        }
    }

    /// The trigger's runs so far.
    pub(super) fn runs(h: &Harness) -> u32 {
        h.inspect(|m: &Model| *m.runs)
    }
}

/// The first instant in ns, in steps of 5 ns up to 200 ns, at which `ck` has counted 2 edges, with a restart at
/// `5 * at_edge` ns, and the trigger's runs up to then.
fn second_edge(at_edge: u32) -> (Option<u64>, u32) {
    let r = Restarted::default();
    let (kernel_clock, second) = (r.kernel_clock(), r.second());
    let mut h = Harness::of(r).expect("the harness builds");
    assert_eq!(h.access(Request::write(0x0, at_edge)).into_result(), Ok(0));
    h.clock(&kernel_clock, Freq::hz(100_000_000).ok());
    let step = SimDuration::from_ps(5_000);
    let reached = (1..=40).map(|i| 5 * i).find(|_| {
        h.advance(step);
        h.output(&second) == Level::High
    });
    (reached, restarted::runs(&h))
}

/// A divide by 2 of 10 ns edges (edges at 20, 40 ns) restarted at 30 or 35 ns counts its next edge at the source's
/// second edge after it, 50 ns; without a restart, its second edge is at 40 ns. The trigger on the reach runs at its
/// rise and at its fall.
#[test]
fn a_restart_from_a_trigger_takes_effect_at_its_instant() {
    assert_eq!(second_edge(6), (Some(50), 2), "restarted at 30 ns");
    assert_eq!(second_edge(7), (Some(50), 2), "restarted at 35 ns");
    assert_eq!(second_edge(1_000), (Some(40), 0), "never restarted");
}
