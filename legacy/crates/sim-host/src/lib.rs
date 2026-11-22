//! Host platform ports (specs/architecture/crates.md, layer 0): everything the simulator asks of the machine it runs on,
//! each behind a small function over one mature crate, so no platform code (and no `unsafe`) is written here.
//!
//! None of it reaches simulated state or a deterministic output: the cycle counter feeds the profiler's wall-clock
//! columns, the CPU name feeds performance reports (profiling.md "Frames and the host clock").
#![forbid(unsafe_code)]

mod cpu;
mod ticks;

pub use cpu::cpu_name;
pub use ticks::host_ticks;
