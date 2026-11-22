//! Background compilation settings (specs/architecture/execution.md "Concepts", "Guarantees"): a firmware subset runs the same
//! with the production tiering compiling on the main thread (no workers, threshold 1 and 3) and with a pool of
//! two workers as with compile-first. What is compared is what `modes.rs` compares (exits, time, cycles, machine
//! counters, semihosting output, registers, SRAM, blocks entered and helper calls); that file keeps the presets.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::num::{NonZeroU16, NonZeroU32};

use sim_board_stm32u585::Bench;
use sim_machine::{Compiler, EngineConfig, Execution, Lockstep, Warmup};

mod modes_common;
use modes_common::{Observed, SUBSET as FIRMWARE, observe as observe_with};

/// The settings under test: workers, threshold.
const SETTINGS: [(u16, u32); 3] = [(0, 1), (0, 3), (2, 1)];

/// The production mode with threshold `threshold` and `workers` compile threads (0: the main thread compiles),
/// in lockstep with a virtual worker of `latency` guest cycles per job if given (needs workers).
fn production_with(threshold: u32, workers: u16, latency: Option<u32>) -> EngineConfig {
    let compiler = match NonZeroU16::new(workers) {
        None => Compiler::MainThread,
        Some(count) => Compiler::Workers {
            count,
            lockstep: latency.map(|latency| Lockstep { latency }),
        },
    };
    EngineConfig::production().with_execution(Execution::Compile {
        warmup: Some(Warmup {
            threshold: NonZeroU32::new(threshold).unwrap(),
            compiler,
        }),
    })
}

/// Runs `elf` on the bench board with `tiering`.
fn observe(elf: &[u8], tiering: EngineConfig) -> Observed {
    observe_with::<Bench>(elf, tiering).0
}

#[test]
fn every_firmware_runs_the_same_with_every_background_setting() {
    for (name, elf) in FIRMWARE {
        let reference = observe(elf, EngineConfig::compile_first());
        assert!(reference.cpu_cycles > 0, "{name} ran");
        for (workers, k) in SETTINGS {
            let tiering = production_with(k, workers, None);
            assert_eq!(
                observe(elf, tiering),
                reference,
                "{name}: workers {workers}, threshold {k} vs compile-first"
            );
        }
    }
}
