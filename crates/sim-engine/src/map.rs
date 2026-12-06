//! The chip's memory map for the translator (specs/planned/memory-access/fast-path.md, "The plain ranges"): the plain
//! ranges of its targets' shapes, those adjacent in guest addresses with the same access merged; the memories, the
//! merged ranges of 64 KiB or more, which the code tests at each access site, read-write first, then the larger before
//! the smaller, the first [`MEMORIES`] of them; and the small ranges, the rest, by address, which the routines serve
//! ([`crate::routine`]) from their table.
//!
//! ```text
//!  Target::shape ──► Shape::plain ──► merged by guest address and access ──┬► memories (>= 64 KiB), the first 8
//!                                                                          └► small ranges, by address
//!  entry ──► refresh: the region's address, each memory's limits, each small range's table entry; a write's limit
//!            below its targets' translated code
//! ```
//!
//! The merge is exact: the bus lays the targets' bytes out in guest-address order with no gap, so ranges adjacent in
//! guest addresses are adjacent in the region. The rule reads lengths and accesses, never a kind of target.

use sim::MapRange;
use sim::memory::{Bus, Chip, MapAccess, Shape, TargetId, Width};

use crate::code::Code;
use crate::native::{self, Context, MapWords};

/// The memories the context holds words for; a chip's others are small ranges.
pub(crate) const MEMORIES: usize = 8;

/// The fewest bytes of a memory.
const LARGE: u32 = 64 << 10;

/// The bytes of the region a memory's code reaches, at a 32-bit signed displacement from its address
/// ([`MapRange::at`]); a range past them goes to the routines, which hold its host address.
const REACH: u64 = i32::MAX as u64;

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
fn limits(bytes: u32) -> [u32; 3] {
    WIDTHS.map(|width| bytes.saturating_add(1).saturating_sub(width.bytes()))
}

/// The bytes of an entry of the routines' table: the host address of a small range's first byte, then its limits, a
/// read's then a write's, per width ([`MapRange::limit`]).
pub(crate) const ENTRY: usize = 32;

/// A small range's entry of the routines' table, as last computed, and whether the arena holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Entry {
    bytes: [u8; ENTRY],
    written: bool,
}

impl Entry {
    /// Takes the host address `host` and the limits `words`; not written where they changed.
    fn set(&mut self, host: u64, words: MapWords) {
        let mut bytes = [0; ENTRY];
        bytes[..8].copy_from_slice(&host.to_le_bytes());
        let limits = words.read.iter().chain(&words.write);
        for (at, limit) in bytes[8..].as_chunks_mut::<4>().0.iter_mut().zip(limits) {
            *at = limit.to_le_bytes();
        }
        if bytes != self.bytes {
            *self = Self {
                bytes,
                written: false,
            };
        }
    }
}

/// The chip's map and what its refresh last wrote.
#[derive(Debug, Default)]
pub(crate) struct Map {
    /// The memories, in the order the code tests them.
    pub(crate) memories: Vec<Source>,
    /// The small ranges, by address.
    pub(crate) small: Vec<Source>,
    /// Per memory, then per small range, per part: the bytes below its target's translated range at the last refresh.
    lows: Vec<Vec<u32>>,
    /// Per small range: its table entry.
    entries: Vec<Entry>,
    /// Per target, by its id: the read-write ranges it has a part in, by their index among the memories, then the
    /// small ranges.
    writers: Vec<Vec<usize>>,
    /// The small ranges whose entries the arena doesn't hold, each once: [`Map::write_table`] visits only them. Its
    /// capacity, every small range, set at the map's creation, so that a push never allocates.
    unwritten: Vec<usize>,
}

impl Map {
    /// The map of the chip `C`.
    pub(crate) fn of<C: Chip>() -> Self {
        Self::from_sources(merged(&targets::<C>()))
    }

    /// The map of the merged plain ranges `sources`: the first [`MEMORIES`] of 64 KiB or more whose bytes the code
    /// reaches, read-write first, then the larger before the smaller, as memories; the others as small ranges, by
    /// address.
    fn from_sources(sources: Vec<Source>) -> Self {
        let (mut memories, mut small): (Vec<Source>, Vec<Source>) =
            sources.into_iter().partition(|source| {
                source.len >= LARGE && u64::from(source.at) + u64::from(source.len) <= REACH
            });
        memories.sort_by_key(|source| {
            (
                source.access != MapAccess::ReadWrite,
                core::cmp::Reverse(source.len),
            )
        });
        small.extend(memories.drain(MEMORIES.min(memories.len())..));
        small.sort_by_key(|source| source.base);
        let lows = memories
            .iter()
            .chain(&small)
            .map(|source| vec![u32::MAX; source.parts.len()])
            .collect();
        let entries = vec![Entry::default(); small.len()];
        let unwritten = (0..small.len()).collect();
        let mut writers: Vec<Vec<usize>> = Vec::new();
        let parts = memories
            .iter()
            .chain(&small)
            .enumerate()
            .filter(|(_, source)| source.access == MapAccess::ReadWrite)
            .flat_map(|(k, source)| {
                source
                    .parts
                    .iter()
                    .map(move |part| (usize::from(part.id), k))
            });
        for (id, k) in parts {
            writers.resize_with(writers.len().max(id + 1), Vec::new);
            writers[id].push(k);
        }
        Self {
            memories,
            small,
            lows,
            entries,
            writers,
            unwritten,
        }
    }

    /// The memories as the code reads them: each with the context offsets of its limits.
    pub(crate) fn ranges(&self) -> Vec<MapRange> {
        self.memories
            .iter()
            .enumerate()
            .map(|(k, source)| MapRange {
                base: source.base,
                len: source.len,
                access: source.access,
                at: source.at,
                read_limit: core::array::from_fn(|w| native::limit_at(k, false, w)),
                write_limit: core::array::from_fn(|w| native::limit_at(k, true, w)),
            })
            .collect()
    }

    /// Writes into `context` the region's address `region` and the memories' limits, and computes the small ranges'
    /// table entries, a write's limit below the code `code` translated from its targets: every word where `all`, else
    /// only those whose write limits moved since the last refresh, which only a translation lowers: it visits only the
    /// read-write ranges of the targets with translated code ([`Code::translated`]).
    pub(crate) fn refresh(&mut self, context: &mut Context, region: u64, code: &Code, all: bool) {
        if all {
            context.region = region;
            for k in 0..self.memories.len() + self.small.len() {
                self.visit((context, region), code, k, true);
            }
            return;
        }
        for id in code.translated() {
            self.visit_target((context, region), code, id);
        }
    }

    /// The read-write ranges of the target of id `id` visited, their words written where their write limits moved.
    fn visit_target(&mut self, (context, region): (&mut Context, u64), code: &Code, id: usize) {
        for j in 0..self.writers.get(id).map_or(0, Vec::len) {
            let k = self.writers[id][j];
            self.visit((context, region), code, k, false);
        }
    }

    /// The words of the range `k`, among the memories then the small ranges, written into `context` (the region's
    /// address `region`) where `all` or where its write limit moved.
    fn visit(&mut self, (context, region): (&mut Context, u64), code: &Code, k: usize, all: bool) {
        let memories = self.memories.len();
        let source = self
            .memories
            .get(k)
            .unwrap_or_else(|| &self.small[k - memories]);
        let writes = source.access == MapAccess::ReadWrite;
        if !(writes && moved(source, &mut self.lows[k], code) || all) {
            return;
        }
        let write = if writes {
            limits(writable(source, &self.lows[k]))
        } else {
            [0; 3]
        };
        let words = MapWords {
            read: limits(source.len),
            write,
        };
        match k.checked_sub(memories) {
            None => context.map[k] = words,
            Some(j) => {
                let written = self.entries[j].written;
                self.entries[j].set(region + u64::from(source.at), words);
                if written && !self.entries[j].written {
                    self.unwritten.push(j);
                }
            }
        }
    }

    /// Writes each table entry the arena doesn't hold through `write`, with its offset in the table: only those of
    /// `unwritten`, which holds each such entry once and no other.
    pub(crate) fn write_table(&mut self, mut write: impl FnMut(usize, [u8; ENTRY])) {
        for k in self.unwritten.drain(..) {
            let entry = &mut self.entries[k];
            write(k * ENTRY, entry.bytes);
            entry.written = true;
        }
    }
}

/// Whether the bytes below the translated range of a part of `source` moved since `lows`, which takes them.
fn moved(source: &Source, lows: &mut [u32], code: &Code) -> bool {
    let mut moved = false;
    for (part, low) in source.parts.iter().zip(lows) {
        let below = code.below(part.id, part.base);
        moved |= *low != below;
        *low = below;
    }
    moved
}

/// The bytes of `source` from its start that a write may reach, the parts' bytes below their translated ranges
/// `lows`: up to the first part whose code starts inside it.
fn writable(source: &Source, lows: &[u32]) -> u32 {
    let mut bytes = 0;
    for (part, &low) in source.parts.iter().zip(lows) {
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
        map.refresh(stack.context_mut(), 0x1000, &Code::new::<Every>(), true);
        let mut written = Vec::new();
        let mut write = |at, bytes| written.push((at, bytes));
        map.write_table(&mut write);
        map.write_table(&mut write);
        assert_eq!(of::<Ram<4>>(0x10).base, 0x10);
        let flash = written[0].1;
        assert_eq!(
            written.iter().map(|w| w.0).collect::<Vec<_>>(),
            [0, ENTRY, 2 * ENTRY]
        );
        assert_eq!(flash[..12], [0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
        assert_eq!(flash[20..], [0; 12]);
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
        let second = (
            layout[1].base,
            layout[1].read_limit[2],
            layout[1].write_limit[0],
        );
        let limits = (native::limit_at(1, false, 2), native::limit_at(1, true, 0));
        assert_eq!(second, (0x3000_0000, limits.0, limits.1));
    }

    /// A refresh writes the region's address and each memory's limits per width; a write's stop below the code
    /// translated from its part, and a refresh after a translation writes only the write limits that moved.
    #[test]
    fn a_write_limit_stops_below_the_translated_code_of_its_part() {
        let mut map = Map::of::<Every>();
        let mut stack = CodeStack::new(0).expect("a code stack maps");
        let mut code = Code::new::<Every>();
        let id = |addr| TargetId::holding::<Every>(addr).expect("a window holds the address");
        code.widen(id(0x2000_8100), 0x2000_8100, Width::W16);
        map.refresh(stack.context_mut(), 0x1000, &code, true);
        let context = stack.context_mut();
        assert_eq!(context.region, 0x1000);
        assert_eq!(context.map[0].read, [0x2_0000, 0x1_FFFF, 0x1_FFFD]);
        assert_eq!(context.map[0].write, [0x8100, 0x80FF, 0x80FD]);
        assert_eq!(context.map[1].write, [0x1_0000, 0xFFFF, 0xFFFD]);
        context.map[1].write = [0; 3];
        code.widen(id(0x2000_0010), 0x2000_0010, Width::W32);
        map.refresh(stack.context_mut(), 0x2000, &code, false);
        let context = stack.context_mut();
        assert_eq!(
            (context.region, context.map[0].write),
            (0x1000, [0x10, 0xF, 0xD])
        );
        assert_eq!(context.map[1].write, [0; 3]);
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
        let mut code = Code::new::<Every>();
        let id = TargetId::holding::<Every>(0x2000_0000).expect("a window holds the address");
        code.widen(id, 0x2000_0000, Width::W16);
        assert_eq!(code.below(id, 0x2000_0000), 0);
        assert_eq!(code.below(id, 0x2000_0004), u32::MAX);
        assert_eq!(limits(0), [0; 3]);
    }
}
