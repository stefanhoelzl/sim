//! The compute benchmarks on the CPU-only machine (specs/planned/cortex-m-core/benchmarks.md): `CoreMark` and the 19
//! kernels of Embench-IoT 1.0, built by `tools/bench/build.py` into the directory `SIM_BENCH` names, which `./x gate`
//! sets. The test class `bench`, in the release profile, outside coverage and outside `./x check`.
//!
//! Each test runs its ELF to the benchmark's start trigger (`BKPT #1`), its stop trigger (`BKPT #2`), and its end
//! (`BKPT #0`), resuming past each trigger as a debugger does, within twice the benchmark's measured cycles, on the
//! interpreter, which prints the cycles between the triggers, and on the translator, which gives the same output,
//! `r0`, cycles at each trigger and at the end, core state, and memory
//! (specs/planned/handler-tier/benchmark-instructions.md). The verdict is the benchmark's own: `r0` = 1, which the port
//! sets from Embench's `verify_benchmark`, and for `CoreMark` the lines of `bench/firmware/coremark-port/expected.txt`
//! in its output.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers: a missing file, symbol, or stop fails its test"
)]

use std::path::PathBuf;

use sim::Executor;
use sim::memory::{Align, Width};
use sim::time::Instant;
use sim_engine::Translator;
use sim_engine_interpreter::Interpreter;
use sim_isa_armv8m::{Armv8m, Armv8mSlot as S};
use sim_model_cortex_m::testing::cpu_only_on;
use sim_model_cortex_m::{CortexM, StopReason};

/// The picoseconds of a cycle at 160 MHz, the CPU-only machine's clock: 10^12 / (160 * 10^6) = 6 250, exact.
const PS_PER_CYCLE: u64 = 6_250;

/// `BKPT #imm8` [DDI0553 rB.z §C2.4.25 p.579]: 0xBE00 | imm8.
const BKPT: u32 = 0xBE00;

/// `CoreMark`'s expected lines, in output order; `#` lines are comments.
const COREMARK_EXPECTED: &str =
    include_str!("../../../../bench/firmware/coremark-port/expected.txt");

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

/// What a run on one executor leaves: its output, the cycles at each trigger and at the end, and the core.
struct Ended<E: Executor<Armv8m>> {
    out: String,
    cycles: [u64; 3],
    core: CortexM<E>,
}

/// Runs to the next stop within `end`, which must be a halt at `BKPT #imm`; returns its cycle count.
fn halt_at<E: Executor<Armv8m>>(core: &mut CortexM<E>, end: Instant, imm: u32, name: &str) -> u64 {
    core.run_until(end);
    let stop = core
        .stop()
        .unwrap_or_else(|| panic!("{name}: no stop within {end:?}, waiting for BKPT #{imm}"));
    let pc = core.state().pc();
    assert_eq!(
        stop.reason,
        StopReason::Halted,
        "{name}: stopped at {pc:#010x}, waiting for BKPT #{imm}"
    );
    let insn = core
        .address_space()
        .read(pc, Width::W16, Align::Natural)
        .unwrap();
    assert_eq!(
        insn,
        BKPT | imm,
        "{name}: halted at {pc:#010x}, waiting for BKPT #{imm}"
    );
    core.cycles().get()
}

/// Runs the benchmark `name` on `executor` to its end within twice `measured` cycles, through its two triggers.
fn run_on<E: Executor<Armv8m>>(name: &str, measured: u64, executor: E) -> Ended<E> {
    let elf = std::fs::read(elf_dir().join(format!("{name}.elf"))).unwrap();
    let (mut core, image) = cpu_only_on(&elf, executor).unwrap();
    let end = Instant::from_ps(2 * measured * PS_PER_CYCLE);
    let start = halt_at(&mut core, end, 1, name);
    core.resume(core.state().pc() + 2).unwrap();
    let stop = halt_at(&mut core, end, 2, name);
    core.resume(core.state().pc() + 2).unwrap();
    let last = halt_at(&mut core, end, 0, name);
    let base = image.symbol("bench_out").unwrap();
    let space = core.address_space();
    let len = space
        .read(
            image.symbol("bench_out_len").unwrap(),
            Width::W32,
            Align::Natural,
        )
        .unwrap();
    let bytes: Vec<u8> = (0..len)
        .map(|i| {
            let byte = space.read(base + i, Width::W8, Align::Natural).unwrap();
            u8::try_from(byte).unwrap()
        })
        .collect();
    Ended {
        out: String::from_utf8(bytes).unwrap(),
        cycles: [start, stop, last],
        core,
    }
}

/// Runs the benchmark `name` to its end within twice `measured` cycles, through its two triggers, on the
/// interpreter, and checks `r0` = 1; then on the translator, which gives the same output, the same cycles at each
/// trigger and at the end, and the same core state and memory.
fn run(name: &str, measured: u64) -> Run {
    let interpreted = run_on(name, measured, Interpreter::new());
    let [start, stop, last] = interpreted.cycles;
    let between_triggers = stop - start;
    println!("{name}: {between_triggers} cycles between the triggers, {last} in all");
    let (out, core) = (&interpreted.out, &interpreted.core);
    assert_eq!(
        core.state()[S::R0],
        1,
        "{name}: r0, its verdict; its output:\n{out}"
    );
    let translated = run_on(name, measured, Translator::new().unwrap());
    assert_eq!(&translated.out, out, "{name}: the translator's output");
    assert_eq!(
        translated.cycles, interpreted.cycles,
        "{name}: the translator's cycles at the triggers and the end"
    );
    let (ours, theirs) = (translated.core.state().words(), core.state().words());
    let first = (0..ours.len()).find(|&i| ours[i] != theirs[i]);
    assert_eq!(
        first.map(|i| (i, ours[i], theirs[i])),
        None,
        "{name}: the translator's first state word that differs, its value, and the interpreter's"
    );
    assert!(
        translated.core.address_space() == core.address_space(),
        "{name}: the translator's memory differs from the interpreter's"
    );
    Run {
        out: interpreted.out,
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
