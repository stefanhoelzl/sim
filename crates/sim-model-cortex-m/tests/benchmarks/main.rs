//! The benchmarks on the CPU-only machine (specs/planned/cortex-m-core/benchmarks.md): `CoreMark`, the 19 kernels of
//! Embench-IoT 1.0, membench's data parts, 16 kernels and 2 mixes (specs/planned/memory-access/membench-data.md), and
//! membench-code, the system part linked to RAM (specs/planned/memory-access/code-in-ram.md); and the test firmware of
//! code in RAM (`code_in_ram.rs`); all built by `tools/bench/build.py` into the directory `SIM_BENCH` names, which
//! `./x gate` sets. The test class `bench`, in the release profile, outside coverage and outside `./x check`. The
//! harness, `harness.rs`, is shared with `sim-model-bench`'s benchmark tests on the bench machine.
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
mod harness;

use sim_model_cortex_m::testing::CpuOnly;

use harness::{Run, membench_lines};

/// `CoreMark`'s expected lines, in output order; `#` lines are comments.
const COREMARK_EXPECTED: &str =
    include_str!("../../../../bench/firmware/coremark-port/expected.txt");

/// Runs the benchmark `name` on the CPU-only machine through the harness, with its stored cycles.
fn run(name: &str, measured: u64) -> Run {
    harness::run::<CpuOnly>(name, measured, cycles::stored(name))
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
    embench_aha_mont64: "embench-aha-mont64", 3_971_444;
    embench_crc32: "embench-crc32", 4_737_411;
    embench_cubic: "embench-cubic", 5_266_872;
    embench_edn: "embench-edn", 4_838_986;
    embench_huffbench: "embench-huffbench", 4_668_445;
    embench_matmult_int: "embench-matmult-int", 5_940_147;
    embench_minver: "embench-minver", 4_606_120;
    embench_nbody: "embench-nbody", 6_316_184;
    embench_nettle_aes: "embench-nettle-aes", 4_120_131;
    embench_nettle_sha256: "embench-nettle-sha256", 3_709_505;
    embench_nsichneu: "embench-nsichneu", 4_633_231;
    embench_picojpeg: "embench-picojpeg", 5_640_205;
    embench_qrduino: "embench-qrduino", 4_896_586;
    embench_sglib_combined: "embench-sglib-combined", 4_147_918;
    embench_slre: "embench-slre", 3_682_866;
    embench_st: "embench-st", 4_417_744;
    embench_statemate: "embench-statemate", 3_177_682;
    embench_ud: "embench-ud", 4_580_210;
    embench_wikisort: "embench-wikisort", 5_347_001;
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
