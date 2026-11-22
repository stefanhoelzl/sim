//! Taps (machine-description.md "Deferred writers", "Taps", "JIT view") with the firmware's tap program: loads at
//! constant addresses, which the JIT bakes, and a window reached through middleware and an alias. A tap gives the
//! CPU's pages of the bytes it covers their machine bits: a page that the machine must see invalidates exactly
//! the blocks with loads baked on it (also loads crossing in from the previous page), and instruction fetches
//! from it go through the machine.

use std::ops::Range;

use sim_machine::{EngineConfig, Interest, Tap, TapHit, TapId};
use sim_periph::{MasterId, Response};
use sim_types::{AccessKind, Size};

use crate::counts::once::Once;
use crate::desc::TestBoard;
use crate::firmware::{TAP_CROSS, TAP_LOOP, TAP_OTHER};
use crate::models::device::Device;
use crate::support::*;

/// The program's constant addresses: a word on its own page, a word crossing into the next page, a word on
/// a third page (stored to E).
const OWN: u32 = 0x2000_4000;
const CROSS: u32 = 0x2000_4FFE;
const NEXT_PAGE: u32 = 0x2000_5000;
const OTHER: u32 = 0x2000_6000;
/// The window the program reads (a Device behind pass-through middleware, one JIT page large) and its alias.
const MIRROR: u32 = 0x4000_3000;
const MIRROR_ALIAS: u32 = 0x5000_3000;
/// The word at `OTHER`.
const OTHER_WORD: u32 = 0x1234_5678;

/// The test machine running the tap program, with the mirror window and known words around `CROSS` and at
/// `OTHER`.
fn tap_testbed() -> Testbed {
    let r = testbed_with(TAP, EngineConfig::default(), |d: &mut TestBoard, _| {
        d.profiler(sim_machine::Recorder::counting());
        // The mirror's window is behind [`Once`]: its answer holds for this access only, so no place keeps it.
        let once = d.part("once", Once::default());
        let mirror = d.behind(
            ("mirror", Device::default()),
            MIRROR,
            0x1000,
            once.middleware(),
        );
        d.bus.input(mirror.port(()));
        (d.bus.output(MIRROR_ALIAS..MIRROR_ALIAS + 0x1000)).to(&*mirror);
    });
    let mut r = r;
    assert!(r.m.write_memory(CROSS - 2, &[1, 2, 3, 4, 5, 6, 7, 8]));
    assert!(r.m.write_memory(OTHER, &OTHER_WORD.to_le_bytes()));
    r
}

fn tap(range: Range<u32>, interest: Interest) -> Tap {
    Tap {
        range,
        interest,
        master: None,
    }
}

/// Runs 20 us: the translations so far, the hits of the run and its loop iterations.
fn run(r: &mut Testbed) -> (u64, Vec<TapHit>, usize) {
    let loops = r.word(LOOPS);
    r.m.run_for(us(20)).unwrap();
    let iterations = (r.word(LOOPS) - loops) as usize;
    (
        r.m.profiler().counts()[sim_profile::Counter::Translations],
        r.m.take_tap_hits(),
        iterations,
    )
}

/// How many of `hits` are tap `id`'s.
fn count(hits: &[TapHit], id: TapId) -> usize {
    hits.iter().filter(|h| h.tap == id).count()
}

/// `(address, size, store data, kind, response)` of a hit.
fn shape(h: &TapHit) -> (u32, Size, Option<u32>, AccessKind, Response) {
    (
        h.request.addr(),
        h.request.size(),
        h.request.data,
        h.request.attrs().kind,
        h.response,
    )
}

/// A tap on the page the crossing load runs into.
fn next_page() -> Tap {
    tap(NEXT_PAGE..NEXT_PAGE + 1, Interest::Accesses)
}

#[test]
fn a_tap_invalidates_only_the_blocks_with_loads_baked_on_its_pages() {
    let mut r = tap_testbed();
    let (translated, _, n) = run(&mut r);
    assert!(n > 0);
    // The page the crossing load runs into: its block (and only it) is translated again, and the tap sees
    // the load of every iteration.
    let id = r.m.add_tap(next_page());
    let (t, hits, n) = run(&mut r);
    let want = (CROSS, Size::Word, None, AccessKind::Data, Ok(0x0605_0403));
    let all = hits.iter().all(|h| shape(h) == want && h.tap == id);
    assert!(all && hits.len().abs_diff(n) <= 1, "{hits:?}");
    assert_eq!(t, translated + 1);
    // The page of the first load: its block.
    let own = r.m.add_tap(tap(OWN..OWN + 4, Interest::Accesses));
    let (t, hits, n) = run(&mut r);
    assert_eq!(
        (t, count(&hits, own).abs_diff(n) <= 1),
        (translated + 2, true)
    );
    sticky(&mut r, translated + 2, [id, own]);
}

/// After `taps` on the crossing load's pages slowed them (`translated` translations so far): removed taps
/// observe nothing more and their pages stay on the flag-checking path. A page a tap no longer wants stays slow until
/// the place of the CPU's next access there teaches it again (`System::watch_changed`), from the slow path, which
/// ends the running block (machine-description.md "JIT view"): the first load (at `OWN`) teaches its page, and the
/// rest of its block (`b tap_cross`) is translated as a block of its own. A place teaches only the page of its
/// access's address (`learn_place_page`), so the page the crossing load runs into stays slow, and the sticky rule is
/// shown on the first load: rewriting its code translates its block again while its page is fast, the load stays on
/// the flag-checking path there (sticky), so a tap there again invalidates nothing.
fn sticky(r: &mut Testbed, translated: u64, taps: [TapId; 2]) {
    assert!(taps.iter().all(|&id| r.m.remove_tap(id)));
    assert!(!r.m.remove_tap(taps[0]));
    let (t, hits, _) = run(r);
    assert_eq!((t, hits), (translated + 1, vec![]));
    let mut code = [0; 8];
    assert!(r.m.read_memory(TAP_LOOP, &mut code) && r.m.write_memory(TAP_LOOP, &code));
    assert_eq!(run(r).0, translated + 2);
    let again = r.m.add_tap(tap(OWN..OWN + 4, Interest::Accesses));
    let (t, hits, n) = run(r);
    assert_eq!(
        (t, count(&hits, again).abs_diff(n) <= 1),
        (translated + 2, true)
    );
    assert_eq!(r.m.profiler().counts()[sim_profile::Counter::Flushes], 0);
}

/// A load beside a tap on its page goes through the machine, on the memory route it learns: the tap sees none of
/// it, and each load reads the memory's bytes, as only a register's route has a register-image try (mmio.md
/// "Register image").
#[test]
fn a_load_beside_a_tap_reads_the_memory_through_its_learned_route() {
    let mut r = tap_testbed();
    run(&mut r);
    let id = r.m.add_tap(tap(OTHER + 4..OTHER + 8, Interest::Accesses));
    let slow = |r: &mut Testbed| r.m.profiler().counts()[sim_profile::Counter::SlowLoads];
    let before = slow(&mut r);
    let (_, hits, n) = run(&mut r);
    assert_eq!(count(&hits, id), 0, "{hits:?}");
    assert!(
        n > 1 && slow(&mut r) - before >= n as u64,
        "every load of the word is slow"
    );
    assert_eq!(r.word(E), OTHER_WORD);
    assert!(r.m.write_memory(OTHER, &[9, 0, 0, 0]));
    run(&mut r);
    assert_eq!(r.word(E), 9, "the memory's bytes");
}

#[test]
fn taps_on_stores_or_on_other_masters_leave_the_cpus_loads_baked() {
    let mut r = tap_testbed();
    let (translated, _, _) = run(&mut r);
    r.m.add_tap(tap(OTHER..OTHER + 4, Interest::Stores));
    r.m.add_tap(Tap {
        master: Some(MasterId::new(7)),
        ..tap(OWN..OWN + 4, Interest::Accesses)
    });
    let (t, hits, _) = run(&mut r);
    assert_eq!((t, hits), (translated, vec![]));
    // A tap on the stores of a page sees them (through the page table) but not the loads there.
    let lp = SRAM + LOOPS;
    r.m.add_tap(tap(lp..lp + 4, Interest::Stores));
    let (_, hits, n) = run(&mut r);
    let stores = hits
        .iter()
        .all(|h| h.request.addr() == lp && h.request.data.is_some());
    assert!(stores && hits.len().abs_diff(n) <= 1, "{hits:?}");
}

#[test]
fn fetches_from_a_page_with_a_tap_go_through_the_machine() {
    let mut r = tap_testbed();
    let id = r.m.add_tap(Tap {
        master: Some(MasterId::new(0)),
        ..tap(FLASH..FLASH + 0x1000, Interest::Accesses)
    });
    r.m.run_for(us(20)).unwrap();
    assert!(r.word(LOOPS) > 0);
    let hits = r.m.take_tap_hits();
    let fetches: Vec<&TapHit> = hits
        .iter()
        .filter(|h| h.request.attrs().kind == AccessKind::Fetch)
        .collect();
    for label in [TAP_LOOP, TAP_CROSS, TAP_OTHER] {
        assert!(
            fetches.iter().any(|h| h.request.addr() == label),
            "{label:#x}"
        );
    }
    let halves = fetches
        .iter()
        .all(|h| h.request.size() == Size::Half && h.request.data.is_none() && h.tap == id);
    assert!(halves, "{fetches:?}");
}

#[test]
fn a_tap_on_an_alias_sees_the_accesses_through_every_range() {
    let mut r = tap_testbed();
    r.m.add_tap(tap(MIRROR_ALIAS..MIRROR_ALIAS + 4, Interest::Accesses));
    // A window smaller than a JIT page, which the program does not access: no page bits, no hits.
    r.m.add_tap(tap(DEV..DEV + 4, Interest::Accesses));
    let (_, hits, n) = run(&mut r);
    // As the CPU issued them (at the window, not its alias), with their final response.
    let issued = hits.iter().all(|h| {
        h.request.addr() == MIRROR
            && h.request.attrs().kind == AccessKind::Data
            && h.response.is_ok()
    });
    assert!(issued && hits.len().abs_diff(n) <= 1, "{hits:?}");
}

/// Instructions go through the machine when they are translated, not each time a cached block runs
/// (machine-description.md "Taps"): code translated before its page gets `SLOW_ACCESS` keeps running without a
/// fetch, so a tap there sees only the fetches of blocks translated again (here after a code write; a page with
/// a load baked on it would invalidate that block). Deferred writers do not depend on these fetches: they are
/// never granted bytes on a page with translated code (deferred.rs).
#[test]
fn cached_blocks_are_not_fetched_again_through_the_machine() {
    let mut r = tap_testbed();
    let (translated, _, n) = run(&mut r);
    assert!(n > 0);
    let id = r.m.add_tap(Tap {
        master: Some(MasterId::new(0)),
        ..tap(FLASH..FLASH + 0x1000, Interest::Accesses)
    });
    let (t, hits, n) = run(&mut r);
    assert_eq!(
        (t, hits),
        (translated, vec![]),
        "the loop's cached blocks bake no load on the program's page and run on"
    );
    assert!(n > 0);
    let mut code = [0; 8];
    assert!(r.m.read_memory(TAP_CROSS, &mut code) && r.m.write_memory(TAP_CROSS, &code));
    let (t, hits, _) = run(&mut r);
    assert_eq!(t, translated + 1, "the written block only");
    let fetched = |h: &TapHit| {
        h.tap == id
            && h.request.attrs().kind == AccessKind::Fetch
            && (TAP_CROSS..TAP_OTHER).contains(&h.request.addr())
    };
    assert!(
        hits.iter().any(|h| h.request.addr() == TAP_CROSS) && hits.iter().all(fetched),
        "{hits:?}"
    );
}

/// Taps registered through the machine API are its caller's (the debugger, machine-description.md "Taps"), not
/// model state: a system reset keeps them, as it keeps the debugger's state, while a model's own attachments go
/// with its reset. The tap sees the boot count's store of the boot before and after the reset.
#[test]
fn taps_of_the_machine_api_survive_a_system_reset() {
    let mut r = testbed(SEV);
    let boots = SRAM + BOOTS;
    let id = r.m.add_tap(tap(boots..boots + 4, Interest::Stores));
    r.m.run_for(us(10)).unwrap();
    let hits = r.m.take_tap_hits();
    let stored: Vec<Option<u32>> = hits
        .iter()
        .filter(|h| h.tap == id)
        .map(|h| h.request.data)
        .collect();
    assert_eq!(stored, [Some(1), Some(2)], "two boots, both seen");
    assert_eq!(r.word(BOOTS), 2);
}
