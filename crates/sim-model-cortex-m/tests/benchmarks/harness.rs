//! The harness of the benchmark tests, generic over the test machine: the ELFs of `SIM_BENCH`, a run through the
//! benchmark's triggers to its end with its stored cycles, its output, and membench's expected lines. This crate's
//! benchmark tests run it on the CPU-only machine; `sim-model-bench`'s include this file by `#[path]` and run it on
//! the bench machine (specs/planned/memory-access/bench-peripherals.md, "The runners").

use std::path::PathBuf;

use sim::memory::Width;
use sim::time::Instant;

use sim_engine::Translator;
use sim_isa_armv8m::Armv8m;
use sim_model_bench::cpu_only::{SRAM, TestMachine, machine_on};
use sim_model_cortex_m::{CortexM, StopReason};

/// The picoseconds of a cycle at 160 MHz, the test machines' clock: 10^12 / (160 * 10^6) = 6 250, exact.
pub(crate) const PS_PER_CYCLE: u64 = 6_250;

/// `BKPT #imm8` [DDI0553 rB.z §C2.4.25 p.579]: 0xBE00 | imm8.
const BKPT: u32 = 0xBE00;

/// membench's expected lines: `<benchmark> <line>` per line of its output, in output order; `#` lines are comments.
const MEMBENCH_EXPECTED: &str = include_str!("../../../../bench/firmware/membench/expected.txt");

/// The directory of the benchmark ELFs, `SIM_BENCH`.
pub(crate) fn elf_dir() -> PathBuf {
    std::env::var_os("SIM_BENCH")
        .map(PathBuf::from)
        .expect("SIM_BENCH is unset: the benchmark tests run in ./x gate, which builds their ELFs")
}

/// A benchmark's run: its output and the cycles between its triggers.
pub(crate) struct Run {
    pub(crate) out: String,
    pub(crate) between_triggers: u64,
}

/// Runs to the next stop within `end`, which must be a halt at `BKPT #imm`; returns its cycle count.
pub(crate) fn halt_at<M: TestMachine>(
    core: &mut CortexM<M>,
    end: Instant,
    imm: u32,
    name: &str,
) -> u64 {
    core.run_until(end);
    let stop = core
        .stop()
        .unwrap_or_else(|| panic!("{name}: no stop within {end:?}, waiting for BKPT #{imm}"));
    let pc = core.state().pc;
    assert_eq!(
        stop.reason,
        StopReason::Halted,
        "{name}: stopped at {pc:#010x}, waiting for BKPT #{imm}"
    );
    let insn = core
        .bus()
        .fetch(pc, Width::W16)
        .expect("a halfword at the halt's pc");
    assert_eq!(
        insn,
        BKPT | imm,
        "{name}: halted at {pc:#010x}, waiting for BKPT #{imm}"
    );
    core.cycles().get()
}

/// The output buffer `bench_out` of the image's symbols `base` and `len_at`, read from the SRAM's bytes of the
/// machine `M`: no access, no time.
pub(crate) fn output<M: TestMachine>(core: &CortexM<M>, base: u32, len_at: u32) -> String {
    let sram = core.bus().view(SRAM).expect("SRAM has a view");
    let at = |addr: u32| (addr - SRAM) as usize;
    let len = u32::from_le_bytes(
        sram[at(len_at)..at(len_at) + 4]
            .try_into()
            .expect("the length is 4 bytes"),
    );
    let bytes = sram[at(base)..at(base) + len as usize].to_vec();
    String::from_utf8(bytes).expect("the output is UTF-8")
}

/// Runs the benchmark `name` on the machine `M` to its end within twice `measured` cycles, through its two triggers;
/// checks `r0` = 1 and the cycles at each trigger and at the end against `stored`.
pub(crate) fn run<M: TestMachine>(name: &str, measured: u64, stored: [u64; 3]) -> Run {
    run_on::<M>(name, (measured, stored), Translator::new())
}

/// [`run`] on `translator`: with the fast path off (`sim_engine::__private::without_fast_path`), the milestone's
/// oracle runs (specs/planned/memory-access/fast-path.md, "Tests that decide done").
pub(crate) fn run_on<M: TestMachine>(
    name: &str,
    (measured, stored): (u64, [u64; 3]),
    translator: std::io::Result<Translator<Armv8m, M>>,
) -> Run {
    let elf =
        std::fs::read(elf_dir().join(format!("{name}.elf"))).expect("the benchmark ELF exists");
    let (mut core, image) =
        machine_on::<M>(&elf, translator).expect("the benchmark ELF builds a machine");
    let end = Instant::from_ps(2 * measured * PS_PER_CYCLE);
    let start = halt_at(&mut core, end, 1, name);
    core.resume(core.state().pc + 2)
        .expect("the core resumes past BKPT #1");
    let stop = halt_at(&mut core, end, 2, name);
    core.resume(core.state().pc + 2)
        .expect("the core resumes past BKPT #2");
    let last = halt_at(&mut core, end, 0, name);
    let base = image
        .symbol("bench_out")
        .expect("the image has the symbol bench_out");
    let out = output::<M>(
        &core,
        base,
        image
            .symbol("bench_out_len")
            .expect("the image has the symbol bench_out_len"),
    );
    let between_triggers = stop - start;
    println!("{name}: {between_triggers} cycles between the triggers, {last} in all");
    assert_eq!(
        core.state().r[0],
        1,
        "{name}: r0, its verdict; its output:\n{out}"
    );
    assert_eq!(
        [start, stop, last],
        stored,
        "{name}: the cycles at the triggers and the end, and the stored ones"
    );
    Run {
        out,
        between_triggers,
    }
}

/// The expected output lines of the membench benchmark `name`, in order.
pub(crate) fn membench_lines(name: &str) -> Vec<&'static str> {
    MEMBENCH_EXPECTED
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once(' '))
        .filter(|(benchmark, _)| *benchmark == name)
        .map(|(_, line)| line)
        .collect()
}
