//! The runner of our simulator, sim, in `./x bench-reference` on the bench machine: `bench-machine <ELF>`
//! (`examples/shared/bench.rs`), for the benchmarks of the parts `tools/bench/build.py` puts on
//! the bench machine.

use std::process::ExitCode;

use sim_model_bench::BenchMachine;

#[path = "shared/bench.rs"]
mod bench;
#[path = "shared/halt.rs"]
mod halt;
#[path = "shared/results.rs"]
mod results;

fn main() -> ExitCode {
    bench::main::<BenchMachine>("bench-machine")
}
