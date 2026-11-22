//! `load-elf <firmware.elf>...`: load ELF files with `sim-loader`, one JSON line per file (see
//! [`sim_harness::corpus::cli`]). Used by the full run's corpus check.
#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    match sim_harness::corpus::cli(&paths, &|p| std::fs::read(p), &mut std::io::stdout().lock()) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("load-elf: {e}");
            ExitCode::from(2)
        }
    }
}
