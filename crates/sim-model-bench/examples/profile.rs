//! The runner of `./x bench` and of the translator's profile on the bench machine: `profile <ELF> <MAP>`
//! (`shared/profile.rs`).

use std::process::ExitCode;

#[path = "shared/halt.rs"]
mod halt;
#[path = "shared/profile.rs"]
mod profile;
#[path = "shared/results.rs"]
mod results;

fn main() -> ExitCode {
    profile::main("profile")
}
