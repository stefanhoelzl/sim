//! Memory/bus access attributes shared by every access path: the IR, the core model, the machine and the
//! peripherals (one [`crate::Attrs`] for all of them, machine-description.md "Access path").

use serde::{Deserialize, Serialize};

/// The size of a memory or bus access.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Size {
    /// 8-bit access.
    Byte,
    /// 16-bit access.
    Half,
    /// 32-bit access.
    Word,
}

impl Size {
    /// Width in bytes.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Byte => 1,
            Self::Half => 2,
            Self::Word => 4,
        }
    }

    /// Width in bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.bytes() * 8
    }

    /// Mask of the bits an access of this size carries (in the low lanes).
    #[must_use]
    pub const fn mask(self) -> u32 {
        match self {
            Self::Byte => 0xFF,
            Self::Half => 0xFFFF,
            Self::Word => 0xFFFF_FFFF,
        }
    }

    /// The byte lanes an access of this size at `addr` addresses in its 32-bit word, as a bit mask in register
    /// position (`addr & 3` is the first lane): a byte at lane 1 is `0x0000_FF00`.
    #[must_use]
    pub const fn lanes_at(self, addr: u32) -> u32 {
        self.mask() << ((addr & 3) * 8)
    }
}

/// Why a memory access happens; the core model derives fault status from it (core-machine.md).
///
/// A bus access
/// carries it in its attributes ([`crate::Attrs::kind`]). The privilege of an access is not its kind but another
/// attribute ([`crate::Attrs::privilege`]): an Arm `LDRT` is a `Data` access made unprivileged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AccessKind {
    /// Ordinary load or store.
    Data,
    /// Instruction fetch that reaches the bus (translation of code on a page the machine must see,
    /// machine-description.md "Deferred writers"; other fetches read guest memory directly).
    Fetch,
    /// Exception stacking / unstacking.
    Stack,
    /// Vector table fetch.
    VectorFetch,
}

/// The bus master that makes an access (the CPU, a DMA controller, the debug access port), filled in by the
/// machine; the framework only carries it.
///
/// It names the master's slot and the index of the port the access leaves through, the same two values as the
/// access path's `MasterPort`, which converts from and into it without loss. The old access path compares masters
/// by their slot ([`MasterId::index`]), so the accesses on every port of a master are that master's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MasterId {
    slot: u32,
    port: usize,
}

impl MasterId {
    /// The master in slot `index`, on its port 0 (a master with one port uses index 0).
    #[must_use]
    pub const fn new(index: u32) -> Self {
        Self::with_port(index, 0)
    }

    /// Port `port` of the master in slot `slot` (the framework's: the core with its second port, the harness's
    /// other ports).
    #[doc(hidden)]
    #[must_use]
    pub const fn with_port(slot: u32, port: usize) -> Self {
        Self { slot, port }
    }

    /// The master index: its slot.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.slot
    }

    /// The index of the port the access leaves through in the master's group of ports (the framework's: the
    /// conversion into `MasterPort`).
    #[doc(hidden)]
    #[must_use]
    pub const fn port(self) -> usize {
        self.port
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_know_their_width_and_mask() {
        assert_eq!(
            (Size::Byte.bytes(), Size::Byte.bits(), Size::Byte.mask()),
            (1, 8, 0xFF)
        );
        assert_eq!(
            (Size::Half.bytes(), Size::Half.bits(), Size::Half.mask()),
            (2, 16, 0xFFFF)
        );
        assert_eq!(
            (Size::Word.bytes(), Size::Word.bits(), Size::Word.mask()),
            (4, 32, 0xFFFF_FFFF)
        );
    }

    #[test]
    fn lanes_are_in_register_position() {
        assert_eq!(Size::Byte.lanes_at(0x4001_3801), 0x0000_FF00);
        assert_eq!(Size::Half.lanes_at(0x4001_3802), 0xFFFF_0000);
        assert_eq!(Size::Word.lanes_at(0x4001_3804), 0xFFFF_FFFF);
        assert_eq!(
            Size::Byte.lanes_at(7),
            0xFF00_0000,
            "only the offset in the word counts"
        );
    }

    #[test]
    fn a_master_is_its_slot_and_the_port_of_its_access() {
        let second = MasterId::with_port(3, 1);
        assert_eq!((second.index(), second.port()), (3, 1));
        assert_eq!(
            MasterId::new(3),
            MasterId::with_port(3, 0),
            "a master made from its slot is on port 0"
        );
        assert_ne!(second, MasterId::new(3), "two ports of one master differ");
    }
}
