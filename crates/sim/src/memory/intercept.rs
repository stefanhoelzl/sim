//! The interceptors of a chip (specs/architecture/interceptors.md, "The catch-ups"): what a chip lists, the ranges that
//! they configure at run time, and the bytes that a catch-up reaches.

use core::fmt::Debug;
use core::ops::Range;

use super::table::{self, Table};
use super::view::load;
use super::{BusFault, CallbackRange, Hull, MAX_TARGETS, TargetId, Transfer, Width, is_called};
use crate::time::Instant;

/// A master of a chip that stands in the way of accesses: it configures ranges at run time
/// ([`View::intercept`](super::View::intercept)), and before an access that touches one the bus calls its catch-up. The
/// access then passes. A master's own transfers don't call its interceptor.
///
/// ```
/// use sim::memory::{
///     Access, AddressRange, Bus, BusFault, Bytes, CallbackRange, Chip, Interceptor, Master, MemoryView, Shape, Target,
///     Transfer, View, Width,
/// };
/// use sim::time::{Instant, SimDuration};
///
/// /// A lazy DMA: a write of its register starts the copy of four words from 0x200 to 0x300, one every 100 ps.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Copier {
///     start: Option<Instant>,
///     moved: u32,
/// }
///
/// /// The bytes that the copy writes, whose reads and writes call it, and those that it reads, whose writes do.
/// const RANGES: [AddressRange; 2] = [
///     AddressRange { start: 0x300, end: 0x310, read: true, write: true },
///     AddressRange { start: 0x200, end: 0x210, read: false, write: true },
/// ];
///
/// impl Copier {
///     /// The instant of the unit `unit`, from 1 on.
///     fn at(&self, unit: u32) -> Option<Instant> {
///         self.start.map(|start| start + SimDuration::from_ps(100 * u64::from(unit)))
///     }
///
///     /// The wake-up at the start, which sets the ranges, and at the last unit, which the bus has moved by then.
///     fn wake(&mut self, view: &mut View<'_>, now: Instant) {
///         if self.start.is_none() {
///             (self.start, self.moved) = (Some(now), 0);
///             RANGES.into_iter().for_each(|range| view.intercept(range));
///             view.wake_at(self.at(4));
///         } else {
///             RANGES.into_iter().for_each(|range| view.release(range));
///             self.start = None;
///         }
///     }
///
///     /// Moves the units due at or before `through`.
///     fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
///         while self.moved < 4 && self.at(self.moved + 1).is_some_and(|at| at <= through) {
///             let word = bytes.load(0x200 + 4 * self.moved, Width::W32).unwrap_or(0);
///             let _ = bytes.store(0x300 + 4 * self.moved, Width::W32, word);
///             self.moved += 1;
///         }
///     }
/// }
///
/// impl MemoryView for Copier {
///     const SIZE: u32 = 4;
///     const BACKED: u32 = 0;
///     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: true, write: true }];
///
///     /// The units moved: the bus caught the copy up before.
///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
///         Ok(self.moved)
///     }
///
///     fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, _: u32) -> Result<(), BusFault> {
///         view.wake_at(Some(access.instant().into()));
///         Ok(())
///     }
/// }
///
/// /// A page of memory.
/// struct Memory;
///
/// impl MemoryView for Memory {
///     const SIZE: u32 = 0x400;
///     const BACKED: u32 = 0x400;
///     const RANGES: &'static [CallbackRange] = &[];
///
///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
///         Err(BusFault::new())
///     }
///
///     fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
///         Err(BusFault::new())
///     }
/// }
///
/// struct Board;
///
/// impl Chip for Board {
///     type State = Copier;
///     const TARGETS: &'static [Target<Copier>] = &[
///         Target {
///             base: 0,
///             shape: Shape::of::<Memory>(),
///             read: |_, view, access| sim::memory::read(&mut Memory, view, access),
///             write: |_, view, access, value| sim::memory::write(&mut Memory, view, access, value),
///         },
///         Target { base: 0x400, shape: Shape::of::<Copier>(), read: sim::memory::read, write: sim::memory::write },
///     ];
///     const MASTERS: &'static [Master<Copier>] = &[Master {
///         target: 0x400,
///         wake: |copier, view, now| {
///             copier.wake(view, now);
///             None
///         },
///         answer: |_, _, _, _| None,
///     }];
///     const INTERCEPTORS: &'static [Interceptor<Copier>] =
///         &[Interceptor { target: 0x400, catch_up: Copier::catch_up }];
/// }
///
/// let mut bus = Bus::<Board>::new(Copier { start: None, moved: 0 });
/// let word = |addr| Transfer::new(addr, Width::W32).ok_or("aligned");
/// let ps = Instant::from_ps;
/// for k in 0..4 {
///     bus.write(word(0x200 + 4 * k)?, 7 + k, || ps(0))?;
/// }
/// bus.write(word(0x400)?, 1, || ps(1_000))?;
/// bus.wake(ps(1_000));
/// // Nothing wakes before the end, and no unit has moved; a read of the output at the second unit's instant sees two.
/// assert_eq!((bus.head(), bus.state().moved), (Some(ps(1_400)), 0));
/// assert_eq!(bus.read(word(0x304)?, || ps(1_200))?.0, 8);
/// assert_eq!(bus.state().moved, 2);
/// // A write of the input comes after the units that read it; the count, asked at the third unit's instant, is 3.
/// bus.write(word(0x200)?, 0, || ps(1_250))?;
/// assert_eq!(bus.read(word(0x400)?, || ps(1_300))?.0, 3);
/// // The end: the last unit moves, and the ranges go.
/// bus.wake(ps(1_400));
/// assert_eq!((bus.head(), bus.fetch(0x300, Width::W32), bus.fetch(0x30C, Width::W32)), (None, Ok(7), Ok(10)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[expect(
    clippy::too_long_first_doc_paragraph,
    reason = "the public text the human agreed word for word (specs/planned/dma/interceptors-bus.md at 70e57ea9b, \
              \"The public API\")"
)]
pub struct Interceptor<S> {
    /// The base of its master's target in [`Chip::TARGETS`](super::Chip::TARGETS), whose views configure its ranges.
    pub target: u32,
    /// Brings the model's lazy state up to an instant: does everything due at or before it, nothing later. The model
    /// never calls it. While the master has a range, the framework does: before each of its callbacks and reactions,
    /// but not while its own wake-up runs; before its wake-up; before an access that touches one of its ranges; and
    /// where [`Bus::wake`](super::Bus::wake) and `CortexM::run_until` return to host code. The instant may lie before
    /// the last one's; then nothing is due. A catch-up never goes past a wake-up of the master that is still to
    /// come: its instant lies before it. The one right before the wake-up goes through the wake-up's instant. It sets no
    /// output, and what firmware can see beside bytes and registers, such as a flag or a line, stays in the wake-ups. A
    /// read callback of the model answers from its state, never from the access's instant.
    pub catch_up: fn(&mut S, &mut Bytes<'_>, Instant),
}

// Clone, Copy, and Debug by hand, with no bound on `S`, as `Master`'s: the debug output names the target.
impl<S> Clone for Interceptor<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for Interceptor<S> {}

impl<S> Debug for Interceptor<S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Interceptor")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

/// A range that an interceptor configures, addresses `start` to `end`, and the accesses that call it.
///
/// ```
/// use sim::memory::AddressRange;
///
/// /// What a DMA reads: a write there would change what it hasn't read yet.
/// const INPUT: AddressRange = AddressRange { start: 0x2000_0000, end: 0x2000_0100, read: false, write: true };
/// assert!(INPUT.write && !INPUT.read);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddressRange {
    /// The first address.
    pub start: u64,
    /// The address past the last. No access reaches 2^32, so what lies past it calls nothing.
    pub end: u64,
    /// A read in the range calls the interceptor.
    pub read: bool,
    /// A write in the range calls the interceptor.
    pub write: bool,
}

impl AddressRange {
    /// A range of no byte and no access.
    pub(super) const EMPTY: Self = Self {
        start: 0,
        end: 0,
        read: false,
        write: false,
    };

    /// The bytes of `transfer`, a write where `write`, else a read.
    pub(super) fn of(transfer: Transfer, write: bool) -> Self {
        let start = u64::from(transfer.addr());
        Self {
            start,
            end: start + u64::from(transfer.width().bytes()),
            read: !write,
            write,
        }
    }

    /// Its first address, of a transfer's bytes, which fits 32 bits.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a transfer's address, which fits 32 bits"
    )]
    pub(super) const fn first(&self) -> u32 {
        self.start as u32
    }

    /// Whether an access of the kinds of `other` to one of its bytes lies in this range and is of its kinds.
    const fn meets(&self, other: &Self) -> bool {
        (self.read && other.read || self.write && other.write)
            && self.start < other.end
            && other.start < self.end
    }

    /// Its place in a list of ranges.
    const fn key(&self) -> (u64, u64, bool, bool) {
        (self.start, self.end, self.read, self.write)
    }
}

/// The ranges of a bus's interceptors, each with its master's slot, sorted, so that two buses with the same ones are
/// equal. The marks of the route's table follow from them (`marks-are-the-ranges`, specs/architecture/route.md): only
/// [`Ranges::add`], [`Ranges::remove`], and a clone's [`Ranges::mark`] write either.
#[derive(Clone, Debug, Default)]
pub(super) struct Ranges {
    list: Vec<(usize, AddressRange)>,
    /// How often the list changed, from which a translator sees that its limits are older. Not part of `==`.
    changes: u64,
}

impl PartialEq for Ranges {
    fn eq(&self, other: &Self) -> bool {
        self.list == other.list
    }
}

impl Ranges {
    /// Whether there is one.
    #[inline]
    pub(super) const fn stand(&self) -> bool {
        !self.list.is_empty()
    }

    /// Whether the master whose slot is `slot` has one.
    pub(super) fn of_slot(&self, slot: usize) -> bool {
        self.list.iter().any(|(of, _)| *of == slot)
    }

    /// Whether an access of the kinds of `access` to one of its bytes calls the interceptor of the master at `slot`.
    pub(super) fn meet(&self, slot: usize, access: &AddressRange) -> bool {
        self.list
            .iter()
            .any(|(of, range)| *of == slot && range.meets(access))
    }

    /// Whether one of any interceptor meets an access of the kinds of `access` to one of its bytes.
    pub(super) fn touch(&self, access: AddressRange) -> bool {
        self.list.iter().any(|(_, range)| range.meets(&access))
    }

    /// How often the list changed ([`Bus::range_changes`](super::Bus::range_changes)).
    pub(super) const fn changes(&self) -> u64 {
        self.changes
    }

    /// The bytes from `base` on, of `len`, below the lowest range of writes, where `write`, else of reads.
    // Measured: compiled here, it moves the crate's codegen units, and dynasmrt's `write_value` is no longer inlined into
    // the block's assembler: CoreMark's window +0.27 % on a chip that lists no interceptor (FAILED_APPROACHES.md, "JIT:
    // backend and translation").
    #[inline]
    pub(super) fn free(&self, (base, len): (u32, u32), write: bool) -> u32 {
        let memory = AddressRange {
            start: base.into(),
            // #[gamma::skip(expr.increment, reason = "a range that starts at the memory's end is then met too, and leaves `len` bytes free, as where none is met")]
            end: u64::from(base) + u64::from(len),
            read: !write,
            write,
        };
        let met = self.list.iter().filter(|(_, range)| range.meets(&memory));
        let starts = met.map(|(_, range)| range.start.saturating_sub(memory.start));
        // Below `len`, since the range meets the memory.
        starts
            .min()
            .and_then(|free| u32::try_from(free).ok())
            .unwrap_or(len)
    }

    /// The place of `of` in the list, or where it would go.
    fn place(&self, (slot, range): &(usize, AddressRange)) -> Result<usize, usize> {
        let key = |(slot, range): &(usize, AddressRange)| (*slot, range.key());
        self.list.binary_search_by_key(&(*slot, range.key()), key)
    }

    /// Adds the range `of` a slot and marks its pages in `table`; whether the slot is an interceptor's, without which it
    /// adds none. An empty range isn't added.
    pub(super) fn add(&mut self, table: &mut Table, of: (usize, AddressRange)) -> bool {
        let listed = table.intercepts(of.0);
        if listed && of.1.start < of.1.end {
            let (Ok(at) | Err(at)) = self.place(&of);
            self.list.insert(at, of);
            self.changes += 1;
            table.mark(table::touched(&of.1));
        }
        listed
    }

    /// Takes one range equal to that `of` a slot away, and the marks of its pages in `table` that no other touches.
    pub(super) fn remove(&mut self, table: &mut Table, of: (usize, AddressRange)) {
        let Ok(at) = self.place(&of) else { return };
        self.list.remove(at);
        self.changes += 1;
        let (first, past) = table::touched(&of.1);
        table.unmark((first, past));
        for (_, range) in &self.list {
            let (other, end) = table::touched(range);
            let shared = (first.max(other), past.min(end));
            // #[gamma::skip(relational.lt_to_le, reason = "a span of no page marks none")]
            // #[gamma::skip(cond.always_true, reason = "a span of no page marks none")]
            if shared.0 < shared.1 {
                table.mark(shared);
            }
        }
    }

    /// Marks the pages of every range in `table`.
    pub(super) fn mark(&self, table: &mut Table) {
        for (_, range) in &self.list {
            table.mark(table::touched(range));
        }
    }
}

/// The chip's bytes by address, as a catch-up reaches them: they run no callback and call no interceptor.
///
/// ```
/// use sim::memory::{Bytes, Width};
///
/// /// Copies the word at 0x200 to 0x300, where both are plain bytes.
/// fn copy(bytes: &mut Bytes<'_>) -> Result<(), sim::memory::BusFault> {
///     let word = bytes.load(0x200, Width::W32)?;
///     bytes.store(0x300, Width::W32, word)
/// }
/// ```
pub struct Bytes<'a> {
    /// The bus's region.
    region: &'a mut [u8],
    /// The bus's route.
    table: &'a Table,
    /// The chip's targets.
    places: &'static Places,
    /// The hull of the addresses written.
    stored: Hull,
}

impl Debug for Bytes<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Bytes")
            .field("region", &self.region.len())
            .finish_non_exhaustive()
    }
}

impl<'a> Bytes<'a> {
    /// Those of the bus with `region` and `table`, whose targets are `places`.
    pub(super) const fn new(
        region: &'a mut [u8],
        table: &'a Table,
        places: &'static Places,
    ) -> Self {
        Self {
            region,
            table,
            places,
            stored: Hull::EMPTY,
        }
    }

    /// The hull of the addresses written so far.
    pub(super) const fn stored(&self) -> Hull {
        self.stored
    }

    /// The place in the region of the `len` bytes at `addr`: none where the target's bytes don't hold all of them, or a
    /// callback of a range runs there, by `of`.
    #[inline]
    fn place(&self, addr: u32, len: u64, of: fn(&CallbackRange) -> bool) -> Option<u32> {
        let place = self.places.at(self.table, addr)?;
        let offset = addr.wrapping_sub(place.base);
        let end = u64::from(offset) + len;
        let plain = end <= u64::from(place.len) && !is_called(place.ranges, (offset, end), of);
        plain.then_some(place.at.wrapping_add(offset))
    }

    /// The places in the region of the `len` bytes at `addr` that a read reaches with no callback.
    #[inline]
    fn read_at(&self, addr: u32, len: u64) -> Result<Range<usize>, BusFault> {
        let at = self.place(addr, len, |range| range.read);
        self.in_region(at, len)
    }

    /// Those that a write reaches with no callback, which count as written from here on.
    #[inline]
    fn write_at(&mut self, addr: u32, len: u64) -> Result<Range<usize>, BusFault> {
        let at = self.place(addr, len, |range| range.write);
        let at = self.in_region(at, len)?;
        let lo = u64::from(addr);
        self.stored = self.stored.join(Hull { lo, hi: lo + len });
        Ok(at)
    }

    /// The `len` places from `at` on, where there are some and the region holds them.
    #[inline]
    fn in_region(&self, at: Option<u32>, len: u64) -> Result<Range<usize>, BusFault> {
        let end = at.and_then(|at| usize::try_from(u64::from(at) + len).ok());
        let end = end.filter(|&end| end <= self.region.len());
        at.zip(end)
            .map(|(at, end)| at as usize..end)
            .ok_or(BusFault::new())
    }
}

impl Bytes<'_> {
    /// The value of `width` at `addr`.
    ///
    /// # Errors
    /// A [`BusFault`] where a read there runs a callback or finds no bytes.
    pub fn load(&self, addr: u32, width: Width) -> Result<u32, BusFault> {
        let at = self.read_at(addr, u64::from(width.bytes()))?;
        load(self.region, at.start, width)
    }

    /// Writes the low bytes of `value`, of `width`, at `addr`.
    ///
    /// # Errors
    /// A [`BusFault`] where a write there runs a callback or finds no bytes.
    pub fn store(&mut self, addr: u32, width: Width, value: u32) -> Result<(), BusFault> {
        let at = self.write_at(addr, u64::from(width.bytes()))?;
        let (value, width) = (value.to_le_bytes(), at.len());
        self.region[at].copy_from_slice(&value[..width]);
        Ok(())
    }

    /// Copies the `len` bytes from `from` on to `to`, the lowest first: where the output overlaps what is read later,
    /// that is read as written.
    ///
    /// # Errors
    /// A [`BusFault`] where a read or a write there runs a callback or finds no bytes; then nothing is copied.
    ///
    /// ```
    /// use sim::memory::{BusFault, Bytes};
    ///
    /// /// Copies the 64 bytes at 0x200 to 0x300, and then fills 64 more with the first four of them.
    /// fn copies(bytes: &mut Bytes<'_>) -> Result<(), BusFault> {
    ///     bytes.copy(0x200, 0x300, 64)?;
    ///     bytes.copy(0x300, 0x304, 64)
    /// }
    /// ```
    pub fn copy(&mut self, from: u32, to: u32, len: u32) -> Result<(), BusFault> {
        let mut from = self.read_at(from, len.into())?;
        let mut to = self.write_at(to, len.into())?.start;
        // An output that starts inside the input goes in pieces of its distance, each read as the last one left it.
        let above = to.wrapping_sub(from.start);
        let piece = if above == 0 {
            from.len()
        } else {
            above.min(from.len())
        };
        while !from.is_empty() {
            let end = from.end.min(from.start + piece);
            self.region.copy_within(from.start..end, to);
            (from.start, to) = (end, to + piece);
        }
        Ok(())
    }

    /// Reads the bytes from `addr` on into `into`.
    ///
    /// # Errors
    /// A [`BusFault`] as [`Bytes::load`].
    ///
    /// ```
    /// use sim::memory::{BusFault, Bytes};
    ///
    /// /// The sum of the 16 bytes at 0x200.
    /// fn sum(bytes: &Bytes<'_>) -> Result<u32, BusFault> {
    ///     let mut line = [0; 16];
    ///     bytes.load_slice(0x200, &mut line)?;
    ///     Ok(line.iter().map(|&byte| u32::from(byte)).sum())
    /// }
    /// ```
    #[inline]
    pub fn load_slice(&self, addr: u32, into: &mut [u8]) -> Result<(), BusFault> {
        let at = self.read_at(addr, into.len() as u64)?;
        into.copy_from_slice(&self.region[at]);
        Ok(())
    }

    /// Writes `from` from `addr` on.
    ///
    /// # Errors
    /// A [`BusFault`] as [`Bytes::store`]; then nothing is written.
    ///
    /// ```
    /// use sim::memory::{BusFault, Bytes};
    ///
    /// /// Fills the 16 bytes at 0x300.
    /// fn fill(bytes: &mut Bytes<'_>) -> Result<(), BusFault> {
    ///     bytes.store_slice(0x300, &[0xA5; 16])
    /// }
    /// ```
    #[inline]
    pub fn store_slice(&mut self, addr: u32, from: &[u8]) -> Result<(), BusFault> {
        let at = self.write_at(addr, from.len() as u64)?;
        self.region[at].copy_from_slice(from);
        Ok(())
    }
}

/// A chip's targets as [`Bytes`] finds them, without the chip's type: the compiler computes them from the description.
pub(super) struct Places {
    /// Each target, by its index in the description; past the last, targets of no bytes.
    pub(super) targets: [Place; MAX_TARGETS],
    /// The target that holds an address, on a page that a window edge splits: [`TargetId::holding`].
    pub(super) holding: fn(u32) -> Option<TargetId>,
}

impl Places {
    /// The target that holds `addr`, by the route of `table`: none in a gap.
    #[inline]
    pub(super) fn at(&self, table: &Table, addr: u32) -> Option<&Place> {
        // The route 0 and SHARED name no target, and nor does the scan by address in a gap.
        let named = self.targets.get(table.plain(addr).wrapping_sub(1));
        named.or_else(|| (self.holding)(addr).map(|id| &self.targets[usize::from(id)]))
    }
}

/// A target's bytes: its window's base, their place in the region and their number, its callback ranges, and whether a
/// model, a master, or a connection has the target, whose functions may see the bytes beside an access.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub(super) base: u32,
    pub(super) at: u32,
    pub(super) len: u32,
    pub(super) ranges: &'static [CallbackRange],
    pub(super) seen: bool,
}

impl Place {
    /// `range` as a master configures it whose units may reach its bytes later than at their instants: an output with its
    /// reads and its writes, an input with its writes. Itself in a target of plain bytes; for an input in a target whose
    /// only functions are write callbacks, such as a flash, which may change any of its bytes, all of them. None where
    /// the target's bytes don't hold it, or another function of the chip may see them.
    pub(super) fn plain(&self, range: AddressRange) -> Option<AddressRange> {
        let start = u64::from(self.base);
        let end = start + u64::from(self.len);
        if self.seen || range.start >= range.end || range.end > end {
            return None;
        }
        if self.ranges.is_empty() {
            return Some(range);
        }
        let programs = !range.read && !self.ranges.iter().any(|called| called.read);
        programs.then_some(AddressRange {
            start,
            end,
            ..range
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{
        Access, Bus, BusFault, Bytes, CallbackRange, Chip, Interceptor, MAX_TARGETS, Master,
        MemoryView, NO_MODEL, Shape, Step, Target, Transfer, View, Width, interceptors,
        interceptors_of, places,
    };
    use super::super::{AddressRange, All, Table};
    use crate::time::Instant;

    /// The master at 0x400 whose wake-up reads the word at 0x800 and is done.
    pub(in crate::memory) const IDLE: Master<()> = Master {
        target: 0x400,
        wake: |(), _, _| Transfer::new(0x800, Width::W32).map(Step::Read),
        answer: |(), _, _, _| None,
    };

    /// The interceptor of the master at `target` with nothing due.
    pub(in crate::memory) const fn silent(target: u32) -> Interceptor<()> {
        const fn catch_up((): &mut (), _: &mut Bytes<'_>, _: Instant) {}
        Interceptor { target, catch_up }
    }

    /// A word whose read answers 7.
    struct Seven;

    impl MemoryView for Seven {
        const SIZE: u32 = 4;
        const BACKED: u32 = 0;
        const RANGES: &'static [CallbackRange] = &[CallbackRange {
            start: 0,
            end: 4,
            read: true,
            write: true,
        }];

        fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
            Ok(7)
        }

        fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
            Err(BusFault::new())
        }
    }

    /// Two words, the second of whose masters has an interceptor.
    struct Two;

    impl Chip for Two {
        type State = ();
        const TARGETS: &'static [Target<()>] = &[
            SEVEN,
            Target {
                base: 0x800,
                ..SEVEN
            },
        ];
        const MASTERS: &'static [Master<()>] = &[
            IDLE,
            Master {
                target: 0x800,
                ..IDLE
            },
        ];
        const INTERCEPTORS: &'static [Interceptor<()>] = &[silent(0x800)];
    }

    /// The word at 0x400.
    const SEVEN: Target<()> = Target {
        base: 0x400,
        shape: Shape::of::<Seven>(),
        read: |(), view, access| super::super::read(&mut Seven, view, access),
        write: |(), view, access, value| super::super::write(&mut Seven, view, access, value),
    };

    /// The list by slot: the second master's.
    #[test]
    fn an_interceptor_has_its_master_s_slot() {
        let table = interceptors::<Two>();
        assert_eq!(table.slot[0], 1);
        assert_eq!(table.of_slot[..3], [NO_MODEL, 0, NO_MODEL]);
        assert_eq!(table.of_slot.len(), MAX_TARGETS);
    }

    /// The targets as a master's views ask them: those of masters are seen by more than an access; a chip that lists no
    /// interceptor has none to ask.
    #[test]
    fn a_master_s_target_is_seen_and_a_chip_that_lists_none_has_no_places() {
        /// The first word, plain, with no master.
        struct Alone;
        impl Chip for Alone {
            type State = ();
            const TARGETS: &'static [Target<()>] = &[SEVEN];
        }
        let places = places::<Two>();
        let seen: Vec<_> = places.targets[..3]
            .iter()
            .map(|of| (of.base, of.seen))
            .collect();
        assert_eq!(seen, [(0x400, true), (0x800, true), (0, true)]);
        assert!(All::<Two>::INTERCEPTED.is_some());
        assert!(All::<Alone>::INTERCEPTED.is_none());
        assert!(!All::<Alone>::PLACES.targets[0].seen);
    }

    /// The compile-time check, at run time.
    #[test]
    #[should_panic(expected = "an interceptor's target is the target of a master")]
    fn an_interceptor_of_no_target_is_refused() {
        interceptors_of(&[silent(0xC00)], Two::TARGETS, (All::<Two>::MODELS, 0));
    }

    /// A catch-up with nothing due changes no answer: of the core, and of a master on the marked page.
    #[test]
    fn a_catch_up_with_nothing_due_is_silent() {
        let mut bus = Bus::<Two>::new(());
        let range = AddressRange {
            start: 0x800,
            end: 0x804,
            read: true,
            write: true,
        };
        let (word, at) = (
            Transfer::new(0x800, Width::W32).expect("an aligned word"),
            Instant::from_ps(100),
        );
        let (ranges, table): (_, &mut Table) = (&mut bus.agenda.ranges, &mut bus.agenda.table);
        assert!(ranges.add(table, (1, range)));
        bus.agenda.slots().set(0, Some(at));
        bus.wake(at);
        assert_eq!((bus.head(), bus.now()), (None, at));
        assert_eq!(bus.read(word, || at).map(|(value, _)| value), Ok(7));
        assert_eq!(bus.write(word, 1, || at), Err(BusFault::new()));
    }

    /// An interceptor, a copy of it, and a catch-up's bytes show what they are of.
    #[test]
    fn an_interceptor_and_the_bytes_print_their_names() {
        let shown = "Interceptor { target: 2048, .. }";
        let interceptor = silent(0x800);
        #[expect(clippy::clone_on_copy, reason = "the clone is what is tested")]
        let clone = interceptor.clone();
        assert_eq!(
            [interceptor, clone].map(|one| format!("{one:?}")),
            [shown; 2]
        );
        let (mut region, table) = ([0; 4], Table::of::<Two>());
        let bytes = Bytes::new(&mut region, &table, All::<Two>::PLACES);
        assert_eq!(format!("{bytes:?}"), "Bytes { region: 4, .. }");
    }
}
