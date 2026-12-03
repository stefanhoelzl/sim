//! The benchmarks on the CPU-only machine (specs/planned/cortex-m-core/benchmarks.md): `CoreMark`, the 19 kernels of
//! Embench-IoT 1.0, membench's data parts, 16 kernels and 2 mixes (specs/planned/memory-access/membench-data.md), and
//! membench-code, the system part linked to RAM (specs/planned/memory-access/code-in-ram.md); and the test firmware of
//! code in RAM (`code_in_ram.rs`); all built by `tools/bench/build.py` into the directory `SIM_BENCH` names, which
//! `./x gate` sets. The test class `bench`, in the release profile, outside coverage and outside `./x check`.
//!
//! Each test runs its ELF to the benchmark's start trigger (`BKPT #1`), its stop trigger (`BKPT #2`), and its end
//! (`BKPT #0`), resuming past each trigger as a debugger does, within twice the benchmark's measured cycles, and
//! prints the cycles between the triggers; the cycles at each trigger and at the end are the stored ones (`cycles.rs`,
//! specs/planned/handler-tier/switch.md). The verdict is the benchmark's own: `r0` = 1, which the port sets from
//! Embench's `verify_benchmark` and membench's kernels' own checks, for `CoreMark` the lines of
//! `bench/firmware/coremark-port/expected.txt` in its output, and for a membench benchmark its output, exactly the
//! lines of `bench/firmware/membench/expected.txt`.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers: a missing file, symbol, or stop fails its test"
)]

mod code_in_ram;
mod cycles;

use std::path::PathBuf;

use sim::memory::Width;
use sim::time::Instant;

use sim_model_cortex_m::testing::{CpuOnly, SRAM, cpu_only};
use sim_model_cortex_m::{CortexM, StopReason};

/// The picoseconds of a cycle at 160 MHz, the CPU-only machine's clock: 10^12 / (160 * 10^6) = 6 250, exact.
const PS_PER_CYCLE: u64 = 6_250;

/// `BKPT #imm8` [DDI0553 rB.z §C2.4.25 p.579]: 0xBE00 | imm8.
const BKPT: u32 = 0xBE00;

/// `CoreMark`'s expected lines, in output order; `#` lines are comments.
const COREMARK_EXPECTED: &str =
    include_str!("../../../../bench/firmware/coremark-port/expected.txt");

/// membench's expected lines: `<benchmark> <line>` per line of its output, in output order; `#` lines are comments.
const MEMBENCH_EXPECTED: &str = include_str!("../../../../bench/firmware/membench/expected.txt");

/// The directory of the benchmark ELFs, `SIM_BENCH`.
fn elf_dir() -> PathBuf {
    std::env::var_os("SIM_BENCH")
        .map(PathBuf::from)
        .expect("SIM_BENCH is unset: the benchmark tests run in ./x gate, which builds their ELFs")
}

/// A benchmark's run: its output and the cycles between its triggers.
struct Run {
    out: String,
    between_triggers: u64,
}

/// Runs to the next stop within `end`, which must be a halt at `BKPT #imm`; returns its cycle count.
fn halt_at(core: &mut CortexM, end: Instant, imm: u32, name: &str) -> u64 {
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
    let insn = core.soc().peek(pc, Width::W16).unwrap();
    assert_eq!(
        insn,
        BKPT | imm,
        "{name}: halted at {pc:#010x}, waiting for BKPT #{imm}"
    );
    core.cycles().get()
}

/// The output buffer `bench_out` of the image's symbols `base` and `len_at`, read from the SRAM's bytes: no access, no
/// time.
fn output(core: &CortexM, base: u32, len_at: u32) -> String {
    let sram = core.soc().state::<CpuOnly>().unwrap().sram.bytes();
    let at = |addr: u32| (addr - SRAM) as usize;
    let len = u32::from_le_bytes(sram[at(len_at)..at(len_at) + 4].try_into().unwrap());
    let bytes = sram[at(base)..at(base) + len as usize].to_vec();
    String::from_utf8(bytes).unwrap()
}

/// Runs the benchmark `name` to its end within twice `measured` cycles, through its two triggers; checks `r0` = 1
/// and the stored cycles at each trigger and at the end.
fn run(name: &str, measured: u64) -> Run {
    let elf = std::fs::read(elf_dir().join(format!("{name}.elf"))).unwrap();
    let (mut core, image) = cpu_only(&elf).unwrap();
    let end = Instant::from_ps(2 * measured * PS_PER_CYCLE);
    let start = halt_at(&mut core, end, 1, name);
    core.resume(core.state().pc + 2).unwrap();
    let stop = halt_at(&mut core, end, 2, name);
    core.resume(core.state().pc + 2).unwrap();
    let last = halt_at(&mut core, end, 0, name);
    let base = image.symbol("bench_out").unwrap();
    let out = output(&core, base, image.symbol("bench_out_len").unwrap());
    let between_triggers = stop - start;
    println!("{name}: {between_triggers} cycles between the triggers, {last} in all");
    assert_eq!(
        core.state().r[0],
        1,
        "{name}: r0, its verdict; its output:\n{out}"
    );
    assert_eq!(
        [start, stop, last],
        cycles::stored(name),
        "{name}: the cycles at the triggers and the end, and the stored ones"
    );
    Run {
        out,
        between_triggers,
    }
}

/// `CoreMark` (`TOTAL_DATA_SIZE` 2000, the 2K validation run, 10 iterations): its output holds the expected lines in
/// order, and no other line with "ERROR".
#[test]
fn coremark() {
    // Its measured cycles in all (2026-11-25).
    let run = run("coremark", 4_394_319);
    let expected: Vec<&str> = COREMARK_EXPECTED
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    let mut lines = run.out.lines();
    for line in &expected {
        assert!(
            lines.any(|out| out == *line),
            "coremark: no line {line:?} in order; its output:\n{}",
            run.out
        );
    }
    let errors: Vec<&str> = run
        .out
        .lines()
        .filter(|line| line.contains("ERROR"))
        .collect();
    let expected_errors: Vec<&str> = expected
        .iter()
        .copied()
        .filter(|line| line.contains("ERROR"))
        .collect();
    assert_eq!(
        errors, expected_errors,
        "coremark: its output:\n{}",
        run.out
    );
    assert!(run.between_triggers > 0);
}

/// One test per Embench-IoT 1.0 kernel (`CPU_MHZ` 1): `verify_benchmark` decides `r0`.
macro_rules! embench {
    ($($test:ident: $name:literal, $measured:literal;)*) => {$(
        #[test]
        fn $test() {
            assert!(run($name, $measured).between_triggers > 0);
        }
    )*};
}

// Each kernel's measured cycles in all (2026-11-25).
embench! {
    aha_mont64: "aha-mont64", 3_971_444;
    crc32: "crc32", 4_737_411;
    cubic: "cubic", 5_266_872;
    edn: "edn", 4_838_986;
    huffbench: "huffbench", 4_668_445;
    matmult_int: "matmult-int", 5_940_147;
    minver: "minver", 4_606_120;
    nbody: "nbody", 6_316_184;
    nettle_aes: "nettle-aes", 4_120_131;
    nettle_sha256: "nettle-sha256", 3_709_505;
    nsichneu: "nsichneu", 4_633_231;
    picojpeg: "picojpeg", 5_640_205;
    qrduino: "qrduino", 4_896_586;
    sglib_combined: "sglib-combined", 4_147_918;
    slre: "slre", 3_682_866;
    st: "st", 4_417_744;
    statemate: "statemate", 3_177_682;
    ud: "ud", 4_580_210;
    wikisort: "wikisort", 5_347_001;
}

/// The expected output lines of the membench benchmark `name`, in order.
fn membench_lines(name: &str) -> Vec<&'static str> {
    MEMBENCH_EXPECTED
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once(' '))
        .filter(|(benchmark, _)| *benchmark == name)
        .map(|(_, line)| line)
        .collect()
}

/// One test per membench benchmark (`MEMBENCH_SCALE` 1): the kernels' own checks decide `r0`, and its output is
/// exactly its lines of `expected.txt`. The bound is twice its stored cycles at the end.
macro_rules! membench {
    ($($test:ident: $name:literal;)*) => {$(
        #[test]
        fn $test() {
            let run = run($name, cycles::stored($name)[2]);
            let expected = membench_lines($name);
            assert!(!expected.is_empty(), "{}: no lines in expected.txt", $name);
            assert_eq!(
                run.out.lines().collect::<Vec<_>>(),
                expected,
                "{}: its checksum lines",
                $name
            );
            assert!(run.between_triggers > 0);
        }
    )*};
}

membench! {
    membench_system_queue: "membench-system-queue";
    membench_system_stream: "membench-system-stream";
    membench_system_lists: "membench-system-lists";
    membench_system_alloc: "membench-system-alloc";
    membench_system_packets: "membench-system-packets";
    membench_system_calls: "membench-system-calls";
    membench_system_copies: "membench-system-copies";
    membench_system_interpreter: "membench-system-interpreter";
    membench_arrays_dot: "membench-arrays-dot";
    membench_arrays_biquad: "membench-arrays-biquad";
    membench_arrays_fft: "membench-arrays-fft";
    membench_arrays_strided: "membench-arrays-strided";
    membench_arrays_cipher: "membench-arrays-cipher";
    membench_arrays_hash: "membench-arrays-hash";
    membench_arrays_bignum: "membench-arrays-bignum";
    membench_arrays_pixels: "membench-arrays-pixels";
    membench_system: "membench-system";
    membench_arrays: "membench-arrays";
    membench_code_queue: "membench-code-queue";
    membench_code_stream: "membench-code-stream";
    membench_code_lists: "membench-code-lists";
    membench_code_alloc: "membench-code-alloc";
    membench_code_packets: "membench-code-packets";
    membench_code_calls: "membench-code-calls";
    membench_code_copies: "membench-code-copies";
    membench_code_interpreter: "membench-code-interpreter";
    membench_code: "membench-code";
}
