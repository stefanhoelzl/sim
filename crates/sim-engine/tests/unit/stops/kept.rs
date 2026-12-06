//! The blocks a stop compiles where the code doesn't hold the flags (specs/planned/lean-code/stop-blocks.md): kept and
//! run again by a later stop there, so that a repeated stop compiles nothing. Every stop equals the run at block cap 1 to
//! the same deadline; what the translator compiles and flushes is read through its counters only.

use sim::memory::Bus;
use sim_engine::__private::{blocks, stats, with_kept};
use sim_engine::Core;
use sim_engine::Translator;
use sim_isa_armv8m::Armv8m;

use super::{FILLERS, at_cap_1, core, difference, long_span, memory, run_from};
use crate::Memories;

/// The deadlines of [`long_span`]'s stale boundaries: those after the ADDS, whose flags only the CMP after the 46 fillers
/// overwrites, to the one before the CMP; each fillers a cycle, the ADDS one.
const STALE: core::ops::RangeInclusive<u64> = 1..=47;

/// The blocks `translator` compiled so far.
fn compiled(translator: &Translator<Armv8m, Memories>) -> u64 {
    stats(translator).blocks
}

/// `start` run on `translator` to each deadline of `deadlines`, each run equal to `expected`'s at its deadline: the
/// blocks the runs compiled.
fn stops(
    translator: &mut Translator<Armv8m, Memories>,
    start: &Core<Armv8m, Bus<Memories>>,
    deadlines: impl Iterator<Item = u64>,
    expected: &[super::Outcome],
) -> u64 {
    let before = compiled(translator);
    for deadline in deadlines {
        let ours = run_from(translator, start, deadline);
        let theirs = &expected[usize::try_from(deadline).expect("a deadline fits a usize")];
        assert_eq!(difference(&ours, theirs), None, "at {deadline}");
    }
    compiled(translator) - before
}

#[test]
fn a_repeated_stop_past_stale_flags_compiles_nothing() {
    for filler in FILLERS {
        let start = core(&long_span(filler), &[]);
        let expected = at_cap_1(&start, 50);
        let mut translator = Translator::new().expect("the translator builds");
        // The first stops compile the two blocks of the program, the first cut at the cap of 48 after the CMP, and the
        // span of each stale boundary, from the program's start.
        let first = stops(&mut translator, &start, 0..=50, &expected);
        assert_eq!(first, 2 + 47, "{filler:x?}");
        for _ in 0..2 {
            let again = stops(&mut translator, &start, (0..=50).rev(), &expected);
            assert_eq!(again, 0, "{filler:x?}");
        }
        assert_eq!(stats(&translator).flushes, 0);
    }
}

#[test]
fn a_stop_past_stale_flags_after_another_region_layout_is_exact() {
    // Two programs at the same pcs, whose spans have the same keys and counts, on cores of two region layouts: each
    // change of the layout flushes the cache, so that each core's stops run its own code. The table keeps the 47 spans.
    let first = core(&long_span(FILLERS[0]), &[]);
    let program = long_span(FILLERS[1]);
    let mut second = core(&program, &[]);
    *second.bus_mut() = memory(&program, 0x100);
    let expected = [at_cap_1(&first, 50), at_cap_1(&second, 50)];
    let mut translator =
        with_kept(1 << 20, 64).expect("the translator with a small table of kept blocks builds");
    for round in 0..2_u64 {
        for (start, expected) in [&first, &second].into_iter().zip(&expected) {
            let compiled = stops(&mut translator, start, STALE, expected);
            // The first block, cut after the CMP, and the 47 spans.
            assert_eq!(compiled, 1 + 47, "round {round}");
            let again = stops(&mut translator, start, STALE.rev(), expected);
            assert_eq!(again, 0, "round {round}");
        }
        assert_eq!(stats(&translator).flushes, 2 * round + 1);
    }
}

#[test]
fn a_stop_past_stale_flags_after_a_full_arena_s_flush_is_exact() {
    // A STMDB r0, {r0-r12, lr} (T1, §C2.4.223) and B to the next (T2), some 2 KiB of code each: the fillers fill the
    // smallest arena, 256 KiB, and more between the stops at the span's stale boundaries, whose table keeps 16 blocks,
    // more than the stops' 10 spans. After the fillers, the span's program.
    let fillers = 160_usize;
    let mut program = [0xE900, 0x5FFF, 0xE7FF].repeat(fillers);
    let span_at =
        super::CODE + u32::try_from(2 * program.len()).expect("the program's length fits a u32");
    program.extend(long_span(FILLERS[0]));
    let start = core(&program, &[(access!(r[0]), super::RAM + 0x40)]);
    let mut spanning = start.clone();
    spanning.state.pc = span_at;
    let expected = at_cap_1(&spanning, 50);
    let mut translator =
        with_kept(256 << 10, 16).expect("the translator with a small table of kept blocks builds");
    let deadlines = || STALE.step_by(5);
    for k in 0..u32::try_from(fillers).expect("the count of fillers fits a u32") {
        let mut filling = start.clone();
        filling.state.pc = super::CODE + 6 * k;
        run_from(&mut translator, &filling, 25);
        let flushes = stats(&translator).flushes;
        stops(&mut translator, &spanning, deadlines(), &expected);
        // Without a flush in between, the second time compiles nothing.
        let again = stops(&mut translator, &spanning, deadlines(), &expected);
        if stats(&translator).flushes == flushes {
            assert_eq!(again, 0, "after the filler {k}");
        }
    }
    assert!(stats(&translator).flushes > 0);
}

#[test]
fn a_full_table_takes_the_block_back_and_its_stop_is_exact() {
    // A table that keeps 8 blocks, fewer than the 47 spans of the program: the stops after it filled
    // compile their span at each stop, and the arena takes it back, so that more of them than the arena holds don't fill
    // it.
    let start = core(&long_span(FILLERS[0]), &[]);
    let expected = at_cap_1(&start, 50);
    let mut translator =
        with_kept(256 << 10, 8).expect("the translator with a small table of kept blocks builds");
    stops(&mut translator, &start, STALE, &expected);
    let full: Vec<u64> = STALE
        .filter(|&deadline| stops(&mut translator, &start, [deadline].into_iter(), &expected) == 1)
        .collect();
    assert!(!full.is_empty() && full.len() < 47, "{full:?}");
    // Each such stop a block of at least the first 17 instructions, some 3 KiB of code: 180 of them would fill the 256 KiB
    // arena twice.
    for _ in 0..180 {
        assert_eq!(
            stops(&mut translator, &start, [full[0]].into_iter(), &expected),
            1
        );
    }
    assert_eq!(stats(&translator).flushes, 0);
    let kept: Vec<u64> = STALE.filter(|deadline| !full.contains(deadline)).collect();
    let again = stops(&mut translator, &start, kept.into_iter(), &expected);
    assert_eq!(again, 0);
}

/// The seam of the profile's block map lists a kept span as a block of its own, at the pc where it starts, and not as
/// bytes of the block before it.
#[test]
fn the_block_map_lists_a_kept_span_as_a_block_of_its_own() {
    let start = core(&long_span(FILLERS[0]), &[]);
    let mut translator = Translator::new().expect("the translator builds");
    run_from(&mut translator, &start, 40);
    // The block at the program's start, and the span of its first 40 instructions, which starts there too.
    let pcs: Vec<u32> = blocks(&translator).iter().map(|b| b.pc).collect();
    assert_eq!(pcs, [super::CODE, super::CODE]);
}

/// A table keeps as many spans as it has room for (the default arena's 1 024, the library's unit test): past them, a
/// stop at a new stale boundary compiles its span at each stop, and the arena takes it back.
#[test]
fn a_table_keeps_the_spans_it_has_room_for_and_takes_the_next_back() {
    // 2 blocks of the cap, each ADDS r0, #1, 46 fillers, and CMP r0, #0 (48 cycles); then B .. A stop at each cycle
    // resumes at the boundary before it: at the 47 stale boundaries of each block, the stop runs the one instruction
    // from there as a span of its own, (pc, count 1), 2 * 47 = 94 of them, past a table that keeps 64.
    let mut program = [&[0x3001][..], &FILLERS[0].repeat(46), &[0x2800]]
        .concat()
        .repeat(2);
    program.push(super::B_SELF);
    let start = core(&program, &[]);
    let last = 2 * 48;
    let expected = at_cap_1(&start, last);
    let mut translator =
        with_kept(1 << 20, 64).expect("the translator with a small table of kept blocks builds");
    // One chip for every pass: a clone takes a fresh code key, which flushes the cache.
    let mut kept = Some(start.clone());
    let mut pass = |translator: &mut Translator<Armv8m, Memories>| {
        let mut core = kept.take().expect("the core of the last pass");
        core.isa = start.isa.clone();
        (core.state, core.clock, core.budget) = (start.state, start.clock, start.budget);
        let before = compiled(translator);
        for deadline in 1..=last {
            let end = super::run(translator, &mut core, deadline);
            let theirs = &expected[usize::try_from(deadline).expect("a deadline fits a usize")];
            assert_eq!(
                difference(&(end, core.clone()), theirs),
                None,
                "at {deadline}"
            );
        }
        kept = Some(core);
        compiled(translator) - before
    };
    // The first pass: the 2 blocks and the 94 spans.
    assert_eq!(pass(&mut translator), 2 + 94);
    // Each later pass: the 30 spans past the table's 64, taken back at each stop.
    for _ in 0..2 {
        assert_eq!(pass(&mut translator), 94 - 64);
    }
    assert_eq!(stats(&translator).flushes, 0);
}
