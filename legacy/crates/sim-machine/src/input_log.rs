//! The host-input log and its replay (external-interfaces.md "Limits", debug.md "Run control", snapshots.md;
//! A-machine-2 S3).
//!
//! Every call by which the host feeds the machine (a probe request, a host pin's `set_at` and `set`) is one entry:
//! the simulated time of the call and the call itself ([`HostCall`]). The log keeps the calls in call order; the
//! position of an entry is its index since the machine was built, which is also the sequence key of the entry
//! (requests while halted share one time and are ordered by it). A replay ([`Machine::replay`]) runs the machine to
//! the time of each entry and makes its call again, so a machine built from the same description does the same run
//! (a run split at other places does the same steps, core-machine.md "The run loop").
//!
//! Relation to a snapshot: a snapshot carries the log position `p` (the number of calls it has seen); a restore
//! sets the machine's log to the entries from `p` on (none yet): the calls of the snapshot's past are part of its
//! state, the calls of the future are logged again as they are made. Restore plus the suffix of a recorded log
//! from `p` on ([`Machine::replay`] skips the entries below the machine's position) is the recorded run. The log
//! itself is no snapshot data, so it needs no serde and a pin kind needs none for its entries.

use std::any::Any;
use std::fmt;

use sim_periph::{Instant, Resolve};

use crate::builder::ProbeId;
use crate::error::{Exit, MachineError, PinError};
use crate::machine::Machine;

/// Keeps [`HostCall`] closed: only the calls of this crate are logged.
pub(crate) mod sealed {
    /// Implemented by the logged calls.
    pub trait Sealed {}
}

/// A call of the host that the machine logs and a replay makes again (sealed: the machine's own calls only).
pub trait HostCall: sealed::Sealed + Any + Send + fmt::Debug {
    /// Makes the call on `machine`, which is at the time of the call.
    ///
    /// # Errors
    /// The call failed (the machine is not of the description the log was recorded on).
    fn replay(&self, machine: &mut Machine) -> Result<(), PinError>;

    /// A copy (the log is cloned for a replay).
    fn boxed_clone(&self) -> Box<dyn HostCall>;
}

/// One entry of the log: a call and the simulated time it was made at.
#[derive(Debug)]
pub struct LoggedCall {
    /// The time of the machine when the call was made.
    pub called: Instant,
    /// How the last run since the previous entry ended, if one was made. A stop before the time the run was asked
    /// for ([`Exit::Halted`]) puts the machine where it was at the call, with the steps up to the stop made.
    pub after: Option<Exit>,
    call: Box<dyn HostCall>,
}

impl LoggedCall {
    /// Makes the call again on `machine` (a replay).
    pub(crate) fn replay(&self, machine: &mut Machine) -> Result<(), PinError> {
        self.call.replay(machine)
    }

    /// The call as a `T`, if it is one.
    #[must_use]
    pub fn call<T: HostCall>(&self) -> Option<&T> {
        let call: &dyn Any = &*self.call;
        call.downcast_ref()
    }
}

impl Clone for LoggedCall {
    fn clone(&self) -> Self {
        Self {
            called: self.called,
            after: self.after,
            call: self.call.boxed_clone(),
        }
    }
}

/// The host calls of a machine in call order (module docs).
#[derive(Clone, Debug, Default)]
pub struct InputLog {
    /// The position of the first entry: the calls before it are in the state a snapshot restored.
    base: u64,
    entries: Vec<LoggedCall>,
    /// How the last run since the last entry ended.
    ran: Option<Exit>,
}

impl InputLog {
    /// The position the next call gets: the number of calls since the machine was built.
    #[must_use]
    pub fn position(&self) -> u64 {
        self.base + self.entries.len() as u64
    }

    /// The entries held, from the position of the first on ([`InputLog::first`]).
    #[must_use]
    pub fn entries(&self) -> &[LoggedCall] {
        &self.entries
    }

    /// The position of the first entry held (after a restore, the log position of the snapshot).
    #[must_use]
    pub const fn first(&self) -> u64 {
        self.base
    }

    /// Logs `call` made at `called`; its position.
    pub(crate) fn push(&mut self, called: Instant, call: impl HostCall) -> u64 {
        let position = self.position();
        let after = self.ran.take();
        self.entries.push(LoggedCall {
            called,
            after,
            call: Box::new(call),
        });
        position
    }

    /// A run ended with `exit`.
    pub(crate) const fn ran(&mut self, exit: Exit) {
        self.ran = Some(exit);
    }

    /// A restore to a snapshot at position `position` (`ran`: how the last run since its last entry ended):
    /// the entries are gone, the next one gets `position`.
    pub(crate) fn rebase(&mut self, position: u64, ran: Option<Exit>) {
        self.base = position;
        self.ran = ran;
        self.entries.clear();
    }

    /// How the last run since the last entry ended.
    pub(crate) const fn last_run(&self) -> Option<Exit> {
        self.ran
    }
}

/// A request for probe `probe` (for example, a GDB packet), [`Machine::host_request`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeRequest {
    /// The probe.
    pub probe: ProbeId,
    /// The request.
    pub bytes: Vec<u8>,
}

impl sealed::Sealed for ProbeRequest {}

impl HostCall for ProbeRequest {
    fn replay(&self, machine: &mut Machine) -> Result<(), PinError> {
        machine.host_request(self.probe, &self.bytes);
        Ok(())
    }

    fn boxed_clone(&self) -> Box<dyn HostCall> {
        Box::new(self.clone())
    }
}

/// Host pin `pin` drives `drive` from the next step on ([`Machine::pin_set`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostPinSet<K> {
    /// The host pin.
    pub pin: String,
    /// What it drives.
    pub drive: K,
}

impl<K: Resolve> sealed::Sealed for HostPinSet<K> {}

impl<K: Resolve> HostCall for HostPinSet<K> {
    fn replay(&self, machine: &mut Machine) -> Result<(), PinError> {
        machine.pin_set(&self.pin, self.drive.clone())
    }

    fn boxed_clone(&self) -> Box<dyn HostCall> {
        Box::new(self.clone())
    }
}

/// Why a replay stopped.
#[derive(Debug, thiserror::Error)]
pub enum ReplayError {
    /// The machine is further along than the log: it holds entries from `first` on, the machine is at `position`.
    #[error("the log starts at {first}, the machine is at position {position}")]
    Gap {
        /// The position of the log's first entry.
        first: u64,
        /// The position of the machine.
        position: u64,
    },
    /// The run ended with another exit than the recorded run, at `at`, where the recorded one was at `called`.
    #[error("the run ended with {exit:?} at {at:?}, before the call at {called:?}")]
    Stopped {
        /// How the run ended.
        exit: Exit,
        /// The time it ended at.
        at: Instant,
        /// The time of the call.
        called: Instant,
    },
    /// The machine is past the time of the call.
    #[error("the machine is at {now:?}, past the call at {called:?}")]
    Late {
        /// The time of the machine.
        now: Instant,
        /// The time of the call.
        called: Instant,
    },
    /// The call failed.
    #[error(transparent)]
    Call(#[from] PinError),
    /// A run failed.
    #[error(transparent)]
    Machine(#[from] MachineError),
}
