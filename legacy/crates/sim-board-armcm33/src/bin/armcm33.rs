//! `armcm33 [--stats] <firmware.elf>`: runs firmware built for the generic `ARMCM33` device (CMSIS `CoreValidation`)
//! until it exits through semihosting. See [`sim_board::cli`] for output and exit status.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use sim_board::main_with;
use sim_board_armcm33::Armcm33;
use sim_machine::CountingAlloc;

/// Installed for `--profile`, which attributes heap allocations to profile frames (profiling.md "Heap allocations").
#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn main() -> ExitCode {
    main_with::<Armcm33>()
}
