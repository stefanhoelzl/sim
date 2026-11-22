//! A reaction's warnings reach `Harness::warnings` with the run that ran its instant, and the machine is quiet for a
//! snapshot after it.
//!
//! A run ends its last instant before it returns, as a board's run does (core-machine.md "The run loop": every step
//! but a joining `on_event` ends the open instant), so no later access is needed to hand the warnings over or to
//! leave the instant's touched slots clean.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{Freq, Instant, SimDuration};

/// The register of `Alarm`: `ARM.GO` (a write arms the alarm for the next `hclk` edge).
macro_rules! alarm_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            ARM @ 0x0 reset 0x0 { GO @ 0 rw; }
        } }
    };
}

/// An alarm that rings at the `hclk` edge after a write of `ARM.GO`: its reaction warns and raises `rang`.
#[sim_regs_macro::model(regs = alarm_regs)]
pub mod alarm {
    use sim_periph::model::Effects;
    use sim_periph::time::{Anchored, Step, Timeline, TimelineExt};
    use sim_periph::{Clock, FieldWrite, Polled, State, Warning};

    /// False until `clock` reaches edge `count`, true from it on; false forever while nothing is pending.
    fn due(clock: Anchored<Clock>, count: Option<u64>) -> impl Timeline<Value = bool> {
        match count {
            Some(count) => Step::now(false).then_at_count(clock, count, true).left(),
            None => Step::now(false).right(),
        }
    }

    /// The alarm's warning.
    pub(crate) const RANG: Warning = Warning::Model {
        model: "Alarm",
        name: "Rang",
    };

    /// The alarm's description.
    pub struct Alarm {}

    struct Model {
        pub hclk: Polled<Clock>,
        at: State<Option<u64>>,
        done: State<bool>,
    }

    impl Model {
        /// Whether the alarm rang.
        #[must_use]
        pub fn rang(&self) -> bool {
            *self.done
        }

        #[write(ARM.GO)]
        fn go(&mut self, fx: &mut Effects, req: FieldWrite<AlarmArm, bool>) {
            *self.arm.go = req.written();
            *self.at = Some(fx.value(&*self.hclk).saturating_add(1));
        }

        #[on(due(*self.hclk, *self.at))]
        fn ring(&mut self, fx: &mut Effects) {
            *self.at = None;
            *self.done = true;
            fx.warn(RANG);
        }
    }
}

use alarm::{Alarm, RANG};

const ARM: u32 = 0x0;

/// The ring's instant: the first edge of the 1 GHz `hclk` after the write at 0.
const RING: Instant = Instant::from_ps(1_000);

/// A harness whose alarm was armed at 0 and rings at [`RING`], and the handle of `rang`.
fn armed() -> (Harness, sim_periph::describe::OutputHandle<Alarm, bool>) {
    let alarm = Alarm::default();
    let (hclk, rang) = (alarm.hclk(), alarm.rang());
    let mut h = Harness::of(alarm).expect("the harness builds");
    h.clock(&hclk, Freq::hz(1_000_000_000).ok());
    let _reply = h.access(Request::write(ARM, 1));
    (h, rang)
}

#[test]
fn a_reactions_warning_is_kept_after_advance_to_its_instant() {
    let (mut h, _) = armed();
    h.advance_to(Instant::from_ps(999));
    assert_eq!(h.warnings(), [], "before the ring");
    h.advance_to(RING);
    assert_eq!(h.warnings(), [RANG]);
}

#[test]
fn a_reactions_warning_is_kept_after_an_advance_that_ends_at_its_instant_and_one_of_zero() {
    let (mut h, _) = armed();
    h.advance(SimDuration::from_ps(1_000));
    assert_eq!(h.warnings(), [RANG]);
    h.advance(SimDuration::ZERO);
    assert_eq!(h.warnings(), [RANG], "taken once");
}

#[test]
fn a_reactions_warning_comes_with_the_change_of_its_instant() {
    let (mut h, rang) = armed();
    h.advance_to(RING);
    assert_eq!(h.warnings(), [RANG], "the warning of the ring");
    assert_eq!(h.history(&rang), [(RING, true)], "the change of the ring");
    h.advance_to(Instant::from_ps(5_000));
    assert_eq!(h.warnings(), [RANG], "no other instant warned");
}

/// The warnings of every instant a run ran, the last one included, one per ring.
#[test]
fn every_instant_of_a_run_hands_over_its_warnings() {
    let (mut h, _) = armed();
    h.advance_to(RING);
    let _reply = h.access(Request::write(ARM, 1));
    h.advance(SimDuration::from_ps(1_000));
    assert_eq!(h.warnings(), [RANG, RANG]);
}

/// A snapshot right after the run of a reaction, with no access since, is taken, and its restore gives the state of
/// that run.
#[test]
fn a_run_that_ends_after_a_reaction_leaves_a_quiet_point() {
    let (mut h, rang) = armed();
    h.advance_to(RING);
    let snapshot = h.snapshot().expect("a quiet point after the ring");
    h.restore(&snapshot).expect("the restore");
    assert_eq!(h.now(), RING);
    assert!(h.output(&rang), "the ring's change");
}
