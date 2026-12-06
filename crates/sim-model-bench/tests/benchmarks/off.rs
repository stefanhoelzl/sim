//! The fast path off (specs/planned/memory-access/fast-path.md, "Tests that decide done", Decision 12): each
//! membench-registers ELF runs once more on the bench machine, through the harness, on a translator with an empty map
//! and no routines: its verdict, its stored cycles, and its lines; and split into slices, it ends as its whole run with
//! the fast path on.

use sim_engine::__private::without_fast_path;
use sim_model_bench::BenchMachine;

use crate::harness::PS_PER_CYCLE;
use crate::{REGISTERS, cycles, every, harness, seeded, sliced, sliced_on};

#[test]
fn each_membench_registers_elf_gives_its_lines_and_cycles_with_the_fast_path_off() {
    for name in REGISTERS {
        let stored = cycles::stored(name);
        let run = harness::run_on::<BenchMachine>(name, (stored[2], stored), without_fast_path());
        assert_eq!(
            run.out.lines().collect::<Vec<_>>(),
            harness::membench_lines(name),
            "{name}"
        );
    }
}

/// Each membench-registers ELF split at every 10 000 cycles and at seeded deadlines on a translator with the fast path
/// off ends as its whole run with it on: its output, the core's state, the chip, and the cycles (slicing, the
/// milestone's oracle run).
#[test]
fn a_run_split_into_slices_with_the_fast_path_off_ends_as_one_run_with_it() {
    for name in REGISTERS {
        let whole = sliced(name, || u64::MAX);
        for (how, split) in [
            (
                "every 10 000 cycles",
                sliced_on(name, every(10_000 * PS_PER_CYCLE), without_fast_path()),
            ),
            (
                "seeded",
                sliced_on(name, seeded(0x9E37_79B9_7F4A_7C15), without_fast_path()),
            ),
        ] {
            assert_eq!(split.out, whole.out, "{name}, {how}: the output");
            assert_eq!(split.core.state(), whole.core.state(), "{name}, {how}");
            assert!(
                split.core.bus() == whole.core.bus(),
                "{name}, {how}: the chip"
            );
            assert_eq!(split.core.cycles(), whole.core.cycles(), "{name}, {how}");
        }
    }
}
