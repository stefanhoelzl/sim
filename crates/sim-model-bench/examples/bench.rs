//! The runner of our simulator, sim, in `./x bench-reference` on the bench machine: `bench <ELF>`
//! (`shared/bench.rs`).

use std::process::ExitCode;

#[path = "shared/bench.rs"]
mod bench;
#[path = "shared/halt.rs"]
mod halt;
#[path = "shared/results.rs"]
mod results;

fn main() -> ExitCode {
    bench::main("bench")
}
