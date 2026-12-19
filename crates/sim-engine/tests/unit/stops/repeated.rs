//! Repeated stops inside long blocks (specs/architecture/exceptions.md, "The stepping version"): the first stop inside
//! a block compiles its stepping version, and a later stop there compiles nothing. Every stop equals the run at block
//! cap 1 to the same deadline; what the translator compiles and flushes is read through its counters only.

use crate::Timed;
use sim_arch_armv8m::Armv8m;
use sim_engine::__private::{stats, with_arena};
use sim_engine::Translator;

use super::{FILLERS, Small, at_cap_1, core, difference, long_span, memory, run_from};

/// The deadlines inside [`long_span`]'s first block: after the ADDS, each of the 46 fillers a cycle, to the one before
/// the CMP.
const INSIDE: core::ops::RangeInclusive<u64> = 1..=47;

/// The blocks `translator` compiled so far, the stepping versions among them.
fn compiled(translator: &Translator<Armv8m, Small>) -> u64 {
    stats(translator).blocks
}

/// `start` run on `translator` to each deadline of `deadlines`, each run equal to `expected`'s at its deadline: the
/// blocks the runs compiled.
fn stops(
    translator: &mut Translator<Armv8m, Small>,
    start: &Timed<Small>,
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
fn a_repeated_stop_inside_a_long_block_compiles_nothing() {
    for filler in FILLERS {
        let start = core(&long_span(filler), &[]);
        let expected = at_cap_1(&start, 50);
        let mut translator = Translator::new().expect("the translator builds");
        // The first stops compile the two blocks of the program, the first cut at the cap of 48 after the CMP, and the
        // stepping version of each, at the first stop inside it.
        let first = stops(&mut translator, &start, 0..=50, &expected);
        assert_eq!(first, 2 + 2, "{filler:x?}");
        for _ in 0..2 {
            let again = stops(&mut translator, &start, (0..=50).rev(), &expected);
            assert_eq!(again, 0, "{filler:x?}");
        }
        assert_eq!(stats(&translator).flushes, 0);
    }
}

#[test]
fn a_stop_inside_a_block_after_another_region_layout_is_exact() {
    // Two programs at the same pcs, whose blocks and versions have the same keys, on cores of two region layouts: each
    // change of the layout flushes the cache, so that each core's stops run its own code.
    let first = core(&long_span(FILLERS[0]), &[]);
    let program = long_span(FILLERS[1]);
    let mut second = core(&program, &[]);
    *second.bus_mut() = memory(&program, 0x100);
    let expected = [at_cap_1(&first, 50), at_cap_1(&second, 50)];
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    for round in 0..2_u64 {
        for (start, expected) in [&first, &second].into_iter().zip(&expected) {
            let compiled = stops(&mut translator, start, INSIDE, expected);
            // The first block, cut after the CMP, and its version.
            assert_eq!(compiled, 1 + 1, "round {round}");
            let again = stops(&mut translator, start, INSIDE.rev(), expected);
            assert_eq!(again, 0, "round {round}");
        }
        assert_eq!(stats(&translator).flushes, 2 * round + 1);
    }
}

#[test]
fn a_stop_inside_a_block_after_a_full_arena_s_flush_is_exact() {
    // A STMDB r0, {r0-r12, lr} (T1, §C2.4.223) and B to the next (T2), some 2 KiB of code each, with its version: the
    // fillers fill the smallest arena, 512 KiB, and more between the stops inside the long block. After the fillers, the
    // long block's program.
    let fillers = 160_usize;
    let mut program = [0xE900, 0x5FFF, 0xE7FF].repeat(fillers);
    let span_at =
        super::CODE + u32::try_from(2 * program.len()).expect("the program's length fits a u32");
    program.extend(long_span(FILLERS[0]));
    let start = core(&program, &[(access!(r[0]), super::RAM + 0x40)]);
    let mut spanning = start.clone();
    spanning.jump(span_at);
    let expected = at_cap_1(&spanning, 50);
    let mut translator =
        with_arena(512 << 10).expect("the translator with an arena of 512 KiB builds");
    let deadlines = || INSIDE.step_by(5);
    for k in 0..u32::try_from(fillers).expect("the count of fillers fits a u32") {
        let mut filling = start.clone();
        filling.jump(super::CODE + 6 * k);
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
fn each_pass_of_stops_at_every_cycle_is_exact_and_the_later_ones_compile_nothing() {
    // 2 blocks of the cap, each ADDS r0, #1, 46 fillers, and CMP r0, #0 (48 cycles); then B .. A stop at each cycle
    // goes on from the boundary before it, in the block's version.
    let mut program = [&[0x3001][..], &FILLERS[0].repeat(46), &[0x2800]]
        .concat()
        .repeat(2);
    program.push(super::B_SELF);
    let start = core(&program, &[]);
    let last = 2 * 48;
    let expected = at_cap_1(&start, last);
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    // One chip for every pass: a clone takes a fresh code key, which flushes the cache.
    let mut kept = Some(start.clone());
    let mut pass = |translator: &mut Translator<Armv8m, Small>| {
        let mut core = kept.take().expect("the core of the last pass");
        core.set_arch(start.arch().clone());
        (*core.state_mut(), core.clock, core.now) = (*start.state(), start.clock, start.now);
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
    // The first pass: the 2 blocks and their 2 versions.
    assert_eq!(pass(&mut translator), 2 + 2);
    for _ in 0..2 {
        assert_eq!(pass(&mut translator), 0);
    }
    assert_eq!(stats(&translator).flushes, 0);
}
