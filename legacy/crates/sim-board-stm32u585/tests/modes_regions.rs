//! Loop regions (specs/architecture/execution.md "Loop regions", step 3d): a firmware subset runs the same with
//! `EngineConfig::regions` on as with it off, in lockstep (one worker, virtual latency 15 and 5120 guest cycles) and
//! with the free-running worker. What is compared is what `modes_lockstep.rs` compares (exits, time, cycles,
//! machine counters, semihosting output, registers, SRAM, blocks entered and helper calls). In lockstep the
//! regions form the same in every run, and some firmware compiles one (the code cache grows).
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::num::{NonZeroU16, NonZeroU32};

use sim_board_stm32u585::Bench;
use sim_machine::{Compiler, EngineConfig, Execution, Lockstep, Warmup};

mod modes_common;
use modes_common::{Observed, SUBSET as FIRMWARE, observe as observe_with};

/// The virtual worker's latencies under test, in guest cycles: 15 (about 3 dispatches) interprets a loop header up
/// to its region threshold; 5120 is the speed check's.
const LATENCIES: [u32; 2] = [15, 5120];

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

/// Runs `elf` on the bench board with `tiering` and regions on or off; what was observed and the host bytes of
/// the code cache.
fn observe(elf: &[u8], tiering: EngineConfig, regions: bool) -> (Observed, usize) {
    let jit = tiering.with_regions(regions);
    let (observed, _, code_bytes) = observe_with::<Bench>(elf, jit);
    (observed, code_bytes)
}

#[test]
fn every_firmware_runs_the_same_with_regions_on_as_off() {
    let mut compiled = Vec::new();
    for (name, elf) in FIRMWARE {
        for latency in LATENCIES {
            let tiering = production_with(1, 1, Some(latency));
            let (off, off_bytes) = observe(elf, tiering, false);
            assert!(off.cpu_cycles > 0, "{name} ran");
            let (on, on_bytes) = observe(elf, tiering, true);
            assert_eq!(on, off, "{name}: lockstep, latency {latency}");
            if on_bytes > off_bytes {
                compiled.push((name, latency));
            }
        }
        let (off, _) = observe(elf, EngineConfig::production(), false);
        let (on, _) = observe(elf, EngineConfig::production(), true);
        assert_eq!(on, off, "{name}: free-running worker");
    }
    assert!(
        compiled.iter().any(|&(_, latency)| latency == LATENCIES[0]),
        "a region was compiled: {compiled:?}"
    );
}
