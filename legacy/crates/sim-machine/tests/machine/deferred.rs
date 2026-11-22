//! Deferred writers (machine-description.md "Deferred writers") with a test writer, the
//! [`Copier`](crate::models::copier::Copier): it copies words, one per beat; a beat whose words lie in granted
//! ranges needs no event (catch-ups make it), the last one does. The machine grants plain RAM (and flash to read)
//! that no other writer covers and, for a destination, no translated code lies in; it catches the writer up before
//! each of its handlers, when another master's access reaches covered bytes and at the end of a run; an instruction
//! fetch of bytes it writes makes it go exact. The core, the debugger and taps see the memory of the exact beats at
//! their instants.

use sim_machine::{Exit, Interest, Recorder, Tap, TapHit};
use sim_periph::Instant;

use crate::models::{DEBUG, DHCSR, HALT, Script, Scripted};
use crate::support::*;

const CP_SRC: u32 = 0x0;
const CP_DST: u32 = 0x4;
/// Writing the length starts the copy.
const CP_LEN: u32 = 0x8;
/// Reads the words copied so far.
const CP_COUNT: u32 = 0xC;

/// The copier's source, destination and log in SRAM (`copier_test`, `copier_code`).
const SOURCE: u32 = 0x8000;
const DEST: u32 = 0x9000;
const LOG: u32 = 0xA000;
const CODE: u32 = 0xC000;

/// The first `n` words of the log.
fn logged(t: &Testbed, n: u32) -> Vec<u32> {
    (0..n).map(|k| t.word(LOG + 4 * k)).collect()
}

/// Runs `c` for `total` ns in slices of `slice` ns (the core reads memory at the slice ends' instants).
fn run_slices(c: &mut CopierTestbed, slice: u64, total: u64) {
    for _ in 0..total / slice {
        c.t.m.run_for(ns(slice)).unwrap();
    }
}

#[test]
fn deferred_beats_change_nothing_the_core_sees_and_need_no_events() {
    let mut c = copier_testbed(COPIER_TEST, Script::default(), &copier_source());
    let mut mixed = false;
    for _ in 0..50 {
        run_slices(&mut c, 617, 617);
        let log = logged(&c.t, 64);
        mixed |= log.contains(&0) && log.iter().any(|&w| w != 0);
    }
    assert!(
        mixed,
        "the core read destination words before and after their copy"
    );
    let copier = c.t.m.model(c.copier);
    assert_eq!(copier.copied(), 64, "the copy is done");
    assert_eq!(
        copier.events(),
        2,
        "the first beat (before the grant was known) and the last"
    );
    assert_eq!(c.t.word(F), 64, "the count register");
}

/// dma-batch.md "Decisions": the machine asks a writer's catch-ups to batch (`CatchUpRequest::batch`).
#[test]
fn the_machine_asks_the_catch_ups_to_batch() {
    let mut c = copier_testbed(COPIER_TEST, Script::default(), &copier_source());
    run_slices(&mut c, 617, 617 * 50);
    let copier = c.t.m.model(c.copier);
    assert_eq!(copier.copied(), 64, "the copy is done");
    assert!(copier.batched() > 0);
}

/// mmio.md "Guarantees": the store that starts the copy is the second to its key, so it takes its place, and its
/// collect asks for the first grant inside the routed write; the copier's next accesses take the generic path (it
/// defers).
#[test]
fn a_routed_write_may_ask_for_the_first_grant() {
    let mut c = copier_testbed(COPIER_ROUTED, Script::default(), &copier_source());
    c.t.m.run_for(ns(617 * 40)).unwrap();
    let copier = c.t.m.model(c.copier);
    assert_eq!(copier.copied(), 64, "the copy is done");
    assert_eq!(
        copier.events(),
        2,
        "granted inside the store: only the first and the last beat are events"
    );
}

#[test]
fn a_fetch_of_written_bytes_makes_the_writer_exact() {
    // `movs r0, #0xFF; bx lr` in every word of the destination until the copier brings `movs r0, #k; bx lr`.
    let code: Vec<(u32, u32)> = (0..16).map(|k| (CODE + 4 * k, 0x4770_20FF)).collect();
    let mut c = copier_testbed(COPIER_CODE, Script::default(), &code);
    run_slices(&mut c, 911, 2_733);
    let log = logged(&c.t, 16);
    assert!(
        log.contains(&0xFF) && log.iter().any(|&w| w < 16),
        "old code and copied code ran: {log:x?}"
    );
    run_slices(&mut c, 911, 9_110);
    let copier = c.t.m.model(c.copier);
    assert_eq!(copier.copied(), 16);
    assert_eq!(
        copier.exacts(),
        1,
        "the core's first call into the destination"
    );
    assert!(copier.events() > 2, "exact after the fetch");
    // With G set, the destination's page holds translated code before the copy starts: never granted.
    let mut code = code;
    code.push((G, 1));
    let mut c = copier_testbed(COPIER_CODE, Script::default(), &code);
    run_slices(&mut c, 911, 12_000);
    let copier = c.t.m.model(c.copier);
    assert_eq!((copier.copied(), copier.exacts()), (16, 0));
    let source = copier.deferral().covered()[0].range().start;
    assert!(source < SRAM, "copier_code_src in flash");
    assert!(
        copier.deferral().granted(source, 4, false),
        "a source in flash, with code on its page"
    );
    assert!(
        !copier.deferral().granted(SRAM + CODE, 4, true),
        "code on its page"
    );
}

/// The core reaches covered bytes without a handler of the writer in between (`copier_poll`): its stores into the
/// source come after the beats due before them, and its loads of the destination see every beat due by then.
#[test]
fn accesses_passing_the_layer_catch_the_writer_up() {
    let fill: Vec<(u32, u32)> = (0..16).map(|k| (SOURCE + 4 * k, 0x5000_0000 + k)).collect();
    let mut c = copier_testbed(COPIER_POLL, Script::default(), &fill);
    run_slices(&mut c, 313, 8_000);
    let copied = logged(&c.t, 16);
    let old = copied.iter().take_while(|&&w| w >> 28 == 5).count();
    assert!(
        (1..14).contains(&old) && copied[old..].iter().all(|&w| w == u32::MAX),
        "the beats before the stores copy the old words, the later ones the stored ones: {copied:x?}"
    );
    assert_eq!(
        c.t.m.model(c.copier).events(),
        2,
        "the first beat (before the grant was known) and the last"
    );
}

/// The core keeps calling a function in the destination (`copier_spin`): its first fetch makes the copier exact
/// inside the run, so the copier's next beat ends the run at its instant and the core sees the new code from the
/// beat on.
#[test]
fn a_writer_gone_exact_in_a_fetch_ends_the_run_for_its_next_beat() {
    let code: Vec<(u32, u32)> = (0..16).map(|k| (CODE + 4 * k, 0x4770_20FF)).collect();
    let mut c = copier_testbed(COPIER_SPIN, Script::default(), &code);
    run_slices(&mut c, 2_000, 6_000);
    let log = logged(&c.t, 2);
    assert_eq!(log[0], 0, "the copied function runs");
    assert!(log[1] > 0, "the old one ran {} times first", log[1]);
    assert_eq!(c.t.m.model(c.copier).exacts(), 1);
}

/// The grants of the copier (`src` and `dst` ranges of 4 words) started by the debugger at 1 µs, after a second
/// copier was started there on `other` (source, destination).
fn grants(src: u32, dst: u32, other: Option<(u32, u32)>) -> (bool, bool) {
    let start = |at: u32, (src, dst): (u32, u32)| {
        [(at + CP_SRC, src), (at + CP_DST, dst), (at + CP_LEN, 4)]
    };
    let mut writes: Vec<(u32, u32)> = other.into_iter().flat_map(|o| start(COPIER2, o)).collect();
    writes.extend(start(COPIER, (src, dst)));
    let script = Script {
        wake: Some(Instant::from_ps(1_000_000)),
        wake_writes: writes,
        ..Script::default()
    };
    let mut c = copier_testbed(0, script, &[]);
    c.t.m.run_for(ns(1_100)).unwrap();
    let d = c.t.m.model(c.copier).deferral();
    (d.granted(src, 16, false), d.granted(dst, 16, true))
}

/// A copy of no words asks for empty ranges: none is granted.
#[test]
fn empty_ranges_are_never_granted() {
    let at = |off| COPIER + off;
    let script = Script {
        wake: Some(Instant::from_ps(1_000_000)),
        wake_writes: vec![
            (at(CP_SRC), SRAM),
            (at(CP_DST), SRAM + 0x100),
            (at(CP_LEN), 0),
        ],
        ..Script::default()
    };
    let mut c = copier_testbed(0, script, &[]);
    c.t.m.run_for(ns(1_100)).unwrap();
    let d = c.t.m.model(c.copier).deferral();
    assert_eq!(d.covered().len(), 2, "two empty ranges asked for");
    assert!(!d.any_granted());
}

#[test]
fn ranges_are_granted_in_plain_memory_nobody_else_defers_into() {
    let ram = |off: u32| SRAM + off;
    for (src, dst, want, what) in [
        (ram(0x100), ram(0x200), (true, true), "RAM to RAM"),
        (FLASH, ram(0x200), (true, true), "a source in flash"),
        (
            ram(0x100),
            FLASH + 0x1000,
            (true, false),
            "a destination in flash",
        ),
        (ram(0x100), DEV, (true, false), "a destination in a window"),
        (DEV, ram(0x200), (false, true), "a source in a window"),
        (
            0x6000_0000,
            ram(0x200),
            (false, true),
            "a source where nothing is",
        ),
        (
            ram(0x100),
            ram(SRAM_SIZE - 8),
            (true, false),
            "a destination past the end of SRAM",
        ),
    ] {
        assert_eq!(grants(src, dst, None), want, "{what}");
    }
    assert_eq!(
        grants(ram(0x100), ram(0x208), Some((ram(0x300), ram(0x200)))),
        (true, false),
        "a destination another writer covers"
    );
    assert_eq!(
        grants(ram(0x100), ram(0x200), Some((ram(0x300), ram(0x400)))),
        (true, true),
        "beside another writer"
    );
}

/// What a tap saw, in the order of its hits: (time, master, address, value).
fn seen(hits: &[TapHit]) -> Vec<(u64, u32, u32, Option<u32>)> {
    let hit = |h: &TapHit| {
        let r = &h.request;
        (r.at.as_ps(), r.attrs().master.index(), r.addr(), r.data)
    };
    hits.iter().map(hit).collect()
}

/// A tap on the copier's destination.
fn destination_tap() -> Tap {
    Tap {
        range: SRAM + DEST..SRAM + DEST + 0x100,
        interest: Interest::Accesses,
        master: None,
    }
}

/// The hits of the copier's writes (not the core's) among `hits`.
fn copier_writes(hits: &[(u64, u32, u32, Option<u32>)]) -> usize {
    hits.iter().filter(|h| h.3.is_some() && h.1 != 0).count()
}

#[test]
fn the_debugger_and_taps_see_what_an_exact_writer_makes() {
    let reads: Vec<u32> = (0..8)
        .map(|k| SRAM + DEST + 4 * k)
        .chain([COPIER + CP_COUNT])
        .collect();
    let script = Script {
        wake: Some(Instant::from_ps(5_300_000)),
        wake_reads: reads,
        ..Script::default()
    };
    let CopierTestbed {
        mut t,
        copier,
        probe,
    } = copier_testbed(COPIER_TEST, script, &copier_source());
    t.m.add_tap(destination_tap());
    t.m.run_for(ns(30_000)).unwrap();
    let log = t.m.probe::<Scripted>(probe).unwrap().log.clone();
    let hits = seen(&t.m.take_tap_hits());
    assert!(log.iter().any(|(_, e)| e.contains("read Ok(5")), "{log:?}");
    assert_eq!(copier_writes(&hits), 64, "the copier's writes");
    let c = t.m.model(copier);
    assert!(
        !c.deferral().granted(SRAM + DEST, 4, true),
        "no deferral into tapped bytes"
    );
    assert_eq!(
        c.events(),
        64,
        "every beat into the tapped destination is an event"
    );
}

#[test]
fn a_tap_attached_mid_transfer_makes_the_writer_exact() {
    let mut c = copier_testbed(COPIER_TEST, Script::default(), &copier_source());
    run_slices(&mut c, 617, 617 * 4);
    let before = c.t.m.model(c.copier).events();
    assert!(c.t.m.model(c.copier).deferral().any_granted());
    c.t.m.add_tap(destination_tap());
    run_slices(&mut c, 617, 617 * 30);
    let hits = seen(&c.t.m.take_tap_hits());
    assert!(
        hits.iter().any(|h| h.1 != 0),
        "the copier's writes after the tap"
    );
    let c = c.t.m.model(c.copier);
    assert!(!c.deferral().any_granted(), "exact once the tap is there");
    assert_eq!(c.exacts(), 1, "one switch to exact");
    assert!(c.events() > before + 2, "its beats are events again");
}

/// A run can end inside an instant (a probe's exit or halt at a wakeup, a lockup): what a deferred writer made
/// by then is mid-copy, the machine goes on from there, and the copy of the lockup program is done.
#[test]
fn runs_ending_inside_an_instant_leave_what_exact_beats_leave() {
    for k in 0..30 {
        let wake = Instant::from_ps(2_000_000 + 10_000 * k);
        for halt in [false, true] {
            let script = Script {
                wake: Some(wake),
                wake_writes: if halt {
                    vec![(DHCSR, DEBUG | HALT)]
                } else {
                    Vec::new()
                },
                exit_on_wake: (!halt).then_some(3),
                go: Some(b"go".to_vec()),
                ..Script::default()
            };
            let mut c = copier_testbed(COPIER_TEST, script, &copier_source());
            let exit = if halt {
                Exit::Halted
            } else {
                Exit::ProbeExit(3)
            };
            assert_eq!(c.t.m.run_for(ns(20_000)).unwrap(), exit);
            let copied = c.t.m.model(c.copier).copied();
            assert!((1..64).contains(&copied), "mid-copy at {wake:?}: {copied}");
            c.t.m.host_request(c.probe, b"go");
            c.t.m.run_for(ns(5_000)).unwrap();
            assert!(c.t.m.model(c.copier).copied() >= copied, "at {wake:?}");
        }
    }
    let mut c = copier_testbed(COPIER_LOCKUP, Script::default(), &copier_source());
    assert_eq!(c.t.m.run_for(ns(20_000)).unwrap(), Exit::Lockup);
    assert_eq!(c.t.m.model(c.copier).copied(), 16);
}

/// A copy the debugger starts: source, destination, words.
type Copy = (u32, u32, u32);

/// The machine (deferral on, no program) in which the debugger starts `copies` (the first on the copier, the
/// second on the other) at 1 us, with the words `fill`.
fn started(copies: &[Copy], fill: &[(u32, u32)]) -> CopierTestbed {
    let writes = copies
        .iter()
        .zip([COPIER, COPIER2])
        .flat_map(|(&(s, d, n), at)| [(at + CP_SRC, s), (at + CP_DST, d), (at + CP_LEN, n)]);
    let script = Script {
        wake: Some(Instant::from_ps(1_000_000)),
        wake_writes: writes.collect(),
        ..Script::default()
    };
    copier_testbed(0, script, fill)
}

/// Consecutive words from `0x7000_0000 + k` at SRAM offset `off`.
fn words(off: u32, n: u32) -> Vec<(u32, u32)> {
    (0..n).map(|k| (off + 4 * k, 0x7000_0000 + k)).collect()
}

/// The writer's own beats take its per-master cache entries: whatever the beats reach (plain RAM, a beat running
/// into the next (granted) page, flash to read, flash to write (refused), a second writer on the same page),
/// the copier is done and memory holds the copy.
#[test]
fn own_grant_beats_leave_what_the_generic_path_leaves() {
    let ram = |off: u32| SRAM + off;
    let flash_dest = (ram(0x100), FLASH + 0x1000, 8);
    for (what, copies, fill) in [
        (
            "RAM to RAM",
            vec![(ram(0x100), ram(0x200), 32)],
            words(0x100, 32),
        ),
        (
            "a beat into the next page",
            vec![(ram(0x1FFE), ram(0x4FFE), 8)],
            words(0x1FF8, 12),
        ),
        ("flash source", vec![(FLASH, ram(0x300), 16)], Vec::new()),
        ("flash destination", vec![flash_dest], words(0x100, 8)),
        (
            "a second writer on the same page",
            vec![(ram(0x100), ram(0x200), 16), (ram(0x300), ram(0x400), 16)],
            [words(0x100, 16), words(0x300, 16)].concat(),
        ),
    ] {
        let mut on = started(&copies, &fill);
        run_slices(&mut on, 617, 617 * 24);
        assert_eq!(on.t.m.model(on.copier).copied(), copies[0].2, "{what}");
        for &(src, dst, n) in copies.iter().filter(|c| c.1 >= SRAM) {
            let read = |addr: u32| {
                let mut b = vec![0; 4 * n as usize];
                assert!(on.t.m.read_memory(addr, &mut b));
                b
            };
            assert_eq!(read(src), read(dst), "{what}: the copy");
        }
    }
}

/// A tap registered through the machine API while the writer runs deferred makes it go exact
/// (`System::tap_attached`): the beats take the generic path and the tap sees them.
#[test]
fn a_tap_attached_mid_transfer_ends_the_own_grant_rule() {
    let copy = (SRAM + SOURCE, SRAM + DEST, 40);
    let mut c = started(&[copy], &words(SOURCE, 40));
    run_slices(&mut c, 617, 617 * 6);
    assert!(c.t.m.model(c.copier).deferral().any_granted());
    c.t.m.add_tap(destination_tap());
    run_slices(&mut c, 617, 617 * 20);
    assert_eq!(c.t.m.model(c.copier).copied(), 40);
    assert!(
        copier_writes(&seen(&c.t.m.take_tap_hits())) > 0,
        "the tap sees the copier's writes"
    );
}

/// PROF1-9-generic-mmio-dma: the copiers' work through the generic path is the same under every recorder; a counting
/// and a full recorder count the same admitted accesses, and one that is off counts nothing.
#[test]
fn prof1_9_the_generic_path_counts_in_a_recorder_and_works_alike_without_one() {
    let ran = |recorder| {
        let mut c = copier_testbed_with(COPIER_TEST, Script::default(), &copier_source(), recorder);
        run_slices(&mut c, 617, 20 * 617);
        let copier = c.t.m.model(c.copier);
        let state = format!(
            "{} | {:?}",
            c.t.fingerprint(),
            (
                copier.events(),
                copier.exacts(),
                copier.batched(),
                copier.deferral()
            )
        );
        (state, copier.copied(), c.t.m.profiler().counts())
    };
    let counting = ran(Recorder::counting());
    assert!(counting.1 > 0, "the copier copied");
    assert!(counting.2[sim_profile::Counter::Mmio] > 0);
    let full = ran(Recorder::full());
    assert_eq!(full, counting);
    let off = ran(Recorder::off());
    assert_eq!((&off.0, off.1), (&counting.0, counting.1));
    assert_eq!(off.2, sim_profile::RunCounts::default());
}
