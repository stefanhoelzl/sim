//! Fixed-iteration runner for the speed check of the gate (tools/bench/README.md): runs one workload of
//! `benches/workloads` a given number of times, so that instruction counts under callgrind depend only on the
//! code, not on wall time (criterion picks its iteration counts by wall time).
//!
//! `perf_runner --list` prints `<group>/<name>\t<elements per iteration>` per workload;
//! `perf_runner --workload <group>/<name> --iters <n>` runs the set-up plus `n` iterations and prints the memory
//! figures of the run: `cache_blocks\t<n>\tcode_bytes\t<n>\theap_peak_bytes\t<n>` (the code
//! cache it ends with and the peak live heap bytes, 0 unless `SIM_COUNT_HEAP` is set; the
//! speed check runs it plain, not under valgrind, for them).
#![expect(
    clippy::unwrap_used,
    reason = "benchmark harness; a failed unwrap is a benchmark setup error"
)]

#[path = "../benches/workloads/mod.rs"]
mod workloads;

use std::process::ExitCode;

use workloads::{WORKLOADS, Workload};

/// The counting allocator, switched on by `SIM_COUNT_HEAP` ([`count_heap`]); off, it costs one relaxed load per
/// allocation.
#[global_allocator]
static ALLOC: sim_engine::CountingAlloc = sim_engine::CountingAlloc;

const USAGE: &str = "usage: perf_runner --list | --workload <group>/<name> --iters <n>";

fn id(w: &Workload) -> String {
    format!("{}/{}", w.group, w.name)
}

/// Counts the heap of this run when `SIM_COUNT_HEAP` is set, as a memory run does; the Ir runs under
/// callgrind leave it unset. The same function is in `machine_perf_runner.rs`.
fn count_heap() {
    if std::env::var_os("SIM_COUNT_HEAP").is_some() {
        sim_engine::set_counting(true);
    }
}

fn run(name: &str, iters: &str) -> Result<(), String> {
    count_heap();
    let w = WORKLOADS
        .iter()
        .find(|w| id(w) == name)
        .ok_or_else(|| format!("unknown workload {name}"))?;
    let iters: u64 = iters.parse().map_err(|e| format!("--iters {iters}: {e}"))?;
    let mut p = (w.setup)();
    for _ in 0..iters {
        p.iteration();
    }
    // Not part of the measurement: the memory figures of the run (A-memory-metrics; the speed check reports them).
    let size = p.jit.cache_size();
    println!(
        "cache_blocks\t{}\tcode_bytes\t{}\theap_peak_bytes\t{}",
        size.blocks,
        size.code_bytes,
        sim_engine::heap_peak()
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--list"] => {
            for w in WORKLOADS {
                println!("{}\t{}\t-", id(w), w.elements);
            }
            Ok(())
        }
        ["--workload", name, "--iters", iters] => run(name, iters),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("perf_runner: {e}");
            ExitCode::FAILURE
        }
    }
}
