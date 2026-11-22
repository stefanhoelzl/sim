//! Unit tests of the stop granule and the stop handle.

use std::sync::mpsc;
use std::thread;

use super::*;
use crate::Exit;
use crate::machine::tests::machine;

/// 1 ms in picoseconds.
const G: u64 = 1_000_000_000;

fn at(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// The machine with a vector table at the start of flash and `b .` as its reset handler: it runs for ever.
fn spinning() -> crate::Machine {
    let mut m = machine();
    let mut image = Vec::new();
    image.extend_from_slice(&0x0800_1000u32.to_le_bytes());
    image.extend_from_slice(&0x0800_0009u32.to_le_bytes());
    image.extend_from_slice(&0xE7FEu16.to_le_bytes());
    assert!(m.write_memory(0x0800_0000, &image));
    m
}

#[test]
fn a_granule_ends_at_the_next_multiple_or_at_the_end_of_the_run() {
    assert_eq!(granule_end(at(0), Instant::MAX), at(G));
    assert_eq!(granule_end(at(G - 1), Instant::MAX), at(G));
    assert_eq!(
        granule_end(at(G), Instant::MAX),
        at(2 * G),
        "strictly after"
    );
    assert_eq!(
        granule_end(at(5), at(G / 2)),
        at(G / 2),
        "the end comes first"
    );
    assert_eq!(granule_end(Instant::MAX, Instant::MAX), Instant::MAX);
}

#[test]
fn a_request_ends_the_next_run_at_its_first_granule_and_is_taken() {
    let mut m = spinning();
    let handle = m.stop_handle();
    assert!(!handle.is_requested());
    handle.clone().stop();
    assert!(handle.is_requested(), "all handles share one request");
    let long = SimDuration::from_ps(100 * G);
    assert_eq!(m.run_for(long).unwrap(), Exit::Stopped);
    assert_eq!(m.now(), at(G));
    assert!(!handle.is_requested(), "the run took it");
    assert_eq!(
        m.run_for(long).unwrap(),
        Exit::TimeReached,
        "no request, no stop"
    );
    assert_eq!(m.now(), at(101 * G));
}

#[test]
fn a_run_within_its_first_granule_never_looks_and_leaves_the_request() {
    let mut m = spinning();
    m.stop_handle().stop();
    assert_eq!(
        m.run_for(SimDuration::from_ps(G / 2)).unwrap(),
        Exit::TimeReached
    );
    assert!(m.stop_handle().is_requested());
    assert_eq!(m.run_for(SimDuration::from_ps(G)).unwrap(), Exit::Stopped);
    assert_eq!(m.now(), at(G), "the granule after the half one");
}

#[test]
fn a_stop_is_logged_as_the_run_up_to_its_time() {
    let mut m = spinning();
    m.stop_handle().stop();
    m.run_for(SimDuration::from_ps(100 * G)).unwrap();
    assert_eq!(m.sys.log.last_run(), Some(Exit::TimeReached));
}

#[test]
fn a_run_for_ever_is_ended_by_a_request_from_another_thread() {
    let mut m = spinning();
    let handle = m.stop_handle();
    let (go, wait) = mpsc::channel();
    // 213 days of simulated time: only the request ends this run.
    let exit = thread::scope(|s| {
        s.spawn(move || {
            wait.recv().unwrap();
            handle.stop();
        });
        go.send(()).unwrap();
        m.run_for(SimDuration::from_ps(u64::MAX)).unwrap()
    });
    assert_eq!(exit, Exit::Stopped);
    assert_eq!(m.now().as_ps() % G, 0, "at the end of a granule");
    assert!(m.now() < Instant::MAX);
    assert!(!m.stop_handle().is_requested());
}
