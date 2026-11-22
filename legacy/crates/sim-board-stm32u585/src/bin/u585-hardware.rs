//! `u585-hardware`: prints every part of the U585 assemblies' machines with its model and its register windows
//! ([`sim_board_stm32u585::listing`]) for `tools/docs/gen.py hardware`, which generates
//! docs/reference/supported-hardware.md from it. It is built and shipped with the product binaries of this crate
//! (Cargo has no test-only binaries), but it is meant for `./x docs-gen` only, not for users; it takes no arguments.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use sim_board_stm32u585::listing;

fn main() -> ExitCode {
    let arguments = std::env::args().skip(1).len();
    match listing::hardware(arguments, listing::assemblies, &mut std::io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("u585-hardware: {e}");
            ExitCode::from(e.status())
        }
    }
}
