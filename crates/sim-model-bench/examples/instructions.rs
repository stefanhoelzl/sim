//! The guest instructions of a benchmark's window on the bench machine: `instructions <ELF>` runs to `BKPT #1`, then to
//! `BKPT #2`, and prints `cycles C idle I instructions N`: the guest cycles between the two triggers, those of them in
//! which the core executes no instruction, asleep or in an exception's entry or return, and the instructions.
//! `tools/bench/rates.py` writes the table of the bench board's rates from it (specs/architecture/bench-board.md, "The
//! guest's time"), N instructions per C - I cycles. The window runs one clock period at a time (`shared/count.rs`).

use std::process::ExitCode;

use sim::time::Instant;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::machine;

#[path = "shared/count.rs"]
mod count;
#[path = "shared/halt.rs"]
mod halt;

use count::{Count, count_to_stop};
use halt::{halted_at, resume_past};

/// The bound of the run to the start trigger: far beyond any benchmark; the caller's timeout ends a run that hangs.
const BOUND: Instant = Instant::from_ps(u64::MAX / 2);

/// The count of the window of the ELF file `path`.
fn window(path: &str) -> Result<Count, String> {
    let elf = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let (mut core, _) = machine::<BenchMachine>(&elf).map_err(|e| format!("{path}: {e}"))?;
    core.run_until(BOUND);
    let trigger = core.stop().filter(|_| halted_at(&core) == Some(1));
    let now = trigger
        .ok_or_else(|| format!("{path}: no stop at BKPT #1"))?
        .at;
    resume_past(&mut core)?;
    let count = count_to_stop(&mut core, now);
    if halted_at(&core) != Some(2) {
        return Err(format!("{path}: another stop than BKPT #2 in the window"));
    }
    Ok(count)
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let result = match (args.next(), args.next()) {
        (Some(path), None) => window(&path),
        _ => Err("usage: instructions <ELF>".to_string()),
    };
    match result {
        Ok(count) => {
            let (cycles, idle, instructions) = (count.cycles, count.idle, count.instructions);
            println!("cycles {cycles} idle {idle} instructions {instructions}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("instructions: {e}");
            ExitCode::FAILURE
        }
    }
}
