//! The runner of our simulator, sim, in `./x bench-reference` (specs/planned/cortex-m-core/competitor-benchmark.md,
//! specs/planned/vectors-and-speed/bench-tools.md), generic over the test machine: `<runner> <ELF>` runs one benchmark
//! on its machine. It speaks the stop protocol of `tools/bench/core.py` in its working directory. At each halt it
//! writes one byte to the FIFO `stop` (`0`, `1`, or `2` for `BKPT #0` to `#2`, `f` for any other stop) and waits for
//! one byte on the FIFO `go`; it resumes past `BKPT #1` and `#2` with [`CortexM::resume`].
//! At the end (`0` or `f`) it has written the output buffer `bench_out` to `out.bin` and `r0` to `r0.bin` (4 bytes,
//! little-endian), and it prints `cycles N`: the guest cycles between the two triggers, the benchmark's guest time at
//! 160 MHz. Exit 0 after `BKPT #0`, else 1. Each machine's runner includes this file as its module `bench` and calls
//! its `main`: `bench` with the CPU-only machine, `sim-model-bench`'s `bench-machine` with the bench machine.

use std::fs::File;
use std::io::{Read, Write};
use std::process::ExitCode;

use sim::time::Instant;
use sim_model_cortex_m::CortexM;
use sim_model_cortex_m::testing::{TestMachine, machine};

use crate::halt::halted_at;
use crate::results::write_results;

/// The bound of the whole run: far beyond any benchmark; the harness's timeout ends a run that hangs.
const BOUND: Instant = Instant::from_ps(u64::MAX / 2);

/// The FIFOs of the stop protocol.
struct Harness {
    stop: File,
    go: File,
}

impl Harness {
    /// Tells the harness about the stop `byte` and waits for its go.
    fn stopped(&mut self, byte: u8) -> Result<(), String> {
        self.stop
            .write_all(&[byte])
            .map_err(|e| format!("stop: {e}"))?;
        let mut go = [0];
        self.go.read_exact(&mut go).map_err(|e| format!("go: {e}"))
    }
}

/// The stop byte of the core's stop: `0`, `1`, `2` at a halt on `BKPT #0` to `#2`, else `f`.
fn stop_byte<M: TestMachine>(core: &CortexM<M>) -> u8 {
    match halted_at(core) {
        Some(imm) if imm <= 2 => b"012"[imm as usize],
        _ => b'f',
    }
}

/// The run of the ELF file `path` on the machine `M`: Ok(true) after `BKPT #0`, Ok(false) after another stop.
fn bench<M: TestMachine>(path: &str) -> Result<bool, String> {
    let elf = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let (mut core, image) = machine::<M>(&elf).map_err(|e| format!("{path}: {e}"))?;
    let mut harness = Harness {
        stop: File::options()
            .write(true)
            .open("stop")
            .map_err(|e| format!("stop: {e}"))?,
        go: File::open("go").map_err(|e| format!("go: {e}"))?,
    };
    let (mut start, mut end) = (0, 0);
    loop {
        core.run_until(BOUND);
        let byte = stop_byte(&core);
        match byte {
            b'1' => start = core.cycles().get(),
            b'2' => end = core.cycles().get(),
            _ => {
                write_results::<M>(&core, &image)?;
                harness.stopped(byte)?;
                println!("cycles {}", end.saturating_sub(start));
                return Ok(byte == b'0');
            }
        }
        harness.stopped(byte)?;
        core.resume(core.state().pc + 2)
            .map_err(|e| e.to_string())?;
    }
}

/// The runner `name` on the machine `M`: its command line, its run, and its exit code.
pub(crate) fn main<M: TestMachine>(name: &str) -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [_, path] => bench::<M>(path),
        _ => Err(format!("usage: {name} <ELF>")),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{name}: {e}");
            ExitCode::FAILURE
        }
    }
}
