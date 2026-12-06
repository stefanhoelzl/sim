//! The runner of `./x bench` and of the gate's speed check on the bench machine: `bench-machine-profile <ELF> <MAP>`
//! (`examples/shared/profile.rs`), for the benchmarks of the parts `tools/bench/build.py` puts
//! on the bench machine.

use std::process::ExitCode;

use sim_model_bench::BenchMachine;

#[path = "shared/halt.rs"]
mod halt;
#[path = "shared/profile.rs"]
mod profile;
#[path = "shared/results.rs"]
mod results;

fn main() -> ExitCode {
    profile::main::<BenchMachine>("bench-machine-profile")
}
