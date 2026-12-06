//! Memory: the peripheral API, and the bus that leads transfers to the models of a chip.
//!
//! A model answers the bus as a [`MemoryView`]: the bytes of its window that it backs are a view, which the bus owns,
//! and the [`CallbackRange`]s of its type run the model, which gets the access and a [`View`] of its bytes. The bus
//! reads and writes the bytes of an access outside every callback range itself and runs no code of the model for it. The
//! [`Bus`] of a [`Chip`] type holds the chip's state and one region of every view's bytes, laid out in guest-address
//! order, and leads each naturally aligned [`Transfer`] by its address to a target of the chip's description, by a
//! comparison tree over its windows that the compiler builds. A route miss, an access past a view's bytes with no
//! callback, or a callback's refusal is a bus fault.
//!
//! ```
//! use sim::memory::{
//!     Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, Transfer, View, Width,
//! };
//! use sim::time::Instant;
//! use sim::{AccessKind, Fault, FaultKind, Transfers};
//!
//! /// A flash: its bytes read, a write the one callback, which stores nothing.
//! #[derive(Clone, Debug, PartialEq)]
//! struct Rom;
//!
//! impl MemoryView for Rom {
//!     const SIZE: u32 = 4;
//!     const BACKED: u32 = 4;
//!     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: false, write: true }];
//!
//!     fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
//!         view.load(access.offset(), access.width())
//!     }
//!
//!     fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
//!         Ok(())
//!     }
//! }
//!
//! /// A RAM: its bytes, read and written by the bus alone.
//! #[derive(Clone, Debug, PartialEq)]
//! struct Ram;
//!
//! impl MemoryView for Ram {
//!     const SIZE: u32 = 4;
//!     const BACKED: u32 = 4;
//!     const RANGES: &'static [CallbackRange] = &[];
//!
//!     fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
//!         view.load(access.offset(), access.width())
//!     }
//!
//!     fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
//!         view.store(access.offset(), access.width(), value)
//!     }
//! }
//!
//! #[derive(Clone, Debug, PartialEq)]
//! struct MyChip {
//!     flash: Rom,
//!     ram: Ram,
//! }
//!
//! impl Chip for MyChip {
//!     type State = Self;
//!     const TARGETS: &'static [Target<Self>] = &[
//!         Target {
//!             base: 0x0,
//!             shape: Shape::of::<Rom>(),
//!             read: |c: &mut MyChip, view, access| sim::memory::read(&mut c.flash, view, access),
//!             write: |c: &mut MyChip, view, access, value| sim::memory::write(&mut c.flash, view, access, value),
//!         },
//!         Target {
//!             base: 0x2000_0000,
//!             shape: Shape::of::<Ram>(),
//!             read: |c: &mut MyChip, view, access| sim::memory::read(&mut c.ram, view, access),
//!             write: |c: &mut MyChip, view, access, value| sim::memory::write(&mut c.ram, view, access, value),
//!         },
//!     ];
//! }
//!
//! let mut bus = Bus::<MyChip>::new(MyChip { flash: Rom, ram: Ram });
//! bus.view_mut(0x0).expect("address 0 has a view").copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
//! let at = Instant::from_ps(0);
//! let word = |addr| Transfer::new(addr, Width::W32).expect("an aligned word transfer");
//! assert_eq!(bus.read(word(0x0), || at), Ok((0x1234_5678, None)));
//! // Host code splits an access as the core does: a halfword in the RAM.
//! let split = Transfers::split(0x2000_0002, Width::W16);
//! assert_eq!(split.write(0xBEEF, |t, value| bus.write(t, value, || at)), Ok(()));
//! assert_eq!(bus.read(word(0x2000_0000), || at), Ok((0xBEEF_0000, None)));
//! // The flash stores nothing of a write; nothing is at 0x1000.
//! assert_eq!(bus.write(word(0x0), 1, || at), Ok(None));
//! assert_eq!(bus.fetch(0x0, Width::W8), Ok(0x78));
//! assert_eq!(bus.fetch(0x1000, Width::W8), Err(BusFault::new()));
//! let read = Fault { kind: FaultKind::Bus, addr: 0x1001, access: AccessKind::Read };
//! let split = Transfers::split(0x1001, Width::W16);
//! assert_eq!(split.read(|t| bus.read(t, || at).map(|(value, _)| value)), Err(read));
//! assert_eq!(bus.view(0x2000_0000), Some(&[0, 0, 0xEF, 0xBE][..]));
//! ```

use core::fmt::Debug;
use core::marker::PhantomData;
use core::ops::Range;

use crate::time::Instant;

mod index;
mod packed;
mod tree;
mod view;

pub use view::{CallbackRange, MemoryView, View, read, write};

use index::{ALL, Index};
use packed::Packed;

/// The most targets a chip's description has: the length of the bus's tree, of the ids, and of the core's ranges.
pub const MAX_TARGETS: usize = 512;

/// A target of a chip's description, by its index there: what a [`Change`] names, and what a fetch's address names.
/// Only sim makes one.
///
/// ```
/// use sim::memory::{Access, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, TargetId, View};
///
/// /// A word of plain bytes.
/// struct Word;
///
/// impl MemoryView for Word {
///     const SIZE: u32 = 4;
///     const BACKED: u32 = 4;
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
/// struct Two;
///
/// impl Chip for Two {
///     type State = ();
///     const TARGETS: &'static [Target<()>] = &[
///         Target {
///             base: 0x100,
///             shape: Shape::of::<Word>(),
///             read: |_, view, access| sim::memory::read(&mut Word, view, access),
///             write: |_, view, access, value| sim::memory::write(&mut Word, view, access, value),
///         },
///         Target {
///             base: 0x200,
///             shape: Shape::of::<Word>(),
///             read: |_, view, access| sim::memory::read(&mut Word, view, access),
///             write: |_, view, access, value| sim::memory::write(&mut Word, view, access, value),
///         },
///     ];
/// }
///
/// let id = TargetId::holding::<Two>(0x203).map(usize::from);
/// assert_eq!(id, Some(1));
/// assert_eq!(TargetId::holding::<Two>(0x203).map(u16::from), Some(1));
/// assert_eq!(TargetId::holding::<Two>(0x104), None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TargetId(Index);

impl From<TargetId> for usize {
    fn from(id: TargetId) -> Self {
        id.0 as Self
    }
}

impl From<TargetId> for u16 {
    fn from(id: TargetId) -> Self {
        id.0 as Self
    }
}

impl TargetId {
    /// The target of `C` whose window holds `addr`, by the bus's tree; none outside every window.
    #[must_use]
    pub fn holding<C: Chip>(addr: u32) -> Option<Self> {
        tree::find::<All<C>, _>(addr, HoldingLeaf::<C>(addr, PhantomData))
    }
}

/// What an access changed of a target's bytes: the target, and whether the bus holds the record of
/// the bytes, [`Bus::changed`], or the bytes are the transfer's. Only sim makes one.
///
/// ```
/// use sim::memory::{BusFault, Change};
///
/// assert_eq!(size_of::<Result<Option<Change>, BusFault>>(), 2);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Change(Packed);

impl Change {
    /// The change of the target `id` by the transfer's bytes.
    const fn of_transfer(id: TargetId) -> Self {
        Self(packed::ALL[id.0 as usize])
    }

    /// The change of the target `id` whose record is in the bus.
    const fn recorded_of(id: TargetId) -> Self {
        Self(packed::ALL[MAX_TARGETS + id.0 as usize])
    }

    /// The target whose bytes changed.
    #[must_use]
    pub const fn target(self) -> TargetId {
        TargetId(ALL[self.0 as usize % MAX_TARGETS])
    }

    /// Whether the bus holds the record of the bytes that changed, [`Bus::changed`]; else they are the transfer's.
    #[must_use]
    pub const fn recorded(self) -> bool {
        self.0 as usize >= MAX_TARGETS
    }
}

// compile-time: the whole answer of a write is one u16, its None and Err in Packed's niches (1024, 1025), so that the
// core's test of the answer folds into each leaf of the bus's tree (views.md, Decision 19).
const _: () = assert!(size_of::<Result<Option<Change>, BusFault>>() == 2);

/// The width of an access.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Width {
    /// One byte.
    W8,
    /// Two bytes.
    W16,
    /// Four bytes.
    W32,
}

impl Width {
    /// The number of bytes of the access.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::W8 => 1,
            Self::W16 => 2,
            Self::W32 => 4,
        }
    }
}

/// A bus of any chip, as the translator, the reset, and host code read code from it: [`Bus::fetch`] without the chip's
/// type. Only [`Bus`] implements it; no model does. A crate interface.
#[doc(hidden)]
pub trait Code: sealed::Sealed {
    /// As [`Bus::fetch`].
    ///
    /// # Errors
    /// As [`Bus::fetch`].
    fn fetch(&self, addr: u32, width: Width) -> Result<u32, BusFault>;
}

/// The seal of [`Code`]: a trait no other crate can name.
mod sealed {
    /// Implemented by [`Bus`](super::Bus) alone.
    pub trait Sealed {}
}

/// An access as a target sees it: its offset in the target's window, its width, and the instant it reaches the
/// target.
///
/// Its value is in the bus's byte lanes: the byte at offset `k` of the access is the value's bits 8k to 8k + 7. The
/// convention is the bus's; a big-endian core swaps the bytes in its own load and store.
///
/// ```
/// use sim::memory::{Access, Width};
/// use sim::time::Instant;
///
/// let access = Access::new(0x10, Width::W16, Instant::from_ps(6_250));
/// assert_eq!((access.offset(), access.width()), (0x10, Width::W16));
/// assert_eq!(access.instant(), Instant::from_ps(6_250));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    at: Instant,
    offset: u32,
    width: Width,
}

impl Access {
    /// The access of `width` at `offset`, reaching its target at `at`.
    #[must_use]
    pub const fn new(offset: u32, width: Width, at: Instant) -> Self {
        Self { at, offset, width }
    }

    /// The offset in the target's window.
    #[must_use]
    pub const fn offset(&self) -> u32 {
        self.offset
    }

    /// The width.
    #[must_use]
    pub const fn width(&self) -> Width {
        self.width
    }

    /// The instant the access reaches its target.
    #[must_use]
    pub const fn instant(&self) -> Instant {
        self.at
    }
}

/// A target's answer to an access it doesn't take: the core sees a bus fault.
///
/// ```
/// use sim::memory::BusFault;
///
/// assert_eq!(BusFault::new(), BusFault::default());
/// assert_eq!(BusFault::new().to_string(), "bus fault");
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, thiserror::Error)]
#[error("bus fault")]
pub struct BusFault(());

impl BusFault {
    /// The fault.
    #[must_use]
    pub const fn new() -> Self {
        Self(())
    }
}

/// A chip as a type: its state struct, which holds the models, and its description, the targets that lead accesses to
/// them.
///
/// The description is constant data. It has at most 512 targets; a chip of more doesn't compile. It is sorted by base
/// and its windows lie apart; each window's base is a multiple of 4; each target's model keeps the rules of
/// [`MemoryView`]'s constants; a description that breaks one of these doesn't compile. The compiler builds each target's
/// functions into the chip's bus ([`Bus`]). `State` is a type of its own, so that a marker type describes a memory
/// model, or any other state without a wrapper. A temporary crate interface, until the public API for building
/// machines.
pub trait Chip: 'static {
    /// The state struct, which holds the models.
    type State: Clone + Debug + PartialEq + 'static;
    /// The targets.
    const TARGETS: &'static [Target<Self::State>];
}

/// A target of a chip as its author describes it: its window's base, the shape of its model, and the functions of the
/// chip's state `S` that reach its model.
///
/// A temporary crate interface, until the public API for building machines.
#[derive(Debug)]
pub struct Target<S> {
    /// The address of the window's first byte.
    pub base: u32,
    /// The model's shape, `Shape::of::<Model>()` of the model that `read` and `write` reach
    /// (`shape-is-the-model-s`).
    pub shape: Shape,
    /// A read, with the view of the target's bytes.
    pub read: fn(&mut S, &mut View<'_>, Access) -> Result<u32, BusFault>,
    /// A write, with the view of the target's bytes.
    pub write: fn(&mut S, &mut View<'_>, Access, u32) -> Result<(), BusFault>,
}

impl<S> Clone for Target<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for Target<S> {}

/// A model's constants as a target holds them: the size of its window, the bytes the bus holds for it, and its callback
/// ranges.
///
/// Only [`Shape::of`] makes one, from a model's type. A temporary crate interface, until the public API for building
/// machines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    size: u32,
    backed: u32,
    ranges: &'static [CallbackRange],
}

impl Shape {
    /// The shape of the model `M`: its [`MemoryView::SIZE`], [`MemoryView::BACKED`], and [`MemoryView::RANGES`].
    #[must_use]
    pub const fn of<M: MemoryView>() -> Self {
        Self {
            size: M::SIZE,
            backed: M::BACKED,
            ranges: M::RANGES,
        }
    }

    /// The bytes of the window.
    #[must_use]
    pub const fn size(self) -> u32 {
        self.size
    }

    /// The model's plain ranges, sorted by start: its backed bytes outside every range with a callback of a direction,
    /// each run of bytes of one access as one range; a byte plain for writes alone in none. The translator reads them at
    /// its creation (specs/planned/memory-access/fast-path.md, "The plain ranges").
    ///
    /// ```
    /// use sim::memory::{CallbackRange, MapAccess, Plain, Shape};
    /// # use sim::memory::{Access, BusFault, MemoryView, View};
    /// /// 16 bytes: a read-only word at 4, a computed word at 8.
    /// struct Regs;
    /// # impl MemoryView for Regs {
    /// #     const SIZE: u32 = 16;
    /// #     const BACKED: u32 = 16;
    /// #     const RANGES: &'static [CallbackRange] = &[
    /// #         CallbackRange { start: 4, end: 8, read: false, write: true },
    /// #         CallbackRange { start: 8, end: 12, read: true, write: true },
    /// #     ];
    /// #     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Ok(0) }
    /// #     fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> { Ok(()) }
    /// # }
    /// let plain: Vec<Plain> = Shape::of::<Regs>().plain().collect();
    /// assert_eq!(plain, [
    ///     Plain { start: 0, end: 4, access: MapAccess::ReadWrite },
    ///     Plain { start: 4, end: 8, access: MapAccess::Read },
    ///     Plain { start: 12, end: 16, access: MapAccess::ReadWrite },
    /// ]);
    /// ```
    pub fn plain(&self) -> impl Iterator<Item = Plain> + use<> {
        let shape = *self;
        let first = (shape.backed > 0).then(|| (0, shape.run(0)));
        let next = move |&(_, (end, _)): &(u32, (u32, Option<MapAccess>))| {
            (end < shape.backed).then(|| (end, shape.run(end)))
        };
        core::iter::successors(first, next)
            .filter_map(|(start, (end, access))| access.map(|access| Plain { start, end, access }))
    }

    /// The bytes from `at`, below the backed ones, of one access, as far as they go: their end, and the access, none
    /// where a read runs a callback.
    fn run(self, at: u32) -> (u32, Option<MapAccess>) {
        let (mut end, access) = self.segment(at);
        while end < self.backed && self.segment(end).1 == access {
            end = self.segment(end).0;
        }
        (end, access)
    }

    /// The bytes from `at`, below the backed ones, of one access: their end, and the access, none where a read runs a
    /// callback.
    fn segment(self, at: u32) -> (u32, Option<MapAccess>) {
        let next = self.ranges.iter().find(|range| at < range.end);
        let (end, read, write) = match next {
            Some(range) if range.start <= at => (range.end, !range.read, !range.write),
            Some(range) => (range.start, true, true),
            None => (self.backed, true, true),
        };
        let access = match (read, write) {
            (true, true) => Some(MapAccess::ReadWrite),
            (true, false) => Some(MapAccess::Read),
            (false, _) => None,
        };
        (end.min(self.backed), access)
    }
}

/// A plain range of a model's window, offsets `start` to `end`, and its access: what the translator's code reads and
/// writes without calling the bus ([`Shape::plain`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plain {
    /// The first offset.
    pub start: u32,
    /// The offset past the last.
    pub end: u32,
    /// Its access.
    pub access: MapAccess,
}

/// The access of a plain range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapAccess {
    /// Plain for reads: its writes run a callback (a flash).
    Read,
    /// Plain for both directions.
    ReadWrite,
}

/// The window of a target, as its check sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    base: u32,
    size: u32,
}

impl Window {
    /// The window of `target`.
    const fn of<S>(target: &Target<S>) -> Self {
        Self {
            base: target.base,
            size: target.shape.size,
        }
    }

    /// The offset of the access of `width` at `addr` if the window holds every byte of it.
    ///
    /// One compare decides both ends. The end is compared with the bytes of the window an address reaches, its size
    /// clamped to `2^32 - base`. An address below the base wraps to an offset of at least `2^32 - base`, past that
    /// clamp, so it is refused, even where the window's size reaches past 2^32 and the wrapped offset lies inside it.
    fn offset(self, addr: u32, width: Width) -> Option<u32> {
        let offset = addr.wrapping_sub(self.base);
        let reach = u64::from(self.size).min((1 << 32) - u64::from(self.base));
        let end = u64::from(offset) + u64::from(width.bytes());
        (end <= reach).then_some(offset)
    }
}

/// One naturally aligned transfer, its address a multiple of its width: what one access of a target takes, and what the
/// bus leads to it.
///
/// ```
/// use sim::memory::{Transfer, Width};
///
/// let halfword = Transfer::new(0x1002, Width::W16);
/// assert_eq!(halfword.map(|t| (t.addr(), t.width())), Some((0x1002, Width::W16)));
/// assert!(Transfer::new(0x1002, Width::W32).is_none());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    addr: u32,
    width: Width,
}

impl Transfer {
    /// The transfer of `width` at `addr`, `None` if it isn't naturally aligned.
    #[must_use]
    pub const fn new(addr: u32, width: Width) -> Option<Self> {
        if addr.is_multiple_of(width.bytes()) {
            Some(Self { addr, width })
        } else {
            None
        }
    }

    /// The address of its first byte.
    #[must_use]
    pub const fn addr(self) -> u32 {
        self.addr
    }

    /// The width.
    #[must_use]
    pub const fn width(self) -> Width {
        self.width
    }

    /// The widest transfer at `addr` of at most `left` bytes, which is a byte, if no wider one.
    pub(crate) const fn widest(addr: u32, left: u32) -> Self {
        let width = if addr.is_multiple_of(4) && left >= 4 {
            Width::W32
        } else if addr.is_multiple_of(2) && left >= 2 {
            Width::W16
        } else {
            Width::W8
        };
        Self { addr, width }
    }

    /// The widest transfer after this one of at most `left` bytes.
    pub(crate) const fn next(self, left: u32) -> Self {
        Self::widest(self.addr.wrapping_add(self.width.bytes()), left)
    }
}

/// The bits of a value of `width`.
pub(crate) const fn mask(width: Width) -> u32 {
    u32::MAX >> (32 - 8 * width.bytes())
}

/// Every non-empty window of the chip `C`, sorted by base: the list of its bus's tree.
struct All<C>(PhantomData<C>);

impl<C: Chip> tree::List for All<C> {
    /// The bases of the non-empty windows in description order and their indices, computed by the compiler from the
    /// description, which it checks: at most [`MAX_TARGETS`] targets, sorted by base, the windows apart, each base and
    /// size a multiple of 4, and each target's ranges as [`Chip`] states.
    const KEYS: tree::Keys = {
        let targets = C::TARGETS;
        // compile-time: the description has at most 512 targets, empty windows included, so that the keys hold them.
        assert!(
            targets.len() <= MAX_TARGETS,
            "a chip's description has at most 512 targets"
        );
        let mut keys = tree::Keys {
            bases: [0; MAX_TARGETS],
            indices: [0; MAX_TARGETS],
            len: 0,
        };
        let mut end = 0;
        let mut index = 0;
        while index < targets.len() {
            let Target { base, shape, .. } = targets[index];
            let (size, backed, ranges) = (shape.size, shape.backed, shape.ranges);
            // compile-time: the description is sorted by base and its windows lie apart, so that the last window whose
            // base is at or below an address is the one window that can hold it.
            assert!(
                end <= base as u64,
                "a chip's description is sorted by base and its windows lie apart"
            );
            // compile-time: every window's ends and every view's end are words, so that no halfword or word transfer
            // crosses one.
            assert!(
                base.is_multiple_of(4) && size.is_multiple_of(4) && backed.is_multiple_of(4),
                "a window's base, a model's SIZE, and its BACKED are multiples of 4"
            );
            // compile-time: the view lies in the window.
            assert!(backed <= size, "a model's BACKED is at most its SIZE");
            // The first byte from BACKED on that no range holds yet.
            let mut bare = backed;
            let mut past = 0;
            let mut k = 0;
            while k < ranges.len() {
                let CallbackRange { start, end, .. } = ranges[k];
                // compile-time: a range's ends are words, so that no transfer straddles one.
                assert!(
                    start.is_multiple_of(4) && end.is_multiple_of(4),
                    "a range's start and end are multiples of 4"
                );
                // compile-time: the ranges are sorted and apart, so that the scan's first range past an offset is the
                // one that can hold it.
                assert!(
                    past <= start && start < end,
                    "a model's ranges are sorted, apart, and each starts below its end"
                );
                // compile-time: the ranges lie in the window.
                assert!(end <= size, "a model's ranges end in its window");
                // compile-time: past the view, every byte lies in a range, so that no access there reads bytes no view
                // holds without a callback.
                assert!(
                    end <= bare || start <= bare,
                    "every byte of a model's window past BACKED lies in a range"
                );
                bare += end.saturating_sub(bare);
                past = end;
                k += 1;
            }
            // compile-time: as above, to the window's end.
            assert!(
                bare >= size,
                "every byte of a model's window past BACKED lies in a range"
            );
            end = base as u64 + size as u64;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "below MAX_TARGETS, asserted above, so it fits 16 bits"
            )]
            let packed = index as u16;
            // An empty window's key is written over by the next window's.
            (keys.bases[keys.len], keys.indices[keys.len]) = (base, packed);
            keys.len += (size > 0) as usize;
            index += 1;
        }
        keys
    };
}

/// Where each target's bytes lie in the bus's region, by the target's index in the description: one after the other,
/// in guest-address order, with no gap.
struct Layout {
    /// The offset of each target's bytes.
    at: [u32; MAX_TARGETS],
    /// The bytes each target backs.
    len: [u32; MAX_TARGETS],
    /// The bytes of the region.
    size: usize,
}

impl<C: Chip> All<C> {
    /// The layout of the region of `C`, computed by the compiler from the description, which [`tree::List::KEYS`]
    /// checks.
    const LAYOUT: Layout = {
        // The description's checks first, so that a description of too many targets fails with its own message.
        let _ = <Self as tree::List>::KEYS;
        let targets = C::TARGETS;
        let mut layout = Layout {
            at: [0; MAX_TARGETS],
            len: [0; MAX_TARGETS],
            size: 0,
        };
        let mut index = 0;
        while index < targets.len() {
            let len = targets[index].shape.backed;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "below 2^32: the windows lie apart in the 32-bit space, so the bytes before a target's are fewer"
            )]
            let at = layout.size as u32;
            (layout.at[index], layout.len[index]) = (at, len);
            layout.size += len as usize;
            index += 1;
        }
        layout
    };
}

/// The target of the leaf `N` of the tree of the chip `C`, a constant: an index past the description doesn't compile.
struct Leaf<C, N>(PhantomData<(C, N)>);

impl<C: Chip, N: tree::Span> Leaf<C, N> {
    /// The target's index in the description.
    const INDEX: usize = <N::Of as tree::List>::KEYS.indices[N::LO] as usize;
    const TARGET: Target<C::State> = C::TARGETS[Self::INDEX];
    /// The target's id.
    const ID: TargetId = TargetId(ALL[Self::INDEX]);
    /// The offset of the target's bytes in the region, and their length.
    const AT: u32 = All::<C>::LAYOUT.at[Self::INDEX];
    const LEN: u32 = All::<C>::LAYOUT.len[Self::INDEX];
    /// The bytes of the region the view needs: the layout's, where the target backs bytes; none where it backs none.
    const NEEDS: usize = if Self::LEN == 0 {
        0
    } else {
        All::<C>::LAYOUT.size
    };

    /// The view of the target's bytes in `region`, the bus's: the whole layout, the target's bytes at their constant
    /// offset, so that the access's own bounds are its window's and the offset folds into the load's address. The
    /// region's length is compared in place with the layout's size, a constant, after the window's check, by a target
    /// that backs bytes; a target of none compares nothing. Measured: the compiler then reads the length from memory
    /// in each leaf, where a length taken before the tree is one load more and a compare in every leaf, and a check
    /// before the tree costs the targets of no bytes (views.md, "Changes by the author").
    ///
    /// Where the region ends before the layout does, a bug of sim (`region-is-the-layout`), it answers a bus fault: a
    /// panic reachable from an access gives every access a stack frame, since the core's helpers are `extern "C"` and
    /// guard each call that may unwind (measured: `CoreMark` +3.8 % to +15.9 %; views.md, "Changes by the author").
    #[inline]
    fn view(region: &mut Box<[u8]>) -> Result<View<'_>, BusFault> {
        region
            .get_mut(..Self::NEEDS)
            .map(|region| View::in_region(region, Self::AT, Self::LEN))
            .ok_or(BusFault(()))
    }
}

/// The target of `C` whose window holds the address, at a leaf of the tree: its id.
struct HoldingLeaf<C>(u32, PhantomData<C>);

impl<C: Chip> tree::Visit for HoldingLeaf<C> {
    type Out = Option<TargetId>;

    fn leaf<N: tree::Span>(self) -> Self::Out {
        let window = Window::of(&Leaf::<C, N>::TARGET);
        window.offset(self.0, Width::W8).map(|_| Leaf::<C, N>::ID)
    }

    fn none(self) -> Self::Out {
        None
    }
}

/// The bytes of the target of `C` whose window holds the address, at a leaf of the tree: their place in the region.
struct BytesLeaf<C>(u32, PhantomData<C>);

impl<C: Chip> tree::Visit for BytesLeaf<C> {
    type Out = Option<Range<usize>>;

    fn leaf<N: tree::Span>(self) -> Self::Out {
        let window = Window::of(&Leaf::<C, N>::TARGET);
        let at = Leaf::<C, N>::AT as usize;
        let bytes = at..at + Leaf::<C, N>::LEN as usize;
        window.offset(self.0, Width::W8).map(|_| bytes)
    }

    fn none(self) -> Self::Out {
        None
    }
}

/// What a leaf reaches of the bus: the chip's state, the region, and the record of the last change. The region is its
/// box, whose length each leaf reads itself ([`Leaf::view`]).
struct Parts<'a, S> {
    state: &'a mut S,
    region: &'a mut Box<[u8]>,
    changed: &'a mut Range<u64>,
}

/// A read of `transfer` at the instant `at` of the bus's `parts`, at a leaf of the tree: its target's.
struct ReadLeaf<'a, C: Chip, A> {
    parts: Parts<'a, C::State>,
    transfer: Transfer,
    at: A,
}

impl<C: Chip, A: Fn() -> Instant> tree::Visit for ReadLeaf<'_, C, A> {
    type Out = Result<(u32, Option<Change>), BusFault>;

    #[inline]
    fn leaf<N: tree::Span>(self) -> Self::Out {
        let Parts {
            state,
            region,
            changed,
        } = self.parts;
        let target = &Leaf::<C, N>::TARGET;
        let access = access_at(target, self.transfer, &self.at)?;
        let mut view = Leaf::<C, N>::view(region)?;
        let value = (target.read)(state, &mut view, access)? & mask(self.transfer.width);
        let change = answer(&view, access, (target.base, Leaf::<C, N>::ID), changed);
        Ok((value, change))
    }

    fn none(self) -> Self::Out {
        Err(BusFault(()))
    }
}

/// A write of the masked `bits` of `transfer` at the instant `at` to the bus's `parts`, as [`ReadLeaf`]'s.
struct WriteLeaf<'a, C: Chip, A> {
    parts: Parts<'a, C::State>,
    transfer: Transfer,
    bits: u32,
    at: A,
}

impl<C: Chip, A: Fn() -> Instant> tree::Visit for WriteLeaf<'_, C, A> {
    type Out = Result<Option<Change>, BusFault>;

    #[inline]
    fn leaf<N: tree::Span>(self) -> Self::Out {
        let Parts {
            state,
            region,
            changed,
        } = self.parts;
        let target = &Leaf::<C, N>::TARGET;
        let access = access_at(target, self.transfer, &self.at)?;
        let mut view = Leaf::<C, N>::view(region)?;
        (target.write)(state, &mut view, access, self.bits)?;
        Ok(answer(
            &view,
            access,
            (target.base, Leaf::<C, N>::ID),
            changed,
        ))
    }

    fn none(self) -> Self::Out {
        Err(BusFault(()))
    }
}

/// The value of `width` at `addr` in the region `region` that a fetch reads, at a leaf of the tree: its target's bytes.
struct FetchLeaf<'a, C: Chip> {
    region: &'a [u8],
    addr: u32,
    width: Width,
    chip: PhantomData<C>,
}

impl<C: Chip> tree::Visit for FetchLeaf<'_, C> {
    type Out = Result<u32, BusFault>;

    fn leaf<N: tree::Span>(self) -> Self::Out {
        let target = &Leaf::<C, N>::TARGET;
        let at = Leaf::<C, N>::AT as usize;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: region-is-the-layout (views.md): the target's bytes lie in the region, \
                      which the bus allocates at the layout's size"
        )]
        let bytes = self
            .region
            .get(at..at + Leaf::<C, N>::LEN as usize)
            .expect("the bus's region is the layout's size");
        fetch_at(
            (Window::of(target), target.shape.ranges),
            bytes,
            (self.addr, self.width),
        )
    }

    fn none(self) -> Self::Out {
        Err(BusFault(()))
    }
}

/// What an access at `access` changed of the target `id` at `base`, by the record of its `view`: none where nothing
/// was stored, the transfer's bytes where the record is them, else the record, written to `changed` as addresses. Not
/// generic: it takes no state, so one test chip's targets take every arm.
#[inline]
fn answer(
    view: &View<'_>,
    access: Access,
    (base, id): (u32, TargetId),
    changed: &mut Range<u64>,
) -> Option<Change> {
    let record = view.changed()?;
    let offset = access.offset();
    if record == (offset..offset + access.width().bytes()) {
        return Some(Change::of_transfer(id));
    }
    *changed = u64::from(base) + u64::from(record.start)..u64::from(base) + u64::from(record.end);
    Some(Change::recorded_of(id))
}

/// The value of `width` at `addr` in the `bytes` of a target with the window and the ranges `window` and `ranges`, as a
/// fetch reads it: a bus fault where the window doesn't hold it, any of its bytes lies in a range with a read callback,
/// or the bytes end before it does. Not generic, so that one chip's tests take every arm.
fn fetch_at(
    (window, ranges): (Window, &[CallbackRange]),
    bytes: &[u8],
    (addr, width): (u32, Width),
) -> Result<u32, BusFault> {
    let offset = window.offset(addr, width).ok_or(BusFault(()))?;
    // A window can end at 2^32.
    let end = u64::from(offset) + u64::from(width.bytes());
    let computed = ranges
        .iter()
        .any(|range| range.read && u64::from(range.start) < end && offset < range.end);
    if computed {
        return Err(BusFault(()));
    }
    view::load(bytes, offset as usize, width)
}

/// The access of `transfer` at `at` in the window of `target`: a bus fault where the window doesn't hold it. Every way
/// to a target goes through it.
#[inline]
fn access_at<S>(
    target: &Target<S>,
    transfer: Transfer,
    at: &impl Fn() -> Instant,
) -> Result<Access, BusFault> {
    let offset = Window::of(target)
        .offset(transfer.addr, transfer.width)
        .ok_or(BusFault(()))?;
    Ok(Access::new(offset, transfer.width, at()))
}

/// The bus of a chip of the type `C`: it leads each transfer by its address to a target of `C`'s description.
///
/// It holds the chip's state struct, which holds the models of its targets, and one region of every target's bytes.
///
/// The route is a comparison tree over the windows of `C`'s description, built by the compiler; it holds no table. A
/// transfer no window holds, or its target's refusal, is a bus fault. The region lays the targets' bytes out in
/// guest-address order, at offsets the compiler computes from the description; it never moves while the bus lives. It
/// holds nothing of the core that issues the transfers. A temporary crate interface, until the public API for building
/// machines.
pub struct Bus<C: Chip> {
    state: C::State,
    region: Box<[u8]>,
    /// The addresses from the lowest to past the highest that the last access with a recorded [`Change`] stored.
    changed: Range<u64>,
}

impl<C: Chip> Bus<C> {
    /// Whether a read may change bytes a fetch reads: a target of `C` that backs bytes has a range with a read callback.
    /// A fetch reads only a target's bytes, and a callback of a target that backs none stores none.
    pub const READS_CHANGE: bool = {
        let targets = C::TARGETS;
        let mut reads = false;
        let mut index = 0;
        while index < targets.len() {
            let target = &targets[index];
            let mut k = 0;
            while k < target.shape.ranges.len() {
                reads |= target.shape.backed > 0 && target.shape.ranges[k].read;
                k += 1;
            }
            index += 1;
        }
        reads
    };

    /// The bus of `state`, with every target's bytes zero, in one region the bus allocates.
    #[must_use]
    pub fn new(state: C::State) -> Self {
        Self {
            state,
            // Zeroed by the allocator, so that pages no access touches cost nothing, and no value of the region's
            // size is built on the stack.
            region: vec![0; All::<C>::LAYOUT.size].into_boxed_slice(),
            changed: 0..0,
        }
    }

    /// The state struct.
    #[must_use]
    pub const fn state(&self) -> &C::State {
        &self.state
    }

    /// The state struct, to change it without a transfer.
    pub const fn state_mut(&mut self) -> &mut C::State {
        &mut self.state
    }

    /// The bytes of the target whose window holds `addr`; none where no target does or it backs none.
    ///
    /// # Panics
    /// Where the region ends before the layout does: a bug of sim, since the bus allocates it at the layout's size
    /// (`region-is-the-layout`).
    #[must_use]
    pub fn view(&self, addr: u32) -> Option<&[u8]> {
        let bytes = tree::find::<All<C>, _>(addr, BytesLeaf::<C>(addr, PhantomData))?;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: region-is-the-layout (views.md): a target's bytes lie in the region, \
                      which the bus allocates at the layout's size"
        )]
        let bytes = self
            .region
            .get(bytes)
            .expect("the bus's region is the layout's size");
        Some(bytes).filter(|bytes| !bytes.is_empty())
    }

    /// The same, to change them: the loader and the tests write a chip's bytes through it.
    ///
    /// # Panics
    /// As [`Bus::view`].
    pub fn view_mut(&mut self, addr: u32) -> Option<&mut [u8]> {
        let bytes = tree::find::<All<C>, _>(addr, BytesLeaf::<C>(addr, PhantomData))?;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: region-is-the-layout (views.md): as in Bus::view"
        )]
        let bytes = self
            .region
            .get_mut(bytes)
            .expect("the bus's region is the layout's size");
        Some(bytes).filter(|bytes| !bytes.is_empty())
    }

    /// The region of every target's bytes: the translator's code reads and writes a plain range's bytes at their
    /// offset in it ([`Bus::at`]). It never moves while the bus lives.
    pub fn region_mut(&mut self) -> &mut [u8] {
        &mut self.region
    }

    /// The offset in the region of the bytes of the target at `index` of `C`'s description, a constant of the chip's
    /// type: the targets' bytes lie in guest-address order with no gap.
    ///
    /// # Panics
    /// Where `index` is [`MAX_TARGETS`] or more.
    #[must_use]
    pub const fn at(index: usize) -> u32 {
        All::<C>::LAYOUT.at[index]
    }

    /// The addresses from the lowest to past the highest that the last access answered with a recorded [`Change`]
    /// stored; what the core tests against its translated code where the change is recorded.
    #[must_use]
    pub const fn changed(&self) -> &Range<u64> {
        &self.changed
    }

    /// The parts a leaf reaches.
    const fn parts(&mut self) -> Parts<'_, C::State> {
        Parts {
            state: &mut self.state,
            region: &mut self.region,
            changed: &mut self.changed,
        }
    }

    /// The value of `transfer`, zero-extended, read at the instant `at`, in the bus's byte lanes: the byte at offset
    /// `k` of the transfer is the value's bits 8k to 8k + 7; what its target answers above its width is dropped. With
    /// it, `Some` where a read callback changed its target's bytes, the [`Change`] saying which; host code
    /// ignores it.
    ///
    /// The tree of `C`'s windows leads the transfer to its target, whose window and functions are constants the
    /// compiler builds in.
    ///
    /// # Errors
    /// A [`BusFault`] where no window holds the transfer or its target answers one.
    #[inline]
    pub fn read(
        &mut self,
        transfer: Transfer,
        at: impl Fn() -> Instant,
    ) -> Result<(u32, Option<Change>), BusFault> {
        let leaf = ReadLeaf::<C, _> {
            parts: self.parts(),
            transfer,
            at,
        };
        tree::find::<All<C>, _>(transfer.addr, leaf)
    }

    /// Writes the low bytes of `value`, of `transfer`'s width, at the instant `at`, in the bus's byte lanes: the byte at
    /// offset `k` of the transfer is the value's bits 8k to 8k + 7; its target sees nothing above them.
    ///
    /// The tree leads the transfer as for [`Bus::read`]. The answer is `Some` where the write changed bytes, its
    /// [`Change`] saying which: the transfer's, or a record the bus holds, [`Bus::changed`]; `None` where it stored
    /// nothing: what the core tests against the code it translated from that target.
    ///
    /// # Errors
    /// As [`Bus::read`]'s.
    #[inline]
    pub fn write(
        &mut self,
        transfer: Transfer,
        value: u32,
        at: impl Fn() -> Instant,
    ) -> Result<Option<Change>, BusFault> {
        let leaf = WriteLeaf::<C, _> {
            parts: self.parts(),
            transfer,
            bits: value & mask(transfer.width),
            at,
        };
        tree::find::<All<C>, _>(transfer.addr, leaf)
    }

    /// The value of `width` at `addr` as a fetch reads it, zero-extended, in the bus's byte lanes: the bytes of the
    /// target whose window holds it, with no instant, and no code of a model run. A translator reads code through it, and
    /// host code reads a chip's bytes.
    ///
    /// # Errors
    /// A [`BusFault`] where no window holds the value, it lies in a range with a read callback, or the target's bytes
    /// end before it does.
    pub fn fetch(&self, addr: u32, width: Width) -> Result<u32, BusFault> {
        let leaf = FetchLeaf::<C> {
            region: &self.region,
            addr,
            width,
            chip: PhantomData,
        };
        tree::find::<All<C>, _>(addr, leaf)
    }
}

impl<C: Chip> sealed::Sealed for Bus<C> {}

/// The bus's fetch, without the chip's type.
impl<C: Chip> Code for Bus<C> {
    fn fetch(&self, addr: u32, width: Width) -> Result<u32, BusFault> {
        Self::fetch(self, addr, width)
    }
}

/// A clone with a state and a region of its own.
impl<C: Chip> Clone for Bus<C> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
            region: self.region.clone(),
            changed: self.changed.clone(),
        }
    }
}

/// Equal states and equal bytes; the windows are the type's.
impl<C: Chip> PartialEq for Bus<C> {
    fn eq(&self, other: &Self) -> bool {
        self.state == other.state && self.region == other.region
    }
}

/// The state, the region's length, and the last record.
impl<C: Chip> Debug for Bus<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Bus")
            .field("state", &self.state)
            .field("region", &self.region.len())
            .field("changed", &self.changed)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Access, Bus, BusFault, CallbackRange, Chip, MapAccess, MemoryView, Shape, Target, Transfer,
        View, Width,
    };
    use crate::time::Instant;

    /// Eight bytes: a word of plain bytes, then a word of one callback range both ways that refuses every access.
    #[derive(Clone, Debug, PartialEq)]
    struct Word;

    impl MemoryView for Word {
        const SIZE: u32 = 8;
        const BACKED: u32 = 8;
        const RANGES: &'static [CallbackRange] = &[CallbackRange {
            start: 4,
            end: 8,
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

    /// A chip of one [`Word`] at 0.
    struct One;

    impl Chip for One {
        type State = Word;
        const TARGETS: &'static [Target<Word>] = &[Target {
            base: 0,
            shape: Shape::of::<Word>(),
            read: |w: &mut Word, view, access| super::read(w, view, access),
            write: |w: &mut Word, view, access, value| super::write(w, view, access, value),
        }];
    }

    /// A chip of no target.
    struct Nothing;

    impl Chip for Nothing {
        type State = ();
        const TARGETS: &'static [Target<()>] = &[];
    }

    /// The instant of the tests' accesses: one function, so that every test of a chip reaches one instance of its
    /// leaves, which are generic over it.
    fn at() -> Instant {
        Instant::from_ps(0)
    }

    /// The word transfer at `addr`.
    fn word(addr: u32) -> Transfer {
        Transfer::new(addr, Width::W32).expect("an aligned word transfer")
    }

    /// Each way a leaf answers, on one target: its bytes, its callback's refusal, and an access past its window.
    #[test]
    fn a_leaf_answers_the_bytes_a_refusal_and_faults() {
        let mut bus = Bus::<One>::new(Word);
        assert!(
            bus.write(word(0), 7, at)
                .expect("the write at 0 is in the window")
                .is_some()
        );
        assert_eq!(bus.read(word(0), at), Ok((7, None)));
        assert_eq!(bus.read(word(4), at), Err(BusFault::new()));
        assert_eq!(bus.write(word(4), 7, at), Err(BusFault::new()));
        assert_eq!(bus.read(word(0x10), at), Err(BusFault::new()));
        assert_eq!(bus.write(word(0x10), 7, at), Err(BusFault::new()));
    }

    /// A fetch reads no byte of a range with a read callback: a word at 2, whose upper half lies in the range at 4,
    /// faults; the word at 0 and the halfword at 2 give the bytes.
    #[test]
    fn a_fetch_that_reaches_into_a_read_callback_s_range_faults() {
        let mut bus = Bus::<One>::new(Word);
        bus.view_mut(0).expect("address 0 has a view")[..4]
            .copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
        assert_eq!(bus.fetch(2, Width::W32), Err(BusFault::new()));
        assert_eq!(bus.fetch(0, Width::W32), Ok(0x4433_2211));
        assert_eq!(bus.fetch(2, Width::W16), Ok(0x4433));
    }

    /// The bus of [`One`] with a region shorter than its layout, which the bus never allocates.
    fn short() -> Bus<One> {
        let mut bus = Bus::<One>::new(Word);
        bus.region = Box::new([0; 3]);
        bus
    }

    /// A read or a write where the region is shorter than the layout (`region-is-the-layout`), a bug of sim, faults
    /// at its leaf: a panic there would cost every access a frame.
    #[test]
    fn an_access_over_a_region_shorter_than_the_layout_faults() {
        let mut bus = short();
        assert_eq!(bus.read(word(0), at), Err(BusFault::new()));
        assert_eq!(bus.write(word(0), 7, at), Err(BusFault::new()));
    }

    /// A fetch, as a read.
    #[test]
    #[should_panic(expected = "the bus's region is the layout's size")]
    fn a_fetch_over_a_region_shorter_than_the_layout_panics() {
        let _ = short().fetch(0, Width::W32);
    }

    /// A view, as a read.
    #[test]
    #[should_panic(expected = "the bus's region is the layout's size")]
    fn a_view_over_a_region_shorter_than_the_layout_panics() {
        let _ = short().view(0);
    }

    /// A view to change the bytes, as a read.
    #[test]
    #[should_panic(expected = "the bus's region is the layout's size")]
    fn a_view_mut_over_a_region_shorter_than_the_layout_panics() {
        let _ = short().view_mut(0);
    }

    /// A chip of no target has no bytes.
    #[test]
    fn a_chip_of_no_target_has_no_view() {
        let mut bus = Bus::<Nothing>::new(());
        assert_eq!(bus.view(0), None);
        assert_eq!(bus.view_mut(0), None);
    }

    /// A change gives back its target and its flag, for each of the 512 ids, by the transfer's bytes and recorded.
    #[test]
    fn a_change_gives_back_its_target_and_its_flag() {
        for k in 0..super::MAX_TARGETS {
            let id = super::TargetId(super::ALL[k]);
            let transfer = super::Change::of_transfer(id);
            let recorded = super::Change::recorded_of(id);
            assert_eq!((transfer.target(), transfer.recorded()), (id, false), "{k}");
            assert_eq!((recorded.target(), recorded.recorded()), (id, true), "{k}");
            assert_eq!(usize::from(id), k);
        }
    }

    /// Two registers of bytes: a write of the first, its one callback range, stores the value into the second.
    struct Stamp;

    impl MemoryView for Stamp {
        const SIZE: u32 = 8;
        const BACKED: u32 = 8;
        const RANGES: &'static [CallbackRange] = &[CallbackRange {
            start: 0,
            end: 4,
            read: false,
            write: true,
        }];

        fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
            view.load(access.offset(), access.width())
        }

        fn write(
            &mut self,
            view: &mut View<'_>,
            _: usize,
            _: Access,
            value: u32,
        ) -> Result<(), BusFault> {
            view.store(4, Width::W32, value)
        }
    }

    /// A window of no bytes, one callback range both ways, which refuses every access.
    struct Quiet;

    impl MemoryView for Quiet {
        const SIZE: u32 = 4;
        const BACKED: u32 = 0;
        const RANGES: &'static [CallbackRange] = &[CallbackRange {
            start: 0,
            end: 4,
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

    /// A chip of a [`Quiet`] at 0x100 and a [`Stamp`] at 0x200.
    struct Two;

    impl Chip for Two {
        type State = ();
        const TARGETS: &'static [Target<()>] = &[
            Target {
                base: 0x100,
                shape: Shape::of::<Quiet>(),
                read: |(), view, access| super::read(&mut Quiet, view, access),
                write: |(), view, access, value| super::write(&mut Quiet, view, access, value),
            },
            Target {
                base: 0x200,
                shape: Shape::of::<Stamp>(),
                read: |(), view, access| super::read(&mut Stamp, view, access),
                write: |(), view, access, value| super::write(&mut Stamp, view, access, value),
            },
        ];
    }

    /// A write callback that stores another register of a target other than the first is a recorded change of that
    /// target, its record the addresses of the register: `Bus::changed`.
    #[test]
    fn a_callback_s_change_names_its_target_and_the_addresses_it_stored() {
        let mut bus = Bus::<Two>::new(());
        let at = || Instant::from_ps(0);
        let change = bus
            .write(word(0x200), 7, at)
            .expect("the write at 0x200 is in the window")
            .expect("the callback's write changes its target");
        assert_eq!((usize::from(change.target()), change.recorded()), (1, true));
        assert_eq!(*bus.changed(), 0x204..0x208);
        assert_eq!(bus.read(word(0x204), at), Ok((7, None)));
        let mut bytes = [0; 8];
        let read = MemoryView::read(
            &mut Stamp,
            &mut View::of(&mut bytes),
            0,
            Access::new(0, Width::W32, at()),
        );
        assert_eq!(read, Ok(0));
        assert_eq!(bus.read(word(0x100), at), Err(BusFault::new()));
        assert_eq!(bus.write(word(0x100), 7, at), Err(BusFault::new()));
    }

    /// A read may change bytes only where a target that backs bytes has a range with a read callback: not on a chip
    /// whose target of bytes has only a write callback and whose read callback's target backs none.
    #[test]
    fn reads_change_only_with_a_read_callback_over_bytes() {
        let reads = [Bus::<One>::READS_CHANGE, Bus::<Two>::READS_CHANGE];
        assert_eq!(reads, [true, false]);
    }

    /// The callback range of `start` to `end`, with a read callback if `read` and a write one if `write`.
    const fn range(start: u32, end: u32, read: bool, write: bool) -> CallbackRange {
        CallbackRange {
            start,
            end,
            read,
            write,
        }
    }

    /// The plain ranges of the shape of `size` and `backed` bytes and `ranges`, as `(start, end, read-write)`.
    fn plain(size: u32, backed: u32, ranges: &'static [CallbackRange]) -> Vec<(u32, u32, bool)> {
        let shape = Shape {
            size,
            backed,
            ranges,
        };
        shape
            .plain()
            .map(|p| (p.start, p.end, p.access == MapAccess::ReadWrite))
            .collect()
    }

    /// A shape's plain ranges are its backed bytes outside each direction's callbacks: bytes of no range both ways; a
    /// range of a write callback alone plain for reads, two such ranges side by side one; a range plain for writes alone,
    /// or for neither, in none; nothing past the backed bytes, nor of a target that backs none.
    #[test]
    fn the_plain_ranges_are_the_backed_bytes_outside_each_direction_s_callbacks() {
        static ALL: [CallbackRange; 1] = [range(0, 16, true, true)];
        static RANGES: [CallbackRange; 5] = [
            range(4, 8, false, true),
            range(8, 12, false, true),
            range(16, 20, true, false),
            range(20, 24, true, true),
            range(28, 40, true, true),
        ];
        static TAIL: [CallbackRange; 1] = [range(0, 8, false, true)];
        assert_eq!(plain(16, 16, &[]), [(0, 16, true)]);
        assert_eq!(plain(16, 0, &ALL), []);
        assert_eq!(
            plain(40, 32, &RANGES),
            [(0, 4, true), (4, 12, false), (12, 16, true), (24, 28, true)]
        );
        assert_eq!(plain(8, 8, &TAIL), [(0, 8, false)]);
        assert_eq!(range(0, 8, false, true), TAIL[0]);
    }

    /// The region is every target's bytes, each at its constant offset, with no gap: the second target's after the
    /// first's none.
    #[test]
    fn a_target_s_bytes_lie_at_their_offset_in_the_region() {
        let mut bus = Bus::<Two>::new(());
        bus.view_mut(0x200).expect("the second target has a view")[4] = 0xAB;
        let at = Bus::<Two>::at(1);
        assert_eq!(
            (
                at,
                bus.region_mut().len(),
                bus.region_mut()[at as usize + 4]
            ),
            (0, 8, 0xAB)
        );
    }

    /// A shape of no backed bytes has no plain range, whatever its first range's callbacks: one with a write callback
    /// alone, plain for reads where it had bytes, gives none.
    #[test]
    fn a_shape_of_no_bytes_has_no_plain_range_even_without_a_read_callback() {
        const WRITES: [CallbackRange; 1] = [range(0, 16, false, true)];
        assert_eq!(plain(16, 0, &WRITES), []);
    }

    /// A store of plain bytes whose record is exactly its transfer's bytes is a change of its target by those bytes,
    /// not a recorded one, past the target's first word and at each width.
    #[test]
    fn a_plain_store_is_a_change_by_its_transfer_s_bytes() {
        let mut bus = Bus::<Two>::new(());
        let at = || Instant::from_ps(0);
        for (addr, width) in [(0x204, Width::W32), (0x206, Width::W16), (0x207, Width::W8)] {
            let change = bus
                .write(
                    Transfer::new(addr, width).expect("an aligned transfer"),
                    7,
                    at,
                )
                .expect("the write at 0x204 to 0x207 is in the window")
                .expect("a store of bytes changes its target");
            assert_eq!(
                (usize::from(change.target()), change.recorded()),
                (1, false),
                "{addr:#x} {width:?}"
            );
        }
    }
}
