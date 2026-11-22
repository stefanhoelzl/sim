//! The targets of the machine's accesses as the taps and the deferred writers' grants name them: a memory region, a
//! model's register window ([`Window`]), and the identity of each ([`TargetId`]); and the bytes of one target, in its
//! own coordinates ([`Span`]), which a tap or a grant covers whichever output (alias) reaches them.

use std::ops::Range;

use sim_engine::RegionKind;

/// A memory region as described: host-backed guest memory at `base`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Region {
    pub(crate) base: u32,
    pub(crate) size: u32,
    pub(crate) kind: RegionKind,
}

/// A model's register window as a target: its slot, whose instance serves the registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    /// The slot index.
    pub(crate) slot: usize,
}

/// The identity of an answering target: what an access reaches, whichever output (alias) it took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TargetId {
    /// Guest memory starting at this guest address.
    Memory(u32),
    /// The window of this slot.
    Window(usize),
}

/// Bytes of one answering target, in its coordinates (offsets from the start of its range).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) target: TargetId,
    pub(crate) offsets: Range<u64>,
}

impl Span {
    /// Whether the span holds a byte of the `len` bytes at `offset` of `target`.
    pub(crate) fn hits(&self, target: TargetId, offset: u32, len: u32) -> bool {
        let start = u64::from(offset);
        self.target == target
            && start < self.offsets.end
            && self.offsets.start < start + u64::from(len)
    }

    /// Whether the span holds a byte of `other`.
    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        self.target == other.target
            && other.offsets.start < self.offsets.end
            && self.offsets.start < other.offsets.end
    }
}
