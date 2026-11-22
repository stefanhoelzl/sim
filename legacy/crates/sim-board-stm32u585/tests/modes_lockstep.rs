//! Lockstep (specs/architecture/execution.md "Lockstep", "Guarantees"): a firmware subset runs the same in lockstep (one worker,
//! virtual latency 0, 1 and 1024 guest cycles) as with compile-first. What is compared is what `modes.rs` and
//! `modes_background.rs` compare (exits, time, cycles, machine counters, semihosting output, registers, SRAM, blocks
//! entered and helper calls). Lockstep also makes the tier-dependent counters repeatable: the same run twice gives
//! the same translations, interpreted executions and flushes.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::num::{NonZeroU16, NonZeroU32};

use sim_board_stm32u585::Bench;
use sim_machine::{Compiler, EngineConfig, Execution, Lockstep, Warmup};
use sim_profile::{Counter, RunCounts};

mod modes_common;
use modes_common::{Observed, SUBSET as FIRMWARE, observe as observe_with};

/// The virtual worker's latencies under test, in guest cycles.
const LATENCIES: [u32; 3] = [0, 1, 1024];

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

/// Runs `elf` on the bench board with `tiering`; what was observed and the engine's counters.
fn observe(elf: &[u8], tiering: EngineConfig) -> (Observed, RunCounts) {
    let (observed, stats, _) = observe_with::<Bench>(elf, tiering);
    (observed, stats)
}

#[test]
fn every_firmware_runs_the_same_in_lockstep_as_compile_first() {
    for (name, elf) in FIRMWARE {
        let (reference, _) = observe(elf, EngineConfig::compile_first());
        assert!(reference.cpu_cycles > 0, "{name} ran");
        for latency in LATENCIES {
            let tiering = production_with(1, 1, Some(latency));
            let (observed, _) = observe(elf, tiering);
            assert_eq!(
                observed, reference,
                "{name}: lockstep, latency {latency} vs compile-first"
            );
        }
    }
}

/// What the engine counts per tier (translations, interpreted executions, flushes, ...) does not depend on the
/// worker's speed in lockstep: the same run gives the same counters.
#[test]
fn lockstep_makes_the_tier_dependent_counters_repeatable() {
    for (name, elf) in FIRMWARE {
        let (_, interpreted_only) = observe(elf, EngineConfig::interpret_only());
        for latency in LATENCIES {
            let tiering = production_with(1, 1, Some(latency));
            let (first, stats) = observe(elf, tiering);
            let (again, stats_again) = observe(elf, tiering);
            assert_eq!(first, again, "{name}, latency {latency}");
            assert_eq!(stats, stats_again, "{name}, latency {latency}");
            // With a short latency blocks were installed (fewer executions were interpreted than without
            // compilation); a long one may outlast a short firmware.
            let ceiling = interpreted_only[Counter::Interpreted];
            assert!(
                0 < stats[Counter::Interpreted] && stats[Counter::Interpreted] <= ceiling,
                "{name}, latency {latency}: {} of {ceiling} interpreted",
                stats[Counter::Interpreted]
            );
            assert!(
                latency > 1 || stats[Counter::Interpreted] < ceiling,
                "{name}, latency {latency}: nothing installed"
            );
        }
    }
}
