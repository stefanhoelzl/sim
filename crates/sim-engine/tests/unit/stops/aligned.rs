//! Every block starts at a 64-byte line, whatever the lengths of the blocks placed before it
//! (specs/planned/lean-code/block-alignment.md): the first block after the stubs, the stepping versions stops compile,
//! and the blocks placed after a version.

use sim_engine::__private::{blocks, code_range, stats, with_arena};
use sim_engine::Translator;
use sim_isa_armv8m::Armv8m;

use super::{FILLERS, Small, core, long_span, run_from};

/// The host addresses of the starts of `translator`'s blocks that aren't multiples of 64.
fn unaligned(translator: &Translator<Armv8m, Small>) -> Vec<usize> {
    blocks(translator)
        .iter()
        .map(|block| block.range.start)
        .filter(|start| start % 64 != 0)
        .collect()
}

#[test]
fn every_block_starts_at_a_64_byte_line() {
    let start = core(&long_span(FILLERS[0]), &[]);
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    // The stop after the ADDS: the program's first block, cut at the cap after the CMP, then its stepping version.
    run_from(&mut translator, &start, 1);
    let first = blocks(&translator)[0].range.start;
    assert!(first > code_range(&translator).start, "{first:x}");
    assert_eq!(
        unaligned(&translator),
        [],
        "the first block and its version"
    );
    // The run on past the first block: the block of MOVS r1, #1 and B ., then its version, after the first version,
    // whose code doesn't end at a line.
    let version_end = blocks(&translator)[1].range.end;
    assert_ne!(version_end % 64, 0, "{version_end:x}");
    run_from(&mut translator, &start, 100);
    let pcs: Vec<u32> = blocks(&translator).iter().map(|block| block.pc).collect();
    let second = super::CODE + 188;
    assert_eq!(pcs, [super::CODE, super::CODE, second, second]);
    assert_eq!(
        unaligned(&translator),
        [],
        "the versions and the blocks after them"
    );
    assert_eq!(stats(&translator).flushes, 0);
}
