//! The parties of the test core on the wires of pins (testing.md "Ports of the test core"): the build joins a host
//! pin to each unconnected pin pair of a placed part that a typed handle was taken of, of the drive type of the pin's
//! wire, which the part's description lists ([`HostPin`]).

use std::any::TypeId;
use std::fmt;

use sim_periph::model::{Description, KindVisitor, PinDrive, PinKinds};

use crate::builder::MachineBuilder;

/// How the build adds a party on a wire of a pin pair of a placed part: a host pin of a drive type of the part's
/// description.
#[derive(Clone, Copy)]
pub struct HostPin(fn(&mut MachineBuilder, TypeId, &str) -> Option<usize>);

/// Its name only: the maker is generated code.
impl fmt::Debug for HostPin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HostPin")
    }
}

impl HostPin {
    /// The host pins of a part described by `D`.
    pub(crate) fn of<D: Description>() -> Self {
        Self(host_pin::<D>)
    }

    /// Adds the host pin `name` of the drive type `kind` to the pin nets of `b`; its node (`None`: the description
    /// has no pin pair of `kind`).
    pub(crate) fn add(self, b: &mut MachineBuilder, kind: TypeId, name: &str) -> Option<usize> {
        (self.0)(b, kind, name)
    }
}

/// The host pin `name` of the drive type `kind` of a part described by `D`, added to `b` ([`HostPin::add`]).
fn host_pin<D: Description>(b: &mut MachineBuilder, kind: TypeId, name: &str) -> Option<usize> {
    let mut find = HostKind {
        b,
        kind,
        name,
        node: None,
    };
    D::Drives::each(&mut find);
    find.node
}

/// Adds the host pin `name` of the drive type `kind` when it visits that type.
struct HostKind<'b> {
    b: &'b mut MachineBuilder,
    kind: TypeId,
    name: &'b str,
    node: Option<usize>,
}

impl KindVisitor for HostKind<'_> {
    fn kind<K: PinDrive>(&mut self) {
        let found = TypeId::of::<K>() == self.kind;
        self.node = self.node.or(found.then(|| self.b.pin_host::<K>(self.name)));
    }
}

#[cfg(test)]
mod tests {
    use super::HostPin;
    use crate::harness::{Bytes, TestMemory};

    #[test]
    fn a_host_pin_maker_shows_its_name() {
        assert_eq!(
            format!("{:?}", HostPin::of::<TestMemory<Bytes>>()),
            "HostPin"
        );
    }
}
