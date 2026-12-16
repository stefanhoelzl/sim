//! `CoreMark` on bench machines whose core clocks are 48 MHz and 120 MHz (`sim::time`'s module doc;
//! specs/architecture/signals.md, "The core's clock"), built by `machine_with_clock`: the cycles at its triggers and at
//! its end are the stored ones of 160 MHz (`cycles.rs`), since a cycle's cost doesn't depend on the clock; its output
//! holds the lines of `bench/firmware/coremark-port/expected.txt` in order and no other line with "ERROR"; `r0` is 1;
//! and each halt's `Stop::at` is the edge of its cycles, from an exact reference of the test's own.

use sim::time::{Freq, Instant};
use sim_engine::Translator;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::machine_with_clock;

use crate::harness::{elf_dir, halt_at, output};
use crate::{COREMARK_EXPECTED, cycles};

/// Picoseconds per second.
const TICKS: u128 = 1_000_000_000_000;

/// The instant of cycle `cycle` at `hz` from 0, exactly: `cycle × 10^12 / hz` rounded up to a picosecond.
fn edge_of(hz: u64, cycle: u64) -> Instant {
    let ps = (u128::from(cycle) * TICKS).div_ceil(u128::from(hz));
    Instant::from_ps(u64::try_from(ps).expect("an instant of the line"))
}

/// `CoreMark` at `hz`: run to `BKPT #1`, `BKPT #2`, and `BKPT #0` within twice its stored cycles, resuming past each
/// trigger; the cycles and the instant of each halt, the verdict, and the output lines.
fn coremark_at(hz: u64) {
    let elf = std::fs::read(elf_dir().join("coremark.elf")).expect("the benchmark ELF exists");
    let clock = Freq::from_hz(hz).expect("hz is a frequency");
    let (mut core, image) = machine_with_clock::<BenchMachine>(&elf, Translator::new(), clock)
        .expect("the benchmark ELF builds a machine");
    let stored = cycles::stored("coremark");
    let end = edge_of(hz, 2 * stored[2]);
    let mut halts = [0; 3];
    for (k, imm) in [1, 2, 0].into_iter().enumerate() {
        halts[k] = halt_at(&mut core, end, imm, "coremark");
        let stop = core.stop().expect("the core halted");
        assert_eq!(
            stop.at,
            edge_of(hz, halts[k]),
            "{hz} Hz: the instant of BKPT #{imm}"
        );
        if imm != 0 {
            core.resume(core.state().pc + 2)
                .expect("the core resumes past its trigger");
        }
    }
    assert_eq!(
        halts, stored,
        "{hz} Hz: the cycles at the triggers and the end"
    );
    let symbol = |name| {
        image
            .symbol(name)
            .expect("the image has the output's symbols")
    };
    let out = output::<BenchMachine>(&core, symbol("bench_out"), symbol("bench_out_len"));
    assert_eq!(
        core.state().r[0],
        1,
        "{hz} Hz: r0, its verdict; its output:\n{out}"
    );
    let expected: Vec<&str> = COREMARK_EXPECTED
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    let mut lines = out.lines();
    for line in &expected {
        assert!(
            lines.any(|got| got == *line),
            "{hz} Hz: no line {line:?} in order; its output:\n{out}"
        );
    }
    let errors: Vec<&str> = out.lines().filter(|line| line.contains("ERROR")).collect();
    let expected_errors: Vec<&str> = expected
        .iter()
        .copied()
        .filter(|line| line.contains("ERROR"))
        .collect();
    assert_eq!(errors, expected_errors, "{hz} Hz: its output:\n{out}");
}

#[test]
fn coremark_at_48_mhz() {
    coremark_at(48_000_000);
}

#[test]
fn coremark_at_120_mhz() {
    coremark_at(120_000_000);
}
