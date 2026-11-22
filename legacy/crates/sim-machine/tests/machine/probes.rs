//! Probes: semihosting through the Debug Control Block, BKPT without a probe, halting freezes time, halting
//! steps, host requests while halted, wakeups, FPB breakpoints, debugger accesses.

use sim_cortex_m::CortexM;
use sim_machine::{EngineConfig, Exit, ProbeId, ProbeRequest, ReplayError, SnapshotError};
use sim_semihost::{Config, MemConsole, Semihosting};
use sim_types::{CoreModel, Instant, RunMode};

use crate::firmware::BUSY_LOOP;
use crate::models::{
    ATTRS, Access, DEBUG, DHCSR, FP_COMP0, FP_CTRL, HALT, STAMP, Script, Scripted,
};
use crate::support::*;

/// `HFSR.DEBUGEVT` [DDI0553 rB.z §D1.2.123 p.1671].
const DEBUGEVT: u32 = 1 << 31;

fn probe(r: &Testbed, id: ProbeId) -> &Scripted {
    r.m.probe::<Scripted>(id).unwrap()
}

#[test]
fn semihosting_is_served_through_dcrsr_and_dcrdr() {
    let mut id = None;
    let mut r = testbed_with(SEMIHOST, EngineConfig::default(), |d, _| {
        id = Some(d.probe(Semihosting::new(Config::default(), MemConsole::new())));
    });
    let id = id.unwrap();
    assert_eq!(r.m.run_for(us(10)).unwrap(), Exit::ProbeExit(0));
    let sh = r.m.probe::<Semihosting<MemConsole>>(id).unwrap();
    assert_eq!(sh.console().stdout, b"hello\n");
    assert!(sh.error().is_none());
    assert!(
        r.m.now() < Instant::from_ps(1_000_000),
        "stopped where the guest exited"
    );
    assert!(r.m.probe::<Scripted>(id).is_none(), "another probe type");
}

#[test]
fn without_a_probe_bkpt_escalates_to_hardfault_with_debugevt() {
    let mut r = testbed(SEMIHOST);
    assert_eq!(r.m.run_for(us(2)).unwrap(), Exit::TimeReached);
    assert_eq!(r.word(IPSR_AT), 3);
    assert_eq!(r.word(HFSR_AT) & DEBUGEVT, DEBUGEVT);
}

/// Probes are no snapshot state (snapshots.md "Restoring"): a restore attaches them again, and a probe of a halted core
/// is told the halt again.
#[test]
fn a_restore_attaches_the_probes_again() {
    let script = Script {
        writes: vec![(DHCSR, DEBUG | HALT)],
        ..Script::default()
    };
    let (mut r, id) = scripted_testbed(BUSY, script);
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::Halted);
    let snapshot = r.m.snapshot().unwrap();
    r.m.restore(&snapshot).unwrap();
    assert_eq!(probe(&r, id).events(), ["Attached", "Halted", "Attached"]);
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::Halted);
    let events = probe(&r, id).events();
    assert_eq!(events[3..], ["Halted"], "told again");
}

#[test]
fn a_halted_core_freezes_time() {
    let script = Script {
        writes: vec![(DHCSR, DEBUG | HALT)],
        ..Script::default()
    };
    let (mut r, id) = scripted_testbed(BUSY, script);
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::Halted);
    let (now, cycles) = (r.m.now(), r.m.cpu_cycles());
    assert_eq!(
        r.m.core::<CortexM>().unwrap().model().run_mode(),
        RunMode::Halted
    );
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::Halted);
    assert_eq!(
        (r.m.now(), r.m.cpu_cycles()),
        (now, cycles),
        "no time passes"
    );
    assert_eq!(probe(&r, id).events(), ["Attached", "Halted"], "told once");
}

#[test]
fn halting_steps_execute_one_instruction_each() {
    let script = Script {
        writes: vec![(DHCSR, DEBUG | HALT)],
        steps: 3,
        resume: true,
        ..Script::default()
    };
    let (mut r, id) = scripted_testbed(BUSY, script);
    assert_eq!(r.m.run_for(us(2)).unwrap(), Exit::TimeReached);
    let halts = probe(&r, id)
        .events()
        .iter()
        .filter(|e| **e == "Halted")
        .count();
    assert_eq!(halts, 4, "the halt request, then one halt per step");
    assert!(r.word(LOOPS) > 0, "resumed");
}

#[test]
fn host_requests_reach_a_halted_probe_in_order() {
    let script = Script {
        writes: vec![(DHCSR, DEBUG | HALT)],
        go: Some(b"go".to_vec()),
        ..Script::default()
    };
    let (mut r, id) = scripted_testbed(BUSY, script);
    assert_eq!(r.m.run_for(us(1)).unwrap(), Exit::Halted);
    for request in [&b"a"[..], b"b", b"go"] {
        r.m.host_request(id, request);
    }
    assert_eq!(r.m.run_for(us(1)).unwrap(), Exit::TimeReached);
    let events = probe(&r, id).events();
    assert_eq!(events[2..], ["host a", "host b", "host go"]);
    assert!(r.word(LOOPS) > 0, "resumed by the last request");
}

#[test]
fn a_probe_wakes_at_its_time_and_may_end_the_run() {
    let script = Script {
        wake: Some(Instant::from_ps(2_000_000)),
        exit_on_wake: Some(7),
        ..Script::default()
    };
    let (mut r, id) = scripted_testbed(BUSY, script);
    assert_eq!(r.m.run_for(us(10)).unwrap(), Exit::ProbeExit(7));
    assert_eq!(r.m.now(), Instant::from_ps(2_000_000));
    assert_eq!(probe(&r, id).log[1], (2_000_000, "Wake".to_owned()));
}

#[test]
fn an_fpb_breakpoint_halts_the_core() {
    let script = Script {
        writes: vec![(DHCSR, DEBUG), (FP_COMP0, BUSY_LOOP | 1), (FP_CTRL, 0b11)],
        ..Script::default()
    };
    let (mut r, id) = scripted_testbed(BUSY, script);
    assert_eq!(r.m.run_for(us(2)).unwrap(), Exit::Halted);
    assert_eq!(r.m.core::<CortexM>().unwrap().registers().r[15], BUSY_LOOP);
    assert_eq!(probe(&r, id).events(), ["Attached", "Halted"]);
}

#[test]
fn a_breakpoint_removed_while_halted_lets_the_core_run_on() {
    let script = Script {
        writes: vec![(DHCSR, DEBUG), (FP_COMP0, BUSY_LOOP | 1), (FP_CTRL, 0b11)],
        halted: vec![Access::Write(FP_CTRL, 0b10)],
        resume: true,
        ..Script::default()
    };
    let (mut r, id) = scripted_testbed(BUSY, script);
    assert_eq!(r.m.run_for(us(2)).unwrap(), Exit::TimeReached);
    assert_eq!(
        probe(&r, id).events(),
        ["Attached", "Halted"],
        "halted once"
    );
    assert!(r.word(LOOPS) > 1, "looping past the old breakpoint");
}

#[test]
fn debugger_accesses_carry_the_debug_attribute() {
    let script = Script {
        reads: vec![DEV + ATTRS, DEV + STAMP, 0x6000_0000],
        writes: vec![(0x6000_0000, 1)],
        ..Script::default()
    };
    let (r, id) = scripted_testbed(0, script);
    let events = probe(&r, id).events();
    assert_eq!(events[1], "read Ok(3)", "privileged and debug");
    assert_eq!(events[2], "read Ok(0)", "at time zero");
    assert_eq!(events[3], "read Err(MemFault { addr: Addr(60000000) })");
    assert_eq!(events[4], "guest memory fault at 0x60000000");
}

/// A halted probe testbed, the requests `a`, `b`, `go` made while halted (logged in call order, all at one time), the
/// run on.
fn halted_requests() -> (Testbed, ProbeId) {
    let script = Script {
        writes: vec![(DHCSR, DEBUG | HALT)],
        go: Some(b"go".to_vec()),
        ..Script::default()
    };
    let (mut r, id) = scripted_testbed(BUSY, script);
    assert_eq!(r.m.run_for(us(1)).unwrap(), Exit::Halted);
    for request in [&b"a"[..], b"b", b"go"] {
        r.m.host_request(id, request);
    }
    assert_eq!(r.m.run_for(us(1)).unwrap(), Exit::TimeReached);
    (r, id)
}

#[test]
fn host_requests_are_logged_in_call_order_at_the_time_of_the_call() {
    let (r, id) = halted_requests();
    let log = r.m.input_log();
    assert_eq!(log.position(), 3);
    let calls: Vec<(&ProbeRequest, Instant)> = (log.entries().iter())
        .map(|e| (e.call::<ProbeRequest>().unwrap(), e.called))
        .collect();
    let bytes: Vec<&[u8]> = calls.iter().map(|(c, _)| c.bytes.as_slice()).collect();
    assert_eq!(bytes, [&b"a"[..], b"b", b"go"]);
    assert!(calls.iter().all(|(c, t)| c.probe == id && *t == calls[0].1));
    assert_eq!(
        calls[0].1,
        Instant::from_ps(0),
        "halted at the start: time stood"
    );
}

#[test]
fn a_replay_of_the_requests_gives_the_recorded_probe_run() {
    let (recorded, id) = halted_requests();
    let script = Script {
        writes: vec![(DHCSR, DEBUG | HALT)],
        go: Some(b"go".to_vec()),
        ..Script::default()
    };
    let (mut replay, id2) = scripted_testbed(BUSY, script);
    let log = recorded.m.input_log().clone();
    replay.m.replay(&log).unwrap();
    assert_eq!(replay.m.run_for(us(1)).unwrap(), Exit::TimeReached);
    assert_eq!(probe(&replay, id2).log, probe(&recorded, id).log);
    assert_eq!(replay.m.now(), recorded.m.now());
    assert_eq!(replay.m.input_log().position(), 3);
    assert_eq!(replay.word(LOOPS), recorded.word(LOOPS));
}

#[test]
fn a_replay_stops_where_the_machine_halted_before_the_call() {
    let (mut running, id) = scripted_testbed(BUSY, Script::default());
    assert_eq!(running.m.run_for(us(3)).unwrap(), Exit::TimeReached);
    running.m.host_request(id, b"late");
    let halting = Script {
        writes: vec![(DHCSR, DEBUG | HALT)],
        ..Script::default()
    };
    let (mut halted, _) = scripted_testbed(BUSY, halting);
    let error = halted.m.replay(running.m.input_log()).unwrap_err();
    assert!(
        matches!(
            error,
            ReplayError::Stopped {
                exit: Exit::Halted,
                ..
            }
        ),
        "{error}"
    );
    // The other way round: the recorded machine stopped at the call, the replaying one does not.
    let (recorded, _) = halted_requests();
    let (mut never, _) = scripted_testbed(BUSY, Script::default());
    let error = never.m.replay(recorded.m.input_log()).unwrap_err();
    assert!(
        matches!(
            error,
            ReplayError::Stopped {
                exit: Exit::TimeReached,
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn a_snapshot_waits_for_the_queued_requests_and_a_restore_logs_them_again() {
    let (mut r, id) = scripted_testbed(BUSY, Script::default());
    r.m.run_for(us(1)).unwrap();
    let snapshot = r.m.snapshot().unwrap();
    r.m.run_for(us(1)).unwrap();
    r.m.host_request(id, b"x");
    assert!(
        matches!(r.m.snapshot(), Err(SnapshotError::NotQuiet(_))),
        "a request queued is neither delivered nor in the snapshot"
    );
    // The request of the timeline the restore leaves is the restored timeline's call now.
    r.m.restore(&snapshot).unwrap();
    assert_eq!(r.m.input_log().first(), 0);
    let calls = r.m.input_log().entries();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].called, snapshot.now());
    r.m.run_for(us(1)).unwrap();
    assert_eq!(probe(&r, id).events().last(), Some(&"host x"));
    assert!(r.m.snapshot().is_ok(), "delivered");
}
