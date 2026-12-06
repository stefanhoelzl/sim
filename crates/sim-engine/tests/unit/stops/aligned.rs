//! Every block starts at a 64-byte line, whatever the lengths of the blocks placed before it
//! (specs/planned/lean-code/block-alignment.md): the first block after the stubs, the blocks a stop keeps, and the block
//! placed where the arena took back one that the full table of kept blocks didn't keep.

use sim_engine::__private::{blocks, code_range, stats, with_arena};
use sim_engine::Translator;
use sim_isa_armv8m::Armv8m;

use super::{FILLERS, core, long_span, run_from};
use crate::Memories;

/// The host addresses of the starts of `translator`'s blocks that aren't multiples of 64.
fn unaligned(translator: &Translator<Armv8m, Memories>) -> Vec<usize> {
    blocks(translator)
        .iter()
        .map(|block| block.range.start)
        .filter(|start| start % 64 != 0)
        .collect()
}

/// The end of the code last placed: the end of the block map's last block.
fn end(translator: &Translator<Armv8m, Memories>) -> usize {
    blocks(translator)
        .last()
        .expect("the block map has a block")
        .range
        .end
}

#[test]
fn every_block_starts_at_a_64_byte_line() {
    let start = core(&long_span(FILLERS[0]), &[]);
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    // The stop after the ADDS: the program's first block, cut at the cap after the CMP, then the span of the ADDS, kept.
    run_from(&mut translator, &start, 1);
    let first = blocks(&translator)[0].range.start;
    assert!(first > code_range(&translator).start, "{first:x}");
    assert_eq!(unaligned(&translator), [], "the first block");
    // A stop at each stale boundary: each span, of the ADDS and 1 to 46 fillers, a length of its own, kept until the
    // table is full.
    let mut ends = vec![end(&translator)];
    for deadline in 2..=47 {
        run_from(&mut translator, &start, deadline);
        ends.push(end(&translator));
    }
    assert!(ends.iter().any(|end| end % 64 != 0), "{ends:x?}");
    assert_eq!(unaligned(&translator), [], "the kept spans");
    // A stop whose span the full table doesn't keep: the arena takes it back, and the block of MOVS r1, #1 and B . goes
    // where the span was.
    let taken = (1..=47).find_map(|deadline| {
        let (next, compiled) = (code_range(&translator).end, stats(&translator).blocks);
        run_from(&mut translator, &start, deadline);
        (stats(&translator).blocks > compiled).then_some(next)
    });
    let taken = taken.expect("a stop whose span the full table doesn't keep");
    run_from(&mut translator, &start, 100);
    let after = blocks(&translator);
    let movs = after.iter().find(|block| block.pc == super::CODE + 188);
    assert_eq!(movs.map(|block| block.range.start), Some(taken));
    assert_eq!(unaligned(&translator), [], "after a take-back");
    assert_eq!(stats(&translator).flushes, 0);
}
