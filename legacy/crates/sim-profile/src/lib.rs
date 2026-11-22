//! Profiling data model (specs/architecture/profiling.md "Concepts", "The pprof file"): the recorder's keys and values, the aggregate of
//! a profile with its merge, and the gzipped pprof writer and reader.
//!
//! Two levels: [`Aggregate`] maps compact numeric [`StackKey`]s to [`Values`] (what the recorder adds to on the
//! main thread); [`Profile`] holds named pseudo-stacks (guest first) with one value per sample type, which is what
//! the pprof file stores and what [`Profile::read`] returns for any pprof file, also one of another writer.
#![forbid(unsafe_code)]

mod clock;
mod counts;
mod estimate;
mod frames;
mod key;
mod memory;
mod profile;
mod read;
mod show;
mod symbols;
mod write;

/// The pprof messages: prost-build output of `proto/profile.proto`, checked in unmodified (proto/README.md).
#[expect(
    unreachable_pub,
    reason = "generated code, checked in unmodified; the module is private"
)]
#[expect(
    clippy::doc_link_with_quotes,
    clippy::doc_markdown,
    clippy::struct_excessive_bools,
    clippy::struct_field_names,
    reason = "generated code, checked in unmodified: doc comments and field names of profile.proto"
)]
mod pprof;

pub use clock::{Calibration, Stopwatch, unix_nanos};
pub use counts::{Counter, RunCounts};
pub use frames::{DEPTH, Frames, PairCost};
pub use key::{
    AccessClass, Aggregate, Component, Names, Root, Settled, StackKey, TimerWork, Transition,
    Values,
};
pub use memory::MemoryUse;
pub use profile::{
    Frame, Label, LabelValue, Mapping, Profile, ProfileError, SampleType, Stack, run_mark,
};
pub use read::ReadError;
pub use show::{View, render, render_diff};
pub use symbols::Symbols;
