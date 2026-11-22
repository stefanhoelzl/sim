//! A stop from another thread is no host input (crates/sim-machine/README.md "Stopping a run"): it is not
//! logged, and a replay of the log reaches the time of the call after a stop by an ordinary run.

use sim_machine::Exit;

use super::*;

/// 1 ms and 2 ms (ps): the first stop granule and the length of the run after the call.
const GRANULE: u64 = 1_000_000_000;
const AFTER: u64 = 2_000_000_000;

#[test]
fn a_stop_is_not_logged_and_the_replay_of_the_calls_after_it_gives_the_recorded_run() {
    let (mut recorded, led) = button();
    recorded.stop_handle().stop();
    let exit = recorded
        .run_for(SimDuration::from_ps(10 * GRANULE))
        .unwrap();
    assert_eq!(exit, Exit::Stopped);
    assert_eq!(recorded.now(), at(GRANULE));
    assert_eq!(recorded.input_log().position(), 0, "the stop is no input");
    recorded.pin_set("button", Drive::from(false)).unwrap();
    let exit = recorded.run_for(SimDuration::from_ps(AFTER)).unwrap();
    assert_eq!(exit, Exit::TimeReached);
    let log = recorded.input_log();
    assert_eq!(
        log.entries()[0].called,
        at(GRANULE),
        "called where the run stopped"
    );

    let (mut replay, _) = button();
    replay.replay(log).unwrap();
    assert_eq!(
        replay.now(),
        at(GRANULE),
        "the replay reaches the call without a stop"
    );
    replay.run_for(SimDuration::from_ps(AFTER)).unwrap();
    assert_eq!(self::log(&replay, &led), self::log(&recorded, &led));
    assert_eq!(
        self::log(&recorded, &led),
        [(hosted(GRANULE), clean(Level::Low))]
    );
    assert_eq!(replay.now(), recorded.now());
}
