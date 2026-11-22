//! Why a machine cannot be built or a run cannot go on, and how a run ends.

use std::ops::Range;

use sim_engine::{JitError, MapError};
use sim_isa::TranslateError;
use sim_periph::state::StateError;
use sim_types::Instant;

/// A machine description `build()` refuses.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BuildError {
    /// No core was added.
    #[error("the machine has no core")]
    MissingCore,
    /// More than one core was added.
    #[error("the machine has more than one core")]
    DuplicateCore,
    /// More peripherals were added than the cell ids have slots for.
    #[error(
        "the machine has {count} peripherals, more than the {max} that cell ids have slots for"
    )]
    TooManyPeripherals {
        /// The peripherals added.
        count: usize,
        /// The most a machine has: the core is slot 0, the peripherals slots 1 to `max`; the slot after them is that
        /// of a cell without a place.
        max: usize,
    },
    /// More distinct access chains were described than a place id can name.
    #[error("the machine has {count} access chains, more than the {max} that place ids can name")]
    TooManyChains {
        /// The distinct chains of the description.
        count: usize,
        /// The most a machine has.
        max: usize,
    },
    /// A part of the description is connected to a component that is not a field of any composite
    /// (machine-description.md "Describe").
    #[error("{from} is connected to a {part} that is no part of the description")]
    Unreachable {
        /// The connected part.
        from: String,
        /// The type of the unreachable component.
        part: &'static str,
    },
    /// A part of the description is built a second time: an earlier build took it (a description is built once,
    /// its models move into the machine, machine-description.md "Concepts"), or this build reached it at another
    /// path before (a part has one place in a description).
    #[error("{0} is built a second time: a description is built once, each part at one path")]
    AlreadyBuilt(String),
    /// A memory is placed more than once (guest memory has no aliases).
    #[error("memory {0} is placed more than once")]
    MemoryAlias(String),
    /// Two memory regions or windows share addresses.
    #[error("{first} and {second} overlap at {at:#010x}")]
    Overlap {
        /// The part whose placement comes first in the machine's list (memories, then windows in slot order).
        first: String,
        /// The part whose placement shares addresses with it.
        second: String,
        /// The lowest address both placements cover.
        at: u32,
    },
    /// A window is empty or leaves the 32-bit address space, or, in a harness, reaches the last byte of the address
    /// space ([`crate::HarnessBuilder::at`]), or the interconnect outputs of a part give different sizes (or a
    /// memory's output a size other than the memory's), or a core's description is placed
    /// (at an interconnect output), or a harness joins a part with registers, which it places
    /// instead ([`crate::HarnessBuilder::join`]), or a harness's middleware range covers a placed part only partly or
    /// meets none ([`crate::HarnessBuilder::with`]; the string names the range or the part, and why).
    #[error(
        "{0}: the window is empty, leaves the address space or, in a harness, reaches its last byte, has \
         interconnect outputs of different sizes, is a placed core, is joined to a harness instead of placed, or \
         doesn't fit a harness's middleware range"
    )]
    Placement(String),
    /// A model's register list does not fit the size it is mapped with.
    #[error("the registers of {name} end at {extent:#x}, beyond its window of {size:#x} bytes")]
    Extent {
        /// The model.
        name: String,
        /// The end of its register list.
        extent: u32,
        /// The mapped size.
        size: u32,
    },
    /// The derivations inside an instant form a cycle: a clock a model derives reaches its own clock input again
    /// through the clock nets, or a value output reaches a polled input its own evaluation reads again through the
    /// static wiring and the reset values (ports.md "Cycles"); a cycle the guest closes later is a warning,
    /// [`sim_periph::Warning::DerivationCycle`] (model.md "The order of actions in one instant").
    #[error("the derivations form a cycle through {}", slots.join(" -> "))]
    DerivationCycle {
        /// The part paths of the slots on the cycle, in wiring order.
        slots: Vec<String>,
    },
    /// A wire names a port outside the range of an input of a part, by its type or by the part's parameters
    /// (ports.md "Wiring").
    #[error("{part}.{port} has no port {index}")]
    PortOutOfRange {
        /// The receiving part.
        part: String,
        /// Its input.
        port: &'static str,
        /// The port number the wire names.
        index: usize,
    },
    /// Two wires drive one input whose value type has no resolution (ports.md "Wiring").
    #[error("{part}.{port}[{index}] has more than one driver")]
    MultipleDrivers {
        /// The receiving part.
        part: String,
        /// Its input.
        port: &'static str,
        /// The port number of the input.
        index: usize,
    },
    /// Two explicit pin nets were joined into one (a pin or a host pin joined to both).
    #[error("the pin nets {0} and {1} are joined into one")]
    PinTwoNets(String, String),
    /// Two outputs of an interconnect, or two outputs of the interconnects one master port reaches, share addresses
    /// (memory-access.md "Interconnects").
    #[error("the interconnect outputs {0:#x?} and {1:#x?} overlap")]
    OutputOverlap(Range<u32>, Range<u32>),
    /// An output of the interconnect lists an input of another interconnect among the inputs that reach it
    /// (`.from`).
    #[error("an output of {0} lists an input of another interconnect")]
    ForeignInput(String),
    /// Two inputs of the interconnect come from one source: one master port or one interconnect.
    #[error("{0} has two inputs from one source")]
    DuplicateInput(String),
    /// An input of the interconnect comes from an interconnect no output of which leads to it.
    #[error("an input of {0} comes from an interconnect no output of which leads to it")]
    OrphanInput(String),
    /// The outputs of interconnects lead back to the interconnect, so a master's path through them has no end.
    #[error("the outputs of the interconnects lead back to {0}")]
    InterconnectCycle(String),
    /// An output of an interconnect leads to a part that answers no access at all, such as a model without registers
    /// (the part's name).
    #[error("an interconnect output leads to {0}, which answers no access")]
    Unmapped(String),
    /// A selector's owner is a step and the target of one list (the list's name): the places of that list would
    /// drop the reads of its rules with the reads its key stands for.
    #[error("the list {0} has a selector's owner as a step and as its target")]
    SelectorOnItsOwnList(String),
    /// A memory region the JIT refuses.
    #[error("memory {0}: {1}")]
    Region(String, MapError),
}

/// A host-side failure during a run (not a guest fault: those are the core's business).
#[derive(Debug, thiserror::Error)]
pub enum MachineError {
    /// The JIT could not compile a block, or a debug check failed.
    #[error(transparent)]
    Jit(#[from] JitError),
    /// The front-end produced an invalid block.
    #[error("translation at {pc:#010x} failed: {error:?}")]
    Translate {
        /// Where.
        pc: u32,
        /// Why.
        error: TranslateError,
    },
}

/// A snapshot the machine does not take, or one it does not restore (snapshots.md "Restoring").
#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    /// Snapshots are taken at quiet points only: work is due at or before this time (a sampling whose instant has
    /// come, for example; timelines.md "Snapshots").
    #[error("no snapshot at {0:?}: the instant has not completed")]
    NotQuiet(Instant),
    /// The snapshot is of a machine of another description (restore is state only, into a machine built from
    /// the same description), or its parts are not those of this machine's description (a damaged snapshot).
    #[error("the snapshot is of another machine description")]
    Mismatch,
    /// A part of the snapshot does not read back (damaged bytes, another version).
    #[error(transparent)]
    State(#[from] StateError),
}

/// A call of the machine's pin API that cannot be done (machine-description.md "Taps").
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PinError {
    /// No pin net has this name: an explicit net, a host pin or a port path in a net.
    #[error("no pin net is named {0}")]
    Unknown(String),
    /// The name is no host pin.
    #[error("{0} is no host pin")]
    NotHost(String),
    /// The net of the name is of another port kind than the call's.
    #[error("the pin net of {0} is of another kind")]
    Kind(String),
    /// A host input must be later than the current time (an input at or before it would change the past).
    #[error("a host input at {at:?} is not after the current time {now:?}")]
    Past {
        /// The input's time.
        at: Instant,
        /// The current time.
        now: Instant,
    },
}

/// How [`crate::Machine::run_for`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Exit {
    /// The requested time was reached.
    TimeReached,
    /// A probe ended the run (for example, semihosting `SYS_EXIT`) with this code.
    ProbeExit(i32),
    /// The core is halted in Debug state and no probe or host input resumes it (time is frozen).
    Halted,
    /// The core is locked up and nothing is scheduled that could wake it.
    Lockup,
    /// Another thread asked for the stop ([`crate::StopHandle`]); the machine is at the end of a stop granule,
    /// where `run_for` of the time up to it would have ended.
    Stopped,
}
