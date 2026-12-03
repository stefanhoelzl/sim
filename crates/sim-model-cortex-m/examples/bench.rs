//! The runner of our simulator, sim, in `./x bench-reference` on the CPU-only machine: `bench <ELF>`
//! (`shared/bench.rs`).

use std::process::ExitCode;

use sim_model_cortex_m::testing::CpuOnly;

#[path = "shared/bench.rs"]
mod bench;
#[path = "shared/halt.rs"]
mod halt;
#[path = "shared/results.rs"]
mod results;

fn main() -> ExitCode {
    bench::main::<CpuOnly>("bench")
}
