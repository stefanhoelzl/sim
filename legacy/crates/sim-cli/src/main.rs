//! `sim profile show <file> [--view <view>]`: see [`sim_cli::sim`].
#![forbid(unsafe_code)]

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = sim_cli::sim(&args, &|p| std::fs::read(p));
    // Nothing is left to report a failed write of the output to.
    let _ = std::io::stdout().write_all(out.stdout.as_bytes());
    let _ = std::io::stderr().write_all(out.stderr.as_bytes());
    ExitCode::from(out.code)
}
