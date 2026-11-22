//! Machine snapshots on the test machine (snapshots.md, machine-description.md "Deferred writers"): a deferred writer
//! restored mid-transfer gets its ranges decided again, so the core's reads of its destination catch it up as in
//! the original run; the pin nets are snapshot state; the reactions a delivery deferred to the next instant are
//! snapshot state, with the event values that wait and the values their outputs last delivered.

use sim_machine::{Machine, Memory, Recorder};
use sim_periph::SimDuration;
use sim_profile::RunCounts;

use crate::core::model_loops;
use crate::desc::{Held, TestBoard};
use crate::models::Script;
use crate::models::loops::{Loops, Mode};
use crate::support::*;

/// What the core and memory look like now, and the copier's progress.
fn seen(c: &CopierTestbed) -> (String, u32) {
    (c.t.fingerprint(), c.t.m.model(c.copier).copied())
}

#[test]
fn a_writer_restored_mid_transfer_is_caught_up_before_the_core_reads_its_bytes() {
    let mut c = copier_testbed(COPIER_TEST, Script::default(), &copier_source());
    c.t.m.run_for(ns(3 * 617)).unwrap();
    let copied = c.t.m.model(c.copier).copied();
    assert!(
        (1..64).contains(&copied) && c.t.m.model(c.copier).deferral().any_granted(),
        "mid-transfer with granted ranges: {copied} words"
    );
    let snapshot = c.t.m.snapshot().unwrap();
    for _ in 0..20 {
        c.t.m.run_for(ns(617)).unwrap();
    }
    let expected = seen(&c);
    c.t.m.restore(&snapshot).unwrap();
    assert_eq!(c.t.m.model(c.copier).copied(), copied, "back mid-transfer");
    for _ in 0..20 {
        c.t.m.run_for(ns(617)).unwrap();
    }
    assert_eq!(seen(&c), expected);
}

/// A core at 1 MHz whose empty flash locks it up (it runs no code, so its engine counts nothing) and the loops model
/// in `mode`, wired as `wire` says, counted; the machine.
fn looped(wire: impl FnOnce(&Held<Loops>), mode: Mode) -> Machine {
    let (mut d, _) = TestBoard::clocked(1_000_000);
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.profiler(Recorder::counting());
    wire(&model_loops(&mut d, mode));
    d.build().unwrap()
}

/// What `m` does in `n` instants of 1 ps: the loops model's input, output, and items taken after each, and the
/// counts of the run.
fn hops(m: &mut Machine, n: usize) -> (Vec<String>, RunCounts) {
    let loops = m.find::<Loops>("loops").unwrap();
    let before = m.profiler().counts();
    let states = (0..n)
        .map(|_| {
            m.run_for(SimDuration::from_ps(1)).unwrap();
            let l = m.model(loops);
            format!("{:?} {:?} {:?} {}", m.now(), l.d_level(), l.q(), l.ticks())
        })
        .collect();
    (states, m.profiler().counts().since(&before))
}

/// The run from a snapshot taken at 1 us, while a reaction a delivery deferred waits for 1 us + 1 ps (model.md "The
/// order of actions in one instant"), is the run without the snapshot: the same instants and model states, and
/// every counter (the restore counts its flush before the run).
fn restores_to_the_same_run(mut m: Machine) {
    m.run_for(us(1)).unwrap();
    let snapshot = m.snapshot().unwrap();
    let unbroken = hops(&mut m, 4);
    m.restore(&snapshot).unwrap();
    assert_eq!(hops(&mut m, 4), unbroken);
}

/// A state input's deferred reaction: the inverter wired to itself, its commit at 1 us; the output's delivered value
/// and the reaction are in flight, and the reaction's commit delivers the change once, as without the snapshot.
#[test]
fn a_snapshot_with_a_deferred_reaction_restores_to_the_same_run_counters_included() {
    let m = looped(|l| l.q().to(l.d()), Mode::Oscillate);
    restores_to_the_same_run(m);
}

/// An event value waits for its reaction: the event loop of the model with itself (3, 2, 1, 0 from 1 us on, a hop
/// per picosecond), its first value in flight at the snapshot. Its `q`, wired to its `d` too, stays low: the restore
/// evaluates the value it delivered, so the reactions' commits deliver nothing, as without the snapshot.
#[test]
fn a_snapshot_with_an_event_value_waiting_restores_to_the_same_run_counters_included() {
    let m = looped(
        |l| {
            l.tick().to(l.tock());
            l.q().to(l.d());
        },
        Mode::Events,
    );
    restores_to_the_same_run(m);
}

/// A state input's and an event input's reactions at once: the inverter wired to itself and the event loop, both
/// from 1 us on.
#[test]
fn a_snapshot_with_a_state_and_an_event_reaction_in_flight_restores_to_the_same_run() {
    let m = looped(
        |l| {
            l.tick().to(l.tock());
            l.q().to(l.d());
        },
        Mode::Oscillate,
    );
    restores_to_the_same_run(m);
}

/// PROF1-8-outside-slices: a restore, outside any slice, counts its flush of the code cache once, and the counts go
/// on from before it (none goes back).
#[test]
fn prof1_8_a_restore_counts_its_flush_once_and_keeps_the_counts() {
    let mut c = copier_testbed(COPIER_TEST, Script::default(), &copier_source());
    c.t.m.run_for(ns(3 * 617)).unwrap();
    let snapshot = c.t.m.snapshot().unwrap();
    c.t.m.run_for(ns(617)).unwrap();
    let before = c.t.m.profiler().counts();
    c.t.m.restore(&snapshot).unwrap();
    let after = c.t.m.profiler().counts();
    let flushes = sim_profile::Counter::Flushes;
    assert_eq!(after[flushes], before[flushes] + 1);
    assert!(
        before.0.iter().zip(after.0).all(|(b, a)| a >= *b),
        "{before:?} {after:?}"
    );
}
