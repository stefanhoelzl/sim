//! The benchmark tests on the bench machine (specs/architecture/benchmarks.md): every benchmark of the list,
//! `bench/numbers.toml`'s `[elfs]` (`list.rs`), `CoreMark`, the 19 kernels of Embench-IoT 1.0, membench's data parts,
//! membench-code, membench-registers, irqbench, sigbench, and fpbench, checked by one pattern (`pattern.rs`); and the
//! tests of a mechanism on test firmware: code in RAM (`code_in_ram.rs`, `flushes.rs`, `wipes.rs`), the core's clocks
//! (`clocks.rs`), and the fast path's map on a chip of its own (`u585p.rs`). All built by `tools/bench/build.py` into
//! the directory `SIM_BENCH` names, which `./x gate` sets. The test class `bench`, in the release profile, outside
//! coverage and outside `./x check`.
//!
//! Each benchmark runs to its start trigger (`BKPT #1`), its stop trigger (`BKPT #2`), and its end (`BKPT #0`),
//! resuming past each trigger as a debugger does, within twice its stored cycles at the end; the cycles at each
//! trigger and at the end are the stored ones (`cycles.rs`, the cost oracle). The verdict is the
//! benchmark's own: `r0` = 1, which the port sets from Embench's `verify_benchmark` and the other benchmarks'
//! kernels' own checks, for `CoreMark` the lines of `bench/firmware/coremark-port/expected.txt` in its output, and for
//! every other benchmark its output, exactly its lines of its build list's expected file.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers: a missing file, symbol, or stop fails its test"
)]

mod clocks;
mod code_in_ram;
mod cycles;
mod events;
mod flushes;
mod harness;
mod list;
mod pattern;
mod rates;
mod u585p;
mod wipes;

use sim::time::Instant;
use sim_arch_armv8m::Armv8m;
use sim_engine::Translator;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::machine_on;
use sim_model_cortex_m::CortexM;

use harness::{PS_PER_CYCLE, elf_dir, halt_at, output};
use list::COREMARK_EXPECTED;

/// The end of a run: its output, and the core.
struct End {
    out: String,
    core: CortexM<BenchMachine>,
}

/// Runs `name` on a fresh bench machine to its end, each run of the core to the next deadline of `deadlines` (in
/// picoseconds, rising), resuming past `BKPT #1` and `#2` wherever a run stops at them; ends at `BKPT #0`.
fn sliced(name: &str, deadlines: impl FnMut() -> u64) -> End {
    sliced_on(name, deadlines, Translator::new())
}

/// [`sliced`] on `translator`: with the fast path off (`sim_engine::__private::without_fast_path`), the milestone's
/// oracle runs (specs/planned/memory-access/fast-path.md, "Tests that decide done").
fn sliced_on(
    name: &str,
    mut deadlines: impl FnMut() -> u64,
    translator: std::io::Result<Translator<Armv8m, BenchMachine>>,
) -> End {
    let elf =
        std::fs::read(elf_dir().join(format!("{name}.elf"))).expect("the benchmark ELF exists");
    let (mut core, image) =
        machine_on::<BenchMachine>(&elf, translator).expect("the benchmark ELF builds a machine");
    let limit = 2 * cycles::stored(name)[2] * PS_PER_CYCLE;
    for imm in [1, 2, 0] {
        loop {
            let deadline = deadlines().min(limit);
            core.run_until(Instant::from_ps(deadline));
            if core.stop().is_some() {
                break;
            }
            assert!(deadline < limit, "{name}: no stop within {limit} ps");
        }
        // The core is stopped: `halt_at` checks the stop and runs nothing.
        halt_at(&mut core, Instant::from_ps(limit), imm, name);
        if imm != 0 {
            core.resume(core.state().pc + 2)
                .expect("the core resumes past the BKPT");
        }
    }
    let out = output::<BenchMachine>(
        &core,
        image
            .symbol("bench_out")
            .expect("the image has the symbol bench_out"),
        image
            .symbol("bench_out_len")
            .expect("the image has the symbol bench_out_len"),
    );
    End { out, core }
}

/// The deadlines of a run in steps of `step` picoseconds.
fn every(step: u64) -> impl FnMut() -> u64 {
    let mut at = 0;
    move || {
        at += step;
        at
    }
}

/// The deadlines of a run in steps of 1 ps to 20 000 cycles, from the fixed seed `seed` (xorshift64).
fn seeded(seed: u64) -> impl FnMut() -> u64 {
    let (mut state, mut at) = (seed, 0);
    move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        at += 1 + state % (20_000 * PS_PER_CYCLE);
        at
    }
}
