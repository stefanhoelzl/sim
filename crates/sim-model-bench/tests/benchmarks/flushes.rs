//! The flushes of the test firmware of code in RAM on the bench machine (specs/planned/memory-access/code-tracking.md
//! at 53b89502d, "Tests that decide done"): one per store that SRAM accepts into its translated range, the hull from
//! the lowest word fetched since the last flush to the byte past the highest, whether or not the store changes the
//! bytes. And one per lowering of SRAM's write limit (specs/architecture/access-site.md, "The write limits and the
//! lowering"): a translation below every byte of SRAM translated before; each firmware's first block in SRAM is its
//! lowest, so 1.
//!
//! The derivation, from `bench/firmware/code-in-ram/` and the ELFs' symbols: each RAM copy is a static `code_t` of 32
//! bytes in `.bss`, in declaration order, contiguous, above `code_ok` and `bench_out` and far below the stack, so only
//! the stores into the copies count. A copy stores word by word; only its first store can flush, since a flush empties
//! the range. A block ends at `BX LR` or a branch, so a piece's literal words are read, not fetched.
//!
//! `code-ram-loaded` (`ram_loaded.c`), its copies ascending from `ram_loop`: each piece is copied above every copy run
//! so far, which keeps the code, until the overlay: `second` copied over `first`, which ran, and `first` again over
//! `second`: 2; with its lowering, 3.
//!
//! `code-self-modifying` (`self_modifying.c`): `rewritten` stores into `ram_movs` 64 times, the first before it ran:
//! 63. `widths`: the byte into `ram_byte` 4 times, the first before it ran: 3; the word into `ram_pair` 3 times, the
//! first before it ran, and the unaligned word into `ram_three` each time after the flush of `ram_pair`'s: 2; the STM
//! over `ram_stale`, which ran: 1; the halfword into `ram_movw` 3 times, the first before it ran: 2. `next`: each of
//! its 4 calls stores into its own block, translated whole before it runs: 4. `chain`: the four slots written below
//! nothing translated since `ram_next`, then slot 0 written again after the four ran, its first store the bytes it
//! holds: 1. `literal`: the word beside `ram_literal`'s code is past its range, its end exact: 0. `same`: the copy of
//! `movs` into `ram_same` and its store before it ran: 0; the halfword of the bytes it holds, the copy of `pair` over
//! it, and the word of the bytes it holds, each after a run: 3. In all, 63 + 3 + 2 + 1 + 2 + 4 + 1 + 3 = 79; with its
//! lowering, 80.

use sim::time::Instant;
use sim_engine::__private::stats;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::machine;
use sim_model_cortex_m::__private::translator;

use crate::harness::{PS_PER_CYCLE, elf_dir, halt_at};

/// The flushes of the translator of the bench machine that runs the ELF `name` once, through its triggers to its end.
fn flushes(name: &str) -> u64 {
    let elf =
        std::fs::read(elf_dir().join(format!("{name}.elf"))).expect("the benchmark ELF exists");
    let (mut core, _) = machine::<BenchMachine>(&elf).expect("the benchmark ELF builds a machine");
    let end = Instant::from_ps(1_000_000 * PS_PER_CYCLE);
    for imm in [1, 2, 0] {
        halt_at(&mut core, end, imm, name);
        if imm != 0 {
            core.resume(core.state().pc + 2)
                .expect("the core resumes past the BKPT");
        }
    }
    stats(translator(&core)).flushes
}

/// Each code-in-RAM firmware flushes once per store into its translated code, as the module's derivation counts.
#[test]
fn each_store_into_translated_code_flushes_once() {
    assert_eq!(flushes("code-ram-loaded"), 3);
    assert_eq!(flushes("code-self-modifying"), 80);
}
