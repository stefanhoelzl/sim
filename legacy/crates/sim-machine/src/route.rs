//! The key of the CPU's place index (mmio.md "The routed path"): every attribute value of the CPU's slow path in one
//! word ([`Key`]).

use sim_periph::{AccessKind, Size};

/// The key bits that every entry compares: address, width, direction.
const BASE: u64 = 0xFFFF_FFFF | 7 << 32 | 1 << 35;
/// The privilege bit of a key.
const PRIVILEGED: u64 = 1 << 36;
/// The access-kind bits of a key.
const KIND: u64 = 3 << 37;

/// An access key: every attribute value of the CPU's slow path in one word (address, width, store, privileged,
/// access kind; never 0: the width is at least one byte).
#[derive(Clone, Copy)]
pub(crate) struct Key {
    full: u64,
}

impl Key {
    /// The key of an access of `size` at `addr` (a store if `store`) with the privilege `privileged`, made for
    /// `kind`.
    #[inline]
    pub(crate) fn new(
        addr: u32,
        size: Size,
        store: bool,
        privileged: bool,
        kind: AccessKind,
    ) -> Self {
        Self {
            full: u64::from(addr)
                | u64::from(size.bytes()) << 32
                | u64::from(store) << 35
                | u64::from(privileged) << 36
                | (kind as u64) << 37,
        }
    }

    /// The key and its entry number in the CPU's place index: the word address's bits 2 to 8 folded with bits 9 to 15
    /// and 16 to 22, so the registers of windows at aligned bases and of channels at power-of-two strides spread, then
    /// the direction. An entry compares the key's bits [`Key::place_mask`] gives.
    #[inline]
    pub(crate) const fn place_key(self) -> (u64, u8) {
        let bytes = self.full.to_le_bytes();
        let word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) >> 2;
        let [folded, ..] = (word ^ (word >> 7) ^ (word >> 14)).to_le_bytes();
        // Bit 35, the store, is bit 3 of the key's fifth byte.
        (self.full, (folded << 1) | ((bytes[4] >> 3) & 1))
    }

    /// The key bits an entry of the place index compares: address, width, and direction, and, for a place kept for
    /// an attribute value (`keyed`), every attribute bit of the CPU's slow path (privilege and access kind; its
    /// security domain and debug attribute are the same for every such access).
    #[inline]
    pub(crate) const fn place_mask(keyed: bool) -> u64 {
        if keyed {
            BASE | PRIVILEGED | KIND
        } else {
            BASE
        }
    }
}
