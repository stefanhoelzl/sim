//! The recorder's counts and code hooks (profiling.md "Choosing the instantiation", "Code hooks").

use super::*;

const UNIT: Unit = Unit {
    id: 7,
    start: 0x100,
};

/// Runs every action hooks give at `site` once, as compiled code does; how many there were.
fn run(hooks: &dyn CodeHooks, site: Site) -> usize {
    let mut actions = Actions::default();
    hooks.at(site, &mut actions);
    sim_engine::testing::run_actions(&actions)
}

/// PROF1-5-off-counts-nothing (unit): counts of a recorder that is off do not count in the dynamic form, and its hooks
/// give no actions; the static form adds (an instantiation that counts uses it only).
#[test]
fn counts_off_count_nothing_and_on_count_once() {
    let (off, hooks, translations) = Recorder::off().start();
    off.count(Counter::Mmio, 3);
    assert_eq!(off.run_counts(), RunCounts::default());
    assert_eq!(run(&*hooks, Site::Chained { unit: UNIT }), 0);
    assert!(translations.is_none() && hooks.worker_clock().is_none());
    let (on, _, _) = Recorder::counting().start();
    on.count(Counter::Mmio, 3);
    on.add(Counter::Mmio, 1);
    assert_eq!(on.get(Counter::Mmio), 4);
    assert_eq!(Recorder::default(), Recorder::off());
}

/// `blocks` is the dispatched blocks plus the chained ones; a counting recorder's `Chained` site adds 1 to
/// `chained`, and no other site acts.
#[test]
fn a_counting_recorder_counts_chained_transitions_into_blocks() {
    let (counts, hooks, _) = Recorder::counting().start();
    counts.add(Counter::Blocks, 5);
    assert_eq!(run(&*hooks, Site::Chained { unit: UNIT }), 1);
    assert_eq!(run(&*hooks, Site::BlockEntry { unit: UNIT }), 0);
    let fast = Site::FastAccess {
        unit: UNIT,
        store: false,
    };
    assert_eq!(run(&*hooks, fast), 0);
    hooks.installed(UNIT, 1, 1);
    assert!(hooks.worker_clock().is_none());
    let c = counts.run_counts();
    assert_eq!((c[Counter::Blocks], c[Counter::Chained]), (6, 1));
}

/// A full recorder gives each translation a slot of its own on first ask (one per unit identity, also across
/// chunks), counts its entries and fast accesses there, sets the slow call's PC, and adds by start PC at collect.
#[test]
fn a_full_recorder_counts_each_translation_in_its_own_slot() {
    let (counts, hooks, translations) = Recorder::full().start();
    let translations = translations.unwrap();
    let other = Unit { id: 8, ..UNIT };
    for unit in [UNIT, UNIT, other] {
        run(&*hooks, Site::BlockEntry { unit });
        run(&*hooks, Site::MemberEntry { unit, pc: 0x100 });
    }
    let store = Site::FastAccess {
        unit: UNIT,
        store: true,
    };
    run(&*hooks, store);
    let slow = Site::SlowCall {
        unit: UNIT,
        pc: 0x104,
        kind: sim_engine::SlowCall::Load,
    };
    run(&*hooks, slow);
    assert_eq!(counts.slow_pc(), 0x104);
    run(&*hooks, Site::Chained { unit: UNIT });
    assert_eq!(counts.get(Counter::Chained), 1);
    let counted = translations.counted();
    let c = counted[&0x100];
    assert_eq!((c.entries, c.fast_loads, c.fast_stores), (6, 0, 1));
    assert_eq!(c.weight, 0, "no install: no weight");
    // Slots across a chunk: each unit has its own cells.
    for id in 100..100 + CHUNK as u64 + 2 {
        run(
            &*hooks,
            Site::BlockEntry {
                unit: Unit { id, start: 0x200 },
            },
        );
    }
    assert_eq!(translations.counted()[&0x200].entries, CHUNK as u64 + 2);
    assert!(hooks.worker_clock().is_some());
}

/// The weight of a translation is its entries times the hot instructions its installs reported, less the share
/// of the cycles its early exits skipped; installs add (a block's own code and its region's share).
#[test]
fn the_weight_is_entries_times_hot_instructions_less_skipped_cycles() {
    let (_, hooks, translations) = Recorder::full().start();
    let translations = translations.unwrap();
    hooks.installed(UNIT, 30, 6);
    hooks.installed(UNIT, 10, 4);
    for _ in 0..2 {
        run(&*hooks, Site::BlockEntry { unit: UNIT });
    }
    let exit = Site::EarlyExit {
        unit: UNIT,
        exit: 0,
        skipped_cycles: 5,
    };
    run(&*hooks, exit);
    assert_eq!(translations.counted()[&0x100].weight, 2 * 40 - 5 * 40 / 10);
}

/// The estimate's weight: entries times the entry weight, less the share of skipped cycles; skipping more than ran
/// (a counting error) leaves 0, and a block without cycles skips nothing.
#[test]
fn skipped_cycles_take_their_share_of_the_weight_off() {
    assert_eq!(executed_weight(2, 5, 40, 10), 2 * 40 - 20);
    assert_eq!(executed_weight(2, 1000, 40, 10), 0);
    assert_eq!(executed_weight(2, 5, 40, 0), 80);
}

/// profiling.md "MMIO and slow-path reasons": only a full recorder's hooks keep constant-address image words off their
/// inline path, so the slow path serves and reports each one; a counting recorder and one that is off plan it inline.
#[test]
fn only_a_full_recorder_sends_image_words_to_the_slow_path() {
    let plans = |r: Recorder| r.start().1.plans_image();
    assert!(plans(Recorder::off()) && plans(Recorder::counting()));
    assert!(!plans(Recorder::full()));
}
