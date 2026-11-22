//! `u585-full [--for=<n>us|ms|s] [--stats] [--gpio=<ports>] <firmware.elf>`: runs firmware on the full STM32U585 board (the L4
//! firmware runner, tools/gate/l4.py). See [`sim_board_stm32u585::cli`] for options, output and exit status.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use sim_board_stm32u585::{Full, main_with};
use sim_machine::CountingAlloc;

/// Installed for `--profile`, which attributes heap allocations to profile frames (profiling.md "Heap allocations");
/// off otherwise, where it costs one relaxed load per allocation.
#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn main() -> ExitCode {
    main_with::<Full>()
}
