//! Loop regions compiled as one function (crate docs "Loop regions"), formed by the former and
//! installed at their entry's dispatch with every other member interpreted: a run with the region equals one
//! without it ([`EngineConfig::regions`] off) at every budget (exits name their member: a `Budget` exit runs that
//! member's prefix, a constant fault reports its instruction), internal edges and guarded returns never pass the
//! dispatcher, they count `chained` with exact block statistics.

use super::regions::{
    DEVICE, EXIT, End, FUNC, INNER, LATCH, Loops, OUTER, RETURN, count, interpreted, run_to_trap,
};
use super::{LOOP, layout};
use crate::runtime::{PAGE_SIZE, PageBits, RegionKind};
use crate::testing::{self, ChainCount, EverySite, SiteKind};
use crate::{CodeHooks, Engine, EngineConfig, Exit};
use std::sync::Arc;

/// The block of [`faulty`] that faults.
const FAULTY: u32 = OUTER + 0x50;
/// The block of [`reading`] that reads a device.
const READ: u32 = OUTER + 0x10;

/// One program, the PCs the warm-up runs start at, the region the former forms (its blocks' PCs, the entry
/// first), the PC the measured runs start at and the dispatches of a whole run with the region.
struct Case {
    program: fn() -> Loops,
    warm: &'static [u32],
    pcs: &'static [u32],
    start: u32,
    dispatches: u64,
}

/// A loop whose fourth iteration takes a block that faults at a constant unmapped address (a constant fault in the
/// region's third member; a warm-up run starting there translates it before the loop forms its region).
fn faulty() -> Loops {
    Loops::new(&[
        (OUTER, 1, count(0, 3, LATCH, FAULTY)),
        (LATCH, 2, End::Jump(OUTER)),
        (FAULTY, 2, End::Fault(OUTER)),
    ])
}

/// A loop through a block that reads a device ([`End::Read`]).
fn reading() -> Loops {
    Loops::new(&[
        (OUTER, 2, End::Jump(READ)),
        (READ, 1, End::Read(LATCH)),
        (LATCH, 2, count(0, 7, OUTER, EXIT)),
        (EXIT, 1, End::Trap),
    ])
}

const CASES: [Case; 7] = [
    // A self-loop: every outer iteration dispatches the outer header, the region and the latch.
    Case {
        program: Loops::nested,
        warm: &[OUTER],
        pcs: &[INNER],
        start: OUTER,
        dispatches: 8 * 3 + 1,
    },
    Case {
        program: Loops::pair,
        warm: &[OUTER],
        pcs: &[OUTER, LATCH],
        start: OUTER,
        dispatches: 2,
    },
    // A call: the leaf is a callee copy whose return is a guarded edge to the return site.
    Case {
        program: Loops::call,
        warm: &[OUTER],
        pcs: &[OUTER, FUNC, RETURN],
        start: OUTER,
        dispatches: 2,
    },
    // A rotated loop entered at its test, above its body (the edge back to the entry is a fall-through).
    Case {
        program: Loops::rotated,
        warm: &[OUTER],
        pcs: &[LATCH, INNER],
        start: OUTER,
        dispatches: 3,
    },
    // A call whose return misses its guard every second iteration: the miss leaves through the dispatcher (the
    // second return site), which re-enters the region at the next iteration: 4 hits, 4 misses, the exit.
    Case {
        program: Loops::call_skewed,
        warm: &[OUTER],
        pcs: &[OUTER, FUNC, RETURN],
        start: OUTER,
        dispatches: 9,
    },
    // A loop whose middle block reads a device: a stop request there resumes the rest of its instruction.
    Case {
        program: reading,
        warm: &[OUTER],
        pcs: &[OUTER, READ, LATCH],
        start: OUTER,
        dispatches: 2,
    },
    Case {
        program: faulty,
        warm: &[FAULTY, OUTER],
        pcs: &[OUTER, LATCH, FAULTY],
        start: OUTER,
        dispatches: 1,
    },
];

/// An engine with `config` (every block interpreted but the regions) after the warm-up runs of `case`, each a
/// whole run; with regions if `on`, then with the case's region installed.
fn warm(case: &Case, config: EngineConfig, on: bool) -> Engine<u32, (), (), [u32; 2]> {
    warm_with(case, config, on, testing::no_hooks())
}

/// [`warm`] with the code `hooks`.
fn warm_with(
    case: &Case,
    config: EngineConfig,
    on: bool,
    hooks: Arc<dyn CodeHooks>,
) -> Engine<u32, (), (), [u32; 2]> {
    let config = config
        .with_execution(interpreted().execution())
        .with_regions(on);
    let mut jit = Engine::new(sim_types::LayoutOf::fit(layout()).unwrap(), config, hooks);
    jit.add_region(LOOP, 0x1000, RegionKind::Ram).unwrap();
    for &pc in case.warm {
        jit.run(pc, &mut (case.program)(), 1 << 20).unwrap();
    }
    let installed = on.then(|| (case.pcs.to_vec(), true));
    assert_eq!(jit.regions(), Vec::from_iter(installed));
    jit
}

/// A run of `case` from its start with `budget`: its result and the registers.
fn outcome(
    jit: &mut Engine<u32, (), (), [u32; 2]>,
    case: &Case,
    budget: i64,
) -> (Exit<u32>, u32, u64, [u32; 2]) {
    let mut env = (case.program)();
    let r = jit.run(case.start, &mut env, budget).unwrap();
    (r.exit, r.pc, r.cycles, env.regs)
}

/// With the region, every run ends as without it: at every budget up to a whole run, the same exit at the same
/// PC after the same cycles with the same registers.
#[test]
fn a_region_equals_its_blocks_at_every_budget() {
    for case in &CASES {
        let mut off = warm(case, EngineConfig::default(), false);
        let mut on = warm(case, EngineConfig::default(), true);
        let whole = outcome(&mut off, case, 1 << 20);
        assert_eq!(outcome(&mut on, case, 1 << 20), whole);
        let cycles = i64::try_from(whole.2).unwrap();
        for budget in 0..=cycles {
            assert_eq!(
                outcome(&mut on, case, budget),
                outcome(&mut off, case, budget)
            );
        }
    }
}

/// Internal edges and guarded returns stay inside the region's function: a whole run dispatches only the region
/// and the blocks outside it.
#[test]
fn internal_edges_never_pass_the_dispatcher() {
    for case in &CASES {
        let mut on = warm(case, EngineConfig::default(), true);
        let before = testing::tally();
        outcome(&mut on, case, 1 << 20);
        assert_eq!(testing::tally().since(&before).blocks, case.dispatches);
    }
}

/// PROF1-12-chain-site: an internal edge is a `Chained` site: the region enters as many blocks as the interpreted run
/// (counted by chain-counting hooks), all but the dispatched ones chained.
#[test]
fn internal_edges_count_chained_with_exact_statistics() {
    let config = EngineConfig::default();
    for case in &CASES {
        let (off_hooks, on_hooks) = (ChainCount::new(), ChainCount::new());
        let mut off = warm_with(case, config, false, Arc::<ChainCount>::clone(&off_hooks));
        let mut on = warm_with(case, config, true, Arc::<ChainCount>::clone(&on_hooks));
        let before = off_hooks.tally();
        outcome(&mut off, case, 1 << 20);
        let blocks = off_hooks.tally().since(&before).blocks;
        let before = on_hooks.tally();
        outcome(&mut on, case, 1 << 20);
        let ran = on_hooks.tally().since(&before);
        assert_eq!(ran.blocks, blocks);
        assert_eq!(ran.chained, blocks - case.dispatches);
    }
}

/// A store into any block of an installed region (a member or a callee copy) or a breakpoint at one unlinks the
/// region at its entry's cell: no region is left, and the next runs equal those without regions.
#[test]
fn a_store_or_breakpoint_in_any_block_unlinks_the_region() {
    let hit = |jit: &mut Engine<u32, (), (), [u32; 2]>, pc, breakpoint| {
        if breakpoint {
            jit.set_breakpoint(pc, true);
        } else {
            jit.invalidate(pc, 2);
        }
    };
    for case in &CASES {
        for &pc in case.pcs {
            for breakpoint in [false, true] {
                let mut off = warm(case, EngineConfig::default(), false);
                let mut on = warm(case, EngineConfig::default(), true);
                hit(&mut off, pc, breakpoint);
                hit(&mut on, pc, breakpoint);
                assert_eq!(on.regions(), []);
                let whole = outcome(&mut off, case, 1 << 20);
                assert_eq!(outcome(&mut on, case, 1 << 20), whole);
            }
        }
    }
}

/// A store into a block of a region formed but not yet installed cancels the region's job: nothing is installed
/// at the entry's next dispatch, and the run equals one without regions.
#[test]
fn a_store_before_the_install_cancels_the_region_job() {
    let pair = &CASES[1];
    let config = interpreted().with_regions(true);
    let mut on = Engine::new(
        sim_types::LayoutOf::fit(layout()).unwrap(),
        config,
        crate::testing::no_hooks(),
    );
    on.add_region(LOOP, 0x1000, RegionKind::Ram).unwrap();
    // OUTER, LATCH, OUTER (the region forms at its second execution), then the budget ends.
    let r = on.run(OUTER, &mut (pair.program)(), 6).unwrap();
    assert_eq!((r.exit, r.pc), (Exit::Budget, LATCH));
    assert_eq!(on.regions(), [(pair.pcs.to_vec(), false)]);
    on.invalidate(LATCH, 2);
    assert_eq!(on.regions(), []);
    let mut off = warm(pair, EngineConfig::default(), false);
    let whole = outcome(&mut off, pair, 1 << 20);
    assert_eq!(outcome(&mut on, pair, 1 << 20), whole);
}

/// Code-write detection treats every block of the running region as running: a slow path of one member that
/// stores into another member (or a callee copy) invalidates the running code, since the internal edges bypass
/// the cells; a block outside the region is not hit.
#[test]
fn a_store_into_another_block_of_the_running_region_hits_it() {
    let call = &CASES[2];
    for (running, addr, hit) in [
        (FUNC, OUTER, true),
        (RETURN, FUNC, true),
        (OUTER, RETURN, true),
        (EXIT, RETURN, false),
    ] {
        let mut on = warm(call, EngineConfig::default(), true);
        run_to_trap(&mut on, &mut (call.program)());
        let stored = on.store_while_running(running, addr, &[0; 2]);
        assert_eq!(stored, hit, "{running:#x}");
        assert_eq!(on.regions(), []);
    }
}

/// A stop request in a slow path of a member other than the entry ends the region after that instruction: its
/// `Resume` exit names the member, whose program the region's install kept, and the run ends as without regions.
#[test]
fn a_stop_in_another_member_resumes_with_its_program() {
    let case = &CASES[5];
    let stopped = |jit: &mut Engine<u32, (), (), [u32; 2]>| {
        let mut env = reading();
        env.stop = true;
        let r = jit.run(case.start, &mut env, 1 << 20).unwrap();
        (r.exit, r.pc, r.cycles, env.regs)
    };
    let mut off = warm(case, EngineConfig::default(), false);
    let mut on = warm(case, EngineConfig::default(), true);
    let expected = stopped(&mut off);
    assert_eq!(expected.0, Exit::ExitRequested);
    assert_eq!(stopped(&mut on), expected);
}

/// With a compile worker, free-running and in lockstep, regions change no result, and lockstep forms and
/// installs the same regions in every run.
#[test]
fn regions_with_workers_change_nothing() {
    let free = super::execution(1000, 1);
    for case in &CASES[..6] {
        for execution in [free, super::locked(1000, 1, 3)] {
            let run = |regions| {
                let config = execution.with_regions(regions);
                let mut jit = Engine::new(
                    sim_types::LayoutOf::fit(layout()).unwrap(),
                    config,
                    crate::testing::no_hooks(),
                );
                jit.add_region(LOOP, 0x1000, RegionKind::Ram).unwrap();
                let first = outcome(&mut jit, case, 1 << 20);
                (first, outcome(&mut jit, case, 1 << 20), jit.regions())
            };
            let (on, off) = (run(true), run(false));
            assert_eq!((on.0, on.1), (off.0, off.1));
            if execution != free {
                assert_eq!(on.2, [(case.pcs.to_vec(), true)]);
                assert_eq!(run(true).2, on.2);
            }
        }
    }
}

/// Machine bits (execution.md "Details and edge cases"): the baked loads of every member are indexed under the region. With
/// the device page as RAM, the middle member's load is baked to it; the page getting `SLOW_ACCESS` kills that
/// member, and with it the region at its entry, which has no baked load of its own (a page without baked loads
/// kills nothing).
#[test]
fn a_slow_page_under_a_members_baked_load_kills_its_region() {
    let case = &CASES[5];
    let config = interpreted().with_regions(true);
    let mut jit = Engine::new(
        sim_types::LayoutOf::fit(layout()).unwrap(),
        config,
        crate::testing::no_hooks(),
    );
    jit.add_region(LOOP, 0x1000, RegionKind::Ram).unwrap();
    jit.add_region(DEVICE, 0x1000, RegionKind::Ram).unwrap();
    let mut env = reading();
    env.device_ram = true;
    jit.run(case.start, &mut env, 1 << 20).unwrap();
    assert_eq!(jit.regions(), [(case.pcs.to_vec(), true)]);
    jit.set_page_bits(LOOP, PageBits::SlowAccess);
    assert_eq!(jit.regions(), [(case.pcs.to_vec(), true)]);
    jit.set_page_bits(DEVICE, PageBits::SlowAccess);
    assert_eq!(jit.regions(), []);
}
/// An engine of `config` with the case's memory and code hooks acting at every site.
fn acting(config: EngineConfig) -> (Engine<u32, (), (), [u32; 2]>, Arc<EverySite>) {
    let hooks = EverySite::new();
    let mut jit = Engine::new(
        sim_types::LayoutOf::fit(layout()).unwrap(),
        config,
        Arc::<EverySite>::clone(&hooks),
    );
    jit.add_region(LOOP, 0x1000, RegionKind::Ram).unwrap();
    (jit, hooks)
}

/// The compiled entries the `BlockEntry` and `MemberEntry` sites of `hooks` counted.
fn entries(hooks: &EverySite) -> u64 {
    hooks.count(SiteKind::BlockEntry) + hooks.count(SiteKind::MemberEntry)
}

/// PROF1-26-region-sites: a region's `MemberEntry` site counts at each member's head, internal edges included (they
/// bypass the dispatcher): the compiled entries and the interpreted runs of a whole run are the blocks it entered (the
/// dispatched ones and the `Chained` sites').
#[test]
fn region_members_count_every_entry() {
    let config = interpreted().with_regions(true);
    for case in &CASES {
        let (mut jit, hooks) = acting(config);
        for &pc in case.warm {
            jit.run(pc, &mut (case.program)(), 1 << 20).unwrap();
        }
        assert_eq!(jit.regions(), [(case.pcs.to_vec(), true)]);
        let (before, entered) = (testing::tally(), entries(&hooks));
        let chained = hooks.count(SiteKind::Chained);
        jit.run(case.start, &mut (case.program)(), 1 << 20).unwrap();
        let ran = testing::tally().since(&before);
        let counted = entries(&hooks) - entered + ran.interpreted;
        let blocks = ran.blocks + hooks.count(SiteKind::Chained) - chained;
        assert_eq!(counted, blocks);
        assert!(
            entries(&hooks) - entered > case.dispatches - 1,
            "internal edges count too"
        );
    }
}

/// Runs `case` from its start with `budget` on an engine with `hooks`: its cycles, and the compiled entries plus the
/// interpreted runs, with the blocks entered (dispatched and chained), all of this run.
fn counted_blocks(
    (jit, hooks): (&mut Engine<u32, (), (), [u32; 2]>, &EverySite),
    case: &Case,
    budget: i64,
) -> (i64, u64, u64) {
    let (before, entered) = (testing::tally(), entries(hooks));
    let chained = hooks.count(SiteKind::Chained);
    let r = jit.run(case.start, &mut (case.program)(), budget).unwrap();
    let ran = testing::tally().since(&before);
    (
        i64::try_from(r.cycles).unwrap(),
        entries(hooks) - entered + ran.interpreted,
        ran.blocks + hooks.count(SiteKind::Chained) - chained,
    )
}

/// PROF1-27-short-translations: a block that exits on its budget still counts its entry (its entry site comes before
/// its budget check): at every budget of a whole run, from none to all, the compiled entries and the interpreted runs
/// (a budget's prefix rerun included) are the blocks entered.
fn assert_budget_exits_count(
    jit: &mut Engine<u32, (), (), [u32; 2]>,
    hooks: &EverySite,
    case: &Case,
) {
    let (cycles, ..) = counted_blocks((jit, hooks), case, 1 << 20);
    for budget in 0..=cycles {
        let (_, counted, blocks) = counted_blocks((jit, hooks), case, budget);
        assert_eq!(counted, blocks, "budget {budget}");
    }
}

/// Single compiled blocks, chained or dispatched, count their entry when the budget ends in them.
#[test]
fn a_budget_exit_counts_its_entry_in_a_compiled_block() {
    for case in &CASES {
        let (mut jit, hooks) = acting(EngineConfig::compile_first());
        assert_budget_exits_count(&mut jit, &hooks, case);
    }
}

/// The same for the members of an installed loop region: the budget ends in the middle of the region's function
/// and the member's prefix runs interpreted.
#[test]
fn a_budget_exit_counts_its_entry_in_a_region_member() {
    let config = interpreted().with_regions(true);
    for case in &CASES {
        let (mut jit, hooks) = acting(config);
        for &pc in case.warm {
            jit.run(pc, &mut (case.program)(), 1 << 20).unwrap();
        }
        assert_eq!(jit.regions(), [(case.pcs.to_vec(), true)]);
        assert_budget_exits_count(&mut jit, &hooks, case);
        assert_eq!(jit.regions(), [(case.pcs.to_vec(), true)]);
    }
}

/// The CLIF of everything an engine of `config` with `hooks` compiled in the warm-up runs of `case` and a whole run
/// from its start, with host addresses (and exit words of their width) replaced by `<host>`: they differ from process
/// to process.
fn clif_of_run(config: EngineConfig, hooks: Arc<dyn CodeHooks>, case: &Case) -> String {
    let mut jit = Engine::new(sim_types::LayoutOf::fit(layout()).unwrap(), config, hooks);
    jit.add_region(LOOP, 0x1000, RegionKind::Ram).unwrap();
    for &pc in case.warm.iter().chain([&case.start]) {
        jit.run(pc, &mut (case.program)(), 1 << 20).unwrap();
    }
    let log = std::mem::take(&mut *jit.clif_log().lock().unwrap());
    log.iter()
        .map(|f| host_free(f))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `clif` with every hexadecimal constant of 12 or more digits (`0x1234_5678_9abc`) replaced by `<host>`.
fn host_free(clif: &str) -> String {
    let mut out = String::with_capacity(clif.len());
    let mut rest = clif;
    while let Some(at) = rest.find("0x") {
        out.push_str(&rest[..at]);
        let digits = rest[at + 2..]
            .find(|c: char| !(c.is_ascii_hexdigit() || c == '_'))
            .unwrap_or(rest.len() - at - 2);
        let number = &rest[at..at + 2 + digits];
        if number.len() >= 16 {
            out.push_str("<host>");
        } else {
            out.push_str(number);
        }
        rest = &rest[at + 2 + digits..];
    }
    out.push_str(rest);
    out
}

/// A fixture of [`MAIN_CLIF`], recorded at 4 KiB pages, at the engine's page size: the mask of a page entry's
/// base and `MAPPED` (`!(page size - 1) | MAPPED`, -4095 at 4 KiB) follows the page size.
fn at_page_size(clif: &str) -> String {
    clif.replace("-4095", &format!("-{}", PAGE_SIZE - 1))
}

/// The CLIF the engine compiled at the start tag of A-profiling-one-mechanism (before code hooks), by fixture name:
/// with `host_free` applied, and the frame offsets after `value` moved down by the 16 bytes of the frame fields that
/// went (`slow_pc`, `chained`).
const MAIN_CLIF: [(&str, &str); 9] = [
    ("first-1", include_str!("clif-main/first-1.clif")),
    ("cap1-1", include_str!("clif-main/cap1-1.clif")),
    ("region-0", include_str!("clif-main/region-0.clif")),
    ("region-1", include_str!("clif-main/region-1.clif")),
    ("region-2", include_str!("clif-main/region-2.clif")),
    ("region-3", include_str!("clif-main/region-3.clif")),
    ("region-4", include_str!("clif-main/region-4.clif")),
    ("region-5", include_str!("clif-main/region-5.clif")),
    ("region-6", include_str!("clif-main/region-6.clif")),
];

/// The configuration and case of each fixture of [`MAIN_CLIF`]: a chained block (compiled first), a block cut by the
/// instruction cap, and each case's loop region (background compilation).
fn main_cases() -> Vec<(EngineConfig, &'static Case, &'static str)> {
    let mut all = vec![
        (EngineConfig::compile_first(), &CASES[1], MAIN_CLIF[0].1),
        (
            EngineConfig::compile_first().with_max_block_instrs(1),
            &CASES[1],
            MAIN_CLIF[1].1,
        ),
    ];
    let regions = interpreted().with_regions(true);
    all.extend((CASES.iter().zip(&MAIN_CLIF[2..])).map(|(case, (_, clif))| (regions, case, *clif)));
    all
}

/// PROF1-13-off-is-production: code hooks without actions give the code of the engine before code hooks, byte for
/// byte of its CLIF; hooks that act at every site change it.
#[test]
fn prof1_13_code_without_actions_is_the_code_before_code_hooks() {
    for (config, case, main) in main_cases() {
        let off = clif_of_run(config, testing::no_hooks(), case);
        assert!(off.contains("function"), "compiled something");
        assert_eq!(off, at_page_size(main), "{config:?}");
        assert_ne!(
            clif_of_run(config, EverySite::new(), case),
            off,
            "actions add code"
        );
    }
}

/// PROF1-12-chain-site: a `Chained` site without actions has no linked-cell check and no store; with actions it has
/// the check (a load of the unlinked stub's slot) before its tail call.
#[test]
fn prof1_12_a_chain_site_without_actions_has_no_check() {
    let config = EngineConfig::compile_first();
    let off = clif_of_run(config, testing::no_hooks(), &CASES[1]);
    let counted = clif_of_run(config, ChainCount::new(), &CASES[1]);
    let compares = |clif: &str| clif.matches("icmp ne").count();
    assert!(compares(&counted) > compares(&off), "{counted}");
}
