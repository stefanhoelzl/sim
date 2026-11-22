//! Port metadata and the value types the framework itself defines: the port lists of a `#[model]` model
//! ([`PortList`] of [`PortInfo`], generated with the model), how a store reaches an input ([`Arrival`]), the slot an
//! instance sits in ([`SlotId`]), the supply and reset values ([`Power`], [`Reset`]), and the resolution of a
//! multi-party net ([`Resolve`]).

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fmt::Debug;

/// The contribution of one party to a multi-party net (a pin drive).
///
/// It is resolved over the contributions of all parties into the [`Level`](Resolve::Level) every party's input is
/// handed (ports.md "Concepts": fan-in is an error unless the value type defines a resolution). The machine's nets
/// are generic over it and know no concrete type (`sim-periph` implements it for the pin drive, [`crate::Drive`]).
///
/// The value before a party's first commit is the type's `Default` (not contributing). The net only resolves and
/// delivers; a non-clean result (a short circuit) is a value of the level, warned by its readers.
pub trait Resolve:
    Clone + PartialEq + Debug + Default + Send + Serialize + DeserializeOwned + 'static
{
    /// What the net resolves to and delivers.
    type Level: Clone + PartialEq + Debug + Default + Send + Serialize + DeserializeOwned + 'static;
    /// The resolution of the contributions `drives` of all parties (the order must not matter); `last` is the
    /// net's previous result (initially `Level::default()`).
    fn resolve(drives: &[Self], last: &Self::Level) -> Self::Level;
}

/// A supply (power-and-reset.md), on by default (an unconnected model runs).
///
/// A model has one input of it per supply it hangs on; what power-off does (state loss, ignoring the bus) is the
/// model's behavior. A model without a power input is always on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Power {
    /// The supply is on.
    #[default]
    On,
    /// The supply is off.
    Off,
}

impl Power {
    /// Whether the supply is on.
    #[must_use]
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }
}

/// A reset line (power-and-reset.md), released by default (an unconnected model runs).
///
/// A reset is the model's reaction to its reset input; what survives it is the model's own code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reset {
    /// The line holds the model in reset.
    Asserted,
    /// The model runs.
    #[default]
    Released,
}

impl Reset {
    /// Whether the line holds the model in reset.
    #[must_use]
    pub const fn is_asserted(self) -> bool {
        matches!(self, Self::Asserted)
    }
}

/// `true`: on.
impl From<bool> for Power {
    fn from(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

/// `true`: asserted.
impl From<bool> for Reset {
    fn from(asserted: bool) -> Self {
        if asserted {
            Self::Asserted
        } else {
            Self::Released
        }
    }
}

/// The instance a port handle belongs to: a machine slot, or the single model of a test harness. Handles
/// exist only bound to an instance (peripheral-model.md "Concepts").
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SlotId(u32);

impl SlotId {
    /// The machine itself, as the owner of its own cells (the grants and the taps).
    pub const MACHINE: Self = Self(u32::MAX);

    /// Slot `index`.
    #[must_use]
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// The slot index.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

impl From<sim_types::track::Row> for SlotId {
    /// The slot of the row `row`: a slot whose cells have ids.
    fn from(row: sim_types::track::Row) -> Self {
        Self(row.index())
    }
}

#[cfg(test)]
impl SlotId {
    /// The row of the slot, for a test that builds an instance in it.
    pub(crate) fn row(self) -> sim_types::track::Row {
        sim_types::track::Row::try_from(self.0).unwrap()
    }
}

/// How a store reaches an input (ports.md "Joining").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// A change of the source: a watched input keeps it for its sampling.
    Change,
    /// The input joins its source (the build, a model's reset): the source's value becomes the delivered value,
    /// and no reaction runs for it.
    Join,
}

/// Description of one port: its name (the field or method name) and its number of ports (1, or the length of an
/// array).
#[derive(Clone, Copy, Debug)]
pub struct PortInfo {
    name: &'static str,
    count: usize,
}

impl PortInfo {
    /// The port `name` of a `#[model]` model with `count` ports: an entry of the lists that name the ports of a
    /// profile ([`crate::model::ModelDef::OUTPUT_PORTS`]; generated code only).
    #[doc(hidden)]
    #[must_use]
    pub const fn wired(name: &'static str, count: usize) -> Self {
        Self { name, count }
    }

    /// The port name.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The number of ports: 1, or the length of an array.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.count
    }
}

/// The input or output ports of a model in index order (generated with the model). Port indices count the
/// elements of arrays one each.
#[derive(Clone, Copy, Debug)]
pub struct PortList(&'static [PortInfo]);

impl PortList {
    /// The ports `ports`, in index order.
    #[must_use]
    pub const fn new(ports: &'static [PortInfo]) -> Self {
        Self(ports)
    }

    /// The ports.
    #[must_use]
    pub const fn ports(self) -> &'static [PortInfo] {
        self.0
    }

    /// The number of port indices (array elements count one each); a constant expression, so the generated code
    /// checks its ports' count at compile time.
    #[must_use]
    pub const fn count(self) -> usize {
        let (mut count, mut ports) = (0, self.0);
        while let [first, rest @ ..] = ports {
            count += first.count;
            ports = rest;
        }
        count
    }

    /// The port of index `index` and the element within it (0 for a single port): names an output port in the
    /// machine's profile.
    #[must_use]
    pub fn locate(self, index: usize) -> Option<(PortInfo, usize)> {
        let mut first = 0;
        for &info in self.0 {
            if index < first + info.count {
                return Some((info, index - first));
            }
            first += info.count;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOUR: PortList = PortList::new(&[
        PortInfo::wired("irq", 1),
        PortInfo::wired("kernel_clock", 1),
        PortInfo::wired("lines", 4),
        PortInfo::wired("tx", 1),
    ]);

    /// A port list counts every element of an array port, in a constant.
    #[test]
    fn a_port_list_counts_its_ports_in_a_constant() {
        const COUNT: usize = FOUR.count();
        assert_eq!(COUNT, 7, "irq, kernel_clock, four lines, tx");
        assert_eq!(PortList::new(&[]).count(), 0);
        let four = FOUR;
        assert_eq!(four.count(), 7, "counted at run time too");
    }

    #[test]
    fn port_lists_describe_names_and_counts() {
        let irq = FOUR.ports()[0];
        assert_eq!((irq.name(), irq.count()), ("irq", 1));
        assert!(format!("{FOUR:?}").contains("kernel_clock"));
        let rx = PortInfo::wired("rx", 2);
        assert_eq!((rx.name(), rx.count()), ("rx", 2), "made at run time too");
    }

    #[test]
    fn port_lists_locate_array_elements_one_each() {
        let (lines, element) = FOUR.locate(4).unwrap();
        assert_eq!((lines.name(), element), ("lines", 2));
        assert_eq!(FOUR.locate(6).map(|(p, e)| (p.name(), e)), Some(("tx", 0)));
        assert!(FOUR.locate(7).is_none());
    }

    /// The supply and the reset line default to a running model and convert from their plain values.
    #[test]
    fn power_and_reset_default_to_running_and_convert_from_bool() {
        assert!(Power::default().is_on() && !Power::Off.is_on());
        assert!(!Reset::default().is_asserted() && Reset::Asserted.is_asserted());
        assert_eq!(
            (Power::from(true), Power::from(false)),
            (Power::On, Power::Off)
        );
        assert_eq!(
            (Reset::from(true), Reset::from(false)),
            (Reset::Asserted, Reset::Released)
        );
    }
}
