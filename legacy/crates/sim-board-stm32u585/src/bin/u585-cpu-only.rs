//! `u585-cpu-only [--stats] [--regions=on|off] [--hclk=<n>MHz] <firmware.elf>`: runs firmware on the CPU-only STM32U585 machine until it exits
//! through semihosting (benchmark S1, tools/bench/README.md). See
//! [`sim_board_stm32u585::cli`] for output and exit status.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use sim_board_stm32u585::{CpuOnly, main_with};
use sim_machine::CountingAlloc;

/// Installed for `--profile`, which attributes heap allocations to profile frames (profiling.md "Heap allocations");
/// off otherwise, where it costs one relaxed load per allocation.
#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn main() -> ExitCode {
    main_with::<CpuOnly>()
}
