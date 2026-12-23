//! The test firmware of code in RAM (specs/planned/memory-access/code-in-ram-firmware.md, "The test firmware") on the
//! bench machine (specs/planned/memory-access/code-in-ram.md): each ELF's output is exactly its lines of
//! `bench/firmware/code-in-ram/expected.txt`, which QEMU, QEMU `-icount`, Renode, and Unicorn print alike, and `r0` is 1,
//! in one run and in a run split at every cycle of its window, between its triggers; the two end with the same cycles,
//! core state, and memory.

use sim::time::Instant;
use std::io;

use sim_arch_armv8m::Armv8m;
use sim_engine::__private::without_fast_path;
use sim_engine::Translator;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::machine_on;
use sim_model_cortex_m::CortexM;

use crate::harness::{PS_PER_CYCLE, elf_dir, halt_at, output};

/// The expected lines: `<elf> <line>` per line of its output, in output order; `#` lines are comments.
const EXPECTED: &str = include_str!("../../../../bench/firmware/code-in-ram/expected.txt");

/// More cycles than either ELF runs: each window is under 5 000 instructions (the firmware's report).
const LIMIT: u64 = 1_000_000;

/// The expected output lines of the ELF `name`, in order.
fn lines(name: &str) -> Vec<&'static str> {
    EXPECTED
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once(' '))
        .filter(|(elf, _)| *elf == name)
        .map(|(_, line)| line)
        .collect()
}

/// Runs the ELF `name` through its triggers to its end, its window in one run or, if `split`, in a run to each cycle's
/// edge; the core at its end.
fn run(name: &str, split: bool) -> CortexM<BenchMachine> {
    run_on(name, split, Translator::new())
}

/// [`run`] on `translator`: with the fast path off, the oracle of the fast path (specs/planned/memory-access/fast-path.md,
/// "Tests that decide done").
fn run_on(
    name: &str,
    split: bool,
    translator: io::Result<Translator<Armv8m, BenchMachine>>,
) -> CortexM<BenchMachine> {
    let elf =
        std::fs::read(elf_dir().join(format!("{name}.elf"))).expect("the benchmark ELF exists");
    let (mut core, image) =
        machine_on::<BenchMachine>(&elf, translator).expect("the benchmark ELF builds a machine");
    let end = Instant::from_ps(LIMIT * PS_PER_CYCLE);
    let start = halt_at(&mut core, end, 1, name);
    core.resume(core.state().pc + 2)
        .expect("the core resumes past BKPT #1");
    if split {
        let mut cycle = start;
        while core.stop().is_none() {
            assert!(cycle < LIMIT, "{name}: no stop within {LIMIT} cycles");
            cycle += 1;
            core.run_until(Instant::from_ps(cycle * PS_PER_CYCLE));
        }
    }
    halt_at(&mut core, end, 2, name);
    core.resume(core.state().pc + 2)
        .expect("the core resumes past BKPT #2");
    halt_at(&mut core, end, 0, name);
    let out = output::<BenchMachine>(
        &core,
        image
            .symbol("bench_out")
            .expect("the image has the symbol bench_out"),
        image
            .symbol("bench_out_len")
            .expect("the image has the symbol bench_out_len"),
    );
    assert_eq!(core.state().r[0], 1, "{name}: r0; its output:\n{out}");
    assert_eq!(out.lines().collect::<Vec<_>>(), lines(name), "{name}");
    core
}

/// `name` in one run, split at every cycle of its window, and in one run with the fast path off: its lines, `r0` 1, and
/// the same end.
fn check(name: &str) {
    assert!(!lines(name).is_empty(), "{name}: no lines in expected.txt");
    let (one, split) = (run(name, false), run(name, true));
    let off = run_on(name, false, without_fast_path());
    for (other, label) in [(&split, "split"), (&off, "the fast path off")] {
        assert_eq!(other.cycles(), one.cycles(), "{name}, {label}");
        assert_eq!(other.state(), one.state(), "{name}, {label}");
        assert!(other.bus() == one.bus(), "{name}, {label}: the memory");
    }
}

/// Code copied from flash to RAM and called: a loop, an IT block, a `TBB` table, a 32-bit instruction at an odd
/// halfword, a literal load from the copy, calls across flash and RAM, one function at two addresses, an overlay.
#[test]
fn code_ram_loaded() {
    check("code-ram-loaded");
}

/// Code that changes itself: a `MOVS` rewritten 64 times, stores of each width into code, a store into the instruction
/// right after the barriers, pico's chain slot, a literal word beside code, and a store of the bytes already there.
#[test]
fn code_self_modifying() {
    check("code-self-modifying");
}
