//! `bench-unicorn [--count-instructions] <firmware.elf>`: run benchmark firmware on Unicorn (tools/bench/README.md).
//! See [`oracle_unicorn::cli`] for output and exit status.
#![forbid(unsafe_code)]

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (code, out, err) = oracle_unicorn::cli(&args, |p| std::fs::read(p));
    let _ = std::io::stdout().write_all(&out);
    let _ = std::io::stderr().write_all(err.as_bytes());
    ExitCode::from(code)
}
