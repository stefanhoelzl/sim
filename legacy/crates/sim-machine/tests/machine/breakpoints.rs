//! FPB breakpoints as translate-time hooks (debug.md "Breakpoints") on the test firmware's breakpoint program: the
//! core halts before the instruction at a breakpoint with `DFSR.BKPT`, in the middle of a block, in the middle
//! of an IT block, at the first block of a run (after a WFI wake, after an exception return, at every slice
//! boundary), and resuming does not hit it again; the same in every engine mode and with chaining on and off. The
//! executor re-reads the core's breakpoints after every change of them: a guest store, a debugger write, GDB's
//! insertion, a power cycle, a restore; with `ENABLE` clear it hands the JIT none.

use sim_cortex_m::CortexM;
use sim_machine::{EngineConfig, Exit, ProbeId, Recorder};
use sim_periph::Cpu;
use sim_profile::Counter;
use sim_types::Instant;

use crate::firmware::{BP_GUEST_AT, BP_IT, BP_MID, BP_RET, BP_WAKE, BUSY_LOOP, IDLE, IMAGE};
use crate::models::{Access, DCRDR, DCRSR, DEBUG, DHCSR, FP_COMP0, FP_CTRL, Script, Scripted};
use crate::support::*;

/// `DFSR` and its `BKPT` (breakpoint event) and `HALTED` (step) bits, write-one-to-clear
/// [DDI0553 rB.z §D1.2.38 p.1529-1530].
const DFSR: u32 = 0xE000_ED30;
const DFSR_BKPT: u32 = 1 << 1;
const DFSR_HALTED: u32 = 1 << 0;

/// The breakpoint sites with r6 when the core halts there (one bit per instruction that ran before).
const SITES: [(u32, u32); 4] = [(BP_MID, 1), (BP_IT, 15), (BP_WAKE, 31), (BP_RET, 95)];

/// The firmware's results once every instruction ran (A to D), whatever halted it on the way.
const DONE: [u32; 4] = [7, 31, 95, 223];

/// The breakpoint program with FPB comparator 0 at `addr`, engine options `jit`, and a probe that logs `DFSR` (then
/// clears it), the PC and r6 at every halt, takes `steps` halting steps, then resumes.
fn breakpoint_at(addr: u32, jit: EngineConfig, steps: u32) -> (Testbed, ProbeId) {
    breakpoints_at(&[addr], jit, steps)
}

/// [`breakpoint_at`] with FPB comparators 0, 1, .. at `addrs`.
fn breakpoints_at(addrs: &[u32], jit: EngineConfig, steps: u32) -> (Testbed, ProbeId) {
    let mut writes = vec![(DHCSR, DEBUG)];
    writes.extend((0..).zip(addrs).map(|(n, a)| (FP_COMP0 + 4 * n, a | 1)));
    writes.push((FP_CTRL, 0b11));
    let script = Script {
        writes,
        halted: vec![
            Access::Read(DFSR),
            Access::Write(DFSR, DFSR_BKPT | DFSR_HALTED),
            Access::Write(DCRSR, 15),
            Access::Read(DCRDR),
            Access::Write(DCRSR, 6),
            Access::Read(DCRDR),
        ],
        steps,
        resume: true,
        ..Script::default()
    };
    let mut id = None;
    let r = testbed_with(BP, jit, |b, _| {
        id = Some(b.probe(Scripted::new(script)));
    });
    (r, id.unwrap())
}

/// The probe's log of one halt: `DFSR`, the PC, r6.
fn halt(dfsr: u32, pc: u32, r6: u32) -> Vec<String> {
    let mut log = vec!["Halted".to_owned()];
    log.extend([dfsr, pc, r6].map(|v| format!("read Ok({v:x})")));
    log
}

/// The events the probe logged after `Attached`.
fn halts(r: &Testbed, id: ProbeId) -> Vec<String> {
    let events = r.m.probe::<Scripted>(id).unwrap().events();
    assert_eq!(events[0], "Attached");
    events[1..].iter().map(|e| (*e).to_owned()).collect()
}

/// The firmware's results A to D.
fn results(r: &Testbed) -> [u32; 4] {
    [A, B, C, D].map(|w| r.word(w))
}

/// At each site the core halts once, before the instruction (r6 without its bit), with `DFSR.BKPT`; resuming runs
/// the instruction there and the rest of the program without halting again.
#[test]
fn an_fpb_breakpoint_halts_before_its_instruction_once() {
    for (addr, r6) in SITES {
        let (mut r, id) = breakpoint_at(addr, EngineConfig::default(), 0);
        assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::TimeReached);
        assert_eq!(halts(&r, id), halt(DFSR_BKPT, addr, r6), "{addr:#x}");
        assert_eq!(results(&r), DONE, "{addr:#x}");
        assert!(r.word(LOOPS) > 0);
        if addr == BP_RET {
            assert_eq!(r.word(STACKED_PC), BP_RET, "the interrupt returned there");
        }
    }
}

/// A restore hands the core's breakpoints to the flushed JIT again: the run from the snapshot halts at the site again.
#[test]
fn a_restored_machine_halts_at_its_breakpoints_again() {
    let (addr, r6) = SITES[0];
    let (mut r, id) = breakpoint_at(addr, EngineConfig::default(), 0);
    let snapshot = r.m.snapshot().unwrap();
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::TimeReached);
    r.m.restore(&snapshot).unwrap();
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::TimeReached);
    let mut twice = halt(DFSR_BKPT, addr, r6);
    twice.push("Attached".to_owned());
    twice.extend(halt(DFSR_BKPT, addr, r6));
    assert_eq!(halts(&r, id), twice);
    assert_eq!(results(&r), DONE);
}

/// `DHCSR.S_RETIRE_ST`: the first read after a run and after a halting step has the
/// bit set (instructions retired since the last read), the second read of each halt has it clear.
#[test]
fn s_retire_st_is_set_after_a_run_and_a_step_and_cleared_by_the_read() {
    const S_RETIRE_ST: u32 = 1 << 24;
    let script = Script {
        writes: vec![(DHCSR, DEBUG), (FP_COMP0, BP_MID | 1), (FP_CTRL, 0b11)],
        halted: vec![Access::Read(DHCSR), Access::Read(DHCSR)],
        steps: 1,
        resume: true,
        ..Script::default()
    };
    let mut id = None;
    let mut r = testbed_with(BP, EngineConfig::default(), |b, _| {
        id = Some(b.probe(Scripted::new(script)));
    });
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::TimeReached);
    let events = r.m.probe::<Scripted>(id.unwrap()).unwrap().events();
    let retired: Vec<bool> = events
        .iter()
        .filter_map(|e| e.strip_prefix("read Ok(")?.strip_suffix(')'))
        .map(|v| u32::from_str_radix(v, 16).unwrap() & S_RETIRE_ST != 0)
        .collect();
    assert_eq!(
        retired,
        [true, false, true, false],
        "after the run to the breakpoint, then after the step"
    );
}

/// Only the first instruction after a resume skips the check: a later run starting at another breakpoint (after
/// the WFI wake) halts there.
#[test]
fn a_breakpoint_after_a_resume_halts_at_the_first_block_of_a_later_run() {
    let (mut r, id) = breakpoints_at(&[BP_MID, BP_WAKE], EngineConfig::default(), 0);
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::TimeReached);
    let mut expected = halt(DFSR_BKPT, BP_MID, 1);
    expected.extend(halt(DFSR_BKPT, BP_WAKE, 31));
    assert_eq!(halts(&r, id), expected);
    assert_eq!(results(&r), DONE);
}

/// GDB's "reset, break at the reset handler, continue": a breakpoint at the reset handler halts at the first boot
/// and again in the first run after the software reset (SYSRESETREQ, a Warm reset keeping the FPB and
/// `C_DEBUGEN`), although the core left Debug state before it: the reset keeps the count of Debug-state exits,
/// so that run is no resume.
#[test]
fn a_breakpoint_at_the_reset_handler_halts_again_after_a_reset() {
    let vector = u32::from_le_bytes(IMAGE[4..8].try_into().unwrap());
    let handler = vector & !1;
    let script = Script {
        writes: vec![(DHCSR, DEBUG), (FP_COMP0, handler | 1), (FP_CTRL, 0b11)],
        halted: vec![Access::Write(DCRSR, 15), Access::Read(DCRDR)],
        resume: true,
        ..Script::default()
    };
    let mut id = None;
    let mut r = testbed_with(SEV, EngineConfig::default(), |b, _| {
        id = Some(b.probe(Scripted::new(script)));
    });
    assert_eq!(r.m.run_for(us(10)).unwrap(), Exit::TimeReached);
    let at_handler = vec!["Halted".to_owned(), format!("read Ok({handler:x})")];
    assert_eq!(
        halts(&r, id.unwrap()),
        [at_handler.clone(), at_handler].concat()
    );
    assert_eq!(r.word(BOOTS), 2, "rebooted once");
}

/// A halting step from a breakpoint executes the instruction there (it resumes from Debug state).
#[test]
fn a_halting_step_from_a_breakpoint_executes_its_instruction() {
    let (mut r, id) = breakpoint_at(BP_MID, EngineConfig::default(), 1);
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::TimeReached);
    let mut expected = halt(DFSR_BKPT, BP_MID, 1);
    expected.extend(halt(DFSR_HALTED, BP_MID + 2, 3));
    assert_eq!(halts(&r, id), expected);
    assert_eq!(results(&r), DONE);
}

/// Runs split at every cycle start every instruction as the first block of a run: the breakpoint halts there
/// all the same, and the machine ends in the state of one unsplit run.
#[test]
fn a_breakpoint_halts_at_every_slice_boundary() {
    for (addr, r6) in SITES {
        let (mut whole, _) = breakpoint_at(addr, EngineConfig::default(), 0);
        assert_eq!(whole.m.run_for(us(3)).unwrap(), Exit::TimeReached);
        let (mut split, id) = breakpoint_at(addr, EngineConfig::default(), 0);
        for _ in 0..300 {
            assert_eq!(split.m.run_for(ns(CYCLE_NS)).unwrap(), Exit::TimeReached);
        }
        assert_eq!(halts(&split, id), halt(DFSR_BKPT, addr, r6), "{addr:#x}");
        assert_eq!(split.fingerprint(), whole.fingerprint(), "{addr:#x}");
    }
}

/// Chaining on and off, the interpreter and the hybrid execution mode give the same halts and the
/// same machine state.
#[test]
fn breakpoints_agree_in_every_engine_mode() {
    let modes = [
        (true, EngineConfig::compile_first()),
        (false, EngineConfig::compile_first()),
        (true, EngineConfig::interpret_only()),
        (true, EngineConfig::production()),
    ];
    for (addr, r6) in SITES {
        let mut prints = Vec::new();
        for (chain, execution) in modes {
            let jit = execution.with_chain(chain);
            let (mut r, id) = breakpoint_at(addr, jit, 0);
            assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::TimeReached);
            let mode = format!("{addr:#x} chain {chain} {execution:?}");
            assert_eq!(halts(&r, id), halt(DFSR_BKPT, addr, r6), "{mode}");
            prints.push(r.fingerprint());
        }
        assert!(prints[1..].iter().all(|p| *p == prints[0]), "{addr:#x}");
    }
}

// ------------------------------------------------- the executor re-reads the breakpoints after every change

/// The test machine running `program` with a probe that writes `writes` on attaching and, at every halt, makes the
/// accesses `first`, then logs `DFSR` (then clears it), the PC and r6, and resumes.
fn halting(program: u32, writes: Vec<(u32, u32)>, first: Vec<Access>) -> (Testbed, ProbeId) {
    let mut halted = first;
    halted.extend([
        Access::Read(DFSR),
        Access::Write(DFSR, DFSR_BKPT | DFSR_HALTED),
        Access::Write(DCRSR, 15),
        Access::Read(DCRDR),
        Access::Write(DCRSR, 6),
        Access::Read(DCRDR),
    ]);
    let script = Script {
        writes,
        halted,
        resume: true,
        ..Script::default()
    };
    let mut id = None;
    let r = testbed_with(program, EngineConfig::default(), |b, _| {
        id = Some(b.probe(Scripted::new(script)));
    });
    (r, id.unwrap())
}

/// No breakpoint address.
const NONE: [u32; 0] = [];

/// The core's breakpoint addresses now.
fn core_breakpoints(r: &Testbed) -> Vec<u32> {
    Cpu::breakpoints(r.m.core::<CortexM>().unwrap().model()).collect()
}

/// A guest store to `FP_COMP0` and `FP_CTRL` (a write into the core's window) stops the next run before the armed
/// address, and the guest's disable lets the second pass run through it.
#[test]
fn a_guest_store_arms_a_breakpoint_for_the_next_run_and_a_guest_disable_runs_through() {
    let (mut r, id) = halting(BP_GUEST, vec![(DHCSR, DEBUG)], Vec::new());
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::TimeReached);
    assert_eq!(halts(&r, id), halt(DFSR_BKPT, BP_GUEST_AT, 0));
    assert_eq!(r.word(A), 2, "both passes ran");
    assert_eq!(core_breakpoints(&r), NONE);
}

/// A debugger write in a halt (comparator 1 at `BP_WAKE`, through the probe's port) takes effect at the resume.
#[test]
fn a_debugger_write_in_a_halt_takes_effect_at_the_resume() {
    let writes = vec![(DHCSR, DEBUG), (FP_COMP0, BP_MID | 1), (FP_CTRL, 0b11)];
    let arm = vec![Access::Write(FP_COMP0 + 4, BP_WAKE | 1)];
    let (mut r, id) = halting(BP, writes, arm);
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::TimeReached);
    let mut expected = halt(DFSR_BKPT, BP_MID, 1);
    expected.extend(halt(DFSR_BKPT, BP_WAKE, 31));
    assert_eq!(halts(&r, id), expected);
    assert_eq!(results(&r), DONE);
}

/// GDB's sequence through the same port (`sim-gdb` `breakpoints.rs`): the attach halts the core, clears the
/// comparators and enables the FPB; the insertion in the halt writes the first comparator. The resume stops at it.
#[test]
fn gdb_s_attach_and_insertion_take_effect_at_the_resume() {
    let mut writes = vec![(DHCSR, DEBUG | 0b10)];
    writes.extend((0..8).map(|n| (FP_COMP0 + 4 * n, 0)));
    writes.push((FP_CTRL, 0b11));
    let insert = vec![Access::Write(FP_COMP0, BP_WAKE | 1)];
    let (mut r, id) = halting(BP, writes, insert);
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::TimeReached);
    let log = halts(&r, id);
    assert_eq!(log.iter().filter(|e| *e == "Halted").count(), 2, "{log:?}");
    assert_eq!(log[4..], halt(DFSR_BKPT, BP_WAKE, 31), "{log:?}");
    assert_eq!(results(&r), DONE);
}

/// A power cycle clears the comparators: the boot after it runs through the old address (`IDLE`) with halting debug
/// enabled again.
#[test]
fn a_power_cycle_clears_the_breakpoints_and_the_next_boot_runs_through_the_old_address() {
    let script = Script {
        writes: vec![(DHCSR, DEBUG), (FP_COMP0, IDLE | 1), (FP_CTRL, 0b11)],
        wake: Some(Instant::from_ps(8_000_000)),
        wake_writes: vec![(DHCSR, DEBUG)],
        resume: true,
        ..Script::default()
    };
    let mut id = None;
    let mut r = testbed_with(POWER, EngineConfig::default(), |b, _| {
        id = Some(b.probe(Scripted::new(script)));
    });
    assert_eq!(r.m.run_for(us(12)).unwrap(), Exit::TimeReached);
    assert_eq!(
        halts(&r, id.unwrap()),
        ["Wake"],
        "no halt at the old address"
    );
    assert_eq!(r.word(BOOTS), 2, "rebooted once");
    assert_eq!(core_breakpoints(&r), NONE);
    let pc = r.m.core::<CortexM>().unwrap().registers().r[15];
    assert_eq!(pc, IDLE);
}

/// A restore hands the restored set to a JIT that has another one: a snapshot taken right after the guest armed its
/// breakpoint, restored into a machine that never ran, stops before the armed address. The probe there writes nothing
/// on attaching (the restored core has `C_DEBUGEN`), so no write into the core's window follows the restore.
#[test]
fn a_restore_hands_the_restored_breakpoints_to_the_jit() {
    let (mut before, _) = halting(BP_GUEST, vec![(DHCSR, DEBUG)], Vec::new());
    for _ in 0..200 {
        if !core_breakpoints(&before).is_empty() {
            break;
        }
        assert_eq!(before.m.run_for(ns(CYCLE_NS)).unwrap(), Exit::TimeReached);
    }
    assert_eq!(core_breakpoints(&before), [BP_GUEST_AT]);
    assert_eq!(before.word(A), 0, "not reached yet");
    let snapshot = before.m.snapshot().unwrap();
    let (mut r, id) = halting(BP_GUEST, Vec::new(), Vec::new());
    r.m.restore(&snapshot).unwrap();
    assert_eq!(r.m.run_for(us(5)).unwrap(), Exit::TimeReached);
    let log = halts(&r, id);
    let after = log
        .iter()
        .rposition(|e| e == "Attached")
        .map_or(0, |i| i + 1);
    assert_eq!(log[after..], halt(DFSR_BKPT, BP_GUEST_AT, 0), "{log:?}");
    assert_eq!(r.word(A), 2);
}

/// With `ENABLE` clear the configured comparators are no breakpoints: over a run of many core events (an interrupt
/// 500 ns after each handler) the JIT translates exactly what it translates with no comparator written.
#[test]
fn with_enable_clear_many_core_events_leave_the_jit_breakpoints_unchanged() {
    let translations = |comparators: [u32; 2]| {
        let script = Script {
            writes: vec![
                (DHCSR, DEBUG),
                (FP_COMP0, comparators[0]),
                (FP_COMP0 + 4, comparators[1]),
                (FP_CTRL, 0b10),
            ],
            ..Script::default()
        };
        let mut r = testbed_with(BUSY, EngineConfig::default(), |b, _| {
            b.profiler(Recorder::counting());
            b.probe(Scripted::new(script));
        });
        assert_eq!(r.m.run_for(us(10)).unwrap(), Exit::TimeReached);
        assert!(r.word(IRQS) >= 8, "many core events: {}", r.word(IRQS));
        assert_eq!(core_breakpoints(&r), NONE);
        r.m.profiler().counts()[Counter::Translations]
    };
    let armed = [BUSY_LOOP | 1, (BUSY_LOOP + 2) | 1];
    assert_eq!(translations(armed), translations([0, 0]));
}
