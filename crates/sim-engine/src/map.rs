//! The chip's memory map for the translator (specs/architecture/access-site.md, "The map"): the plain
//! ranges of its targets' shapes, those adjacent in guest addresses with the same access merged; the memories, the
//! merged ranges of 64 KiB or more, which the code tests at each access site, read-write first, then the larger before
//! the smaller, the first [`MEMORIES`] of them; and the small ranges, the rest, by address, which the routines serve
//! ([`crate::routine`]) from their table.
//!
//! ```text
//!  Target::shape ──► Shape::plain ──► merged by guest address and access ──┬► memories (>= 64 KiB), the first 8
//!                                                                          └► small ranges, by address
//!  entry, a new bus or code key ──► refresh: each memory's host address, each small range's table entry
//!  translation ──► write limits from the hulls of the bus's translated code (specs/architecture/access-site.md)
//!  a set or a release of an interceptor's range ──► the bytes that lie free below the ranges, at the next run's start
//! ```
//!
//! The merge is exact: the bus lays the targets' bytes out in guest-address order with no gap, so ranges adjacent in
//! guest addresses are adjacent in the region. The rule reads lengths and accesses, never a kind of target.

use sim::memory::{Bus, Chip, MapAccess, Shape, TargetId, Width};
use sim::{BlockOut, MapRange};

use crate::code::Code;
use crate::native::{self, Context};

/// The memories the context holds words for; a chip's others are small ranges.
pub(crate) const MEMORIES: usize = 8;

/// The fewest bytes of a memory.
const LARGE: u32 = 64 << 10;

/// The widths, in the order of the limits ([`MapRange::limit`]).
const WIDTHS: [Width; 3] = [Width::W8, Width::W16, Width::W32];

/// A part of a merged plain range: one target's plain range, its target and its guest addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    id: TargetId,
    base: u32,
    len: u32,
}

/// A merged plain range: its guest addresses, its access, the offset of its bytes in the region, its parts in
/// guest-address order, and the guest addresses `[lo, hi)` of its targets' windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    pub(crate) base: u32,
    pub(crate) len: u32,
    pub(crate) access: MapAccess,
    pub(crate) at: u32,
    parts: Vec<Part>,
    pub(crate) window: (u32, u64),
}

/// A target as the map reads it: its id, its window's base, its shape, and the offset of its bytes in the region.
type Placed = (TargetId, u32, Shape, u32);

/// The targets of `C` that have a window, as the map reads them.
fn targets<C: Chip>() -> Vec<Placed> {
    C::TARGETS
        .iter()
        .enumerate()
        .filter_map(|(index, target)| {
            let at = Bus::<C>::at(index);
            TargetId::holding::<C>(target.base).map(|id| (id, target.base, target.shape, at))
        })
        .collect()
}

/// The plain ranges of `targets`, sorted by base, those adjacent in guest addresses with the same access merged.
fn merged(targets: &[Placed]) -> Vec<Source> {
    let mut sources: Vec<Source> = Vec::new();
    for &(id, base, shape, at) in targets {
        let window = (base, u64::from(base) + u64::from(shape.size()));
        for plain in shape.plain() {
            let part = Part {
                id,
                base: base.wrapping_add(plain.start),
                len: plain.end - plain.start,
            };
            match sources.last_mut() {
                Some(last)
                    if last.access == plain.access
                        && u64::from(last.base) + u64::from(last.len) == u64::from(part.base) =>
                {
                    last.len += part.len;
                    last.parts.push(part);
                    last.window.1 = window.1;
                }
                _ => sources.push(Source {
                    base: part.base,
                    len: part.len,
                    access: plain.access,
                    at: at + plain.start,
                    parts: vec![part],
                    window,
                }),
            }
        }
    }
    sources
}

/// The limits per width of the offset of an access to `bytes` bytes: `o < limit` where its last byte is inside.
pub(crate) fn limits(bytes: u32) -> [u32; 3] {
    WIDTHS.map(|width| bytes.saturating_add(1).saturating_sub(width.bytes()))
}

/// The words of a memory and a direction in the context ([`sim::Layout::limits`]), for accesses to `bytes` bytes: a limit
/// for each width, and one for a frame.
pub(crate) fn words(bytes: u32) -> [u32; 4] {
    let [w8, w16, w32] = limits(bytes);
    let frame = bytes.saturating_add(1).saturating_sub(BlockOut::FRAME);
    [w8, w16, w32, frame]
}

/// The bytes of an entry of the routines' table, [`TableEntry`].
pub(crate) const ENTRY: usize = size_of::<TableEntry>();

/// A small range's entry of the routines' table: the host address of its first byte, what a routine's leaf reads; its
/// limits are immediates of the leaf.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TableEntry {
    pub(crate) host: u64,
}

/// The chip's map and what its refresh last wrote.
#[derive(Debug, Default)]
pub(crate) struct Map {
    /// The memories, in the order the code tests them.
    pub(crate) memories: Vec<Source>,
    /// The small ranges, by address.
    pub(crate) small: Vec<Source>,
    /// Per small range: its table entry as last computed, 0 until the first refresh.
    entries: Vec<TableEntry>,
    /// The small ranges whose entries the arena doesn't hold, each once: [`Map::write_table`] visits only them. Its
    /// capacity, every small range, set at the map's creation, so that a push never allocates.
    unwritten: Vec<usize>,
    /// Per range, the memories then the small ranges: its bytes below the interceptors' ranges as last taken, for reads
    /// and for writes; all of them on a chip that lists none.
    free: Vec<[u32; 2]>,
}

impl Map {
    /// The map of the chip `C`.
    pub(crate) fn of<C: Chip>() -> Self {
        Self::from_sources(merged(&targets::<C>()))
    }

    /// The map of the merged plain ranges `sources`: the first [`MEMORIES`] of 64 KiB or more, read-write first, then
    /// the larger before the smaller, as memories; the others as small ranges, by address.
    fn from_sources(sources: Vec<Source>) -> Self {
        let (mut memories, mut small): (Vec<Source>, Vec<Source>) =
            sources.into_iter().partition(|source| source.len >= LARGE);
        memories.sort_by_key(|source| {
            (
                source.access != MapAccess::ReadWrite,
                core::cmp::Reverse(source.len),
            )
        });
        small.extend(memories.drain(MEMORIES.min(memories.len())..));
        small.sort_by_key(|source| source.base);
        let entries = vec![TableEntry::default(); small.len()];
        let unwritten = Vec::with_capacity(small.len());
        let sources = memories.iter().chain(&small);
        let free = sources.map(|source| [source.len; 2]).collect();
        Self {
            memories,
            small,
            entries,
            unwritten,
            free,
        }
    }

    /// Takes the bytes that lie free below the ranges of the interceptors of `bus`.
    pub(crate) fn take_free<C: Chip>(&mut self, bus: &Bus<C>) {
        let sources = self.memories.iter().chain(&self.small);
        for (free, source) in self.free.iter_mut().zip(sources) {
            *free = [false, true].map(|write| bus.free((source.base, source.len), write));
        }
    }

    /// The free bytes of each memory, for reads and for writes.
    pub(crate) fn free_memories(&self) -> &[[u32; 2]] {
        &self.free[..self.memories.len()]
    }

    /// Whether an interceptor's range of reads, and one of writes, touches a small range.
    pub(crate) fn touched(&self) -> [bool; 2] {
        let small = self.free[self.memories.len()..].iter().zip(&self.small);
        small.fold([false; 2], |[read, write], (free, source)| {
            [read || free[0] < source.len, write || free[1] < source.len]
        })
    }

    /// The memories as the code reads them: each with the context offset of its host address.
    pub(crate) fn ranges(&self) -> Vec<MapRange> {
        self.memories
            .iter()
            .enumerate()
            .map(|(k, source)| MapRange {
                base: source.base,
                len: source.len,
                access: source.access,
                host: native::host_at(k),
            })
            .collect()
    }

    /// The ranges, the memories then the small ranges.
    pub(crate) fn len(&self) -> usize {
        self.memories.len() + self.small.len()
    }

    /// Writes into `context` the memories' host addresses, the region's address `region` plus their offsets, and
    /// computes the small ranges' table entries, keeping for [`Map::write_table`] those that changed: at a full refresh,
    /// where the bus, its region, or its code key changed.
    pub(crate) fn refresh(&mut self, context: &mut Context, region: u64) {
        for (host, source) in context.host.iter_mut().zip(&self.memories) {
            *host = region + u64::from(source.at);
        }
        for (k, source) in self.small.iter().enumerate() {
            let entry = TableEntry {
                host: region + u64::from(source.at),
            };
            if entry != self.entries[k] {
                self.entries[k] = entry;
                self.unwritten.push(k);
            }
        }
    }

    /// Writes each table entry the arena doesn't hold through `write`, with its offset in the table: only those of
    /// `unwritten`, which holds each such entry once and no other.
    pub(crate) fn write_table(&mut self, mut write: impl FnMut(usize, [u8; ENTRY])) {
        for k in self.unwritten.drain(..) {
            write(k * ENTRY, self.entries[k].host.to_le_bytes());
        }
    }

    /// The write limits per width of the memories, then the small ranges, from the hulls of `code`'s translated ranges,
    /// into `limits`, which holds room for every range, so that nothing allocates: a range's bytes below the hull of the
    /// first of its parts that holds code; none for a range plain for reads alone (`write-below-code`).
    pub(crate) fn write_limits(&self, code: &Code, limits: &mut Vec<[u32; 3]>) {
        limits.clear();
        for source in self.memories.iter().chain(&self.small) {
            let bytes = if source.access == MapAccess::ReadWrite {
                writable(source, code)
            } else {
                0
            };
            limits.push(self::limits(bytes));
        }
    }
}

/// The bytes of `source` from its start that a write may reach: its parts' bytes below their targets' hulls, up to the
/// first part whose code starts inside it.
fn writable(source: &Source, code: &Code) -> u32 {
    let mut bytes = 0;
    for part in &source.parts {
        let low = code.below(part.id, part.base);
        bytes += low.min(part.len);
        if low < part.len {
            break;
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use sim::memory::{Access, BusFault, CallbackRange, MemoryView, Target, View};
    use sim_model_bench::memory::{Flash, Ram};

    use super::*;
    use crate::native::CodeStack;

    /// A window of 128 KiB whose first 64 KiB the bus holds, the rest a range whose callbacks refuse every access.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Half;

    impl MemoryView for Half {
        const SIZE: u32 = 0x2_0000;
        const BACKED: u32 = 0x1_0000;
        const RANGES: &'static [CallbackRange] = &[CallbackRange {
            start: 0x1_0000,
            end: 0x2_0000,
            read: true,
            write: true,
        }];

        fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
            Err(BusFault::new())
        }

        fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
            Err(BusFault::new())
        }
    }

    /// The small ranges of the test chip, by address: the flash and the last two RAMs, past the eight memories, each a
    /// window of its own; a refresh computes their entries, which `write_table` writes once.
    #[test]
    fn the_ranges_past_the_memories_are_small_and_their_entries_written_once() {
        let mut map = Map::of::<Every>();
        let small: Vec<(u32, (u32, u64))> = map.small.iter().map(|s| (s.base, s.window)).collect();
        let window = |base: u32| (base, (base, u64::from(base) + 0x1_0000));
        assert_eq!(
            small,
            [
                window(0x0800_0000),
                window(0x300E_0000),
                window(0x3010_0000)
            ]
        );
        let mut stack = CodeStack::new(0).expect("a code stack maps");
        map.refresh(stack.context_mut(), 0x1000);
        let mut written = Vec::new();
        let mut write = |at, bytes| written.push((at, bytes));
        map.write_table(&mut write);
        map.refresh(stack.context_mut(), 0x1000);
        map.write_table(&mut write);
        assert_eq!(of::<Ram<4>>(0x10).base, 0x10);
        let flash = written[0].1;
        assert_eq!(
            written.iter().map(|w| w.0).collect::<Vec<_>>(),
            [0, ENTRY, 2 * ENTRY]
        );
        assert_eq!(flash, [0, 0x10, 0, 0, 0, 0, 0, 0]);
    }

    /// A target at `base` of the model `M` of a chip of no state.
    const fn of<M: MemoryView + Default>(base: u32) -> Target<()> {
        Target {
            base,
            shape: Shape::of::<M>(),
            read: |(), view, access| sim::memory::read(&mut M::default(), view, access),
            write: |(), view, access, value| {
                sim::memory::write(&mut M::default(), view, access, value)
            },
        }
    }

    /// The test chip: a flash, two RAMs and the backed half of a window side by side, and nine RAMs of 64 KiB apart.
    struct Every;

    impl Chip for Every {
        type State = ();
        const TARGETS: &'static [Target<()>] = &[
            of::<Flash<0x1_0000>>(0x0800_0000),
            of::<Ram<0x8000>>(0x2000_0000),
            of::<Ram<0x8000>>(0x2000_8000),
            of::<Half>(0x2001_0000),
            of::<Ram<0x1_0000>>(0x3000_0000),
            of::<Ram<0x1_0000>>(0x3002_0000),
            of::<Ram<0x1_0000>>(0x3004_0000),
            of::<Ram<0x1_0000>>(0x3006_0000),
            of::<Ram<0x1_0000>>(0x3008_0000),
            of::<Ram<0x1_0000>>(0x300A_0000),
            of::<Ram<0x1_0000>>(0x300C_0000),
            of::<Ram<0x1_0000>>(0x300E_0000),
            of::<Ram<0x1_0000>>(0x3010_0000),
        ];
    }

    /// The memories of the test chip: the RAMs and the half window merged, their bytes at the second target's offset
    /// in the region; read-write first, the larger first, the first eight; the flash, read-only, left out.
    #[test]
    fn the_memories_are_merged_read_write_first_the_larger_first_the_first_eight() {
        let map = Map::of::<Every>();
        let ranges: Vec<(u32, u32, MapAccess, u32)> = map
            .memories
            .iter()
            .map(|m| (m.base, m.len, m.access, m.at))
            .collect();
        let ram = |k: u32| {
            let (base, at) = (0x3000_0000 + 0x2_0000 * k, 0x3_0000 + 0x1_0000 * k);
            (base, 0x1_0000, MapAccess::ReadWrite, at)
        };
        let mut expected = vec![(0x2000_0000, 0x2_0000, MapAccess::ReadWrite, 0x1_0000)];
        expected.extend((0..7).map(ram));
        assert_eq!(ranges, expected);
        assert_eq!(map.memories[0].parts.len(), 3);
        let layout = map.ranges();
        let second = (layout[1].base, layout[1].host);
        assert_eq!(second, (0x3000_0000, native::host_at(1)));
    }

    /// A refresh writes each memory's host address, the region's plus its offset; a write's limit per width stops
    /// below the code translated from its part, a read-only range has none, and a translation lower in the part lowers
    /// it.
    #[test]
    fn a_write_limit_stops_below_the_translated_code_of_its_part() {
        let mut map = Map::of::<Every>();
        let mut stack = CodeStack::new(0).expect("a code stack maps");
        let mut code = Code::new();
        let id = |addr| TargetId::holding::<Every>(addr).expect("a window holds the address");
        code.widen(id(0x2000_8100), 0x2000_8100, Width::W16);
        assert!(code.fold(), "the first translation grows a hull");
        map.refresh(stack.context_mut(), 0x1000);
        assert_eq!(
            stack.context_mut().host[..2],
            [0x1000 + 0x1_0000, 0x1000 + 0x3_0000]
        );
        let mut limits = Vec::with_capacity(map.len());
        map.write_limits(&code, &mut limits);
        assert_eq!(limits[0], [0x8100, 0x80FF, 0x80FD]);
        assert_eq!(limits[1], [0x1_0000, 0xFFFF, 0xFFFD]);
        assert_eq!(limits[MEMORIES], [0; 3], "the flash, read-only");
        code.widen(id(0x2000_0010), 0x2000_0010, Width::W32);
        assert!(code.fold(), "a translation below grows the hull");
        map.write_limits(&code, &mut limits);
        assert_eq!(limits[0], [0x10, 0xF, 0xD]);
    }

    /// The test chip's targets read and write their bytes through the bus; the half window's callbacks refuse.
    #[test]
    fn the_test_chip_s_targets_read_and_write_through_the_bus() {
        let mut bus = Bus::<Every>::new(());
        let at = || sim::time::Instant::from_ps(0);
        let word = |addr| sim::memory::Transfer::new(addr, Width::W32).expect("an aligned word");
        bus.write(word(0x2000_0000), 7, at)
            .expect("the RAM takes a write");
        assert_eq!(bus.read(word(0x2000_0000), at).map(|(v, _)| v), Ok(7));
        assert_eq!(bus.read(word(0x2002_0000), at), Err(BusFault::new()));
        assert_eq!(bus.write(word(0x2002_0000), 7, at), Err(BusFault::new()));
    }

    /// No bytes are writable from a range's first byte where its code starts there; every byte of a part whose code
    /// lies below it; an access of no bytes has no limit.
    #[test]
    fn a_part_above_its_translated_code_is_writable_one_holding_it_none() {
        let mut code = Code::new();
        let id = TargetId::holding::<Every>(0x2000_0000).expect("a window holds the address");
        code.widen(id, 0x2000_0000, Width::W16);
        code.fold();
        assert_eq!(code.below(id, 0x2000_0000), 0);
        assert_eq!(code.below(id, 0x2000_0004), u32::MAX);
        assert_eq!(limits(0), [0; 3]);
    }
}
