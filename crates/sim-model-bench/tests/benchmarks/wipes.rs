//! The wipes of a firmware whose code lies in RAM, bounded (specs/planned/memory-access/site-layout.md at 53b89502d,
//! "Tests that decide done", "Decisions"): each lowering of a write limit flushes the cache once, about once per range,
//! never inside a benchmark's window. A lowering is the first translation of code in SRAM below every byte of SRAM
//! translated before.
//!
//! The derivation, from `bench/firmware/common/sections-ram.ld`, `membench_mix.h`, and the ELF's symbols (`nm -n`):
//! the code of `membench-code` lies in SRAM in link order, `bench.c`'s `put_uint`, `bench_vprintf`, and
//! `bench_printf` first, then `main`, then the kernels and `membench_common.c`; only `Reset_Handler` and its
//! neighbors of `.boot` run from flash, and the copy of `.data` into SRAM runs before any translation from it, and
//! stores into no translated code. Before `BKPT #1`: `Reset_Handler` calls `main`, SRAM's first block, which lowers
//! the limit: 1; `main` then calls the kernels' `_init`, all above it: 1 in all. Between `BKPT #1` and `#2`, the
//! triggers inline in `main`: the kernels' `_call` and their helpers, all above `main`: none. After `BKPT #2`: the
//! kernels' `_verify`, above `main`, then `bench_printf`, `bench_vprintf`, and `put_uint`, each run first after the one
//! above it and each below every byte run before: 3. In all, 1 + 0 + 3 = 4. No store reaches translated code, so no
//! other flush counts.

use sim::time::Instant;
use sim_engine::__private::stats;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::machine;
use sim_model_cortex_m::__private::translator;

use crate::harness::{elf_dir, halt_at};

/// The bound of the run: far beyond any benchmark.
const BOUND: Instant = Instant::from_ps(u64::MAX / 2);

/// `membench-code` flushes 4 times in its run, none between its triggers, as the module's derivation counts.
#[test]
fn membench_code_flushes_four_times_none_inside_its_window() {
    let name = "membench-code";
    let elf =
        std::fs::read(elf_dir().join(format!("{name}.elf"))).expect("the benchmark ELF exists");
    let (mut core, _) = machine::<BenchMachine>(&elf).expect("the benchmark ELF builds a machine");
    let mut flushes = [0; 3];
    for (k, imm) in [1, 2, 0].into_iter().enumerate() {
        halt_at(&mut core, BOUND, imm, name);
        flushes[k] = stats(translator(&core)).flushes;
        if imm != 0 {
            core.resume(core.state().pc + 2)
                .expect("the core resumes past the BKPT");
        }
    }
    assert_eq!(
        flushes,
        [1, 1, 4],
        "the flushes at BKPT #1, #2, and #0: 1, 1 + 0, 1 + 0 + 3"
    );
}
