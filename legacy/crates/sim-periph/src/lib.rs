#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

// Lets the derives and attributes of `sim-regs-macro` (which name `::sim_periph`) run in this crate's tests.
#[cfg(test)]
extern crate self as sim_periph;

#[doc(hidden)]
#[path = "private.rs"]
pub mod __private;
pub mod access;
mod bus;
mod bus_policy;
mod core_instance;
mod cpu;
mod deferral;
pub mod describe;
mod effects;
pub mod element;
mod element_caps;
mod front;
mod host;
mod inspect;
mod instance;
pub mod middleware;
pub mod model;
pub use model::{
    Ack, Connector, Countable, Each, Effects, Finite, Pin, Pollable, Polled, PortIndex, PortNumber,
    PortOutOfRange, PortValue, Sampleable, Sampled, Stream, Wired,
};
mod pin_values;
mod port;
pub mod regs;
mod request;
pub mod serde_array;
mod signal;
mod slot;
pub mod state;
mod test_core;
pub mod time;
mod timer;
mod track;
mod walk;

pub use access::BusError;
pub use bus::{Bus, MasterAccess, Mmio, OnPort};
pub use bus_policy::{PolicyLayer, PolicyNext};
pub use core_instance::{
    CheckedCore, CoreInstance, CoreSnapshot, CoreType, DebugRegisters, DebugTransfer, Halted,
};
pub use cpu::{ConfigOf, Cpu, EntryOf, HelperCall, HelperOf, RunEnd};
pub use deferral::{CatchUpRequest, Covered, Deferral};
pub use describe::{
    ConnectorHandle, InputHandle, MiddlewareHandle, OutputHandle, Peer, PinHandle, PortHandle,
};
pub use effects::Warning;
pub use front::{
    Appended, Bare, ElemRef, ElementHandler, Front, FrontElement, IntoElement, Learn, Sink, Slots,
    SlotsMut, With, route_walk, through,
};
#[doc(hidden)]
pub use host::MemBus;
pub use host::{BusHost, Env, HandlerEffects, Host, RegisterHost, StandInHost};
#[doc(hidden)]
pub use inspect::described;
pub use instance::{Fire, Served, instance_of};
pub use pin_values::{DigitalLevel, Drive, Resolved};
pub use port::{Arrival, PortInfo, PortList, Power, Reset, Resolve, SlotId};
pub(crate) use regs::mapped::MappedMemory;
pub use regs::{FieldRead, FieldWrite};
pub use request::{ReadMemos, Response};
pub use signal::Signal;
pub use sim_types::mem::Request;
pub(crate) use sim_types::track::Span as CellSpan;
pub use sim_types::{AccessKind, Attrs, Freq, Instant, Level, MasterId, SimDuration, Size, Ticks};
pub use slot::{
    ClockCommit, Delivered, GreenFormula, GreenView, Instance, PlaceMode, RouteAccess,
    SampledInputs,
};
// The time types at the root too; the form `Clock` is also the kind of clock ports.
pub use time::{
    AnchorMut, Anchored, BeforeAnchor, Below, Change, Clock, ClockEnable, ClockMut, Continuous,
    Counter, CounterMut, Direction, Either, Events, Latch, LatchSource, LevelChange, Map, Now,
    Reaches, Seek, Sources, Stamp, Step, Then, Timeline, TimelineExt, Wraps, Zip,
};
pub use timer::after_triggers;
pub use track::{
    CellId, CellRef, CellVisitor, Cells, EntryIndex, EntryMasks, EntryReaders, EntrySink,
    HOLD_BITS, HOLD_OVER, HoldIndex, MASTERED_ENTRIES, MasteredIndex, State,
};
