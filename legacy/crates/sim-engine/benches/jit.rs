//! Micro-benchmarks with the toy ISA of the tests (workloads in `workloads/mod.rs`). Run:
//! `./x env cargo bench -p sim-engine --bench jit`.
//!
//! Criterion reports the throughput in elements (blocks, loads) per second; the per-load cost is the
//! difference between the loops with 32 and with 0 loads, divided by 32.
#![expect(
    clippy::unwrap_used,
    reason = "benchmark harness; a failed unwrap is a benchmark setup error"
)]

mod workloads;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use workloads::WORKLOADS;

fn jit(c: &mut Criterion) {
    for w in WORKLOADS {
        let mut g = c.benchmark_group(w.group);
        g.throughput(Throughput::Elements(w.elements));
        let mut p = (w.setup)();
        g.bench_function(w.name, |b| b.iter(|| p.iteration()));
        g.finish();
    }
}

criterion_group!(benches, jit);
criterion_main!(benches);
