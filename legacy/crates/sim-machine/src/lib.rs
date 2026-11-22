#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
// The MIR inliner gives up on a caller whose static call graph holds more than `recursion_limit / 8` instances of
// one item (rustc `mir_callgraph_cyclic`), and then inlines none of this crate's functions into it. At the default
// 128, `System::cpu_access` and `System::generic_access` crossed that bound through the chains' code and lost the MIR
// inlining of their small helpers: p2_timebase callgrind, gate profile, +2.0 % host instructions (+16 per MMIO load in
// the load trampoline). 256 raises the bound to 32 and changes no behavior.
#![recursion_limit = "256"]

// Lets `#[derive(Composite)]` (which names `::sim_machine`) run in this crate's tests.
#[cfg(test)]
extern crate self as sim_machine;

mod builder;
mod cache;
mod cells;
mod core_bench;
mod cpu_clock;
mod cycles;
mod description;
mod error;
mod executor;
mod fault;
mod grants;
mod harness;
mod held;
mod host;
mod input_log;
mod interconnect;
mod machine;
#[cfg(test)]
mod old_names_tests;
mod path;
mod pins;
mod probe;
mod profiling;
mod recorder;
mod route;
mod system;
mod target;
#[cfg(test)]
mod test_clocks;
mod warnings;
mod watch;
mod wire;

#[doc(hidden)]
pub use builder::Handle;
pub use builder::{Memory, ProbeId};
#[doc(hidden)]
pub use core_bench::{BenchMemory, CoreBench, Logged};
pub use description::{BuildOptions, Component, HostPin, MemoryBlock, PinNet, TestPort};
pub use error::{BuildError, Exit, MachineError, PinError, SnapshotError};
pub use harness::{
    Accessed, Driven, DrivenPort, Harness, HarnessBuilder, On, Partner, Placeable, ReadPort,
    SameInstant,
};
pub use input_log::{HostCall, HostPinSet, InputLog, LoggedCall, ProbeRequest, ReplayError};
pub use interconnect::{
    Bus, BusInput, BusInputSource, BusMatrix, BusOutput, BusOutputTo, BusTarget,
};
pub use machine::{Machine, PartInfo, Profiler, Snapshot, StopHandle, WindowInfo};
pub use pins::{HostInput, PinChange, PinObserver, PinRecorder, PinTapId};
pub use recorder::Recorder;
#[doc(hidden)]
pub use sim_engine::ImageKind;
pub use sim_engine::{
    Allocs, CacheSize, CodeRange, Compiler, CountingAlloc, EngineConfig, EngineMemory, Execution,
    Lockstep, MapError, Warmup, heap_peak, set_counting,
};
pub use sim_machine_macro::Composite;
pub use system::Warned;
pub use warnings::TakenWarnings;
pub use watch::{Interest, Tap, TapHit, TapId};

/// What generated code and the framework's own tests name: the flattening of a description and the typed
/// registration of a composite's fields (`#[derive(Composite)]`).
#[doc(hidden)]
pub mod __private {
    pub use crate::description::{Flatten, Register};
}

/// The id of slot `index`: a slot of a machine, or one its build adds.
fn slot_id(index: usize) -> sim_periph::SlotId {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-index-u32 a built machine has at most `Row::LAST` slots, and a \
                  slot index counts the parts or elements of a description in memory"
    )]
    sim_periph::SlotId::new(u32::try_from(index).expect("a slot index fits a u32"))
}
