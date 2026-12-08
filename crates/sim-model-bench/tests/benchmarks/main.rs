//! The benchmarks on the bench machine (specs/planned/memory-access/bench-peripherals.md): membench-registers, its six
//! kernels of the mix, `poll-long`, and the mix, built by `tools/bench/build.py` into the directory `SIM_BENCH` names,
//! which `./x gate` sets. The test class `bench`, in the release profile, outside coverage and outside `./x check`.
//!
//! Each benchmark runs through the harness of `sim-model-cortex-m`'s benchmark tests: to its start trigger, its stop
//! trigger, and its end, within twice its stored cycles at the end (`cycles.rs`), `r0` = 1 its kernels' own checks,
//! and its output exactly its lines of `bench/firmware/membench/expected.txt`, the polls lines included: the lines
//! QEMU, QEMU `-icount`, Renode, and Unicorn agree on with the competitors' C model (feature 6a). And each runs whole,
//! split at every 10 000 cycles, and split at deadlines from a fixed seed, with the same end.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers: a missing file, symbol, or stop fails its test"
)]

#[path = "../../../sim-model-cortex-m/tests/benchmarks/harness.rs"]
mod harness;

mod cycles;
mod flushes;
mod off;
mod u585p;
mod wipes;

use sim::time::Instant;
use sim_engine::Translator;
use sim_isa_armv8m::Armv8m;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::machine_on;
use sim_model_cortex_m::CortexM;

use harness::{PS_PER_CYCLE, elf_dir, halt_at, membench_lines, output, run};

/// One test per membench-registers ELF (`MEMBENCH_SCALE` 1): its kernels' own checks decide `r0`, and its output is
/// exactly its lines of `expected.txt`. The bound is twice its stored cycles at the end.
macro_rules! membench {
    ($($test:ident: $name:literal;)*) => {$(
        #[test]
        fn $test() {
            let stored = cycles::stored($name);
            let run = run::<BenchMachine>($name, stored[2], stored);
            let expected = membench_lines($name);
            assert!(!expected.is_empty(), "{}: no lines in expected.txt", $name);
            assert_eq!(
                run.out.lines().collect::<Vec<_>>(),
                expected,
                "{}: its checksum and polls lines",
                $name
            );
            assert!(run.between_triggers > 0);
        }
    )*};
}

membench! {
    membench_registers_poll_short: "membench-registers-poll-short";
    membench_registers_timebase: "membench-registers-timebase";
    membench_registers_status: "membench-registers-status";
    membench_registers_items: "membench-registers-items";
    membench_registers_writes: "membench-registers-writes";
    membench_registers_config: "membench-registers-config";
    membench_registers_poll_long: "membench-registers-poll-long";
    membench_registers: "membench-registers";
}

/// The ELFs of the slicing test: every membench-registers ELF.
const REGISTERS: [&str; 8] = [
    "membench-registers-poll-short",
    "membench-registers-timebase",
    "membench-registers-status",
    "membench-registers-items",
    "membench-registers-writes",
    "membench-registers-config",
    "membench-registers-poll-long",
    "membench-registers",
];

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

/// Each membench-registers ELF split at every 10 000 cycles and at seeded deadlines ends as one run: its output, the
/// core's state, the chip (the memories, the bench peripherals, and their count), and the cycles.
#[test]
fn a_run_split_into_slices_ends_as_one_run() {
    for name in REGISTERS {
        let whole = sliced(name, || u64::MAX);
        assert_eq!(whole.core.state().r[0], 1, "{name}: r0");
        for (how, split) in [
            (
                "every 10 000 cycles",
                sliced(name, every(10_000 * PS_PER_CYCLE)),
            ),
            ("seeded", sliced(name, seeded(0x9E37_79B9_7F4A_7C15))),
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
