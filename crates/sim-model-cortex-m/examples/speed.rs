//! The speed check's runner (specs/planned/cortex-m-core/benchmarks.md): `speed <ELF>` runs one benchmark on the
//! CPU-only machine to its start trigger (`BKPT #1`), resumes past it, runs a warm-up of `WARM_UP` guest cycles, then
//! a window of `WINDOW` guest cycles inside the function `window`, which callgrind alone counts
//! (`--collect-atstart=no --toggle-collect=*speed::window*`, tools/gate/speed.py). The window lies between the
//! benchmark's triggers: a stop before the warm-up's end or inside the window fails, exit 1.

use std::process::ExitCode;

use sim::memory::{Align, Width};
use sim::time::Instant;
use sim_engine_interpreter::Interpreter;
use sim_isa_armv8m::Armv8m;
use sim_model_cortex_m::testing::cpu_only;
use sim_model_cortex_m::{CortexM, StopReason};

/// The picoseconds of a cycle at 160 MHz, the CPU-only machine's clock.
const PS_PER_CYCLE: u64 = 6_250;
/// The guest cycles after the start trigger that the window skips: the translations of the benchmark's loop.
const WARM_UP: u64 = 500_000;
/// The guest cycles callgrind counts; warm-up and window fit between the triggers of every benchmark the speed check
/// runs (3.1 M cycles at least, its test prints them).
const WINDOW: u64 = 2_000_000;
/// The bound on the run to the start trigger.
const START_BOUND: u64 = 10_000_000;
/// `BKPT #1`, the start trigger [DDI0553 rB.z §C2.4.25 p.579].
const BKPT_1: u32 = 0xBE01;

type Core = CortexM<Interpreter<Armv8m>>;

/// The instant of the edge of cycle `n`.
const fn at(n: u64) -> Instant {
    Instant::from_ps(n * PS_PER_CYCLE)
}

/// The measured run: the core runs to `end`; callgrind counts this function and what it calls.
#[inline(never)]
fn window(core: &mut Core, end: Instant) {
    core.run_until(end);
}

/// An error if the core stopped during `what`.
fn running(core: &Core, what: &str) -> Result<(), String> {
    core.stop().map_or(Ok(()), |stop| {
        Err(format!("{what}: the core stopped: {stop:?}"))
    })
}

/// The run of the ELF file `path`.
fn speed(path: &str) -> Result<(), String> {
    let elf = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let (mut core, _) = cpu_only(&elf).map_err(|e| format!("{path}: {e}"))?;
    core.run_until(at(START_BOUND));
    let pc = core.state().pc();
    let halted = core
        .stop()
        .is_some_and(|stop| stop.reason == StopReason::Halted);
    let bkpt_1 = core.address_space().read(pc, Width::W16, Align::Natural);
    if !halted || bkpt_1 != Ok(BKPT_1) {
        return Err(format!(
            "no BKPT #1 within {START_BOUND} cycles: {:?} at {pc:#010x}",
            core.stop()
        ));
    }
    core.resume(pc + 2).map_err(|e| e.to_string())?;
    let start = core.cycles().get();
    core.run_until(at(start + WARM_UP));
    running(&core, "the warm-up")?;
    window(&mut core, at(start + WARM_UP + WINDOW));
    running(&core, "the window")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.as_slice() {
        [_, path] => speed(path),
        _ => Err("usage: speed <ELF>".to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("speed: {e}");
            ExitCode::FAILURE
        }
    }
}
