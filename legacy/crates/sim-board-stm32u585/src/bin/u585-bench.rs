//! `u585-bench [--stats] [--regions=on|off] <firmware.elf>`: runs firmware on the STM32U585 machine with the peripherals of the
//! benchmark firmware (RCC, GPIOA, USART1) until it exits through semihosting (benchmark S2,
//! tools/bench/README.md). See [`sim_board_stm32u585::cli`] for output and exit status.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use sim_board_stm32u585::{Bench, main_with};
use sim_machine::CountingAlloc;

/// Installed for `--profile`, which attributes heap allocations to profile frames (profiling.md "Heap allocations");
/// off otherwise, where it costs one relaxed load per allocation.
#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn main() -> ExitCode {
    main_with::<Bench>()
}
