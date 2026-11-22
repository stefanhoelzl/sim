//! The sources of the test core (testing.md "Ports of the test core"): what `drive`, `clock` and `push` hand an
//! unconnected input of a placed `#[model]` part. Each is a host call of the machine's input log ([`HostCall`]): the
//! machine logs it, queues it for the host-input step of the next run, and stores it there as a delivery of a commit
//! at that time ([`HostStore`]), as a wire's source would; a replay makes it again. A test access through the test
//! core's master port is a host call of the log too ([`TestAccess`]).

use std::fmt;

use sim_periph::__private::driven_clock;
use sim_periph::access::{Kind, MasterPort, Neutral, NeutralAttrs, Request};
use sim_periph::model::{InputValue, ModelDef, ModelInput, ModelStream, Stream, StreamItem};
use sim_periph::{Anchored, Clock, Freq, Instant, Size};
use sim_types::AccessKind;

use crate::error::PinError;
use crate::host::MachineHost;
use crate::input_log::{HostCall, sealed};
use crate::machine::Machine;
use crate::system::HostStore;

/// A source's delivery, as the input log keeps it.
pub(crate) trait Source: HostStore + fmt::Debug {
    /// A copy, for the log.
    fn boxed(&self) -> Box<dyn Source>;
}

/// A value source: `value` into input `end` of the part in slot `slot`.
pub(crate) struct ValueSource<M: ModelDef, V: InputValue> {
    pub(crate) slot: usize,
    pub(crate) end: ModelInput<M, V>,
    pub(crate) value: V,
}

impl<M: ModelDef, V: InputValue> HostStore for ValueSource<M, V> {
    fn store(&self, host: &mut MachineHost<'_>, now: Instant) {
        host.store((self.slot, now), |slot, flips| {
            slot.store_input(self.end, (self.value, now), flips)
        });
    }
}

impl<M: ModelDef, V: InputValue> Source for ValueSource<M, V> {
    fn boxed(&self) -> Box<dyn Source> {
        Box::new(Self { ..*self })
    }
}

impl<M: ModelDef, V: InputValue> fmt::Debug for ValueSource<M, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        source(f, "ValueSource", self.slot, self.end.input)
    }
}

/// A clock source: input `end` (a polled clock input) of the part in slot `slot` runs at `freq` (`None`: stopped),
/// continued from the clock the input holds.
pub(crate) struct ClockSource<M: ModelDef> {
    pub(crate) slot: usize,
    pub(crate) end: ModelInput<M, Anchored<Clock>>,
    pub(crate) freq: Option<Freq>,
}

impl<M: ModelDef> HostStore for ClockSource<M> {
    fn store(&self, host: &mut MachineHost<'_>, now: Instant) {
        let input = usize::from(self.end.input);
        host.store((self.slot, now), |slot, flips| {
            let mut held = None;
            slot.visit_clocks(&mut |i, clock| {
                held = held.or_else(|| (i == input).then_some(*clock));
            });
            let clock = driven_clock(held.as_ref(), self.freq, now);
            slot.store_input(self.end, (clock, now), flips)
        });
    }
}

impl<M: ModelDef> Source for ClockSource<M> {
    fn boxed(&self) -> Box<dyn Source> {
        Box::new(Self { ..*self })
    }
}

impl<M: ModelDef> fmt::Debug for ClockSource<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        source(f, "ClockSource", self.slot, self.end.input)
    }
}

/// A stream source: the item `item` after the `seen` items pushed before into stream input `end` of the part in
/// slot `slot`.
pub(crate) struct StreamSource<M: ModelDef, T: StreamItem> {
    pub(crate) slot: usize,
    pub(crate) end: ModelStream<M, T>,
    pub(crate) seen: u64,
    pub(crate) item: T,
}

impl<M: ModelDef, T: StreamItem> HostStore for StreamSource<M, T> {
    fn store(&self, host: &mut MachineHost<'_>, now: Instant) {
        let stream = Stream::after(self.seen, self.item.clone());
        host.store((self.slot, now), |slot, flips| {
            slot.store_stream(self.end, (&stream, now), flips)
        });
    }
}

impl<M: ModelDef, T: StreamItem> Source for StreamSource<M, T> {
    fn boxed(&self) -> Box<dyn Source> {
        Box::new(Self {
            item: self.item.clone(),
            ..*self
        })
    }
}

impl<M: ModelDef, T: StreamItem> fmt::Debug for StreamSource<M, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        source(f, "StreamSource", self.slot, self.end.input)
    }
}

/// Shows source `name` of input `input` of slot `slot`; its value is typed by the input.
fn source(f: &mut fmt::Formatter<'_>, name: &str, slot: usize, input: u16) -> fmt::Result {
    f.debug_struct(name)
        .field("slot", &slot)
        .field("input", &input)
        .finish_non_exhaustive()
}

/// A delivery of a source, as the input log keeps it ([`Machine::stimulate`]).
#[derive(Debug)]
pub(crate) struct Stimulus(pub(crate) Box<dyn Source>);

impl sealed::Sealed for Stimulus {}

impl HostCall for Stimulus {
    fn replay(&self, machine: &mut Machine) -> Result<(), PinError> {
        machine.stimulate(self.0.boxed());
        Ok(())
    }

    fn boxed_clone(&self) -> Box<dyn HostCall> {
        Box::new(Self(self.0.boxed()))
    }
}

/// An access through a master port of the test core ([`Machine::test_access`]): the values of its request, the port
/// that issued it, and whether the instant of its effects follows (`settle`; not inside `same_instant`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TestAccess {
    kind: Kind,
    addr: u32,
    size: Size,
    lanes: u32,
    data: u32,
    attrs: NeutralAttrs,
    master: MasterPort,
    pub(crate) settle: bool,
}

impl TestAccess {
    /// The access `req` issued, followed by the instant of its effects.
    pub(crate) fn of(req: &Request<Neutral>) -> Self {
        Self {
            kind: req.kind(),
            addr: req.addr(),
            size: req.size(),
            lanes: req.lanes(),
            data: req.data(),
            attrs: *req.attrs(),
            master: req.master(),
            settle: true,
        }
    }

    /// Its request, as its port issued it.
    pub(crate) fn request(&self) -> Request<Neutral> {
        let (why, data) = match self.kind {
            Kind::Read => (AccessKind::Data, None),
            Kind::Fetch => (AccessKind::Fetch, None),
            Kind::Write => (AccessKind::Data, Some(self.data)),
        };
        Request::new(why, self.addr, self.size, data, self.attrs)
            .with_size(self.size, self.lanes)
            .issued_by(self.master)
    }
}

/// The access by its kind, address, and port, for a test's panic message: `Read of 0x40000004 on port 0`.
impl fmt::Display for TestAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, addr, port) = (self.kind, self.addr, self.master.index());
        write!(f, "{kind:?} of {addr:#x} on port {port}")
    }
}

impl sealed::Sealed for TestAccess {}

impl HostCall for TestAccess {
    fn replay(&self, machine: &mut Machine) -> Result<(), PinError> {
        machine.replay_test_access(*self);
        Ok(())
    }

    fn boxed_clone(&self) -> Box<dyn HostCall> {
        Box::new(*self)
    }
}

/// The end of a harness's `same_instant` ([`Machine::settle`]): the instant of its accesses and deliveries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Settle;

impl sealed::Sealed for Settle {}

impl HostCall for Settle {
    fn replay(&self, machine: &mut Machine) -> Result<(), PinError> {
        machine.settle();
        Ok(())
    }

    fn boxed_clone(&self) -> Box<dyn HostCall> {
        Box::new(*self)
    }
}
