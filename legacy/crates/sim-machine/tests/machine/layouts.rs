//! The rows of the dirty buffer a machine lays out at build: a slot for each peripheral up to the last one cell
//! ids have, and machines of different layouts sharing one thread's buffer without seeing each other's writes.

use sim_machine::{BuildError, EngineConfig, Recorder};
use sim_periph::SimDuration;
use sim_profile::RunCounts;

use crate::desc::TestBoard;
use crate::support::*;

/// A clocked core with `n` peripherals (its clock and `n - 1` more fixed clocks).
fn with_peripherals(n: usize) -> Result<sim_machine::Machine, BuildError> {
    let (mut d, _) = TestBoard::clocked(1_000_000);
    for i in 1..n {
        let _ = d.clock(&format!("c{i}"), 1_000);
    }
    d.build()
}

#[test]
fn a_machine_has_at_most_4094_peripherals() {
    assert!(with_peripherals(4094).is_ok());
    let error = with_peripherals(4095).unwrap_err();
    assert_eq!(
        error,
        BuildError::TooManyPeripherals {
            count: 4095,
            max: 4094
        }
    );
    assert_eq!(
        error.to_string(),
        "the machine has 4095 peripherals, more than the 4094 that cell ids have slots for"
    );
}

/// The test machine running the busy program, counting; `padded` adds a part, so its layout differs.
fn machine(padded: bool) -> Testbed {
    testbed_with(BUSY, EngineConfig::default(), |d, _| {
        d.profiler(Recorder::counting());
        if padded {
            let _ = d.clock("pad", 1_000);
        }
    })
}

/// The run's slices.
const SLICES: u64 = 6;

/// What a run of `testbed` leaves: its state and its counters.
fn result(testbed: &mut Testbed) -> (String, RunCounts) {
    let counts = testbed.m.profiler().counts();
    (testbed.fingerprint(), counts)
}

/// The machine run alone, in [`SLICES`] slices of 500 ns.
fn alone(padded: bool) -> (String, RunCounts) {
    let mut testbed = machine(padded);
    for _ in 0..SLICES {
        testbed.m.run_for(ns(500)).unwrap();
    }
    result(&mut testbed)
}

#[test]
fn two_machines_run_interleaved_on_one_thread_give_what_each_gives_alone() {
    let (mut a, mut b) = (machine(false), machine(true));
    for _ in 0..SLICES {
        a.m.run_for(ns(500)).unwrap();
        b.m.run_for(ns(500)).unwrap();
    }
    assert_eq!(result(&mut a), alone(false), "the first machine");
    assert_eq!(result(&mut b), alone(true), "the second machine");
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test runs two machines on two threads at once"
)]
fn two_machines_on_two_threads_give_what_each_gives_on_one() {
    let runs = [false, true].map(|padded| std::thread::spawn(move || alone(padded)));
    let [a, b] = runs.map(|run| run.join().unwrap());
    assert_eq!([a, b], [alone(false), alone(true)]);
}

#[test]
fn a_machine_dropped_mid_run_leaves_nothing_to_the_next_one() {
    let mut a = machine(true);
    a.m.run_for(SimDuration::from_ps(1_234_567)).unwrap();
    drop(a);
    let mut b = machine(false);
    for _ in 0..SLICES {
        b.m.run_for(ns(500)).unwrap();
    }
    assert_eq!(result(&mut b), alone(false));
}
