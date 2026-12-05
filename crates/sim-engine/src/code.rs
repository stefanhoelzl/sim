//! The core's code tracking (specs/planned/memory-access/bus.md, "How it works"): the marks of the halfwords the
//! translator fetched, by address, and the key of the code; the core's write of one transfer, which tests the marks
//! before the bus's write, and the fetch the translator reads code through.
//!
//! ```text
//!  write ──► Code::covers(t)? ──no──► Bus::write(t)
//!                │ yes, cold
//!                ▼
//!   peek, Bus::write, peek: changed? ──► fresh key, no mark
//! ```
//!
//! The marks are a view of the chip's description of their own, beside the bus's tree: its executable windows cut at
//! each 16 MB line by [`parts`]. Per 16 MB with an executable part, one area of bits, a bit per halfword, spans from the
//! lowest first byte of those parts to the highest last byte; per 16 MB, a flag says whether a halfword there is
//! marked, and an index names its area.

use core::sync::atomic::{AtomicU64, Ordering};

use sim::memory::{Bus, BusFault, Chip, ExecutableMemory, Transfer, Width, parts};
use sim::time::Instant;
use sim::{AccessKind, Fault, FaultKind, Fetch};

/// The next number a [`CodeKey`] takes, one counter for the process.
static NEXT_KEY: AtomicU64 = AtomicU64::new(0);

/// The key of the code a core holds, which it keeps while that code stays.
///
/// A new core, a clone, `Core::bus_mut`, and a write that changes translated code take a fresh one, so no two cores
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

/// The bits of the executable parts of one 16 MB: a bit per halfword from `base`.
#[derive(Debug)]
struct Area {
    base: u32,
    bits: Vec<u64>,
}

impl Area {
    /// The bit of the halfword at `addr`, its word in the bits and its place in that word; past the area, a word the
    /// bits don't hold.
    const fn bit(&self, addr: u32) -> (usize, u32) {
        let halfword = addr.wrapping_sub(self.base) / 2;
        ((halfword / 64) as usize, halfword % 64)
    }
}

/// The code tracking of a core: the marks by address and the key of its code.
#[derive(Debug)]
pub(crate) struct Code {
    key: CodeKey,
    /// Per 16 MB: whether a halfword in it is marked.
    marked: [bool; 256],
    /// Per 16 MB with an executable part: the index of its area.
    area: [u8; 256],
    areas: Vec<Area>,
}

impl Code {
    /// No mark and a fresh key for the executable `windows`, each its base and its size.
    pub(crate) fn new(windows: &[(u32, u32)]) -> Self {
        let mut spans: [Option<(u32, u32)>; 256] = [None; 256];
        for part in windows.iter().flat_map(|&(base, size)| parts(base, size)) {
            let (first, last) = (*part.start(), *part.end());
            let span = &mut spans[(first >> 24) as usize];
            *span = Some(span.map_or((first, last), |(low, high)| {
                (low.min(first), high.max(last))
            }));
        }
        let mut area = [0; 256];
        let mut areas = Vec::new();
        let regions = spans
            .iter()
            .enumerate()
            .filter_map(|(r, span)| span.map(|s| (r, s)));
        // At most 256 regions have an area, so every index fits a byte.
        for (index, (region, (base, last))) in (0..=u8::MAX).zip(regions) {
            area[region] = index;
            let halfwords = (last - base) / 2 + 1;
            areas.push(Area {
                base,
                bits: vec![0; halfwords.div_ceil(64) as usize],
            });
        }
        Self {
            key: CodeKey::fresh(),
            marked: [false; 256],
            area,
            areas,
        }
    }

    /// The key of the code.
    pub(crate) const fn key(&self) -> CodeKey {
        self.key
    }

    /// The area of the 16 MB of `addr`, which has an executable part.
    fn area(&self, addr: u32) -> &Area {
        &self.areas[usize::from(self.area[(addr >> 24) as usize])]
    }

    /// Whether a halfword of `transfer` is marked. A transfer is naturally aligned and every area's base a multiple of
    /// 4 (invariant `even-ends`, helper.md, "Invariants not enforced by types"), so its one or two halfwords lie in one
    /// word of the bits: one load and one mask, and only where its 16 MB's flag is set.
    #[inline]
    pub(crate) fn covers(&self, transfer: Transfer) -> bool {
        self.marked[(transfer.addr() >> 24) as usize] && self.covers_bits(transfer)
    }

    /// The bits' test of [`Code::covers`], in a 16 MB with a mark, so with an area.
    #[inline]
    fn covers_bits(&self, transfer: Transfer) -> bool {
        let area = self.area(transfer.addr());
        let (word, bit) = area.bit(transfer.addr());
        let halfwords = transfer.width().bytes().div_ceil(2);
        let bits = area.bits.get(word).copied().unwrap_or(0);
        bits >> bit & ((1 << halfwords) - 1) != 0
    }

    /// Marks the halfwords of the fetch of `width` at `addr`, which an executable window holds.
    fn mark(&mut self, addr: u32, width: Width) {
        for halfword in (0..width.bytes()).step_by(2).map(|k| addr.wrapping_add(k)) {
            let region = (halfword >> 24) as usize;
            let index = usize::from(self.area[region]);
            let (word, bit) = self.areas[index].bit(halfword);
            self.areas[index].bits[word] |= 1 << bit;
            self.marked[region] = true;
        }
    }

    /// Whether the halfword at `addr` is marked: the read-only seam of the marks.
    pub(crate) fn marked(&self, addr: u32) -> bool {
        self.marked[(addr >> 24) as usize] && {
            let area = self.area(addr);
            let (word, bit) = area.bit(addr);
            area.bits.get(word).is_some_and(|bits| bits >> bit & 1 == 1)
        }
    }

    /// A change of the code: a fresh key, and every mark and flag cleared, since no translation is kept.
    pub(crate) fn changed(&mut self) {
        self.key = CodeKey::fresh();
        if self.marked.contains(&true) {
            for area in &mut self.areas {
                area.bits.fill(0);
            }
            self.marked = [false; 256];
        }
    }
}

/// The executable windows of the chip `C`: those whose target has a `peek`.
pub(crate) fn executable<C: Chip>() -> Vec<(u32, u32)> {
    C::TARGETS
        .iter()
        .filter(|t| t.peek.is_some())
        .map(|t| (t.base, t.size))
        .collect()
}

/// The core's write of `value` in `transfer` at the instant `at`: the test of the marks, then the bus's write; over a
/// mark, the cold compare. A write that changes translated code takes a fresh key and sets `changed`, the context's
/// flag, which the generated code reads after the store.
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
    if !code.covers(transfer) {
        return bus.write(transfer, value, at);
    }
    if write_marked(code, bus, transfer, value, at())? {
        *changed = 1;
    }
    Ok(())
}

/// The write of [`write`] over a marked halfword: the content before and after it compared, and where it changed, a
/// change of the code.
#[cold]
#[inline(never)]
fn write_marked<C: Chip>(
    code: &mut Code,
    bus: &mut Bus<C>,
    transfer: Transfer,
    value: u32,
    at: Instant,
) -> Result<bool, BusFault> {
    let peek = |bus: &Bus<C>| bus.peek(transfer.addr(), transfer.width());
    let before = peek(bus);
    bus.write(transfer, value, || at)?;
    let changed = before != peek(bus);
    if changed {
        code.changed();
    }
    Ok(changed)
}

/// What the translator reads code through: the bus's content, each halfword read marked in the core's code.
pub(crate) struct Fetching<'a> {
    pub(crate) code: &'a mut Code,
    pub(crate) bus: &'a dyn ExecutableMemory,
}

impl Fetch for Fetching<'_> {
    fn fetch(&mut self, addr: u32, width: Width) -> Result<u32, Fault> {
        let word = self
            .bus
            .peek(addr, width)
            .map_err(|BusFault { .. }| Fault {
                kind: FaultKind::Bus,
                addr,
                access: AccessKind::Fetch,
            })?;
        self.code.mark(addr, width);
        Ok(word)
    }
}
