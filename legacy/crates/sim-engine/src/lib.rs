#![doc = include_str!("../README.md")]

mod cache;
mod env;
mod exit;
mod handler;
mod hooks;
mod hybrid;
mod interp;
mod jit;
mod lower;
mod plan;
mod runtime;

#[doc(hidden)]
pub mod testing;

pub use cache::{CacheSize, CodeRange, EngineMemory};
pub use env::{Access, BusCx, ConstTarget, EngineFrame, EngineProbe, Env, ImageKind};
pub use exit::{Exit, JitError, RunResult};
pub use hooks::{Action, Actions, Cell, CellBlock, CodeHooks, NoHooks, Site, SlowCall, Unit};
pub use hybrid::LoopRegionStats;
pub use jit::{Compiler, Engine, EngineConfig, Execution, Inspection, Lockstep, Warmup};
pub use runtime::{
    Allocs, CodeError, CountingAlloc, GuestMemory, HostRegion, MapError, MappingId, PAGE_BITS,
    PageBits, RegionKind, TableKey, discard_allocs, heap_peak, set_attribution, set_counting,
    take_allocs,
};

#[cfg(test)]
mod table_tests;
#[cfg(test)]
mod tests;
