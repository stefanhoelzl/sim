//! `svd2regs <device.svd> <block.overrides.toml> <out.rs>`: generates one register module (see `sim_svd`).
#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match sim_svd::run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("svd2regs: {e}");
            ExitCode::FAILURE
        }
    }
}
