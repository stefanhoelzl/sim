//! What a harness's value source drives (testing.md "Ports of the test core"): a value from now on, or a timeline,
//! whose every change the harness delivers at its instant while it runs ([`Scheduled`]).

use sim_periph::Instant;
use sim_periph::model::{InputValue, ModelDef, ModelInput, PinDrive};
use sim_periph::time::{Step, Timeline};

use super::ports::ValueSource;
use crate::machine::Machine;

/// What `drive` takes for a port that is driven with values `V`: a value (`K` = `Value`) or a timeline of `V` (`K` =
/// `Changes`); the marker keeps the two forms apart, so a value type needs no timeline of its own.
pub trait Driven<V, K>: sealed::Driven<V, K> {}

impl<T: sealed::Driven<V, K>, V, K> Driven<V, K> for T {}

/// The marker of a value [`Driven`].
#[derive(Clone, Copy, Debug)]
pub enum Value {}

/// The marker of a timeline [`Driven`].
#[derive(Clone, Copy, Debug)]
pub enum Changes {}

pub(super) mod sealed {
    use sim_periph::time::Timeline;

    /// The timeline a driven value or timeline gives.
    pub trait Driven<V, K> {
        /// As a timeline of its values.
        fn timeline(self) -> Box<dyn Timeline<Value = V>>;
    }
}

impl<V: PartialEq + Clone + 'static> sealed::Driven<V, Value> for V {
    fn timeline(self) -> Box<dyn Timeline<Value = V>> {
        Box::new(Step::now(self))
    }
}

impl<T: Timeline + 'static> sealed::Driven<T::Value, Changes> for T {
    fn timeline(self) -> Box<dyn Timeline<Value = T::Value>> {
        Box::new(self)
    }
}

/// What a drive drives: an input port of a placed part (its slot, its input, and its element in the input's group),
/// or the test core's party on the wire of a pin (its number among the harness's pins).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Driving {
    Input(usize, u16, usize),
    Pin(usize),
}

/// A drive the harness delivers at the changes of its timeline.
pub(super) trait Scheduled {
    /// What it drives.
    fn driving(&self) -> Driving;
    /// Delivers its timeline's value at `t` to `machine` (at the next step of a run).
    fn deliver(&self, machine: &mut Machine, t: Instant);
    /// The next change of its timeline after `t`.
    fn next_change(&self, t: Instant) -> Option<Instant>;
}

/// A value source that drives a timeline into input `end` of the part in slot `slot`.
pub(super) struct TimelineDrive<M: ModelDef, V: InputValue> {
    pub(super) slot: usize,
    pub(super) end: ModelInput<M, V>,
    pub(super) timeline: Box<dyn Timeline<Value = V>>,
}

impl<M: ModelDef, V: InputValue> Scheduled for TimelineDrive<M, V> {
    fn driving(&self) -> Driving {
        Driving::Input(self.slot, self.end.input, self.end.index)
    }

    fn deliver(&self, machine: &mut Machine, t: Instant) {
        let (slot, end) = (self.slot, self.end);
        machine.stimulate(Box::new(ValueSource {
            slot,
            end,
            value: self.timeline.value_at(t),
        }));
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        self.timeline.next_change(t)
    }
}

/// The test core's party on the wire of a pin, which drives a timeline of drives `K`: the host pin `pin`, the
/// harness's pin number `number`.
pub(super) struct PinTimeline<K> {
    pub(super) number: usize,
    pub(super) pin: String,
    pub(super) timeline: Box<dyn Timeline<Value = K>>,
}

impl<K: PinDrive> Scheduled for PinTimeline<K> {
    fn driving(&self) -> Driving {
        Driving::Pin(self.number)
    }

    fn deliver(&self, machine: &mut Machine, t: Instant) {
        let set = machine.pin_set(&self.pin, self.timeline.value_at(t));
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: harness-handle (the build made `pin` a host pin of the drive type of its \
                      wire, the test core's party)"
        )]
        let () = set.expect("the test core's party on the pin's wire");
    }

    fn next_change(&self, t: Instant) -> Option<Instant> {
        self.timeline.next_change(t)
    }
}
