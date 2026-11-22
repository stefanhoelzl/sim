//! The host-input log of the host pin API and its replay (debug.md "Run control", snapshots.md).
//!
//! Every call is logged in call order with its time, a replay of the log on a fresh machine gives the recorded run,
//! and a restore plus the suffix of the log from the snapshot's position gives it too.

use sim_machine::{HostPinSet, ReplayError};

use super::*;
use gate::Gate;

fn ps(n: u64) -> SimDuration {
    SimDuration::from_ps(n)
}

/// A recorded run on [`button`]: the press set ahead before its time, the release a `set` in a pause at T2, a
/// second press set ahead just before T3.
fn record(m: &mut Machine) {
    m.run_for(ps(T1 / 2)).unwrap();
    m.pin_set_at("button", at(T1), Drive::from(false)).unwrap();
    m.run_for(ps(T2 - T1 / 2)).unwrap();
    m.pin_set("button", Drive::Released).unwrap();
    m.run_for(ps(T3 - T2 - 1)).unwrap();
    m.pin_set_at("button", at(T3), Drive::from(false)).unwrap();
    to_end(m);
}

type Shown = (Vec<(u64, Resolved)>, Result<Resolved, PinError>);

/// What a run shows: the led's edges and the net's level.
fn shown(m: &Machine, led: &Held<Led>) -> Shown {
    (log(m, led), m.pin_level::<Drive>("button"))
}

#[test]
fn a_set_takes_effect_at_the_next_step_in_the_instant_of_the_pause() {
    let (mut m, led) = button();
    m.run_for(ps(T1)).unwrap();
    m.pin_set("button", Drive::from(false)).unwrap();
    assert_eq!(log(&m, &led), [], "not before a step");
    m.run_for(ps(T2 - T1)).unwrap();
    assert_eq!(log(&m, &led), [(hosted(T1), clean(Level::Low))]);
    let error = m.pin_set("led.level", Drive::from(true)).unwrap_err();
    assert_eq!(error, PinError::NotHost("led.level".into()));
    assert_eq!(m.input_log().position(), 1, "a failed set is not logged");
}

#[test]
fn every_host_input_is_logged_in_call_order_with_its_time() {
    let (mut m, _) = button();
    record(&mut m);
    let log = m.input_log();
    assert_eq!((log.first(), log.position()), (0, 3));
    let called: Vec<u64> = log.entries().iter().map(|e| e.called.as_ps()).collect();
    assert_eq!(called, [T1 / 2, T2, T3 - 1]);
    let timed: Vec<bool> = (log.entries().iter())
        .map(|e| e.call::<HostInput<Drive>>().is_some())
        .collect();
    assert_eq!(timed, [true, false, true], "the middle one is a set");
    let set = log.entries()[1].call::<HostPinSet<Drive>>().unwrap();
    assert_eq!((set.pin.as_str(), set.drive), ("button", Drive::Released));
    assert_eq!(m.host_inputs::<Drive>().count(), 2);
}

#[test]
fn a_replay_of_the_log_gives_the_recorded_run() {
    let (mut recorded, led) = button();
    record(&mut recorded);
    let expected = shown(&recorded, &led);
    let edges = [(T1, Level::Low), (T2, Level::High), (T3, Level::Low)];
    assert_eq!(
        expected.0,
        edges.map(|(t, l)| (hosted(t), clean(l))),
        "the run has the edges the inputs make"
    );
    let (mut replay, _) = button();
    replay.replay(recorded.input_log()).unwrap();
    to_end(&mut replay);
    assert_eq!(shown(&replay, &led), expected);
    assert_eq!(replay.input_log().position(), 3, "the replay logs again");
    assert_eq!(
        replay.host_inputs::<Drive>().collect::<Vec<_>>(),
        recorded.host_inputs::<Drive>().collect::<Vec<_>>()
    );
}

#[test]
fn a_replay_without_the_first_input_is_another_run() {
    let (mut recorded, led) = button();
    record(&mut recorded);
    // The log of a machine that made the later calls only: the press set ahead at the start is missing.
    let (mut later, _) = button();
    later.run_for(ps(T2)).unwrap();
    later.pin_set("button", Drive::Released).unwrap();
    later.run_for(ps(T3 - T2 - 1)).unwrap();
    later
        .pin_set_at("button", at(T3), Drive::from(false))
        .unwrap();
    let (mut replay, _) = button();
    replay.replay(later.input_log()).unwrap();
    to_end(&mut replay);
    assert_ne!(shown(&replay, &led), shown(&recorded, &led));
}

#[test]
fn restore_plus_the_log_suffix_is_the_recorded_run() {
    let (mut recorded, led) = button();
    recorded.run_for(ps(T1 / 2)).unwrap();
    recorded
        .pin_set_at("button", at(T1), Drive::from(false))
        .unwrap();
    recorded.run_for(ps(T2 - T1 / 2)).unwrap();
    let snapshot = recorded.snapshot().unwrap();
    recorded.pin_set("button", Drive::Released).unwrap();
    recorded.run_for(ps(T3 - T2 - 1)).unwrap();
    recorded
        .pin_set_at("button", at(T3), Drive::from(false))
        .unwrap();
    to_end(&mut recorded);
    let log = recorded.input_log().clone();
    // Another machine of the description takes the snapshot, then the calls after it.
    let (mut restored, _) = button();
    restored.restore(&snapshot).unwrap();
    assert_eq!(restored.input_log().first(), 1, "the snapshot's position");
    assert!(restored.input_log().entries().is_empty());
    restored.replay(&log).unwrap();
    to_end(&mut restored);
    assert_eq!(shown(&restored, &led), shown(&recorded, &led));
    assert_eq!(restored.input_log().position(), log.position());
    assert_eq!(
        restored.host_inputs::<Drive>().count(),
        1,
        "the call before the snapshot is part of its state, not of the restored log"
    );
    // The recorded machine itself goes back and replays its own log from the snapshot's position.
    recorded.restore(&snapshot).unwrap();
    recorded.replay(&log).unwrap();
    to_end(&mut recorded);
    assert_eq!(shown(&recorded, &led), shown(&restored, &led));
}

#[test]
fn a_replay_says_why_it_cannot_go_on() {
    let (mut recorded, _) = button();
    record(&mut recorded);
    let log = recorded.input_log();
    // A machine past the call.
    let (mut late, _) = button();
    late.run_for(ps(T3)).unwrap();
    let error = late.replay(log).unwrap_err();
    assert!(matches!(error, ReplayError::Late { .. }), "{error}");
    // A log that starts after the machine's position (taken from a restored machine).
    let (mut a, _) = button();
    a.pin_set_at("button", at(T1), Drive::from(false)).unwrap();
    let (mut b, _) = button();
    b.restore(&a.snapshot().unwrap()).unwrap();
    let (mut fresh, _) = button();
    let error = fresh.replay(b.input_log()).unwrap_err();
    assert!(
        matches!(
            error,
            ReplayError::Gap {
                first: 1,
                position: 0
            }
        ),
        "{error}"
    );
    // A machine of another description: the call fails.
    let mut other = desc().build().unwrap();
    let error = other.replay(log).unwrap_err();
    assert!(
        matches!(error, ReplayError::Call(PinError::NotHost(_))),
        "{error}"
    );
}

/// Drives the inverse of the level of its pin `level` while its pin `enable` is high.
#[sim_regs_macro::model]
pub mod gate {
    use sim_iface::Drive;
    use sim_periph::{Level, Pin, Sampled};

    /// The gate's description.
    pub struct Gate {}

    struct Model {
        pub enable: Pin<Sampled<Level>>,
        pub level: Pin<Sampled<Level>>,
    }

    impl Model {
        /// Released: `enable` only reads.
        #[must_use]
        pub fn enable(&self) -> Drive {
            Drive::Released
        }

        /// The inverse of its level while enabled, else released.
        #[must_use]
        pub fn level(&self) -> Drive {
            if self.enable.is_high() {
                Drive::from(!self.level.is_high())
            } else {
                Drive::Released
            }
        }
    }
}

/// A gated ring oscillator: it runs while the host pin `en` is high, one flip of its net per sampling (ports.md
/// "Sampled inputs").
fn ring() -> Machine {
    let mut d = desc();
    let gate = d.part("gate", Gate::default());
    gate.level().to(&PinNet::new("ring"));
    let host = HostPin::<Drive>::new();
    gate.enable().to(&host);
    d.add("en", host);
    d.build().unwrap()
}

/// The levels of the ring's net from `T1` on, one per picosecond for 8 ps, with `en` high from `T1` to `T1 + 5`
/// (set ahead, before the run).
fn ring_levels(m: &mut Machine) -> Vec<Resolved> {
    m.run_for(ps(T1 - 1 - m.now().as_ps())).unwrap();
    (0..8)
        .map(|_| {
            m.run_for(ps(1)).unwrap();
            m.pin_level::<Drive>("ring").unwrap()
        })
        .collect()
}

/// A ring oscillator's run replays: the enable resolves at `T1`, and from then on the gate's reaction to its net
/// flips it once per instant, the first at `T1 + 1`; the disable at `T1 + 5` reaches the gate one instant later,
/// which releases the net.
#[test]
fn a_replay_of_a_ring_oscillators_run_gives_the_recorded_run() {
    let mut recorded = ring();
    recorded
        .pin_set_at("en", at(T1), Drive::from(true))
        .unwrap();
    recorded
        .pin_set_at("en", at(T1 + 5), Drive::from(false))
        .unwrap();
    let levels = ring_levels(&mut recorded);
    let (high, low) = (clean(Level::High), clean(Level::Low));
    assert_eq!(
        levels[1..6],
        [high, low, high, low, high],
        "one flip per instant"
    );
    let released = Resolved::new(DigitalLevel::Floating { last: Level::High });
    assert_eq!(levels[6..], [released, released], "released, it stops");
    let mut replay = ring();
    replay.replay(recorded.input_log()).unwrap();
    assert_eq!(ring_levels(&mut replay), levels);
}

#[test]
fn a_restore_drops_a_queued_set_and_keeps_the_position() {
    let (mut m, led) = button();
    m.run_for(ps(T1)).unwrap();
    let snapshot = m.snapshot().unwrap();
    m.pin_set("button", Drive::from(false)).unwrap();
    m.restore(&snapshot).unwrap();
    assert_eq!(
        m.input_log().position(),
        0,
        "the set was after the snapshot"
    );
    m.run_for(ps(T2 - T1)).unwrap();
    assert_eq!(log(&m, &led), [], "never taken");
}
