//! Wiring (ports.md "The signal path", "Clock ports"): the description resolves each `#[model]` wire into a typed
//! delivery step ([`ModelNet`], one `dyn` call per delivery); a clock output drives a clock net whose receivers get
//! the anchored clock its producer committed ([`ClockSink`]).

use std::any::Any;

use sim_periph::describe::{ClockStep, Lent, WireStep};
use sim_periph::{Anchored, Arrival, Clock, Env, Instant};

use crate::host::MachineHost;

/// Where a port is: slot index and port index.
pub(crate) type End = (usize, usize);

/// The net of a `#[model]` wire: its delivery step, which the wire's typed handles built at the part's build (so
/// the delivery is monomorphized for both models), from the source slot to the receiving one. A `#[model]` output
/// has no event values: only committed values travel it, in the commit phase, and every wired input joins its
/// source at the start.
pub(crate) struct ModelNet {
    pub(crate) step: Box<dyn WireStep>,
    /// The source's slot and the receiver's.
    pub(crate) ends: (usize, usize),
    /// The receiver's flat input port (the cycle check's edge, `cycles.rs`).
    pub(crate) input: usize,
}

impl ModelNet {
    /// Hands the source's committed value to the receiver at `now`, as `arrival` says.
    pub(crate) fn hand(&self, arrival: Arrival, host: &mut MachineHost<'_>, now: Instant) {
        match arrival {
            Arrival::Change => host.wire_store(self.ends, now, &*self.step),
            Arrival::Join => host.wire_join(self.ends, now, &*self.step),
        }
    }

    /// The receiver learns the cell of a polled input before the start's joins.
    pub(crate) fn note(&self, host: &mut MachineHost<'_>, now: Instant) {
        let slot = host.slot(self.ends.1) as &mut dyn Any;
        self.step.note(slot, now);
    }
}

/// A `#[model]` part's polled clock input (`Polled<Clock>`) on a clock net: handed the net's clock after every
/// change, through the step its handle built (a watched one's reaction comes at the next root edge, its sampling).
pub(crate) struct ClockSink {
    slot: usize,
    step: Box<dyn ClockStep>,
}

impl ClockSink {
    /// The input of the `#[model]` part in slot `slot` that `step` delivers into.
    pub(crate) fn new(slot: usize, step: Box<dyn ClockStep>) -> Self {
        Self { slot, step }
    }

    /// The input: its slot and its flat port among the model's inputs.
    pub(crate) fn end(&self) -> End {
        (self.slot, self.step.port())
    }

    /// The input takes `clock` at `now` as `arrival` says: a change stores it, no handler runs, and says whether the
    /// input changed; a join runs the input's join as a handler of its slot and always counts as a change.
    pub(crate) fn store(
        &self,
        clock: &Anchored<Clock>,
        arrival: Arrival,
        host: &mut MachineHost<'_>,
        now: Instant,
    ) -> bool {
        let to = (self.slot, now);
        match arrival {
            Arrival::Change => host.store(to, |slot, flips| {
                self.step.store(slot as &mut dyn Any, (*clock, now), flips)
            }),
            Arrival::Join => {
                host.handle(to, |slot, env| {
                    let env = &mut Env {
                        now: env.now,
                        host: &mut Lent(&mut *env.host),
                    };
                    self.step.join(slot as &mut dyn Any, *clock, env);
                });
                true
            }
        }
    }
}
