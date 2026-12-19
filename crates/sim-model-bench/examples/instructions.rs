//! The guest instructions of a benchmark's window on the bench machine: `instructions <ELF>` runs to `BKPT #1`, then to
//! `BKPT #2`, and prints `cycles C instructions N`, the guest cycles and the instructions between the two triggers.
//! `tools/bench/rates.py` writes the table of `sigbench`'s rates from it (specs/architecture/bench-board.md, "The
//! guest's time").
//!
//! The window runs one instruction at a time. A run to one picosecond after the core's now executes the instruction
//! that starts at now and no other, since every instruction costs a cycle at least and a run leaves out the first one
//! that starts at its end or later. An instruction whose condition fails counts, as QEMU and Renode count it. An
//! exception's entry and return, and a sleeping core's time, are runs without an instruction, so a window that holds
//! one counts too many; `sigbench`'s hold none. Where each exception of a window is known and the core doesn't sleep,
//! as in `irqbench`'s poll and preempt kernels, two less per exception is the count.

use std::process::ExitCode;

use sim::time::Instant;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::machine;

#[path = "shared/halt.rs"]
mod halt;

use halt::{halted_at, resume_past};

/// The bound of the run to the start trigger: far beyond any benchmark; the caller's timeout ends a run that hangs.
const BOUND: Instant = Instant::from_ps(u64::MAX / 2);

/// The cycles and the instructions of the window of the ELF file `path`.
fn window(path: &str) -> Result<(u64, u64), String> {
    let elf = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let (mut core, _) = machine::<BenchMachine>(&elf).map_err(|e| format!("{path}: {e}"))?;
    core.run_until(BOUND);
    let trigger = core.stop().filter(|_| halted_at(&core) == Some(1));
    let mut now = trigger
        .ok_or_else(|| format!("{path}: no stop at BKPT #1"))?
        .at;
    let start = core.cycles().get();
    resume_past(&mut core)?;
    let mut instructions = 0;
    loop {
        now = core.run_until(Instant::from_ps(now.as_ps() + 1));
        if core.stop().is_some() {
            break;
        }
        instructions += 1;
    }
    if halted_at(&core) != Some(2) {
        return Err(format!("{path}: another stop than BKPT #2 in the window"));
    }
    Ok((core.cycles().get() - start, instructions))
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let result = match (args.next(), args.next()) {
        (Some(path), None) => window(&path),
        _ => Err("usage: instructions <ELF>".to_string()),
    };
    match result {
        Ok((cycles, instructions)) => {
            println!("cycles {cycles} instructions {instructions}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("instructions: {e}");
            ExitCode::FAILURE
        }
    }
}
