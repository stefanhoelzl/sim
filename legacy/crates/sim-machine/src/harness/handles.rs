//! The port handles a harness drives and reads (testing.md "Ports of the test core"): an input's source and an
//! output's recorder, and a pin's party of the test core, which drives the pin's wire and reads its resolution.

use sim_periph::__private::Observed;
use sim_periph::describe::{InputHandle, OutputHandle, PinHandle};
use sim_periph::model::{Description, InputValue, PinDrive};
use sim_periph::time::Timeline;
use sim_periph::{Resolve, SlotId};

use super::Harness;
use super::drive::{PinTimeline, TimelineDrive};

/// A port [`Harness::drive`] drives: an unconnected input (with its values) or an unconnected pin pair (with its
/// drives), by its handle or a reference to it.
pub trait DrivenPort: sealed::DrivenPort {}

impl<T: sealed::DrivenPort> DrivenPort for T {}

/// A port [`Harness::output`] reads: an output (its current value) or an unconnected pin pair (its wire's current
/// resolution), by its handle or a reference to it.
pub trait ReadPort: sealed::ReadPort {}

impl<T: sealed::ReadPort> ReadPort for T {}

pub(super) mod sealed {
    use sim_periph::time::Timeline;

    use super::Harness;

    /// Only the framework's handles are driven.
    pub trait DrivenPort {
        /// What drives it.
        type Value: PartialEq + Clone + 'static;
        /// The port is driven by `timeline` from now on, in place of its drive before.
        fn drive(&self, h: &mut Harness, timeline: Box<dyn Timeline<Value = Self::Value>>);
    }

    /// Only the framework's handles are read.
    pub trait ReadPort {
        /// What it reads.
        type Value;
        /// Its current value in `h`.
        fn read(&self, h: &Harness) -> Self::Value;
    }
}

impl<T: sealed::DrivenPort> sealed::DrivenPort for &T {
    type Value = T::Value;

    fn drive(&self, h: &mut Harness, timeline: Box<dyn Timeline<Value = Self::Value>>) {
        (**self).drive(h, timeline);
    }
}

impl<T: sealed::ReadPort> sealed::ReadPort for &T {
    type Value = T::Value;

    fn read(&self, h: &Harness) -> Self::Value {
        (**self).read(h)
    }
}

/// An input takes the values of its source.
impl<D: Description, V: InputValue> sealed::DrivenPort for InputHandle<D, V> {
    type Value = V;

    fn drive(&self, h: &mut Harness, timeline: Box<dyn Timeline<Value = V>>) {
        let (slot, end) = (h.slot_of(self.part()), self.end());
        h.schedule(Box::new(TimelineDrive {
            slot,
            end,
            timeline,
        }));
    }
}

/// A pin pair's wire takes the drives of the test core's party.
impl<D: Description, K: PinDrive> sealed::DrivenPort for PinHandle<D, K> {
    type Value = K;

    fn drive(&self, h: &mut Harness, timeline: Box<dyn Timeline<Value = K>>) {
        let (number, pin) = h.party_of(self);
        let pin = pin.to_owned();
        h.schedule(Box::new(PinTimeline {
            number,
            pin,
            timeline,
        }));
    }
}

/// An output gives its current value, a clock output its frequency (`None` while it is stopped).
impl<D: Description, V: Observed> sealed::ReadPort for OutputHandle<D, V> {
    type Value = V::Value;

    fn read(&self, h: &Harness) -> V::Value {
        let end = self.end();
        let slot = crate::slot_id(h.slot_of(self.part())).index();
        let history = h.recorded::<D, V>(self).unwrap_or(&[]);
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: harness-handle (a handle taken before the build has a recorder, so its \
                      output is consumed and evaluated from the start; a clock output has a value always)"
        )]
        let value = V::current(&end, h.machine.slot(SlotId::new(slot)), history)
            .expect("a recorded output's value");
        value
    }
}

/// A pin pair gives its wire's current resolution.
impl<D: Description, K: PinDrive> sealed::ReadPort for PinHandle<D, K> {
    type Value = <K as Resolve>::Level;

    fn read(&self, h: &Harness) -> Self::Value {
        let (_, pin) = h.party_of(self);
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: harness-handle (the build made the party a host pin of the drive type of \
                      its wire)"
        )]
        let level = h
            .machine
            .pin_level::<K>(pin)
            .expect("the test core's party on the pin's wire");
        level
    }
}
