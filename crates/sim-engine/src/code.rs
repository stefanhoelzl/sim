//! The core's code tracking (specs/planned/memory-access/code-tracking.md, "How it works"): per target of the chip's
//! description, the range of the bytes the translator read code from, and the key of the code; the core's write of one
//! transfer, which the bus answers with the id of a target with `peek` that accepted it, and the fetch the translator
//! reads code through.
//!
//! ```text
//!  write ──► Bus::write(t) ──► Some(id)? ──► ranges[id] holds t? ──yes──► wiped: fresh key, every range empty
//!  fetch ──► Bus::peek ──► ranges[TargetId::holding(addr)] widened
//! ```
//!
//! A write that a target ignores changes no code; one it accepts into its range discards the code, whether or not its
//! bytes changed: the core needs no content before the write.

use core::sync::atomic::{AtomicU64, Ordering};

use sim::memory::{Bus, BusFault, Chip, MAX_TARGETS, Peek, TargetId, Transfer, Width};
use sim::time::Instant;
use sim::{AccessKind, Fault, FaultKind, Fetch};

/// The next number a [`CodeKey`] takes, one counter for the process.
static NEXT_KEY: AtomicU64 = AtomicU64::new(0);

/// The key of the code a core holds, which it keeps while that code stays.
///
/// A new core, a clone, `Core::bus_mut`, and an accepted write into translated code take a fresh one, so no two cores
/// hold one key; a translator keeps the key its blocks were translated for. Firmware never observes it, so the
/// counter's values don't break determinism.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CodeKey(u64);

impl CodeKey {
    /// A key no core held before.
    fn fresh() -> Self {
        Self(NEXT_KEY.fetch_add(1, Ordering::Relaxed))
    }
}

/// The bytes a target's code was translated from, `[lo, lo + len)`, `lo` rounded down to a word; none where `len` is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Range {
    lo: u32,
    len: u32,
}

impl Range {
    /// Whether a naturally aligned transfer at `addr` touches the range: the range starts on a word, so a transfer of at
    /// most a word that starts below it ends at or below its start, and one touches it where its first byte lies in it.
    /// One subtraction and one compare.
    #[inline]
    pub(crate) const fn holds(self, addr: u32) -> bool {
        addr.wrapping_sub(self.lo) < self.len
    }

    /// The range widened over the `bytes` at `addr`, its start on a word: the hull of both, so that the bytes between
    /// two pieces of code lie in it too.
    pub(crate) fn widened(self, addr: u32, bytes: u32) -> Self {
        let lo = u64::from(addr & !3);
        let hi = u64::from(addr) + u64::from(bytes);
        let (lo, hi) = match self.len {
            0 => (lo, hi),
            len => {
                let (old_lo, old_hi) = (u64::from(self.lo), u64::from(self.lo) + u64::from(len));
                (lo.min(old_lo), hi.max(old_hi))
            }
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "lo is an address; hi - lo is clamped to u32::MAX"
        )]
        Self {
            lo: lo as u32,
            len: (hi - lo).min(u64::from(u32::MAX)) as u32,
        }
    }
}

/// The code tracking of a core: the translated range of each target, by its id, and the key of its code.
#[derive(Debug)]
pub(crate) struct Code {
    key: CodeKey,
    /// Per target of the description, by its id: its translated range. Inline, so that a constant id is a constant
    /// offset.
    ranges: [Range; MAX_TARGETS],
    /// The target of the chip whose window holds an address: `TargetId::holding` of the core's chip.
    holding: fn(u32) -> Option<TargetId>,
}

impl Code {
    /// No translated range and a fresh key, for the chip `C`.
    pub(crate) fn new<C: Chip>() -> Self {
        Self {
            key: CodeKey::fresh(),
            ranges: [Range::default(); MAX_TARGETS],
            holding: TargetId::holding::<C>,
        }
    }

    /// The key of the code.
    pub(crate) const fn key(&self) -> CodeKey {
        self.key
    }

    /// Whether the naturally aligned transfer at `addr` touches the translated range of the target `id`.
    #[inline]
    pub(crate) fn holds(&self, id: TargetId, addr: u32) -> bool {
        self.ranges[usize::from(id)].holds(addr)
    }

    /// Widens the range of the target `id` over the fetch of `width` at `addr`.
    pub(crate) fn widen(&mut self, id: TargetId, addr: u32, width: Width) {
        let range = &mut self.ranges[usize::from(id)];
        *range = range.widened(addr, width.bytes());
    }

    /// Whether the byte at `addr` lies in a translated range: the read-only seam of the tests.
    pub(crate) fn marked(&self, addr: u32) -> bool {
        self.ranges.iter().any(|range| range.holds(addr))
    }

    /// A change of the code: a fresh key, and every range emptied, since no translation is kept.
    pub(crate) fn changed(&mut self) {
        self.key = CodeKey::fresh();
        self.ranges = [Range::default(); MAX_TARGETS];
    }
}

/// The core's write of `value` in `transfer` at the instant `at`: the bus's write, then the test of the target's range;
/// where a target with `peek` accepted it inside its translated range, a change of the code, which sets `changed`, the
/// context's flag that the generated code reads after the store.
///
/// Generic over the chip alone, so that each branch is one chip's, whatever form of an access calls it
/// (`FAILED_APPROACHES.md`, "llvm-cov counts the best single instantiation").
///
/// # Errors
/// The [`BusFault`] of the bus's write.
#[inline]
pub(crate) fn write<C: Chip>(
    (code, bus): (&mut Code, &mut Bus<C>),
    (transfer, value): (Transfer, u32),
    at: impl Fn() -> Instant,
    changed: &mut u8,
) -> Result<(), BusFault> {
    if let Some(id) = bus.write(transfer, value, at)?
        && code.holds(id, transfer.addr())
    {
        code.changed();
        *changed = 1;
    }
    Ok(())
}

/// What the translator reads code through: the bus's content, each fetch widening its target's range in the core's
/// code.
pub(crate) struct Fetching<'a> {
    pub(crate) code: &'a mut Code,
    pub(crate) bus: &'a dyn Peek,
}

impl Fetch for Fetching<'_> {
    fn fetch(&mut self, addr: u32, width: Width) -> Result<u32, Fault> {
        let fault = Fault {
            kind: FaultKind::Bus,
            addr,
            access: AccessKind::Fetch,
        };
        let word = self
            .bus
            .peek(addr, width)
            .map_err(|BusFault { .. }| fault)?;
        // A peek that answered lies in a window, so the tree finds its target; no branch of its own here.
        let holding = self.code.holding;
        holding(addr).inspect(|&id| self.code.widen(id, addr, width));
        Ok(word)
    }
}

#[cfg(test)]
mod tests {
    use super::Range;

    /// The range of `len` bytes from `lo`.
    const fn range(lo: u32, len: u32) -> Range {
        Range { lo, len }
    }

    /// A range holds its first byte and its last, not the bytes beside it; an empty range holds none.
    #[test]
    fn a_range_holds_its_bytes_and_no_other() {
        let r = range(0x100, 0x10);
        let held = [0xFF, 0x100, 0x10F, 0x110].map(|addr| r.holds(addr));
        assert_eq!(held, [false, true, true, false]);
        let empty = Range::default();
        assert!(![0, 0x100, u32::MAX].iter().any(|&addr| empty.holds(addr)));
    }

    /// An empty range widens to the fetch, its start on a word; a range widens below, above, and across a gap to the
    /// hull of both.
    #[test]
    fn a_range_widens_to_the_hull_its_start_on_a_word() {
        assert_eq!(Range::default().widened(0x102, 2), range(0x100, 4));
        let r = range(0x100, 0x10);
        assert_eq!(r.widened(0xF6, 2), range(0xF4, 0x1C));
        assert_eq!(r.widened(0x110, 4), range(0x100, 0x14));
        assert_eq!(r.widened(0x200, 2), range(0x100, 0x102));
        assert_eq!(r.widened(0x104, 2), r);
        assert_eq!(Range::default().widened(u32::MAX - 1, 2).len, 4);
    }
}
