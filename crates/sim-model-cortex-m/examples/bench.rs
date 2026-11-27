//! The runner of our simulator, sim, in the competitor benchmark and the gate's speed check
//! (specs/planned/cortex-m-core/competitor-benchmark.md, bench-routine.md): `bench <ELF>`
//! runs one benchmark on the CPU-only machine, on the interpreter or, built with the feature `translator`, with
//! `--executor translator` (`bench [--executor interpreter|translator] <ELF>`) on the translator; without the
//! feature the binary the speed check measures holds no translator. It speaks the stop protocol of
//! `tools/bench/reference.py` in its working directory. At each halt it writes one byte to the FIFO `stop` (`0`, `1`,
//! or `2` for `BKPT #0` to `#2`, `f` for any other stop) and waits for one byte on the FIFO `go`; it resumes past
//! `BKPT #1` and `#2` with [`CortexM::resume`].
//! At the end (`0` or `f`) it has written the output buffer `bench_out` to `out.bin` and `r0` to `r0.bin` (4 bytes,
//! little-endian), and it prints `cycles N`: the guest cycles between the two triggers, the benchmark's guest time at
//! 160 MHz. Exit 0 after `BKPT #0`, else 1.

use std::fs::File;
use std::io::{Read, Write};
use std::process::ExitCode;

use sim::Executor;
use sim::elf::{ElfError, Image};
use sim::memory::{Align, Width};
use sim::time::Instant;
#[cfg(feature = "translator")]
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mSlot as S};
use sim_model_cortex_m::testing::cpu_only;
#[cfg(feature = "translator")]
use sim_model_cortex_m::testing::cpu_only_on;
use sim_model_cortex_m::{CortexM, StopReason};

/// `BKPT #imm8` [DDI0553 rB.z §C2.4.25 p.579]: 0xBE00 | imm8.
const BKPT: u32 = 0xBE00;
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
fn stop_byte<E: Executor<Armv8m>>(core: &CortexM<E>) -> u8 {
    let halted = core
        .stop()
        .is_some_and(|stop| stop.reason == StopReason::Halted);
    let insn = core
        .address_space()
        .read(core.state().pc(), Width::W16, Align::Natural);
    match insn {
        Ok(insn) if halted && insn & 0xFF00 == BKPT && insn & 0xFF <= 2 => {
            b"012"[(insn & 0xFF) as usize]
        }
        _ => b'f',
    }
}

/// Writes the output buffer to `out.bin` and `r0` to `r0.bin`.
fn write_results<E: Executor<Armv8m>>(core: &CortexM<E>, image: &Image) -> Result<(), String> {
    let (Some(base), Some(len_at)) = (image.symbol("bench_out"), image.symbol("bench_out_len"))
    else {
        return Err("no symbol bench_out or bench_out_len".to_owned());
    };
    let space = core.address_space();
    let read = |addr, width| {
        space
            .read(addr, width, Align::Natural)
            .map_err(|e| format!("{addr:#010x}: {e:?}"))
    };
    let len = read(len_at, Width::W32)?;
    let out = (0..len)
        .map(|i| read(base + i, Width::W8).map(|b| b.to_le_bytes()[0]))
        .collect::<Result<Vec<u8>, String>>()?;
    std::fs::write("out.bin", out).map_err(|e| format!("out.bin: {e}"))?;
    std::fs::write("r0.bin", core.state()[S::R0].to_le_bytes()).map_err(|e| format!("r0.bin: {e}"))
}

/// The machine of an ELF file and its image, on one executor.
type Load<E> = Result<(CortexM<E>, Image), ElfError>;

/// The run of the ELF file `path` on the machine `load` makes of it: Ok(true) after `BKPT #0`, Ok(false) after
/// another stop. The interpreter's machine is the library's `cpu_only`, so that the speed check measures the code of
/// before.
fn bench<E: Executor<Armv8m>>(
    path: &str,
    load: impl FnOnce(&[u8]) -> Load<E>,
) -> Result<bool, String> {
    let elf = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let (mut core, image) = load(&elf).map_err(|e| format!("{path}: {e}"))?;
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
                write_results(&core, &image)?;
                harness.stopped(byte)?;
                println!("cycles {}", end.saturating_sub(start));
                return Ok(byte == b'0');
            }
        }
        harness.stopped(byte)?;
        core.resume(core.state().pc() + 2)
            .map_err(|e| e.to_string())?;
    }
}

/// The command line.
const USAGE: &str = "usage: bench [--executor interpreter|translator] <ELF>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [_, path] | [_, "--executor", "interpreter", path] => bench(path, cpu_only),
        #[cfg(feature = "translator")]
        [_, "--executor", "translator", path] => Translator::new()
            .map_err(|e| format!("translator: {e}"))
            .and_then(|translator| bench(path, |elf| cpu_only_on(elf, translator))),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("bench: {e}");
            ExitCode::FAILURE
        }
    }
}
