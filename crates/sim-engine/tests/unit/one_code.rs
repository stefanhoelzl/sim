//! The key of the code (specs/architecture/memory.md, "Code tracking"): a core run in slices through one translator
//! ends as on a fresh one; a core of other code at the same addresses runs its own code through the first's translator,
//! whose cache its key flushes. The filler here fills an arena; the tests of a full arena use it.

use crate::Timed;
use sim::CoreState;
use sim::time::CycleAt;
use sim_arch_armv8m::Armv8m;
use sim_engine::__private::{blocks, stats, with_arena};
use sim_engine::Translator;

use crate::{ADDS_LOOP, B_SELF, CODE, CODE_SIZE, Memories, RAM_SIZE, memory, run, timed};

/// Where the filler's code starts: past every other test's code.
pub(crate) const FILL: u32 = CODE + 0x1000;

/// The cycles of a block of the filler: `MOVS` 1, `B` 20, and its refill 100.
const FILLER_BLOCK: u64 = 121;

/// The filler: from [`FILL`] to the end of the code region, blocks of `MOVS r0, #k` (T1, §C2.4.119) and `B` to the
/// next (T2, §C2.4.19, -2: the next halfword pair), then `B .`: more blocks than the smallest arena, 512 KiB, holds.
pub(crate) fn filler() -> Timed<Memories> {
    let blocks = (CODE + CODE_SIZE - FILL - 2) / 4;
    let movs = |k: u32| 0x2000 | u16::try_from(k % 256).expect("a value below 256 fits a halfword");
    let mut program = vec![0; ((FILL - CODE) / 2) as usize];
    program.extend((0..blocks).flat_map(|k| [movs(k), 0xE7FF]));
    program.push(B_SELF);
    let mut core = timed(&[], &[]);
    *core.bus_mut() = memory(&program, RAM_SIZE, &[]);
    core.jump(FILL);
    core
}

/// Runs the filler on `translator` a block at a time until the translator flushes its cache for a full arena, and gives
/// it back: its first block's run flushes the blocks of another core's code, by the key; the code compiled last, the
/// one that flushed the full arena, is the only one the arena holds, at its first byte after the stubs, and the
/// filler's r0 is its `MOVS`'s.
pub(crate) fn fill(translator: &mut Translator<Armv8m, Memories>) -> Timed<Memories> {
    let mut filler = filler();
    let mut deadline = FILLER_BLOCK;
    assert_eq!(run(translator, &mut filler, deadline), CoreState::Running);
    let flushes = stats(translator).flushes;
    while stats(translator).flushes == flushes {
        assert!(
            filler.state().pc < CODE + CODE_SIZE - 2,
            "the arena never filled"
        );
        deadline += FILLER_BLOCK;
        assert_eq!(run(translator, &mut filler, deadline), CoreState::Running);
    }
    filler
}

/// The filler fills the smallest arena, 512 KiB: its blocks before the flush, each with its stepping version, since each
/// run's budget is its block's cycles, which the block's check doesn't take, the flush, and the one version after it;
/// its r0 is that block's `MOVS`'s.
#[test]
fn the_filler_fills_the_smallest_arena_once() {
    let mut translator =
        with_arena(512 << 10).expect("a translator with the smallest arena builds");
    let filler = fill(&mut translator);
    let stats = stats(&translator);
    let blocks = (filler.state().pc - FILL) / 4;
    assert_eq!((stats.flushes, stats.blocks), (1, 2 * u64::from(blocks)));
    assert_eq!(filler.state().r[0], (blocks - 1) % 256);
    assert_eq!(self::blocks(&translator).len(), 1);
}

/// A core and its clone: the core run in two slices through one translator ends as the clone run on a fresh one.
#[test]
fn a_core_run_in_slices_ends_as_on_a_fresh_translator() {
    let start = timed(&ADDS_LOOP, &[]);
    let mut translator = Translator::new().expect("the translator builds");
    let mut sliced = start.clone();
    run(&mut translator, &mut sliced, 500);
    run(&mut translator, &mut sliced, 1000);
    let mut whole = start;
    run(
        &mut Translator::new().expect("the translator builds"),
        &mut whole,
        1000,
    );
    assert_eq!(*sliced.state(), *whole.state());
    assert_eq!(sliced.now(), whole.now());
    assert_eq!(sliced.bus(), whole.bus());
}

/// `MOVS r0, #1`; `MOVS r1, #2` and `MOVS r0, #3`; `MOVS r1, #4` (T1, §C2.4.119), each with `B .`: two codes at
/// [`CODE`]. The second core runs its own code through the first's translator, whose blocks its key flushes, with no
/// full arena.
#[test]
fn a_core_of_other_code_runs_its_own_through_the_same_translator() {
    let mut translator = with_arena(1 << 20).expect("a translator with a 1 MiB arena builds");
    let mut first = timed(&[0x2001, 0x2102, B_SELF], &[]);
    assert_eq!(run(&mut translator, &mut first, 3), CoreState::Running);
    assert_eq!((first.state().r[0], first.state().r[1]), (1, 2));
    let mut second = timed(&[0x2003, 0x2104, B_SELF], &[]);
    assert_eq!(run(&mut translator, &mut second, 3), CoreState::Running);
    assert_eq!((second.state().r[0], second.state().r[1]), (3, 4));
    assert_eq!(second.now(), CycleAt::new(122));
    assert_eq!(stats(&translator).flushes, 1);
}
