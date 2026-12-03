//! The runner of `./x bench` and of the translator's profile on the CPU-only machine: `profile <ELF> <MAP>`
//! (`shared/profile.rs`).

use std::process::ExitCode;

use sim_model_cortex_m::testing::CpuOnly;

#[path = "shared/halt.rs"]
mod halt;
#[path = "shared/profile.rs"]
mod profile;
#[path = "shared/results.rs"]
mod results;

fn main() -> ExitCode {
    profile::main::<CpuOnly>("profile")
}
