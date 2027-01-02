//! Memory: the peripheral API, and the bus that leads transfers to the models of a chip.
//!
//! A model answers the bus as a [`MemoryView`]: the bytes of its window that it backs are a view, which the bus owns,
//! and the [`CallbackRange`]s of its type run the model, which gets the access and a [`View`] of its bytes. The bus
//! reads and writes the bytes of an access outside every callback range itself and runs no code of the model for it. The
//! [`Bus`] of a [`Chip`] type holds the chip's state and one region of every view's bytes, laid out in guest-address
//! order, and leads each naturally aligned [`Transfer`] by its address to a target of the chip's description, by a
//! page table of its windows, one per chip type, whose page a window edge splits takes a comparison tree the compiler
//! builds. A route miss, an access past a view's bytes with no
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

use crate::signal::sealed::{Lines, Marked as _, Sealed as _};
use crate::signal::{self, Carries, Edges, Input, Marks, OutputSet, Value};
use crate::time::{AccessInstant, Instant};

mod agenda;
mod board;
#[cfg(test)]
mod counted;
#[cfg(test)]
mod due;
mod index;
mod intercept;
mod master;
mod packed;
#[cfg(test)]
mod plain_counted;
mod table;
mod transfers;
mod tree;
mod view;
#[cfg(test)]
mod watched;
#[cfg(test)]
mod wired;

pub use board::{Board, LineOf, NetOf, OnChip, PadOf};
pub use intercept::{AddressRange, Bytes, Interceptor};
pub use master::{Master, Step};
pub use transfers::{TransferPlan, Transfers};
pub use view::{CallbackRange, MemoryView, View, read, write};

use agenda::{Agenda, due};
use index::{ALL, Index};
use intercept::{Place, Places};
use packed::Packed;
use table::Table;
#[doc(hidden)]
pub use table::{ROUTES, Routes, SHARED, route_in};

/// The most targets a chip's description has: the routes of the bus's page table, the ids, and the core's ranges.
pub const MAX_TARGETS: usize = 512;

/// The most connections a chip lists: the bus marks the connections of a wave ([`Connection`]) one bit each, in an
/// array of this many bits.
pub const MAX_CONNECTIONS: usize = 1024;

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
    /// The target of `C` whose window holds `addr`, by the bus's page table; none outside every window.
    #[must_use]
    pub fn holding<C: Chip>(addr: u32) -> Option<Self> {
        let route = Table::of::<C>().plain(addr);
        table::find::<C, _>(route, HoldingLeaf::<C>(addr, PhantomData))
    }
}

/// What an access changed of a target's bytes: the target, and whether the bus holds the record of
/// the bytes, [`Bus::changed`], or the bytes are the transfer's. Only sim makes one.
///
/// With it, whether the access ended the core's run ([`Change::ends_run`]).
///
/// ```
/// use sim::memory::{BusFault, Change};
///
/// assert_eq!(size_of::<Result<Option<Change>, BusFault>>(), 2);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Change(Packed);

/// The bit of a packed change that says the access ended the core's run, above the record's.
const ENDS_RUN: usize = 2 * MAX_TARGETS;

impl Change {
    /// The change of the target `id` by the transfer's bytes.
    const fn of_transfer(id: TargetId) -> Self {
        Self(packed::ALL[id.0 as usize])
    }

    /// The change of the target `id` whose record is in the bus.
    const fn recorded_of(id: TargetId) -> Self {
        Self(packed::ALL[MAX_TARGETS + id.0 as usize])
    }

    /// The same change, by an access that ended the core's run.
    const fn ending(self) -> Self {
        Self(packed::ALL[self.0 as usize | ENDS_RUN])
    }

    /// The target of the access.
    #[must_use]
    pub const fn target(self) -> TargetId {
        TargetId(ALL[self.0 as usize % MAX_TARGETS])
    }

    /// Whether the bus holds the record of the bytes that changed, [`Bus::changed`]; else they are the transfer's; a
    /// record may hold bytes of other targets, which a reaction or a wake-up stored, and none where the access only
    /// ended the run.
    #[must_use]
    pub const fn recorded(self) -> bool {
        self.0 as usize & MAX_TARGETS != 0
    }

    /// Whether the access ended the core's run ([`Bus::ENDS_RUNS`]): an operation of it moved a slot of the chip's
    /// agenda before the run's end ([`Bus::end_run_at`]), set a range of an interceptor ([`View::intercept`]), or
    /// changed an input of the core.
    #[must_use]
    pub const fn ends_run(self) -> bool {
        self.0 as usize & ENDS_RUN != 0
    }
}

// compile-time: the whole answer of a write is one u16, its None and Err in Packed's niches (2048, 2049), so that the
// core's test of the answer folds into each leaf of the bus's routes (specs/architecture/memory.md, "A transfer at its
// target"; specs/architecture/agenda.md, "The early end").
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

    /// As [`Bus::fetch`], and the target whose window holds the value, from one lookup of the route.
    ///
    /// # Errors
    /// As [`Bus::fetch`].
    fn fetch_held(&self, addr: u32, width: Width) -> Result<(u32, TargetId), BusFault>;

    /// Whether a value of `width` at `addr` shares a byte with a range of an interceptor whose reads call: the output of
    /// a transfer, whose bytes may change with no access, and may be those from before a unit that is due.
    fn meets_output(&self, addr: u32, width: Width) -> bool;

    /// As [`Bus::take_end`].
    fn take_end(&mut self) -> bool;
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
pub struct Access<'a> {
    at: AccessInstant<'a>,
    offset: u32,
    width: Width,
}

impl<'a> Access<'a> {
    /// The access of `width` at `offset`, reaching its target at `at`.
    #[must_use]
    pub const fn new(offset: u32, width: Width, at: Instant) -> Self {
        Self {
            at: AccessInstant::at(at),
            offset,
            width,
        }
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

    /// The instant the access reaches its target, computed where it is used as one.
    #[must_use]
    #[inline]
    pub const fn instant(&self) -> AccessInstant<'a> {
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
    /// The connections between the chip's models, none by default, in the order of their producers: those with no
    /// model first, then those with a target, by the base of their model's first target, then those with a name, in
    /// the order of [`MODELS`](Chip::MODELS). A list out of that order or of more than [`MAX_CONNECTIONS`] connections
    /// doesn't compile.
    const CONNECTIONS: &'static [Connection<Self>] = &[];
    /// The chip's models that have a slot in its agenda, a name, or several targets, none by default. A model at no
    /// base or at one that no target has, two models of one target or of one name, or more than [`MAX_TARGETS`] models
    /// don't compile. The chip's masters ([`Chip::MASTERS`]) count toward that limit.
    const MODELS: &'static [Model<Self::State>] = &[];
    /// The chip's masters beside its cores, none by default, in the order in which they run where several are due at
    /// one instant. A master has a slot in the agenda, as a model has. A master whose `target` no target has, one whose
    /// target has a model or another master, or more than [`MAX_TARGETS`] models and masters together don't compile.
    const MASTERS: &'static [Master<Self::State>] = &[];
    /// The counts that the callbacks of the chip's targets ask at an access, at most one per target, none by default. A
    /// base that no target has, or two entries of one target, don't compile.
    const COUNTS: &'static [Counted<Self::State>] = &[];
    /// The chip's interceptors, none by default, in the order in which an access meets them. One whose `target` isn't
    /// the target of a master, and two of one target, don't compile.
    const INTERCEPTORS: &'static [Interceptor<Self::State>] = &[];
}

/// A count that a target's callbacks ask at an access, `edges.count(access.instant())`, in the chip's state `S`.
///
/// The bus makes its constants of the core's clock before the callback, so that the count answers from the core's
/// cycle. A count that no chip lists answers the same from the instant, slower. A read of a target with connections, or
/// of one with a model or a master where a slot lies before the run's end, makes them, and an access of a target with
/// neither, read or write; other accesses answer by those that are there. At a target with neither, a count one to one
/// with the core's clock answers on the quick path ([`Bus::read_quick`]); any other takes each access off it, slower
/// than a count that isn't listed. A target whose callbacks ask counts of two clocks lists the one it asks often. A
/// temporary crate interface, until the public API for building machines.
///
/// ```
/// use sim::memory::Counted;
/// use sim::signal::{Digital, Edges};
/// use sim::time::{Clock, Freq, Instant};
///
/// /// A chip's state with a timer's count.
/// struct Board {
///     ticks: Edges,
/// }
///
/// const TICKS: Counted<Board> = Counted { target: 0x4000_0000, edges: |board| &mut board.ticks };
/// let clock = Clock::new(Freq::from_hz(48_000_000)?, Instant::from_ps(0));
/// let mut board = Board { ticks: Edges::new(Digital::clock(clock), Instant::from_ps(0)) };
/// assert_eq!((TICKS.edges)(&mut board).count(Instant::from_ps(62_500)), 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Counted<S> {
    /// The base of the target in [`Chip::TARGETS`].
    pub target: u32,
    /// The count in the chip's state.
    pub edges: fn(&mut S) -> &mut Edges,
}

// Clone, Copy, and Debug by hand, with no bound on `S`, as `Connection`'s: the debug output names the target.
impl<S> Clone for Counted<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for Counted<S> {}

impl<S> Debug for Counted<S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Counted")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

/// A model with a slot in the agenda: the instant of its next wake-up, which its operations set through the view they
/// get ([`View::wake_at`]), and its wake-up at that instant.
///
/// The model merges its own timers into its one slot, and handles everything due when it wakes. Its callbacks, its
/// reactions, and its wake-up get views that hold its slot: a callback of one of its targets, and a reaction of a
/// [`Consumer`] that names the model by one of its targets or by its name. The slot is empty when the wake-up starts
/// and at [`Bus::new`]. A temporary crate interface, until the public API for building machines.
///
/// ```
/// use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Model, Shape, Target, Transfer, View, Width};
/// use sim::time::{Instant, SimDuration};
///
/// /// A one-shot timer: a write of its first word arms it that many picoseconds later; its second word counts firings.
/// #[derive(Clone, Debug, PartialEq)]
/// struct OneShot;
///
/// impl MemoryView for OneShot {
///     const SIZE: u32 = 8;
///     const BACKED: u32 = 8;
///     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: false, write: true }];
///
///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
///         Err(BusFault::new())
///     }
///
///     fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
///         view.wake_at(Some(access.instant() + SimDuration::from_ps(u64::from(value))));
///         Ok(())
///     }
/// }
///
/// /// The wake-up: one more firing in the second word.
/// fn fire(_: &mut OneShot, view: &mut View<'_>, _: Instant) {
///     let fired = view.load(4, Width::W32).unwrap_or(0);
///     let _ = view.store(4, Width::W32, fired + 1);
/// }
///
/// struct Board;
///
/// impl Chip for Board {
///     type State = OneShot;
///     const TARGETS: &'static [Target<OneShot>] = &[Target {
///         base: 0x100,
///         shape: Shape::of::<OneShot>(),
///         read: sim::memory::read,
///         write: sim::memory::write,
///     }];
///     const MODELS: &'static [Model<OneShot>] = &[Model::at(&[0x100], fire)];
/// }
///
/// let mut bus = Bus::<Board>::new(OneShot);
/// let (word, ps) = (Transfer::new(0x100, Width::W32).ok_or("aligned")?, Instant::from_ps);
/// bus.write(word, 500, || ps(1_000))?;
/// assert_eq!(bus.head(), Some(ps(1_500)));
/// // A wake-up due at 1 500 ps runs once the instant is reached: before the accesses at 1 500 ps.
/// bus.wake(ps(1_499));
/// assert_eq!(bus.fetch(0x104, Width::W32), Ok(0));
/// bus.wake(ps(1_500));
/// assert_eq!((bus.fetch(0x104, Width::W32), bus.head(), bus.now()), (Ok(1), None, ps(1_500)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Model<S> {
    /// The model's targets or its name.
    ids: Ids,
    /// The wake-up at the slot's instant, with the view of the first target's bytes.
    wake: fn(&mut S, &mut View<'_>, Instant),
}

/// How a chip's list names a model: by the bases of its targets, at least one, or by its name.
#[derive(Clone, Copy)]
enum Ids {
    Targets(&'static [u32]),
    Name(&'static str),
}

impl<S> Model<S> {
    /// The one model of the targets at `bases`: they share its slot and its outputs. Its wake-up's view holds the bytes
    /// of the first of `bases`. No base, or one of no target, doesn't compile.
    #[must_use]
    pub const fn at(bases: &'static [u32], wake: fn(&mut S, &mut View<'_>, Instant)) -> Self {
        let ids = Ids::Targets(bases);
        Self { ids, wake }
    }

    /// A model with no target, such as an external model or a net; its views hold no bytes.
    #[must_use]
    pub const fn named(name: &'static str, wake: fn(&mut S, &mut View<'_>, Instant)) -> Self {
        let ids = Ids::Name(name);
        Self { ids, wake }
    }
}

// Clone, Copy, and Debug by hand, with no bound on `S`, as `Connection`'s: the debug output names the model.
impl<S> Clone for Model<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for Model<S> {}

impl<S> Debug for Model<S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let ids: Vec<ModelId> = match self.ids {
            Ids::Targets(bases) => bases.iter().map(|&base| ModelId::Target(base)).collect(),
            Ids::Name(name) => vec![ModelId::Name(name)],
        };
        f.debug_struct("Model")
            .field("ids", &ids)
            .finish_non_exhaustive()
    }
}

/// How an end of a connection names its model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelId {
    /// The base of one of its targets.
    Target(u32),
    /// Its name ([`Model::named`]).
    Name(&'static str),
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

/// The outputs of one model of the chip `C`: the one place that names them.
///
/// `MODEL` names the model: the bus delivers along the connections from the producer after each operation of that model
/// that set a line of them, a callback of any of its targets, a reaction, or its wake-up, and only along those of the
/// lines set, since only a set line can change an input. A model has one set of outputs, whichever of its targets
/// names it: a debug build's [`Bus::new`] panics for a second one.
pub trait Producer<C: Chip> {
    /// The outputs' type: an [`Outputs`](crate::signal::Outputs) of the producer's value type and count of lines, or a
    /// [`PinOutputs`](crate::signal::PinOutputs) of a model with signals and pads.
    type Outputs: OutputSet;
    /// Its model; `None` for a producer with no model, whose lines only host code sets ([`Bus::drive`]).
    const MODEL: Option<ModelId>;
    /// The outputs in the chip's state.
    const OUTPUTS: fn(&mut C::State) -> &mut Self::Outputs;
}

/// A consumer's end of a connection, named once, as [`Producer`] names a producer's: an input of the chip `C`, and its
/// model's reaction to a change.
///
/// [`INPUT`](Consumer::INPUT) reaches the input in the chip's state, and [`MODEL`](Consumer::MODEL) names the model,
/// whose [`View`] the reaction gets, and whose outputs the reaction may set. [`Connection::of`] connects a line of a
/// producer to it. An input has one connection: a debug build's [`Bus::new`] panics for a second one.
///
/// ```
/// use sim::memory::{
///     Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, MemoryView, ModelId, Producer, Shape,
///     Target, Transfer, View, Width,
/// };
/// use sim::signal::{Change, Digital, Input, Level, Outputs};
/// use sim::time::Instant;
///
/// /// A switch: a write of its word sets its line, high for a value other than 0.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Switch {
///     outs: Outputs<Digital, 1>,
/// }
///
/// impl MemoryView for Switch {
///     const SIZE: u32 = 4;
///     const BACKED: u32 = 0;
///     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: false, write: true }];
///
///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
///         Err(BusFault::new())
///     }
///
///     fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, value: u32) -> Result<(), BusFault> {
///         self.outs.set(0, Level::from(value != 0).into());
///         Ok(())
///     }
/// }
///
/// /// A lamp: its word, plain bytes, holds the line's level in bit 0 and the count of its changes above it.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Lamp {
///     line: Input<Digital>,
///     changes: u32,
/// }
///
/// impl MemoryView for Lamp {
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
/// impl Lamp {
///     /// The reaction to a change of its line: its word updated.
///     fn on_line(&mut self, view: &mut View<'_>, change: Change<Digital>) {
///         self.changes += 1;
///         let word = self.changes << 1 | u32::from(change.edge() == Some(Level::High));
///         let _ = view.store(0, Width::W32, word);
///     }
/// }
///
/// #[derive(Clone, Debug, PartialEq)]
/// struct Board {
///     switch: Switch,
///     lamp: Lamp,
/// }
///
/// /// The switch's outputs: one line.
/// struct FromSwitch;
///
/// impl Producer<Board> for FromSwitch {
///     type Outputs = Outputs<Digital, 1>;
///     const MODEL: Option<ModelId> = Some(ModelId::Target(0x100));
///     const OUTPUTS: fn(&mut Board) -> &mut Self::Outputs = |b| &mut b.switch.outs;
/// }
///
/// /// The lamp's line.
/// struct ToLamp;
///
/// impl Consumer<Board> for ToLamp {
///     type Value = Digital;
///     const MODEL: Option<ModelId> = Some(ModelId::Target(0x200));
///     const INPUT: fn(&mut Board) -> &mut Input<Digital> = |b| &mut b.lamp.line;
///     const REACTION: fn(&mut Board, &mut View<'_>, Change<Digital>) = |b, view, change| b.lamp.on_line(view, change);
/// }
///
/// impl Chip for Board {
///     type State = Self;
///     const TARGETS: &'static [Target<Self>] = &[
///         Target {
///             base: 0x100,
///             shape: Shape::of::<Switch>(),
///             read: |b: &mut Board, view, access| sim::memory::read(&mut b.switch, view, access),
///             write: |b: &mut Board, view, access, value| sim::memory::write(&mut b.switch, view, access, value),
///         },
///         Target {
///             base: 0x200,
///             shape: Shape::of::<Lamp>(),
///             read: |b: &mut Board, view, access| sim::memory::read(&mut b.lamp, view, access),
///             write: |b: &mut Board, view, access, value| sim::memory::write(&mut b.lamp, view, access, value),
///         },
///     ];
///     const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<FromSwitch, 0, ToLamp>()];
/// }
///
/// let switch = Switch { outs: Outputs::new([Digital::LOW]) };
/// let lamp = Lamp { line: Input::new(Digital::LOW), changes: 0 };
/// let mut bus = Bus::<Board>::new(Board { switch, lamp });
/// let (word, ps) = (Transfer::new(0x100, Width::W32).ok_or("aligned")?, Instant::from_ps);
/// // A write at 1 000 ps sets the line high: the lamp reacts at that instant, and a plain read sees its word.
/// let answer = bus.write(word, 1, || ps(1_000))?;
/// assert_eq!(bus.fetch(0x200, Width::W32), Ok(0b11));
/// let line = bus.state().lamp.line;
/// assert_eq!(line.last(), Change { at: ps(1_000), before: Digital::LOW, after: Digital::HIGH });
/// assert_eq!((line.sample(ps(1_000)), line.sample(ps(1_001))), (Level::Low, Level::High));
/// // The answer's record holds the bytes the reaction stored, which the core tests against the code it translated.
/// assert_eq!((answer.map(|change| change.recorded()), bus.changed()), (Some(true), &(0x200..0x204)));
/// // The same level again is no change.
/// bus.write(word, 7, || ps(2_000))?;
/// assert_eq!(bus.state().lamp.changes, 1);
/// // Host code sets a value between runs, as a change at the bus's now: the last delivery's instant, or later.
/// assert_eq!(bus.now(), ps(1_000));
/// bus.advance(ps(3_000));
/// bus.drive(|b| b.switch.outs.set(0, Digital::LOW));
/// assert_eq!(bus.fetch(0x200, Width::W32), Ok(0b100));
/// assert_eq!(bus.state().lamp.line.last().at, ps(3_000));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub trait Consumer<C: Chip> {
    /// The signal's value type.
    type Value: Value;
    /// Its model: for a [`Target`](ModelId::Target), the one whose bytes the reaction's view holds; `None` for the
    /// core, whose reaction gets a view of no bytes and whose changes end its run and reach no further.
    const MODEL: Option<ModelId>;
    /// The input in the chip's state.
    const INPUT: fn(&mut C::State) -> &mut Input<Self::Value>;
    /// The model's reaction to a change, which its input holds already; none by default.
    const REACTION: fn(&mut C::State, &mut View<'_>, signal::Change<Self::Value>) = |_, _, _| {};
}

/// A connection in [`Chip::CONNECTIONS`]: the delivery that the bus runs along it, which [`Connection::of`] makes from
/// a [`Producer`]'s line and a [`Consumer`], their value type erased into function pointers.
///
/// The bus delivers the changes of one instant in waves. The first wave holds the connections of the lines that an
/// operation set: those of its model's outputs after a callback, every connection after [`Bus::new`] and
/// [`Bus::drive`]. First, each connection of the wave compares its line's value with its input's, and where they
/// differ, the input takes the change at the bus's instant: no reaction of the wave has run yet, so every input takes
/// the value its producer's operation ended with. Then the reactions to those changes run, in the list's order. The
/// connections of the lines that the reactions set make the next wave, at the same instant, until a wave changes no
/// input. An equal value is no change, so that a loop of models ends where nothing changes; a loop whose values never
/// settle never ends, as a ring oscillator doesn't. The list's order decides only the order of one wave's reactions.
pub struct Connection<C: Chip + ?Sized> {
    /// The producer's model, `Producer::MODEL`.
    from: Option<ModelId>,
    /// The mark of the producer's line.
    line: usize,
    /// The rank of the producer's model in the list's order ([`rank_of`]).
    rank: u16,
    /// The consumer's model, `Consumer::MODEL`.
    to: Option<ModelId>,
    /// The index of the consumer's target in the description, `u16::MAX` for none ([`consumer_of`]).
    consumer: u16,
    /// The commit: the input takes the line's value at the instant where they differ; whether it did.
    commit: fn(&mut C::State, Instant) -> bool,
    /// The marks of the producer's outputs.
    marks: fn(&mut C::State) -> Marks<'_>,
    /// The reaction to the input's last change, with the view of the consumer's bytes: what a board's entry of a chip's
    /// connection calls.
    react: fn(&mut C::State, &mut View<'_>),
    /// The reaction as a wave runs it ([`stepped`]).
    step: Reacting<C>,
    /// The address of the input, by which two connections reach one.
    input: fn(&mut C::State) -> usize,
}

/// A reaction as a wave runs it, at its instant: what it stored, and the connections of the lines it set into the next
/// wave.
type Reacting<C> = for<'a, 'b> fn(Reach<'a, <C as Chip>::State>, &'b mut [u64], Instant) -> Hull;

/// The consumer's end of a connection as its step reaches it: the model and the reaction, constants of the type.
trait End<C: Chip> {
    /// The consumer's model.
    const TO: Option<ModelId>;
    /// The reaction to the input's last change, with `view`.
    fn react(state: &mut C::State, view: &mut View<'_>);
}

/// The end of the consumer `K`.
struct Direct<K>(PhantomData<K>);

/// What a reaction reaches of its consumer's model.
#[derive(Clone, Copy)]
struct Owner {
    /// The model's place in the wiring, [`NO_PLACE`] for the core: the outputs whose lines a reaction sets.
    place: u16,
    /// The model's index in the list, [`NO_MODEL`] for none: the slot that the reaction's view holds.
    slot: u16,
    /// The base of the consumer's target, 0 for none: where the view's bytes lie on the bus.
    base: u32,
}

// Clone, Copy, and Debug by hand, with no bound on `C`: the debug output names the two models.
impl<C: Chip + ?Sized> Clone for Connection<C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C: Chip + ?Sized> Copy for Connection<C> {}

impl<C: Chip + ?Sized> Debug for Connection<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Connection")
            .field("from", &self.from)
            .field("to", &self.to)
            .finish_non_exhaustive()
    }
}

impl<C: Chip> Connection<C> {
    /// From line `LINE` of the producer `P` to the consumer `K`, of one value type, which picks the kind of line where
    /// the producer has two ([`Carries`]).
    ///
    /// A line that the producer doesn't have doesn't compile, nor does a model that the chip doesn't have, by a
    /// target's base or by a name.
    #[must_use]
    pub const fn of<P, const LINE: usize, K>() -> Self
    where
        K: Consumer<C>,
        P: Producer<C, Outputs: Carries<K::Value>>,
    {
        // compile-time: the line is one of the producer's, so that a commit reads it (specs/architecture/signals.md,
        // "Decisions").
        const {
            assert!(
                LINE < <P::Outputs as Carries<K::Value>>::LINES,
                "a connection's LINE is a line of its producer's outputs"
            );
        }
        // compile-time: a producer's MODEL is one of the chip's, so that the bus delivers along it after that model's
        // operations (specs/architecture/signals.md, "Decisions").
        let rank = const {
            let rank = rank_of::<C>(P::MODEL);
            assert!(
                rank != usize::MAX,
                "a producer's MODEL is the base of a target or the name of a model"
            );
            narrow(rank)
        };
        // compile-time: a consumer's MODEL is one of the chip's, so that its reaction's view is that target's bytes and
        // holds that model's slot (specs/architecture/signals.md, "Decisions").
        const {
            assert!(
                placed::<C>(K::MODEL),
                "a consumer's MODEL is the base of a target or the name of a model"
            );
        }
        let consumer = const { consumer_of::<C>(K::MODEL).0 };
        Self {
            from: P::MODEL,
            line: <P::Outputs as Lines<K::Value>>::FIRST + LINE,
            rank,
            to: K::MODEL,
            consumer,
            commit: commit::<C, P, LINE, K>,
            marks: marks::<C, P>,
            react: Direct::<K>::react,
            step: stepped::<C, Direct<K>>,
            input: input::<C, K>,
        }
    }
}

/// The index of the target of `C` that a connection's consumer names, and the place of its bytes in the region;
/// `u16::MAX` and no bytes where it names none.
const fn consumer_of<C: Chip>(to: Option<ModelId>) -> (u16, (u32, u32)) {
    let index = match to {
        Some(ModelId::Target(base)) => index_of(C::TARGETS, base),
        Some(ModelId::Name(_)) | None => None,
    };
    let layout = &All::<C>::LAYOUT;
    match index {
        Some(index) => (narrow(index), (layout.at[index], layout.len[index])),
        None => (u16::MAX, (0, 0)),
    }
}

/// What a reaction reaches of the model `to` of `C`, one that [`placed`] finds.
const fn owner_of<C: Chip>(to: Option<ModelId>) -> Owner {
    let models = All::<C>::MODELS;
    match to {
        None => Owner {
            place: NO_PLACE,
            slot: NO_MODEL,
            base: 0,
        },
        Some(ModelId::Target(base)) => {
            let index = consumer_of::<C>(to).0 as usize;
            Owner {
                place: models.places[index],
                slot: models.of_target[index],
                base,
            }
        }
        Some(ModelId::Name(_)) => {
            let place = rank_of::<C>(to) - 1;
            Owner {
                place: narrow(place),
                slot: narrow(place - MAX_TARGETS),
                base: 0,
            }
        }
    }
}

/// The commit of the connection from the line `LINE` of `P` to `K` at `at`: its input takes the line's value where they
/// differ; whether it did.
fn commit<C: Chip, P, const LINE: usize, K>(state: &mut C::State, at: Instant) -> bool
where
    K: Consumer<C>,
    P: Producer<C, Outputs: Carries<K::Value>>,
{
    let value = *(P::OUTPUTS)(state).line(LINE);
    (K::INPUT)(state).take(&value, at)
}

/// The marks of the producer `P`'s outputs.
fn marks<C: Chip, P: Producer<C>>(state: &mut C::State) -> Marks<'_> {
    (P::OUTPUTS)(state).marked()
}

impl<C: Chip, K: Consumer<C>> End<C> for Direct<K> {
    const TO: Option<ModelId> = K::MODEL;

    #[inline]
    fn react(state: &mut C::State, view: &mut View<'_>) {
        let change = (K::INPUT)(state).last();
        // Measured: a copy of any two signals is a call of `memcpy`, and most changes are of levels, a few bytes.
        if let Some(levels) = K::Value::levels(&change) {
            (K::REACTION)(state, view, levels);
        } else {
            (K::REACTION)(state, view, change);
        }
    }
}

/// The step of the reaction of the end `E`, whose view, slot, and marks are constants, so that a reaction that stores
/// nothing, and a model that sets nothing, cost no code: the catch-up of an interceptor whose master the consumer is,
/// then the reaction with the view of its consumer's bytes in the region, which holds the slot of the consumer's model,
/// then the marks of the lines it set into `next`.
// #[gamma::skip(parameter.default_shadow, reason = "a reaction's instant reaches only its debug check")]
fn stepped<C: Chip, E: End<C>>(
    (state, region, agenda): Reach<'_, C::State>,
    next: &mut [u64],
    at: Instant,
) -> Hull {
    let (offset, len) = const { consumer_of::<C>(E::TO).1 };
    let owner = const { owner_of::<C>(E::TO) };
    if All::<C>::INTERCEPTS
        && let Some(on) = intercepting::<C>(agenda)
    {
        let slot = usize::from(owner.slot);
        let through = agenda.through(slot, at);
        (on.own)((&mut *state, &mut *region, &mut *agenda), slot, through);
    }
    let mut view = View::in_region(region, offset, len).holding(agenda.slots(), owner.slot);
    E::react(state, &mut view);
    let stored = Hull::of(owner.base, view.changed());
    // invariant-not-enforced: wake-not-before-now (specs/architecture/agenda.md): a reaction at `at` sets its model's
    // slot at or after `at`.
    debug_assert!(
        agenda
            .slots()
            .get(usize::from(owner.slot))
            .is_none_or(|slot| slot >= at),
        "a reaction sets its model's slot at or after its instant"
    );
    // A reaction sets lines of its model's outputs; the core, at no place, starts no wave.
    let set = const { set_of::<C>(owner_of::<C>(E::TO).place as usize) };
    gather::<C>(state, set, next);
    stored
}

/// The address of the consumer `K`'s input.
fn input<C: Chip, K: Consumer<C>>(state: &mut C::State) -> usize {
    // #[gamma::skip(expr.decrement, expr.increment, reason = "an address compared with those of the other inputs alone, moved alike")]
    core::ptr::from_mut((K::INPUT)(state)).addr()
}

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
    /// its creation (specs/architecture/access-site.md, "The map").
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

/// Whether no window of the chip `C` holds an address of `range`: the check of a translator that no target lies over
/// the core's own registers ([`Translate::OWN`](crate::Translate::OWN)). A crate interface.
#[doc(hidden)]
#[must_use]
pub const fn apart_from<C: Chip>(range: &Range<u32>) -> bool {
    let mut index = 0;
    while index < C::TARGETS.len() {
        let Target { base, shape, .. } = C::TARGETS[index];
        let (first, past) = (base as u64, base as u64 + shape.size as u64);
        // The bytes that the window and the range share, from the higher start to the lower end.
        let from = if first < range.start as u64 {
            range.start as u64
        } else {
            first
        };
        let to = if past < range.end as u64 {
            past
        } else {
            range.end as u64
        };
        if from < to {
            return false;
        }
        index += 1;
    }
    true
}

/// Every non-empty window of the chip `C`, sorted by base: the list of the tree that routes its shared pages.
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

/// The chip's connections as the bus delivers along them, computed by the compiler from its list, which it checks.
struct Wiring {
    /// The connections from each model, by its place: the first, and past the last; the list is sorted by producer, so
    /// that they are one range.
    from: [(u16, u16); PLACES],
    /// Whether each target, by its index, is the consumer of a connection: its reactions' views are its bytes.
    consumed: [bool; MAX_TARGETS],
    /// The words of marks of each model's outputs that have a line with a connection, by the model's place: the first
    /// in `words`, and past the last.
    marked: [(u16, u16); PLACES],
    /// The words of marks, model after model.
    words: [Marked; MAX_CONNECTIONS],
    /// The first connection of each line that has one: those of a word of `words` one after the other, by line.
    heads: [u16; MAX_CONNECTIONS],
    /// The next connection of the line of each connection, [`NO_CONNECTION`] after the last: the lines' chains, each in
    /// the list's order.
    next: [u16; MAX_CONNECTIONS],
}

/// The places of a chip's models in its wiring: a model of targets has the index of its first one in the description, a
/// target that no model lists its own, and a model with a name [`MAX_TARGETS`] and its index in the list.
const PLACES: usize = 2 * MAX_TARGETS;

/// The place of no model: past [`PLACES`].
const NO_PLACE: u16 = u16::MAX;

/// A word of marks of a model's outputs that has a line with a connection.
#[derive(Clone, Copy)]
struct Marked {
    /// The lines of the word that have a connection.
    lines: u64,
    /// The word's index in the outputs' marks.
    word: u32,
    /// The place in [`Wiring::heads`] of the first of the lines.
    heads: u16,
}

/// The index of no connection: past [`MAX_CONNECTIONS`].
const NO_CONNECTION: u16 = u16::MAX;

impl Marked {
    /// The place in [`Wiring::heads`] of the line of bit `bit`: as many past the word's first as lines lie below it,
    /// which is `bit` where each line up to the last one has a connection, as most models' do.
    #[inline]
    const fn head(&self, bit: u32) -> usize {
        // Measured: a count of bits is 17 host instructions on an x86-64 of no extension.
        // #[gamma::skip(cond.always_false, reason = "a shortcut: with a line at each bit below, the count is the bit")]
        let below = if self.lines & self.lines.wrapping_add(1) == 0 {
            bit
        } else {
            (self.lines & ((1 << bit) - 1)).count_ones()
        };
        self.heads as usize + below as usize
    }

    /// The first word of marks from word `from` on that has a line of the connections `first` to `past` of `list`, its
    /// heads from `heads` on; none where none is left.
    const fn next<C: Chip>(
        list: &[Connection<C>],
        (first, past): (u16, u16),
        from: u32,
        heads: u16,
    ) -> Option<Self> {
        let mut found: Option<Self> = None;
        let mut k = first as usize;
        while k < past as usize {
            let (word, bit) = place_of(list[k].line);
            let lines = match found {
                Some(found) if found.word == word => found.lines,
                _ => 0,
            };
            let lowest = match found {
                Some(found) => word <= found.word,
                None => true,
            };
            if word >= from && lowest {
                found = Some(Self {
                    lines: lines | 1 << bit,
                    word,
                    heads,
                });
            }
            k += 1;
        }
        found
    }
}

/// The word of marks of the line `line` of a producer's outputs, and its bit there.
#[expect(
    clippy::cast_possible_truncation,
    reason = "below the producer's count of lines, whose values lie in memory; a remainder by 64"
)]
const fn place_of(line: usize) -> (u32, u32) {
    ((line / 64) as u32, (line % 64) as u32)
}

impl Wiring {
    /// The wiring of no connection.
    const EMPTY: Self = Self {
        from: [(0, 0); PLACES],
        consumed: [false; MAX_TARGETS],
        marked: [(0, 0); PLACES],
        words: [Marked {
            lines: 0,
            word: 0,
            heads: 0,
        }; MAX_CONNECTIONS],
        heads: [NO_CONNECTION; MAX_CONNECTIONS],
        next: [NO_CONNECTION; MAX_CONNECTIONS],
    };

    /// The wiring with the marks of the model at `place`, whose connections in `list` are in `from`: `words` and
    /// `heads` are the entries of the models before it. One pass over its connections finds each word, and one chains
    /// them.
    const fn with_marks<C: Chip>(
        mut self,
        list: &[Connection<C>],
        place: usize,
        (mut words, mut heads): (u16, u16),
    ) -> (Self, (u16, u16)) {
        let range = self.from[place];
        let (first, mut from) = (words, 0);
        while let Some(marked) = Marked::next(list, range, from, heads) {
            self = self.chained(list, range, marked);
            self.words[words as usize] = marked;
            words += 1;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "at most 64, the bits of a word"
            )]
            let lines = marked.lines.count_ones() as u16;
            heads += lines;
            from = marked.word + 1;
        }
        self.marked[place] = (first, words);
        (self, (words, heads))
    }

    /// The wiring with the connections `first` to `past` of `list` whose lines lie in the word `marked` chained, from
    /// the last to the first, so that each line's chain is in the list's order.
    const fn chained<C: Chip>(
        mut self,
        list: &[Connection<C>],
        (first, past): (u16, u16),
        marked: Marked,
    ) -> Self {
        let mut k = past;
        while k > first {
            k -= 1;
            let (word, bit) = place_of(list[k as usize].line);
            if word == marked.word {
                let head = marked.head(bit);
                self.next[k as usize] = self.heads[head];
                self.heads[head] = k;
            }
        }
        self
    }
}

/// The index of the target of `targets` at `base`; none where no target has it.
const fn index_of<S>(targets: &[Target<S>], base: u32) -> Option<usize> {
    let mut index = 0;
    while index < targets.len() {
        if targets[index].base == base {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// An index of a target, a model, or a connection, or a model's place or rank, in the 16 bits of the tables.
#[expect(
    clippy::cast_possible_truncation,
    reason = "at most PLACES or MAX_CONNECTIONS, 1024 both, which the wiring's and the models' checks assert"
)]
const fn narrow(index: usize) -> u16 {
    index as u16
}

/// The range of connections `first` to `past` with the connection `at` after it: `at` alone where it is empty.
const fn extended((first, past): (u16, u16), at: u16) -> (u16, u16) {
    (if first == past { at } else { first }, at + 1)
}

/// The place of the model `id` of `C`; none where the chip has no such model.
const fn place_of_model<C: Chip>(id: ModelId) -> Option<usize> {
    match id {
        ModelId::Target(base) => match index_of(C::TARGETS, base) {
            Some(index) => Some(All::<C>::MODELS.places[index] as usize),
            None => None,
        },
        ModelId::Name(name) => {
            match index_of_name(C::MODELS, All::<C>::NAMES, name, C::MODELS.len()) {
                Some(index) => Some(MAX_TARGETS + index),
                None => None,
            }
        }
    }
}

/// The index of the model named `name` among the first `count` of `models`, whose names' hashes are `hashes`; none
/// where none has the name. The bytes are compared only where the hashes are equal: the compiler limits the steps of a
/// constant, and a list can have [`MAX_TARGETS`] long names that differ in a few bytes.
const fn index_of_name<S>(
    models: &[Model<S>],
    hashes: &[u64; MAX_TARGETS],
    name: &str,
    count: usize,
) -> Option<usize> {
    let hash = hash_of(name);
    let mut index = 0;
    while index < count {
        if hashes[index] == hash
            && let Ids::Name(other) = models[index].ids
            && same(name, other)
        {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// The hash of a name: FNV-1a over its bytes, 64 bits.
const fn hash_of(name: &str) -> u64 {
    let bytes = name.as_bytes();
    let mut hash = 0xCBF2_9CE4_8422_2325;
    let mut k = 0;
    while k < bytes.len() {
        hash = (hash ^ bytes[k] as u64).wrapping_mul(0x100_0000_01B3);
        k += 1;
    }
    hash
}

/// Whether two names are equal.
const fn same(one: &str, other: &str) -> bool {
    let (one, other) = (one.as_bytes(), other.as_bytes());
    let mut left = one.len();
    if left != other.len() {
        return false;
    }
    while left > 0 {
        left -= 1;
        if one[left] != other[left] {
            return false;
        }
    }
    true
}

/// The rank of a connection's producer in a list's order: 0 for no model, its model's place plus 1, `usize::MAX` where
/// `C` has no such model.
const fn rank_of<C: Chip>(from: Option<ModelId>) -> usize {
    match from {
        None => 0,
        Some(id) => match place_of_model::<C>(id) {
            Some(place) => place + 1,
            None => usize::MAX,
        },
    }
}

/// Whether a connection's consumer has no model, the core, or one of `C`.
const fn placed<C: Chip>(to: Option<ModelId>) -> bool {
    match to {
        None => true,
        Some(id) => place_of_model::<C>(id).is_some(),
    }
}

impl<C: Chip> All<C> {
    /// The wiring of `C`: at most [`MAX_CONNECTIONS`] connections, in the order of their producers ([`rank_of`]). A
    /// reference to a constant, so that a delivery reads its entries in place.
    const WIRING: &'static Wiring = &{
        // The description's checks first, so that a description's error comes with its own message.
        let _ = Self::LAYOUT;
        let list = C::CONNECTIONS;
        // compile-time: the list fits the waves' sets of MAX_CONNECTIONS bits (specs/architecture/signals.md,
        // "Decisions").
        assert!(
            list.len() <= MAX_CONNECTIONS,
            "a chip lists at most 1024 connections"
        );
        let mut wiring = Wiring::EMPTY;
        // The rank of the last connection's producer.
        let mut last = 0;
        let mut k = 0;
        while k < list.len() {
            let Connection { rank, consumer, .. } = list[k];
            // compile-time: the list is sorted by producer, those with no model first, so that a model's connections
            // are one constant range (specs/architecture/signals.md, "Decisions").
            assert!(
                last <= rank,
                "a chip's connections are in the order of their producers: no model, a target's by its base, a name"
            );
            if (consumer as usize) < MAX_TARGETS {
                wiring.consumed[consumer as usize] = true;
            }
            if rank > 0 {
                let place = rank as usize - 1;
                wiring.from[place] = extended(wiring.from[place], narrow(k));
            }
            last = rank;
            k += 1;
        }
        let (mut places, mut place) = ((0, 0), 0);
        while place < PLACES {
            // A model with no connection has no word: the copy of the wiring for it would cost the compiler time.
            if wiring.from[place].0 < wiring.from[place].1 {
                (wiring, places) = wiring.with_marks(list, place, places);
            }
            place += 1;
        }
        wiring
    };

    /// The models and the masters of `C` as its agenda and its wiring hold them, the models' slots first: at most
    /// [`MAX_TARGETS`] together, each model at a base or more, each a target's, or with a name, each master's `target` a
    /// target's base, no two of one target or one name. A reference to a constant, so that a wake-up reads its entries in
    /// place.
    const MODELS: &'static Models = &{
        let models = C::MODELS;
        // compile-time: a model's slot is a leaf of the agenda's tree, its index 16 bits (specs/architecture/agenda.md,
        // "Decisions").
        assert!(models.len() <= MAX_TARGETS, "a chip has at most 512 models");
        let mut table = Models::unlisted();
        let mut k = 0;
        while k < models.len() {
            table = match models[k].ids {
                Ids::Targets(bases) => table.with_targets(C::TARGETS, bases, k),
                Ids::Name(name) => {
                    // compile-time: a name is one model's, so that a connection's end names one (specs/architecture/
                    // agenda.md, "Decisions").
                    assert!(
                        index_of_name(models, Self::NAMES, name, k).is_none(),
                        "a name is one model's"
                    );
                    table.with_place(k, MAX_TARGETS + k)
                }
            };
            k += 1;
        }
        let masters = C::MASTERS;
        // compile-time: a master's slot follows the models' in the agenda's tree (specs/architecture/agenda.md,
        // "Decisions").
        assert!(
            models.len() + masters.len() <= MAX_TARGETS,
            "a chip has at most 512 models and masters together"
        );
        while k < models.len() + masters.len() {
            table = table.with_master(C::TARGETS, masters[k - models.len()].target, k);
            k += 1;
        }
        table
    };

    /// The hash of each model's name, by the model's index in the list, 0 for a model of targets: only the compiler
    /// reads it.
    const NAMES: &'static [u64; MAX_TARGETS] = &{
        let models = C::MODELS;
        let mut hashes = [0; MAX_TARGETS];
        let mut k = 0;
        // MODELS reports a list past the bound with its own message.
        while k < models.len() && k < MAX_TARGETS {
            if let Ids::Name(name) = models[k].ids {
                hashes[k] = hash_of(name);
            }
            k += 1;
        }
        hashes
    };

    /// The interceptors of `C`, checked. On a chip that lists none it names no other constant of the description.
    const INTERCEPTORS: &'static Interceptors = &if Self::INTERCEPTS {
        interceptors::<C>()
    } else {
        Interceptors::NONE
    };

    /// Whether the chip lists an interceptor.
    const INTERCEPTS: bool = !C::INTERCEPTORS.is_empty();

    /// What the bus calls for the interceptors: none on a chip that lists none, so that every test of one folds away and
    /// the compiler builds none of it.
    const INTERCEPTING: Option<&'static Intercepting<C>> = if Self::INTERCEPTS {
        Some(&Intercepting {
            own: catch_up_slot::<C>,
            walk: master::walk_step::<C>,
            first: walk_first::<C>,
            general: before_general::<C>,
            settle: settle::<C>,
        })
    } else {
        None
    };

    /// The route of an address, picked by the compiler: on a chip that lists an interceptor from the table that the bus
    /// holds, with the marks; on every other from the chip type's, one load.
    const ROUTE: fn(&Table, u32) -> usize = if Self::INTERCEPTS {
        Table::marked
    } else {
        Table::plain
    };

    /// The targets of `C` as a catch-up's [`Bytes`] finds them.
    const PLACES: &'static Places = &{
        let (targets, layout) = (C::TARGETS, &Self::LAYOUT);
        let none = Place {
            base: 0,
            at: 0,
            len: 0,
            ranges: &[],
            seen: true,
        };
        let mut places = Places {
            targets: [none; MAX_TARGETS],
            holding: TargetId::holding::<C>,
        };
        let mut k = 0;
        while k < targets.len() {
            let (first, past) = Self::WIRING.from[Self::MODELS.places[k] as usize];
            let connected = first < past || Self::WIRING.consumed[k];
            places.targets[k] = Place {
                base: targets[k].base,
                at: layout.at[k],
                len: layout.len[k],
                ranges: targets[k].shape.ranges,
                seen: connected || Self::MODELS.of_target[k] != NO_MODEL,
            };
            k += 1;
        }
        places
    };

    /// [`All::PLACES`] on a chip that lists an interceptor, as the views of its masters ask it. On every other it names no
    /// other constant of the description.
    const INTERCEPTED: Option<&'static Places> = if Self::INTERCEPTS {
        Some(places::<C>())
    } else {
        None
    };

    /// The route of `addr` in `table` ([`All::ROUTE`]), [`ROUTES`] or more where its page is marked.
    #[inline]
    fn route(table: &Table, addr: u32) -> usize {
        (Self::ROUTE)(table, addr)
    }

    /// The counts of `C` per target, by the target's index in the description: each entry's `target` a target's base, no
    /// two of one target.
    const COUNTS: Counts<C::State> = {
        let (targets, list) = (C::TARGETS, C::COUNTS);
        let mut counts: Counts<C::State> = [None; MAX_TARGETS];
        let mut k = 0;
        while k < list.len() {
            let index = index_of(targets, list[k].target);
            // compile-time: a count's target is a target's base, so that a wrong base, which is slow in silence, doesn't
            // build (specs/architecture/signals.md, "Decisions").
            assert!(index.is_some(), "a count's target is the base of a target");
            let index = match index {
                Some(index) => index,
                None => 0,
            };
            // compile-time: a target has one count, which its leaf takes as a constant
            // (specs/architecture/signals.md, "Decisions").
            assert!(counts[index].is_none(), "a target has at most one count");
            counts[index] = Some(list[k].edges);
            k += 1;
        }
        counts
    };

    /// Whether the bus delivers to a consumer with no model, the core.
    const TO_CORE: bool = {
        let list = C::CONNECTIONS;
        let mut to_core = false;
        let mut k = 0;
        while k < list.len() {
            to_core |= list[k].to.is_none();
            k += 1;
        }
        to_core
    };
}

/// [`All::PLACES`]. A function, so that the description's checks are part of [`All::INTERCEPTED`] on a chip that lists an
/// interceptor alone.
const fn places<C: Chip>() -> &'static Places {
    All::<C>::PLACES
}

/// The interceptors of `C`. A function, so that the masters' checks are part of it on a chip that lists one alone.
const fn interceptors<C: Chip>() -> Interceptors {
    let models = (All::<C>::MODELS, C::MODELS.len());
    interceptors_of(C::INTERCEPTORS, C::TARGETS, models)
}

/// The interceptors of `list` on a chip of `targets` and of `models`, with the slot of its first master: each its
/// master's slot, no two of one.
const fn interceptors_of<S>(
    list: &[Interceptor<S>],
    targets: &[Target<S>],
    (models, masters): (&Models, usize),
) -> Interceptors {
    let mut table = Interceptors::NONE;
    let mut k = 0;
    while k < list.len() {
        let slot = match index_of(targets, list[k].target) {
            Some(index) => models.of_target[index],
            None => NO_MODEL,
        };
        // compile-time: an interceptor is a master, so that its slot, and by it its turn, is known
        // (specs/architecture/interceptors.md, "Decisions").
        assert!(
            slot != NO_MODEL && slot as usize >= masters,
            "an interceptor's target is the target of a master"
        );
        // compile-time: a master has one catch-up (specs/architecture/interceptors.md, "Decisions").
        assert!(
            table.of_slot[slot as usize] == NO_MODEL,
            "a master has at most one interceptor"
        );
        table.slot[k] = slot as usize;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "at most a master each, below MAX_TARGETS, so it fits 16 bits"
        )]
        let interceptor = k as u16;
        table.of_slot[slot as usize] = interceptor;
        k += 1;
    }
    table
}

/// The count of each target of a chip of the state `S` that lists one, by the target's index in the description.
type Counts<S> = [Option<fn(&mut S) -> &mut Edges>; MAX_TARGETS];

/// The chip's interceptors, computed by the compiler from their list, which it checks.
struct Interceptors {
    /// Per interceptor, in the list's order: its master's slot.
    slot: [usize; MAX_TARGETS],
    /// Per slot: its interceptor, [`NO_MODEL`] for none.
    of_slot: [u16; MAX_TARGETS],
}

impl Interceptors {
    /// Of a chip that lists none.
    const NONE: Self = Self {
        slot: [0; MAX_TARGETS],
        of_slot: [NO_MODEL; MAX_TARGETS],
    };
}

/// What the bus calls on a chip that lists an interceptor, each out of the line of its caller.
struct Intercepting<C: Chip> {
    /// The catch-up of the master of a slot before a function of its own: [`catch_up_slot`].
    own: for<'a> fn(Reach<'a, C::State>, usize, Instant),
    /// The walk before a transfer of a master: [`master::walk_step`].
    walk: for<'a> fn(Reach<'a, C::State>, AddressRange, Instant),
    /// The walk before an access of the core or host code: [`walk_first`].
    first: for<'a> fn(Reach<'a, C::State>, (Transfer, bool), Instant),
    /// What comes before a callback on the general path: [`before_general`].
    general: for<'a> fn(Reach<'a, C::State>, Accessing, Instant),
    /// The catch-ups before host code goes on: [`settle`].
    settle: for<'a> fn(Reach<'a, C::State>, Instant),
}

/// The slot of no model and no master.
const NO_MODEL: u16 = u16::MAX;

/// The chip's models and masters as its agenda and its wiring hold them, computed by the compiler from their lists, which
/// it checks: a model's slot is its index in its list, a master's follows the models'.
struct Models {
    /// Per target, by its index in the description: the slot of its model or its master, [`NO_MODEL`] for none.
    of_target: [u16; MAX_TARGETS],
    /// Per target, by its index in the description: its model's place ([`PLACES`]).
    places: [u16; MAX_TARGETS],
    /// Per slot: the place of its model or its master, the index of its first target, whose bytes its wake-up's view
    /// holds, or past every target for a model with a name; [`NO_PLACE`] past the last slot.
    place: [u16; MAX_TARGETS],
}

impl Models {
    /// The table of no model: each target is a place of its own.
    const fn unlisted() -> Self {
        let mut places = [0; MAX_TARGETS];
        let mut index = 0;
        while index < MAX_TARGETS {
            places[index] = narrow(index);
            index += 1;
        }
        Self {
            of_target: [NO_MODEL; MAX_TARGETS],
            places,
            place: [NO_PLACE; MAX_TARGETS],
        }
    }

    /// The table with the model `model` of the list at `place`.
    const fn with_place(mut self, model: usize, place: usize) -> Self {
        self.place[model] = narrow(place);
        self
    }

    /// The table with the model `model` of the list, the one of the targets of `targets` at `bases`: its place is the
    /// first one's.
    const fn with_targets<S>(mut self, targets: &[Target<S>], bases: &[u32], model: usize) -> Self {
        // compile-time: a model has a target or a name, so that a connection's end can name it (specs/architecture/
        // agenda.md, "Decisions").
        assert!(!bases.is_empty(), "a model is at a base or has a name");
        let mut k = 0;
        while k < bases.len() {
            // compile-time: each of a model's bases is a target's, so that the target's callbacks' views hold its slot
            // (specs/architecture/agenda.md, "Decisions").
            let index = match index_of(targets, bases[k]) {
                Some(index) => index,
                None => usize::MAX,
            };
            assert!(
                index != usize::MAX,
                "a model's target is the base of a target"
            );
            // compile-time: a target has one model, so that its views hold one slot (specs/architecture/agenda.md,
            // "Decisions").
            assert!(
                self.of_target[index] == NO_MODEL,
                "a target has at most one model"
            );
            if k == 0 {
                self = self.with_place(model, index);
            }
            self.of_target[index] = narrow(model);
            self.places[index] = self.place[model];
            k += 1;
        }
        self
    }

    /// The table with the master whose target is the one of `targets` at `base` in the slot `slot`.
    const fn with_master<S>(mut self, targets: &[Target<S>], base: u32, slot: usize) -> Self {
        // compile-time: a master's target is a target's base, so that its callbacks' views hold its slot
        // (specs/architecture/agenda.md, "Decisions").
        let index = match index_of(targets, base) {
            Some(index) => index,
            None => usize::MAX,
        };
        assert!(
            index != usize::MAX,
            "a master's target is the base of a target"
        );
        // compile-time: a target has one slot, a model's or a master's (specs/architecture/agenda.md, "Decisions").
        assert!(
            self.of_target[index] == NO_MODEL,
            "a target has at most one model or master"
        );
        self.of_target[index] = narrow(slot);
        self.with_place(slot, index)
    }
}

/// The words of a wave of a chip with more than 64 connections: a bit for each of [`MAX_CONNECTIONS`].
const WORDS: usize = MAX_CONNECTIONS / 64;

/// Adds the connections `first` to `past` to `wave`, a bit each by its index in the list: a mask per word they reach.
fn mark(wave: &mut [u64], (first, past): (u16, u16)) {
    let (mut k, past) = (usize::from(first), usize::from(past));
    while k < past {
        let (word, low) = (k / 64, k % 64);
        let high = (past - 64 * word).min(64);
        wave[word] |= (u64::MAX >> (64 - (high - low))) << low;
        k = 64 * word + high;
    }
}

/// The outputs of a model as a delivery reads their marks: the words of marks that have a line with a connection, and
/// the function that reaches the marks; none for a model with no connection, or no model.
type Set<S> = Option<(&'static [Marked], for<'a> fn(&'a mut S) -> Marks<'a>)>;

/// The outputs of the model at `place` of `C`: a constant where the place is one.
const fn set_of<C: Chip>(place: usize) -> Set<C::State> {
    let wiring = All::<C>::WIRING;
    if place >= PLACES {
        return None;
    }
    let ((from, past), (first, end)) = (wiring.from[place], wiring.marked[place]);
    if from == past {
        return None;
    }
    let words = wiring.words.split_at(end as usize).0;
    let words = words.split_at(first as usize).1;
    Some((words, C::CONNECTIONS[from as usize].marks))
}

/// A place of a model in the wiring, a type so that what is generic over it reads the model's words of marks and their
/// lines as constants.
trait Placed<C: Chip> {
    /// The outputs of the model there.
    const SET: Set<C::State>;
}

/// Whether an operation set a line that has a connection, of the outputs `set`.
#[inline]
// #[gamma::skip(fn_value.bool_true, reason = "a shortcut: a wave of no connection delivers nothing")]
fn marked<S>(state: &mut S, set: Set<S>) -> bool {
    set.is_some_and(|(words, marks)| {
        let marks = marks(state);
        words
            .iter()
            .any(|entry| marks.any(entry.word as usize, entry.lines))
    })
}

/// Moves the marks of the lines that an operation set, of the outputs `set` of a model of `C`, into `wave`:
/// the connections of those lines.
#[expect(
    clippy::inline_always,
    reason = "measured: in its own line it reads its model's words of marks, constants of most callers, from memory"
)]
#[inline(always)]
fn gather<C: Chip>(state: &mut C::State, set: Set<C::State>, wave: &mut [u64]) {
    let Some((words, marks)) = set else {
        return;
    };
    let wiring = All::<C>::WIRING;
    let mut marks = marks(state);
    for entry in words {
        let mut lines = marks.take(entry.word as usize, entry.lines);
        while lines != 0 {
            let mut k = wiring.heads[entry.head(lines.trailing_zeros())];
            lines &= lines - 1;
            while k != NO_CONNECTION {
                wave[usize::from(k / 64)] |= 1 << (k % 64);
                k = wiring.next[usize::from(k)];
            }
        }
    }
}

/// Whether the connections from each model of `C` reach the marks of one producer's outputs.
fn one_producer_per_model<C: Chip>(state: &mut C::State) -> bool {
    let mut last = None;
    C::CONNECTIONS.iter().all(|connection| {
        let of = (connection.rank, (connection.marks)(state).address());
        let one =
            connection.rank == 0 || last.is_none_or(|last: (_, _)| last.0 != of.0 || last == of);
        last = Some(of);
        one
    })
}

/// Whether each input that a connection of `C` reaches has one alone.
fn one_connection_per_input<C: Chip>(state: &mut C::State) -> bool {
    let list = C::CONNECTIONS.iter();
    let mut inputs: Vec<usize> = list.map(|connection| (connection.input)(state)).collect();
    inputs.sort_unstable();
    inputs.windows(2).all(|pair| pair[0] != pair[1])
}

/// What a delivery did: whether an input changed, the hull of the addresses its reactions stored, and whether it
/// changed an input of a consumer with no model, the core.
struct Delivered {
    changed: bool,
    stored: Hull,
    core: bool,
}

impl Delivered {
    /// No change.
    const NONE: Self = Self {
        changed: false,
        stored: Hull::EMPTY,
        core: false,
    };
}

/// The hull of addresses: the lowest, and past the highest; empty where the lowest is past the highest.
#[derive(Clone, Copy)]
struct Hull {
    lo: u64,
    hi: u64,
}

impl Hull {
    /// No address.
    const EMPTY: Self = Self {
        lo: u64::MAX,
        hi: 0,
    };

    /// The hull of `record`, offsets of the target at `base`, none for no record.
    fn of(base: u32, record: Option<Range<u32>>) -> Self {
        record.map_or(Self::EMPTY, |record| Self {
            lo: u64::from(base) + u64::from(record.start),
            hi: u64::from(base) + u64::from(record.end),
        })
    }

    /// The hull of both.
    fn join(self, other: Self) -> Self {
        Self {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }

    /// Whether it holds no address.
    const fn is_empty(self) -> bool {
        self.lo >= self.hi
    }

    /// The hull `addresses`; none where it is empty.
    fn over(addresses: &Range<u64>) -> Self {
        // #[gamma::skip(cond.always_false, reason = "an empty range gives a hull of no address either, and every caller drops such a hull before it joins one")]
        if addresses.is_empty() {
            return Self::EMPTY;
        }
        Self {
            lo: addresses.start,
            hi: addresses.end,
        }
    }

    /// Its addresses; `0..0` where it holds none.
    const fn range(self) -> Range<u64> {
        if self.is_empty() {
            0..0
        } else {
            self.lo..self.hi
        }
    }
}

/// A delivery at an instant, for the words of the chip's waves: along the connections of the lines that an operation set
/// of a model's outputs ([`deliver`]), or along every connection ([`deliver_every`]).
type Delivery<C> = for<'a> fn(Reach<'a, <C as Chip>::State>, Instant) -> Delivered;

/// The wake-ups of an instant's models, from the first due there: [`wake_instant`] for the words of the chip's waves.
type WakeInstant<C> = for<'a> fn(Reach<'a, <C as Chip>::State>, (usize, Instant)) -> Woke;

/// The function `$of` of `C` for the words of its waves, picked by the compiler: one for at most 64 connections, two for
/// at most 128, such as a chip's and its board's, else [`WORDS`].
macro_rules! by_words {
    ($of:ident $(, $place:ident)?) => {
        match C::CONNECTIONS.len() {
            0..=64 => $of::<C, $($place,)? 1>,
            65..=128 => $of::<C, $($place,)? 2>,
            _ => $of::<C, $($place,)? WORDS>,
        }
    };
}

impl<C: Chip> All<C> {
    /// The delivery of `C` along every connection.
    const DELIVER_EVERY: Delivery<C> = by_words!(deliver_every);
    /// The wake-ups of an instant's models of `C`.
    const WAKE_INSTANT: WakeInstant<C> = by_words!(wake_instant);
}

/// Delivers at `at` along the connections of the marked lines of the model at the place `P`, the first wave, and the
/// waves after it, each of `W` words, over the chip's `state`, `region`, the layout's bytes, and `agenda`, whose slots
/// the reactions' views hold: what it did. Out of every leaf's line, so that a leaf's frame holds no wave.
#[inline(never)]
fn deliver<C: Chip, P: Placed<C>, const W: usize>(
    (state, region, agenda): Reach<'_, C::State>,
    at: Instant,
) -> Delivered {
    let mut wave = [0; W];
    gather::<C>(state, P::SET, &mut wave);
    waves::<C, W>((state, region, agenda), &mut wave, at)
}

/// [`deliver`] along every connection, whatever its marks, which go: the first wave of [`Bus::new`] and [`Bus::drive`].
fn deliver_every<C: Chip, const W: usize>(
    (state, region, agenda): Reach<'_, C::State>,
    at: Instant,
) -> Delivered {
    for connection in C::CONNECTIONS {
        // #[gamma::skip(stmt.delete_call, reason = "a stale mark commits an input that didn't change, which delivers nothing")]
        (connection.marks)(state).clear();
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "at most MAX_CONNECTIONS, which WIRING asserts, so it fits 16 bits"
    )]
    let every = (0, C::CONNECTIONS.len() as u16);
    let mut wave = [0; W];
    mark(&mut wave, every);
    waves::<C, W>((state, region, agenda), &mut wave, at)
}

/// The delivery at `at` along the connections of the lines that an operation set of the outputs of the model at the
/// place `P`; none where it set none, since only a set line can change an input; the bus's `now` the instant where an
/// input changed.
#[inline]
fn delivered<C: Chip, P: Placed<C>>(
    (state, region, agenda): Reach<'_, C::State>,
    at: Instant,
    now: &mut Instant,
) -> Delivered {
    // #[gamma::skip(cond.always_false, reason = "a shortcut: a wave of no connection delivers nothing")]
    if !marked(state, P::SET) {
        return Delivered::NONE;
    }
    let deliver: Delivery<C> = const { by_words!(deliver, P) };
    let delivered = deliver((state, region, agenda), at);
    if delivered.changed {
        *now = (*now).max(at);
    }
    delivered
}

/// What a delivery reaches of the bus: the chip's state, the region, the layout's bytes, and the agenda.
type Reach<'a, S> = (&'a mut S, &'a mut [u8], &'a mut Agenda);

/// Whether `wave` has no connection, asked by the word, as each is written ([`waves`]).
#[inline]
fn is_empty(wave: &[u64]) -> bool {
    wave.iter().all(|&word| word == 0)
}

/// The waves at `at` from the first, `wave`, each of `W` words, in `wave` and a second one by turns: none is copied. A
/// wave's words are written one by one, and a copy loads two at once, for which the host waits until both stores are in
/// its cache (specs/architecture/signals.md, "Decisions").
#[inline]
fn waves<C: Chip, const W: usize>(
    (state, region, agenda): Reach<'_, C::State>,
    wave: &mut [u64; W],
    at: Instant,
) -> Delivered {
    let mut delivered = Delivered::NONE;
    let mut other = [0; W];
    let (mut wave, mut next) = (wave, &mut other);
    // Most reactions set no line: the empty wave after theirs commits nothing.
    // #[gamma::skip(cond.always_true, reason = "a shortcut: an empty wave changes no input, which ends the loop too")]
    while !is_empty(wave) {
        delivered.core |= commit_wave::<C, W>(state, wave, at);
        if is_empty(wave) {
            break;
        }
        delivered.changed = true;
        let reach = (&mut *state, &mut *region, &mut *agenda);
        let stored = react_wave::<C, W>(reach, (wave, next), at);
        delivered.stored = delivered.stored.join(stored);
        (wave, next) = (next, wave);
    }
    delivered
}

/// The commit of each connection of `wave` at `at`, in the list's order: the connections whose inputs didn't change
/// leave the wave; whether an input of a consumer with no model, the core, changed.
#[inline]
fn commit_wave<C: Chip, const W: usize>(
    state: &mut C::State,
    wave: &mut [u64; W],
    at: Instant,
) -> bool {
    let mut core = false;
    for (word, set) in wave.iter_mut().enumerate() {
        let (mut bits, mut kept) = (*set, 0);
        while bits != 0 {
            let bit = bits.trailing_zeros();
            bits &= bits - 1;
            let connection = &C::CONNECTIONS[64 * word + bit as usize];
            let changed = (connection.commit)(state, at);
            kept |= u64::from(changed) << bit;
            core |= changed && connection.to.is_none();
        }
        *set = kept;
    }
    core
}

/// The reactions at `at` of the connections of `wave`, which leave it, in the list's order ([`stepped`]): the hull of
/// their stores; the connections of the lines that they set go into `next`.
// #[gamma::skip(parameter.default_shadow, reason = "a reaction's instant reaches only its debug check")]
#[inline]
fn react_wave<C: Chip, const W: usize>(
    (state, region, agenda): Reach<'_, C::State>,
    (wave, next): (&mut [u64; W], &mut [u64; W]),
    at: Instant,
) -> Hull {
    let mut stored = Hull::EMPTY;
    for (word, set) in wave.iter_mut().enumerate() {
        let mut bits = core::mem::take(set);
        while bits != 0 {
            let k = 64 * word + bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let step = C::CONNECTIONS[k].step;
            stored = stored.join(step((&mut *state, &mut *region, &mut *agenda), next, at));
        }
    }
    stored
}

/// What a wake-up's step, or the wake-ups inside an access, did: the hull of the addresses that they and their
/// deliveries stored, and whether a delivery changed an input of the core.
#[derive(Clone, Copy)]
struct Woke {
    stored: Hull,
    core: bool,
}

impl Woke {
    /// No wake-up.
    const NONE: Self = Self {
        stored: Hull::EMPTY,
        core: false,
    };

    /// Hands its stores to `stored`, where there are any; whether an input of the core changed.
    #[inline]
    fn noted(self, stored: &mut impl FnMut(Hull)) -> bool {
        if !self.stored.is_empty() {
            stored(self.stored);
        }
        self.core
    }
}

/// Where the wake-ups of [`Bus::wake_each`] end. A crate interface.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeUntil {
    /// After every one due.
    Due,
    /// Also after the first instant that changed an input of the core: a sleeping core's.
    CoreInput,
}

/// Wakes every model and every master of `C` due at or before `through`, in the order of their instants, the models of
/// one before its masters, over the bus's `state`, `region`, the layout's bytes, and `agenda`; the bus's `now` each
/// instant it woke one at. The stores of each round of an instant's models and of each step of a master go to `stored`.
/// Where `until` ends the wake-ups at a change of an input of the core, its instant is their bound from there on: what
/// else is due at it still wakes. The instant they reached,
/// `through` or that one, and whether an input of the core changed. Its callers differ in `until` and `stored`. While an
/// interceptor has a range, each wake-up marks its slot's turn: asked before each, since the one before may have set the
/// first range.
#[expect(
    clippy::inline_always,
    reason = "measured: in its own line its answer goes through memory, and irqbench-systick-wfi rises by 1.3 %"
)]
#[inline(always)]
fn wakes<C: Chip>(
    (state, region, agenda): Reach<'_, C::State>,
    now: &mut Instant,
    (mut through, until): (Instant, WakeUntil),
    mut stored: impl FnMut(Hull),
) -> (Instant, bool) {
    // #[gamma::skip(literal.bool_flip, reason = "only an access's wake-ups use it, which come only where `moved` is set already and ends the run")]
    let mut core = false;
    // The one descent of an instant: its first slot, a model's where one is due.
    while let Some((slot, at)) = agenda.first_through(through) {
        agenda.woken_at(All::<C>::INTERCEPTS, at, slot);
        let reach = (&mut *state, &mut *region, &mut *agenda);
        let changed = if slot < C::MODELS.len() {
            (All::<C>::WAKE_INSTANT)(reach, (slot, at)).noted(&mut stored)
        } else {
            master::wake::<C, _>(slot, (reach, now), at, &mut stored)
        };
        // #[gamma::skip(logical.or_to_and, reason = "a wake-up due inside an access has its slot before the run's end, so `moved` already ends the run, or the access is past the end, where the budget ends it")]
        // #[gamma::skip(stmt.delete_assign, reason = "only an access's wake-ups use it, which come only where `moved` is set already and ends the run")]
        // #[gamma::skip(logical.or_remove_left, reason = "only an access's wake-ups use it, which come only where `moved` is set already and ends the run")]
        // #[gamma::skip(logical.or_remove_right, reason = "only an access's wake-ups use it, which come only where `moved` is set already and ends the run")]
        // #[gamma::skip(assign_value.default, reason = "only an access's wake-ups use it, which come only where `moved` is set already and ends the run")]
        core = core || changed;
        if changed && until == WakeUntil::CoreInput {
            through = at;
        }
        *now = (*now).max(at);
    }
    (through, core)
}

/// [`wakes`] inside an access, whose record holds the hull of their stores: what they did. Out of every leaf's line: an
/// access reaches it only where a slot moved before it during a run.
#[cold]
#[inline(never)]
fn wake_through<C: Chip>(reach: Reach<'_, C::State>, now: &mut Instant, through: Instant) -> Woke {
    let mut stored = Hull::EMPTY;
    let through = (through, WakeUntil::Due);
    let (_, core) = wakes::<C>(reach, now, through, |one| stored = stored.join(one));
    Woke { stored, core }
}

/// What the bus calls while an interceptor of `C` has a range; a constant `None` on a chip that lists none.
#[inline]
fn intercepting<C: Chip>(agenda: &Agenda) -> Option<&'static Intercepting<C>> {
    All::<C>::INTERCEPTING.filter(|_| agenda.ranges.stand())
}

/// The catch-up of the interceptor `interceptor`, by its place in the list, through `through`, where it has a range: the
/// one call of it. None while its master's wake-up runs, before which it was caught up: the master may be in the middle
/// of a unit. It goes no further than just before a wake-up of its master that is still to come, which an access may
/// have passed in a run that goes on: what the master does there, such as a flag, comes before every later unit. The
/// wake-up empties the slot first, so its own catch-up has no such bound. What it stored is noted for the engine.
fn catch_up<C: Chip>(
    (state, region, agenda): Reach<'_, C::State>,
    interceptor: usize,
    through: Instant,
) {
    let slot = All::<C>::INTERCEPTORS.slot[interceptor];
    if !agenda.is_waking(slot) && agenda.ranges.of_slot(slot) {
        let own = agenda.slots().get(slot);
        let before = own.map_or(Instant::MAX, |own| {
            Instant::from_ps(own.as_ps().saturating_sub(1))
        });
        let mut bytes = Bytes::new(region, &agenda.table, All::<C>::PLACES);
        (C::INTERCEPTORS[interceptor].catch_up)(state, &mut bytes, through.min(before));
        agenda.late = agenda.late.join(bytes.stored());
    }
}

/// [`catch_up`] of the master whose slot is `slot`, before a function of its own; nothing for a slot of no interceptor.
#[cold]
#[inline(never)]
fn catch_up_slot<C: Chip>(reach: Reach<'_, C::State>, slot: usize, through: Instant) {
    let interceptor = All::<C>::INTERCEPTORS.of_slot.get(slot);
    if let Some(&interceptor) = interceptor.filter(|&&k| k != NO_MODEL) {
        catch_up::<C>(reach, usize::from(interceptor), through);
    }
}

/// The walk before `access` at `at` on a marked page: each interceptor of the list, in its order, that has a range which
/// the access touches is caught up as far as the turn says ([`Agenda::through`]).
#[inline]
fn walk<C: Chip>((state, region, agenda): Reach<'_, C::State>, access: AddressRange, at: Instant) {
    for interceptor in 0..C::INTERCEPTORS.len() {
        let slot = All::<C>::INTERCEPTORS.slot[interceptor];
        if agenda.ranges.meet(slot, &access) {
            let through = agenda.through(slot, at);
            let reach = (&mut *state, &mut *region, &mut *agenda);
            catch_up::<C>(reach, interceptor, through);
        }
    }
}

/// Before the access of `transfer` at `at`, a write where `write`, by the core or host code on a marked page: the walk,
/// after which the access completes its instant. Where a slot due at or before `at` lies before the run's end and the
/// target's leaf wakes it first, the walk is left to come after the wake-ups ([`before_general`]), so that a master
/// woken at an earlier instant sees nothing of a later one.
#[cold]
#[inline(never)]
fn walk_first<C: Chip>(
    (state, region, agenda): Reach<'_, C::State>,
    (transfer, write): (Transfer, bool),
    at: Instant,
) {
    if agenda.moved && due(agenda.head(), at) && wakes_first::<C>(agenda, transfer.addr) {
        return;
    }
    agenda.complete(at);
    let access = AddressRange::of(transfer, write);
    walk::<C>((state, region, agenda), access, at);
}

/// Whether an access at `addr` wakes what is due before it: one of a watched target ([`Leaf::WATCHED`]).
fn wakes_first<C: Chip>(agenda: &Agenda, addr: u32) -> bool {
    table::find::<C, _>(agenda.table.marked(addr), WakesLeaf::<C>(addr, PhantomData))
}

/// An access of the core, of host code, or of a master on the general path of a target, while an interceptor has a
/// range.
#[derive(Clone, Copy)]
struct Accessing {
    /// The slot of the target's model or master, [`NO_MODEL`] for none.
    slot: usize,
    /// Its bytes, where wake-ups came before it.
    woken: Option<AddressRange>,
    /// Whether a master makes it, whose wake-up runs.
    by_master: bool,
}

/// Before the callback of an access at `at` on the general path of its target: the turn's mark, but for a master's; the
/// walk where wake-ups came before it, which [`walk_first`] left to come after them; and the catch-up of the target's
/// own master.
#[cold]
#[inline(never)]
fn before_general<C: Chip>(
    (state, region, agenda): Reach<'_, C::State>,
    accessing: Accessing,
    at: Instant,
) {
    if !accessing.by_master {
        agenda.complete(at);
    }
    // #[gamma::skip(relational.ge_to_gt, reason = "the access reached its target's leaf, so its page's route isn't 0, and marked it lies above ROUTES")]
    let marked = |access: &AddressRange| agenda.table.marked(access.first()) >= ROUTES;
    if let Some(access) = accessing.woken.filter(marked) {
        walk::<C>((&mut *state, &mut *region, &mut *agenda), access, at);
    }
    let through = agenda.through(accessing.slot, at);
    catch_up_slot::<C>((state, region, agenda), accessing.slot, through);
}

/// The catch-up of each interceptor with a range through `at`.
fn settle<C: Chip>((state, region, agenda): Reach<'_, C::State>, at: Instant) {
    for interceptor in 0..C::INTERCEPTORS.len() {
        let reach = (&mut *state, &mut *region, &mut *agenda);
        catch_up::<C>(reach, interceptor, at);
    }
}

/// The first model in the list whose slot is `at`: none where only masters are due there, or nothing; a constant `None`
/// on a chip with no model.
#[inline]
fn model_at<C: Chip>(agenda: &Agenda, at: Instant) -> Option<usize> {
    let first = (!C::MODELS.is_empty()).then(|| agenda.first_through(at));
    let (slot, _) = first.flatten()?;
    Some(slot).filter(|&slot| slot < C::MODELS.len())
}

/// The slot `S` of the agenda of `C`, a model's or a master's, a constant of its wake-up: an index past them doesn't
/// compile.
struct Slot<C, const S: usize>(PhantomData<C>);

impl<C: Chip, const S: usize> Placed<C> for Slot<C, S> {
    const SET: Set<C::State> = set_of::<C>(Self::PLACE);
}

impl<C: Chip, const S: usize> Slot<C, S> {
    /// The place of its model or its master in the wiring: the index of its first target, or past every target for a model
    /// with a name.
    const PLACE: usize = All::<C>::MODELS.place[S] as usize;
    /// The base of its first target, 0 for none.
    const BASE: u32 = if Self::PLACE < MAX_TARGETS {
        C::TARGETS[Self::PLACE].base
    } else {
        0
    };
    /// The offset of that target's bytes in the region, and their length: none for a model with no target.
    const BYTES: (u32, u32) = if Self::PLACE < MAX_TARGETS {
        let layout = &All::<C>::LAYOUT;
        (layout.at[Self::PLACE], layout.len[Self::PLACE])
    } else {
        (0, 0)
    };
    /// The slot, as a view holds it.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "below MAX_TARGETS, which MODELS asserts, so it fits 16 bits"
    )]
    const SLOT: u16 = S as u16;

    /// The view of its first target's bytes in `region`, which holds the slot in `agenda`.
    #[inline]
    fn view<'a>(region: &'a mut [u8], agenda: &'a mut Agenda) -> View<'a> {
        let (at, len) = Self::BYTES;
        View::in_region(region, at, len).holding(agenda.slots(), Self::SLOT)
    }
}

/// The wake-up of a model at an instant ([`wake_model`]).
type WakeModel<C, const W: usize> =
    for<'a> fn(Reach<'a, <C as Chip>::State>, Instant, &'a mut [u64; W]) -> Hull;

/// The wake-up of each model of `C` by its slot, for waves of `W` words: a table that the compiler builds, so that each
/// has its function and its target as constants.
struct WakeModels<C, const W: usize>(PhantomData<C>);

/// The row of the slot `S`: none past the models.
struct WakeModelOf<C, const W: usize, const S: usize>(PhantomData<C>);

impl<C: Chip, const W: usize, const S: usize> WakeModelOf<C, W, S> {
    const WAKE: Option<WakeModel<C, W>> = if S < C::MODELS.len() {
        Some(wake_model::<C, W, S>)
    } else {
        None
    };
}

/// The rows of [`WakeModels`].
macro_rules! wake_models {
    ($chip:ty, $words:ident; $($slot:literal)*) => { [$(WakeModelOf::<$chip, $words, $slot>::WAKE),*] };
}

impl<C: Chip, const W: usize> WakeModels<C, W> {
    const ALL: [Option<WakeModel<C, W>>; MAX_TARGETS] = crate::targets!(wake_models!(C, W));
}

/// The wake-up at `at` of the model whose slot is `S`, emptied first, with the view of its target's bytes, which holds
/// its slot: the hull of its stores, the connections of the lines it set into `wave`. The tree over the emptied slot is
/// walked once, after the wake-up: nothing reads the head before.
fn wake_model<C: Chip, const W: usize, const S: usize>(
    (state, region, agenda): Reach<'_, C::State>,
    at: Instant,
    wave: &mut [u64; W],
) -> Hull {
    agenda.slots().empty(S);
    let mut view = Slot::<C, S>::view(region, agenda);
    (C::MODELS[S].wake)(state, &mut view, at);
    let own = Hull::of(Slot::<C, S>::BASE, view.changed());
    let mut slots = agenda.slots();
    if slots.get(S).is_none() {
        slots.set(S, None);
    }
    // invariant-not-enforced: wake-moves-on (specs/architecture/agenda.md): a wake-up at `at` sets its own slot
    // after `at`, or empties it; otherwise it would wake again at `at`, a hang.
    debug_assert!(
        !due(slots.get(S), at),
        "a wake-up sets its own slot after its instant, or empties it"
    );
    gather::<C>(state, Slot::<C, S>::SET, wave);
    own
}

/// The wake-ups at `at`, one operation, from `first`, the first model due there: every model whose slot is `at` wakes
/// in the list's order; then the bus delivers along the connections of the lines they set, in waves of `W` words, at `at`.
fn wake_instant<C: Chip, const W: usize>(
    (state, region, agenda): Reach<'_, C::State>,
    (first, at): (usize, Instant),
) -> Woke {
    let (mut stored, mut wave) = (Hull::EMPTY, [0; W]);
    let mut due = Some(first);
    while let Some(wake) = due.and_then(|slot| WakeModels::<C, W>::ALL[slot]) {
        let reach = (&mut *state, &mut *region, &mut *agenda);
        stored = stored.join(wake(reach, at, &mut wave));
        due = model_at::<C>(agenda, at);
    }
    let delivered = waves::<C, W>((state, region, agenda), &mut wave, at);
    Woke {
        stored: stored.join(delivered.stored),
        core: delivered.core,
    }
}

/// The target `I` of the chip `C`'s description, a constant of its arm in the page table: an index past the description
/// doesn't compile.
struct Leaf<C, const I: usize>(PhantomData<C>);

impl<C: Chip, const I: usize> Placed<C> for Leaf<C, I> {
    const SET: Set<C::State> = set_of::<C>(Self::PLACE);
}

impl<C: Chip, const I: usize> Leaf<C, I> {
    /// The target.
    const TARGET: Target<C::State> = C::TARGETS[I];
    /// The target's id.
    const ID: TargetId = TargetId(ALL[I]);
    /// The offset of the target's bytes in the region, and their length.
    const AT: u32 = All::<C>::LAYOUT.at[I];
    const LEN: u32 = All::<C>::LAYOUT.len[I];
    /// The place of the target's model in the wiring.
    const PLACE: usize = All::<C>::MODELS.places[I] as usize;
    /// The connections from the target's model, the first and past the last: a constant range of the list.
    const FROM: (u16, u16) = All::<C>::WIRING.from[Self::PLACE];
    /// Whether the bus delivers after the target's callbacks: a target whose model has no connection compiles to a leaf
    /// without.
    const WIRED: bool = Self::FROM.0 < Self::FROM.1;
    /// The end of a watched access after the target's callback, picked by the compiler: with a delivery where it has
    /// connections.
    const ENDING: Ending<C> = if Self::WIRED {
        ending_wired::<C, I>
    } else {
        ending::<C, I>
    };
    /// The slot of the target's model or master, [`NO_MODEL`] for none: the one its callbacks' views hold.
    const MODEL: u16 = All::<C>::MODELS.of_target[I];
    /// Whether the slot is a master's, which the target's callbacks may set at their own instant.
    const MASTER: bool = Self::MODEL != NO_MODEL && Self::MODEL as usize >= C::MODELS.len();
    /// The count the target's callbacks ask at an access, where the chip lists one.
    const COUNT: Option<fn(&mut C::State) -> &mut Edges> = All::<C>::COUNTS[I];
    /// Whether an access compares the agenda's head with its instant before its callback and checks for an end of the
    /// run after it: on a chip whose accesses may end the run ([`Bus::ENDS_RUNS`]), a target with a model or a
    /// master, with connections, or that consumes a connection; a leaf without, picked by the compiler, on every other.
    const WATCHED: bool = Bus::<C>::ENDS_RUNS
        && (Self::MODEL != NO_MODEL || Self::WIRED || All::<C>::WIRING.consumed[I]);
    /// Whether the slot is that of a master with an interceptor, which is caught up before the target's callbacks.
    const INTERCEPTS: bool =
        Self::MODEL != NO_MODEL && All::<C>::INTERCEPTORS.of_slot[Self::MODEL as usize] != NO_MODEL;
    /// Whether an access answers on the quick path though it is watched: a target that backs no bytes, so that nothing it
    /// changes but an output or a slot is left to do after its callback ([`General::Delivery`]).
    const QUICK_WATCHED: bool = Self::WATCHED && Self::LEN == 0;
    /// The bytes of the region the view needs: the layout's, where the target backs bytes; none where it backs none.
    const NEEDS: usize = if Self::LEN == 0 {
        0
    } else {
        All::<C>::LAYOUT.size
    };

    /// The addresses of `access`, a write where `write`.
    fn range(access: Access<'_>, write: bool) -> AddressRange {
        let transfer = Transfer {
            addr: Self::TARGET.base.wrapping_add(access.offset),
            width: access.width,
        };
        AddressRange::of(transfer, write)
    }

    /// The view of the target's bytes in `region`, the bus's: the whole layout, the target's bytes at their constant
    /// offset, so that the access's own bounds are its window's and the offset folds into the load's address. The
    /// region's length is compared in place with the layout's size, a constant, after the window's check, by a target
    /// that backs bytes; a target of none compares nothing. Measured: the compiler then reads the length from memory
    /// in each leaf, where a length taken before the route is one load more and a compare in every leaf, and a check
    /// before the route costs the targets of no bytes (specs/planned/memory-access/views.md at 53b89502d, "Changes by
    /// the author").
    ///
    /// Where the region ends before the layout does, a bug of sim (`region-is-the-layout`), it answers a bus fault: a
    /// panic reachable from an access gives every access a stack frame, since the core's helpers are `extern "C"` and
    /// guard each call that may unwind (measured: `CoreMark` +3.8 % to +15.9 %; specs/planned/memory-access/views.md at
    /// 53b89502d, "Changes by the author").
    #[inline]
    fn view(region: &mut Box<[u8]>) -> Result<View<'_>, BusFault> {
        region
            .get_mut(..Self::NEEDS)
            .map(|region| View::in_region(region, Self::AT, Self::LEN))
            .ok_or(BusFault(()))
    }
}

/// The target of `C` whose window holds the address, at its route's function: its id.
struct HoldingLeaf<C>(u32, PhantomData<C>);

impl<C: Chip> table::Visit<C> for HoldingLeaf<C> {
    type Out = Option<TargetId>;

    fn access(&self) -> (u32, Width) {
        (self.0, Width::W8)
    }

    fn leaf<const I: usize>(self) -> Self::Out {
        Some(Leaf::<C, I>::ID)
    }

    fn none(self) -> Self::Out {
        None
    }
}

/// Whether an access of the target of `C` whose window holds the address wakes what is due before it, at its route's
/// function: a watched one's ([`Leaf::WATCHED`]).
struct WakesLeaf<C>(u32, PhantomData<C>);

impl<C: Chip> table::Visit<C> for WakesLeaf<C> {
    type Out = bool;

    fn access(&self) -> (u32, Width) {
        (self.0, Width::W8)
    }

    fn leaf<const I: usize>(self) -> bool {
        Leaf::<C, I>::WATCHED
    }

    fn none(self) -> bool {
        false
    }
}

/// The bytes of the target of `C` whose window holds the address, at its route's function: their place in the region.
struct BytesLeaf<C>(u32, PhantomData<C>);

impl<C: Chip> table::Visit<C> for BytesLeaf<C> {
    type Out = Option<Range<usize>>;

    fn access(&self) -> (u32, Width) {
        (self.0, Width::W8)
    }

    fn leaf<const I: usize>(self) -> Self::Out {
        let at = Leaf::<C, I>::AT as usize;
        Some(at..at + Leaf::<C, I>::LEN as usize)
    }

    fn none(self) -> Self::Out {
        None
    }
}

/// What a leaf reaches of the bus: the chip's state, the region, the record of the last change, the bus's now, and the
/// agenda. The region is its box, whose length each leaf reads itself ([`Leaf::view`]).
struct Parts<'a, S> {
    state: &'a mut S,
    region: &'a mut Box<[u8]>,
    changed: &'a mut Range<u64>,
    now: &'a mut Instant,
    agenda: &'a mut Agenda,
}

/// What a delivery reaches of the bus: as [`Parts`], the region the layout's bytes.
struct Wired<'a, S> {
    state: &'a mut S,
    region: &'a mut [u8],
    changed: &'a mut Range<u64>,
    now: &'a mut Instant,
    agenda: &'a mut Agenda,
}

impl<'a, S> Parts<'a, S> {
    /// The parts of a delivery of `C`: a bus fault where the region ends before the layout (`region-is-the-layout`), and
    /// no input changes then. A watched target that backs no bytes has run its callback by then ([`delivering`]).
    fn wired<C: Chip<State = S>>(self) -> Result<Wired<'a, S>, BusFault> {
        let Self {
            state,
            region,
            changed,
            now,
            agenda,
        } = self;
        region
            .get_mut(..All::<C>::LAYOUT.size)
            .map(|region| Wired {
                state,
                region,
                changed,
                now,
                agenda,
            })
            .ok_or(BusFault(()))
    }
}

/// The end of a watched access after its callback, from what it answered, a write's value 0, and the offsets that its
/// view stored: [`ending`], or [`ending_wired`].
type Ending<C> = for<'a, 'm> fn(
    Parts<'a, <C as Chip>::State>,
    Result<u32, BusFault>,
    Option<Range<u32>>,
    Access<'m>,
) -> Read;

/// The answer of a write: the change, or a bus fault.
type Written = Result<Option<Change>, BusFault>;

/// The answer of a read: the value and the change, or a bus fault.
type Read = Result<(u32, Option<Change>), BusFault>;

/// The leaf of the target `I` for the visitor `V`, picked by the compiler: where an access to `I` may end the
/// core's run ([`Leaf::WATCHED`]), the watched leaf; else a leaf with a delivery where the target has connections, else
/// one without, so that a target with no connection compiles to the leaf without.
struct Pick<V, const I: usize>(PhantomData<V>);

impl<'a, 'm, C: Chip, A: Fn() -> AccessInstant<'m>, const I: usize> Pick<ReadLeaf<'a, C, A>, I> {
    const READ: fn(ReadLeaf<'a, C, A>) -> Read = if Leaf::<C, I>::WATCHED {
        read_watched::<C, I, A>
    } else if Leaf::<C, I>::WIRED {
        read_wired::<C, I, A>
    } else {
        read_followed::<C, I, A>
    };
}

impl<'a, 'm, C: Chip, A: Fn() -> AccessInstant<'m>, const I: usize> Pick<WriteLeaf<'a, C, A>, I> {
    const WRITE: fn(WriteLeaf<'a, C, A>) -> Result<Option<Change>, BusFault> =
        if Leaf::<C, I>::WATCHED {
            write_watched::<C, I, A>
        } else if Leaf::<C, I>::WIRED {
            write_wired::<C, I, A>
        } else {
            write_followed::<C, I, A>
        };
}

/// A read of `transfer` at the instant `at` of the bus's `parts`, at its target's leaf.
struct ReadLeaf<'a, C: Chip, A> {
    parts: Parts<'a, C::State>,
    transfer: Transfer,
    at: A,
}

impl<'m, C: Chip, A: Fn() -> AccessInstant<'m>> table::Visit<C> for ReadLeaf<'_, C, A> {
    type Out = Result<(u32, Option<Change>), BusFault>;

    fn access(&self) -> (u32, Width) {
        (self.transfer.addr, self.transfer.width)
    }

    #[inline]
    fn leaf<const I: usize>(self) -> Self::Out {
        (Pick::<Self, I>::READ)(self)
    }

    fn none(self) -> Self::Out {
        unrouted(self.parts.changed, !C::CONNECTIONS.is_empty());
        Err(BusFault(()))
    }
}

/// The read of a leaf `I` whose target has no connection, off the quick path: before the callback the target's listed
/// count gets the constants of the core's clock ([`Edges::follow_at`]).
#[inline]
fn read_followed<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    leaf: ReadLeaf<'_, C, A>,
) -> Result<(u32, Option<Change>), BusFault> {
    // #[gamma::skip(call_result.default, reason = "it returns nothing")]
    follow(leaf.parts.state, Leaf::<C, I>::COUNT, (leaf.at)());
    read_plain::<C, I, A>(leaf)
}

/// The read of a leaf `I` whose target has no connection.
#[inline]
fn read_plain<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    leaf: ReadLeaf<'_, C, A>,
) -> Result<(u32, Option<Change>), BusFault> {
    let Parts {
        state,
        region,
        changed,
        ..
    } = leaf.parts;
    let target = &Leaf::<C, I>::TARGET;
    let access = access_at(target, leaf.transfer, &leaf.at);
    let mut view = Leaf::<C, I>::view(region)?;
    let value = (target.read)(state, &mut view, access)? & mask(leaf.transfer.width);
    let change = answer(&view, access, (target.base, Leaf::<C, I>::ID), changed);
    Ok((value, change))
}

/// The read of a leaf `I` whose target has connections: [`watched_general`]'s, after the callback, before its answer,
/// the delivery. On a chip whose accesses end no run, the leaf itself, whose wake-ups and end fold away
/// ([`Bus::ENDS_RUNS`]); on another, out of the route's line ([`read_general`]).
///
/// An access to a target that delivers writes the record before it returns, here and in the watched leaf
/// ([`ending_wired`]), its callback's fault included, so that a faulted one records only its own and its reactions'
/// stores; only a region shorter than the layout faults before it, a bug of sim (`region-is-the-layout`). An access to
/// any other target keeps the record, so that a faulted access there may see an earlier operation's record, at worst a
/// change of the code that wasn't needed (specs/architecture/signals.md, "Decisions").
///
/// Before the callback, after the wake-ups, the target's listed count gets the constants of the core's clock
/// ([`Edges::follow_at`]).
#[inline]
fn read_wired<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    leaf: ReadLeaf<'_, C, A>,
) -> Result<(u32, Option<Change>), BusFault> {
    let target = &Leaf::<C, I>::TARGET;
    let access = access_at(target, leaf.transfer, &leaf.at);
    let parts = leaf.parts.wired::<C>()?;
    let (answer, _) = watched_general::<C, I, _, true>(parts, (access, false), |state, view| {
        // #[gamma::skip(call_result.default, reason = "it returns nothing")]
        follow(state, Leaf::<C, I>::COUNT, access.instant());
        (target.read)(state, view, access)
    });
    answer.map(|(value, change)| (value & mask(leaf.transfer.width), change))
}

/// The target's listed count `count`, where it has one, follows the core's clock of an access at `at`
/// ([`Edges::follow_at`]). Not generic over the leaf, so that one chip's tests take both arms; `count` is the leaf's
/// constant.
#[inline]
fn follow<S>(state: &mut S, count: Option<fn(&mut S) -> &mut Edges>, at: AccessInstant<'_>) {
    if let Some(edges) = count {
        edges(state).follow_at(at);
    }
}

/// The record at an access that no window holds, a bus fault: emptied on a chip with connections, `wired`, where the core
/// tests a faulted access's record for its reactions' stores ([`Bus::changed`]), so that it finds none; kept on any
/// other, as an access to a target that doesn't deliver keeps it ([`read_wired`]). Not generic, so that one instance
/// takes both.
#[inline]
fn unrouted(record: &mut Range<u64>, wired: bool) {
    if wired {
        *record = 0..0;
    }
}

/// Whether an access at `at` of a plain leaf whose target's listed count is `count` answers on the quick path: where it
/// has none, or one whose constants are of the access's clock and one to one with it ([`Edges::is_one_to_one_at`]), so
/// that the callback's `edges.count(access.instant())` is an addition there and the compiler drops its calls. Not
/// generic over the leaf, as [`follow`].
#[inline]
fn is_quick<S>(
    state: &mut S,
    count: Option<fn(&mut S) -> &mut Edges>,
    at: AccessInstant<'_>,
) -> bool {
    count.is_none_or(|edges| edges(state).is_one_to_one_at(at))
}

/// As [`is_quick`], where the callback may ask the count by a call: whether the count's constants are of the access's
/// clock already, at whatever ratio, so that [`follow`] would do nothing ([`Edges::is_followed_at`]).
#[inline]
fn is_followed<S>(
    state: &mut S,
    count: Option<fn(&mut S) -> &mut Edges>,
    at: AccessInstant<'_>,
) -> bool {
    count.is_none_or(|edges| edges(state).is_followed_at(at))
}

/// The test of a quick access's listed count: [`is_quick`], or [`is_followed`].
type Answers<S> = for<'m> fn(&mut S, Option<fn(&mut S) -> &mut Edges>, AccessInstant<'m>) -> bool;

/// What [`Bus::read_quick`] or [`Bus::write_quick`] left of an access that it didn't finish. A crate interface, as
/// they are.
///
/// ```
/// assert_eq!(sim::memory::General::default().to_string(), "the access takes the general path");
/// ```
#[derive(Debug, Default, PartialEq, Eq, thiserror::Error)]
pub enum General {
    /// All of it: no transfer was made, and the caller makes the access by [`Bus::read`] or [`Bus::write`]. So
    /// answers, by constants of the chip,
    /// - a watched target, one with a model, a master, or a connection from it or to it on a chip whose accesses may
    ///   end a run ([`Bus::ENDS_RUNS`]): always where it backs bytes, and where it backs none, while a slot may lie
    ///   before the run's end;
    /// - a target with a connection from it on any other chip: always;
    /// - an access on a page that a range of an interceptor touches ([`Interceptor`]), and one of the target of a master
    ///   with an interceptor while a range stands: always;
    /// - a target with a listed count ([`Chip::COUNTS`]) that isn't one to one with the core's clock, but for a write
    ///   of a watched one, which doesn't depend on the count.
    #[default]
    #[error("the access takes the general path")]
    Whole,
    /// Its delivery and its end: the transfer is made, and its callback set an output, a slot before the run's end, or a
    /// range of an interceptor.
    /// The caller goes on by [`Bus::deliver_quick`], and doesn't make the access again.
    #[error("the access's delivery is left")]
    Delivery(Undelivered),
}

/// The answer of a transfer that is made and whose delivery is left ([`General::Delivery`]): the value read, 0 for a
/// write, or the refusal.
///
/// Neither `Clone` nor `Copy`, and only the bus makes one, so that each is delivered at most once. One register of a
/// helper's arguments. A crate interface.
#[derive(Debug, PartialEq, Eq)]
#[repr(C)]
#[must_use = "Bus::deliver_quick delivers what the access changed"]
pub struct Undelivered {
    value: u32,
    refused: bool,
}

// compile-time: one register of a helper's arguments holds it (specs/architecture/route.md, "The frameless helper").
const _: () = assert!(size_of::<Undelivered>() == 8);

impl Undelivered {
    /// The answer `done` of a callback.
    #[inline]
    const fn of(done: Result<u32, BusFault>) -> Self {
        let (value, refused) = match done {
            Ok(value) => (value, false),
            Err(BusFault(())) => (0, true),
        };
        Self { value, refused }
    }

    /// The callback's answer.
    const fn done(self) -> Result<u32, BusFault> {
        if self.refused {
            Err(BusFault(()))
        } else {
            Ok(self.value)
        }
    }
}

/// The read of [`Bus::read_quick`]: [`ReadLeaf`]'s at a plain leaf, where [`is_quick`], and [`read_quick_watched`]'s at a
/// watched one that backs no bytes, whose test of its count is [`is_followed`] where `BY_CALL`; else [`General`].
struct QuickRead<'a, C: Chip, A, const BY_CALL: bool>(ReadLeaf<'a, C, A>);

impl<'m, C: Chip, A: Fn() -> AccessInstant<'m>, const BY_CALL: bool> table::Visit<C>
    for QuickRead<'_, C, A, BY_CALL>
{
    type Out = Result<Read, General>;

    fn access(&self) -> (u32, Width) {
        (self.0.transfer.addr, self.0.transfer.width)
    }

    #[inline]
    fn leaf<const I: usize>(self) -> Self::Out {
        (Pick::<Self, I>::QUICK)(self)
    }

    fn none(self) -> Self::Out {
        unrouted(self.0.parts.changed, !C::CONNECTIONS.is_empty());
        Ok(Err(BusFault(())))
    }
}

/// The write of [`Bus::write_quick`]: [`WriteLeaf`]'s at a plain leaf, where [`is_quick`], and [`write_quick_watched`]'s
/// at a watched one that backs no bytes; else [`General`].
struct QuickWrite<'a, C: Chip, A>(WriteLeaf<'a, C, A>);

impl<'m, C: Chip, A: Fn() -> AccessInstant<'m>> table::Visit<C> for QuickWrite<'_, C, A> {
    type Out = Result<Written, General>;

    fn access(&self) -> (u32, Width) {
        (self.0.transfer.addr, self.0.transfer.width)
    }

    #[inline]
    fn leaf<const I: usize>(self) -> Self::Out {
        (Pick::<Self, I>::QUICK)(self)
    }

    fn none(self) -> Self::Out {
        unrouted(self.0.parts.changed, !C::CONNECTIONS.is_empty());
        Ok(Err(BusFault(())))
    }
}

impl<'a, 'm, C: Chip, A: Fn() -> AccessInstant<'m>, const I: usize, const BY_CALL: bool>
    Pick<QuickRead<'a, C, A, BY_CALL>, I>
{
    /// The watched leaf's quick read where it backs no bytes; [`General::Whole`] where it backs some, or the leaf is
    /// wired on a chip that ends no run; else the plain leaf's.
    const QUICK: fn(QuickRead<'a, C, A, BY_CALL>) -> Result<Read, General> =
        if Leaf::<C, I>::QUICK_WATCHED {
            read_quick_watched::<C, I, A, BY_CALL>
        } else if Leaf::<C, I>::WATCHED || Leaf::<C, I>::WIRED {
            general
        } else {
            read_quick::<C, I, A, BY_CALL>
        };
    /// The test of the watched leaf's listed count.
    const ANSWERS: Answers<C::State> = if BY_CALL { is_followed } else { is_quick };
}

impl<'a, 'm, C: Chip, A: Fn() -> AccessInstant<'m>, const I: usize> Pick<QuickWrite<'a, C, A>, I> {
    /// As a read's.
    const QUICK: fn(QuickWrite<'a, C, A>) -> Result<Written, General> =
        if Leaf::<C, I>::QUICK_WATCHED {
            write_quick_watched::<C, I, A>
        } else if Leaf::<C, I>::WATCHED || Leaf::<C, I>::WIRED {
            general
        } else {
            write_quick::<C, I, A>
        };
}

/// The quick read of a plain leaf `I`: [`read_plain`]'s where [`is_quick`], else nothing done.
#[inline]
fn read_quick<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>, const BY_CALL: bool>(
    QuickRead(leaf): QuickRead<'_, C, A, BY_CALL>,
) -> Result<Read, General> {
    if is_quick(leaf.parts.state, Leaf::<C, I>::COUNT, (leaf.at)()) {
        Ok(read_plain::<C, I, A>(leaf))
    } else {
        Err(General::Whole)
    }
}

/// The quick read of a watched leaf `I` that backs no bytes: nothing done where a slot may lie before the run's end or
/// the target's listed count doesn't answer ([`Answers`]); else the callback, whose view holds the slot of its model and
/// no bytes. Where it set an output, a slot before the end, or a range of an interceptor, its answer is
/// [`General::Delivery`]'s.
///
/// It empties the record before the tests: between the count's test and the callback, the write kept the compiler from
/// seeing that the count's call is never taken, and each read of a counter paid a frame (measured: 29 host instructions
/// in place of 7).
#[inline]
fn read_quick_watched<
    'm,
    C: Chip,
    const I: usize,
    A: Fn() -> AccessInstant<'m>,
    const BY_CALL: bool,
>(
    QuickRead(leaf): QuickRead<'_, C, A, BY_CALL>,
) -> Result<Read, General> {
    let (state, agenda) = (leaf.parts.state, leaf.parts.agenda);
    *leaf.parts.changed = 0..0;
    let answers = Pick::<QuickRead<'_, C, A, BY_CALL>, I>::ANSWERS;
    if (agenda.moved | is_own::<C, I>(agenda)) || !answers(state, Leaf::<C, I>::COUNT, (leaf.at)())
    {
        return Err(General::Whole);
    }
    let target = &Leaf::<C, I>::TARGET;
    let access = access_at(target, leaf.transfer, &leaf.at);
    let mut view = View::in_region(&mut [], 0, 0).holding(agenda.slots(), Leaf::<C, I>::MODEL);
    let done = (target.read)(state, &mut view, access).map(|value| value & mask(access.width()));
    if is_left::<C, I>(state, agenda) {
        return Err(General::Delivery(Undelivered::of(done)));
    }
    after_callback::<C, I>(agenda, access);
    Ok(done.map(|value| (value, None)))
}

/// Whether the target `I` is that of a master with an interceptor while a range stands, so that the general path
/// catches it up before a callback: a constant `false` for every other target.
#[inline]
fn is_own<C: Chip, const I: usize>(agenda: &Agenda) -> bool {
    Leaf::<C, I>::INTERCEPTS & agenda.ranges.stand()
}

/// The catch-up of the master of the target `I` through the instant of `access`, by the core or host code, where
/// [`is_own`].
#[inline]
fn own_first<C: Chip, const I: usize>(parts: &mut Parts<'_, C::State>, access: Access<'_>) {
    if Leaf::<C, I>::INTERCEPTS
        && let Some(on) = intercepting::<C>(parts.agenda)
    {
        let reach = (&mut *parts.state, &mut **parts.region, &mut *parts.agenda);
        let slot = usize::from(Leaf::<C, I>::MODEL);
        (on.own)(reach, slot, access.instant().into());
    }
}

/// Whether a callback of the watched leaf `I`, before which no slot lay before the run's end, left something to do: it set
/// an output, a slot before the end, or a range of an interceptor.
#[inline]
fn is_left<C: Chip, const I: usize>(state: &mut C::State, agenda: &Agenda) -> bool {
    marked(state, Leaf::<C, I>::SET) | agenda.moved
}

/// The quick write of a plain leaf `I`, as [`read_quick`].
#[inline]
fn write_quick<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    QuickWrite(leaf): QuickWrite<'_, C, A>,
) -> Result<Written, General> {
    if is_quick(leaf.parts.state, Leaf::<C, I>::COUNT, (leaf.at)()) {
        Ok(write_plain::<C, I, A>(leaf))
    } else {
        Err(General::Whole)
    }
}

/// The quick write of a watched leaf `I` that backs no bytes, as [`read_quick_watched`], but for the target's listed count,
/// which it doesn't test: no write of a watched target makes the count's constants, so the general path would run the
/// same callback with the same count.
#[inline]
fn write_quick_watched<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    QuickWrite(leaf): QuickWrite<'_, C, A>,
) -> Result<Written, General> {
    let (state, agenda) = (leaf.parts.state, leaf.parts.agenda);
    *leaf.parts.changed = 0..0;
    if agenda.moved | is_own::<C, I>(agenda) {
        return Err(General::Whole);
    }
    let target = &Leaf::<C, I>::TARGET;
    let access = access_at(target, leaf.transfer, &leaf.at);
    let mut view = View::in_region(&mut [], 0, 0).holding(agenda.slots(), Leaf::<C, I>::MODEL);
    let done = (target.write)(state, &mut view, access, leaf.bits);
    if is_left::<C, I>(state, agenda) {
        return Err(General::Delivery(Undelivered::of(done.map(|()| 0))));
    }
    after_callback::<C, I>(agenda, access);
    Ok(done.map(|()| None))
}

/// The quick answer of a watched leaf that backs bytes, or of a wired one: nothing done.
#[inline]
fn general<V, T>(_: V) -> Result<T, General> {
    Err(General::Whole)
}

/// The delivery that a quick access of `transfer` left, whose callback answered `answer`, at the access's instant.
struct DeliverLeaf<'a, C: Chip, A> {
    parts: Parts<'a, C::State>,
    transfer: Transfer,
    answer: Undelivered,
    at: A,
}

impl<'m, C: Chip, A: Fn() -> AccessInstant<'m>> table::Visit<C> for DeliverLeaf<'_, C, A> {
    type Out = Read;

    fn access(&self) -> (u32, Width) {
        (self.transfer.addr, self.transfer.width)
    }

    /// The target backs no bytes, so its callback stored none.
    fn leaf<const I: usize>(self) -> Read {
        let access = access_at(&Leaf::<C, I>::TARGET, self.transfer, &self.at);
        delivering::<C, I>(self.parts, self.answer.done(), None, access)
    }

    fn none(self) -> Read {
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

impl<'m, C: Chip, A: Fn() -> AccessInstant<'m>> table::Visit<C> for WriteLeaf<'_, C, A> {
    type Out = Result<Option<Change>, BusFault>;

    fn access(&self) -> (u32, Width) {
        (self.transfer.addr, self.transfer.width)
    }

    #[inline]
    fn leaf<const I: usize>(self) -> Self::Out {
        (Pick::<Self, I>::WRITE)(self)
    }

    fn none(self) -> Self::Out {
        unrouted(self.parts.changed, !C::CONNECTIONS.is_empty());
        Err(BusFault(()))
    }
}

/// The write of a leaf `I` whose target has no connection, off the quick path, as [`read_followed`].
#[inline]
fn write_followed<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    leaf: WriteLeaf<'_, C, A>,
) -> Result<Option<Change>, BusFault> {
    // #[gamma::skip(call_result.default, reason = "it returns nothing")]
    follow(leaf.parts.state, Leaf::<C, I>::COUNT, (leaf.at)());
    write_plain::<C, I, A>(leaf)
}

/// The write of a leaf `I` whose target has no connection.
#[inline]
fn write_plain<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    leaf: WriteLeaf<'_, C, A>,
) -> Result<Option<Change>, BusFault> {
    let Parts {
        state,
        region,
        changed,
        ..
    } = leaf.parts;
    let target = &Leaf::<C, I>::TARGET;
    let access = access_at(target, leaf.transfer, &leaf.at);
    let mut view = Leaf::<C, I>::view(region)?;
    (target.write)(state, &mut view, access, leaf.bits)?;
    Ok(answer(
        &view,
        access,
        (target.base, Leaf::<C, I>::ID),
        changed,
    ))
}

/// The write of a leaf `I` whose target has connections, as [`read_wired`]'s.
#[inline]
fn write_wired<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    leaf: WriteLeaf<'_, C, A>,
) -> Result<Option<Change>, BusFault> {
    let target = &Leaf::<C, I>::TARGET;
    let access = access_at(target, leaf.transfer, &leaf.at);
    let parts = leaf.parts.wired::<C>()?;
    let bits = leaf.bits;
    let (answer, _) = watched_general::<C, I, _, true>(parts, (access, true), |state, view| {
        (target.write)(state, view, access, bits)
    });
    answer.map(|((), change)| change)
}

/// The read of a leaf `I` whose access may end the core's run ([`Leaf::WATCHED`]): where a slot lies before the run's end,
/// [`watched_general`]'s; else the callback with the view of the target's bytes, which holds the slot of its model, the
/// target's listed count having the constants of the core's clock ([`Edges::follow_at`]), and then the end
/// ([`Leaf::ENDING`]). No slot lies before the end, so none is due at the access's instant, which lies before it.
#[inline]
fn read_watched<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    leaf: ReadLeaf<'_, C, A>,
) -> Result<(u32, Option<Change>), BusFault> {
    // #[gamma::skip(cond.always_true, reason = "the general path taken where the quick one would do")]
    if leaf.parts.agenda.moved {
        return read_general::<C, I, A>(leaf);
    }
    let target = &Leaf::<C, I>::TARGET;
    let access = access_at(target, leaf.transfer, &leaf.at);
    let mut parts = leaf.parts;
    own_first::<C, I>(&mut parts, access);
    // #[gamma::skip(call_result.default, reason = "it returns nothing")]
    follow(parts.state, Leaf::<C, I>::COUNT, access.instant());
    let mut view =
        Leaf::<C, I>::view(parts.region)?.holding(parts.agenda.slots(), Leaf::<C, I>::MODEL);
    let done = (target.read)(parts.state, &mut view, access);
    let own = view.changed();
    let (value, change) = (Leaf::<C, I>::ENDING)(parts, done, own, access)?;
    Ok((value & mask(leaf.transfer.width), change))
}

/// The write of a leaf `I` whose access may end the core's run, as [`read_watched`]'s.
#[inline]
fn write_watched<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    leaf: WriteLeaf<'_, C, A>,
) -> Result<Option<Change>, BusFault> {
    // #[gamma::skip(cond.always_true, reason = "the general path taken where the quick one would do")]
    if leaf.parts.agenda.moved {
        return write_general::<C, I, A>(leaf);
    }
    let target = &Leaf::<C, I>::TARGET;
    let access = access_at(target, leaf.transfer, &leaf.at);
    let mut parts = leaf.parts;
    own_first::<C, I>(&mut parts, access);
    let mut view =
        Leaf::<C, I>::view(parts.region)?.holding(parts.agenda.slots(), Leaf::<C, I>::MODEL);
    // #[gamma::skip(literal.int_increment, reason = "a write's value, which the last line drops")]
    let done = (target.write)(parts.state, &mut view, access, leaf.bits).map(|()| 0);
    let own = view.changed();
    (Leaf::<C, I>::ENDING)(parts, done, own, access).map(|(_, change)| change)
}

/// The end of a watched access at `access` of a target with connections: where its callback set an output, the delivery
/// ([`delivering`]); else the record of the callback's own stores, also where it refused, and [`ending`].
#[expect(
    clippy::inline_always,
    reason = "a call here costs each access of a model with connections about 60 host instructions"
)]
#[inline(always)]
fn ending_wired<C: Chip, const I: usize>(
    parts: Parts<'_, C::State>,
    done: Result<u32, BusFault>,
    own: Option<Range<u32>>,
    access: Access<'_>,
) -> Read {
    // #[gamma::skip(cond.always_true, reason = "the general end taken where the quick one would do: with no output set it delivers nothing")]
    if marked(parts.state, Leaf::<C, I>::SET) {
        return delivering::<C, I>(parts, done, own, access);
    }
    *parts.changed = Hull::of(Leaf::<C, I>::TARGET.base, own.clone()).range();
    ending::<C, I>(parts, done, own, access)
}

/// The end of [`ending_wired`] where the callback set an output, and of a quick access that left its delivery
/// ([`Bus::deliver_quick`]): [`finished`], out of the leaf's line, since an access seldom sets one.
#[cold]
#[inline(never)]
fn delivering<C: Chip, const I: usize>(
    parts: Parts<'_, C::State>,
    done: Result<u32, BusFault>,
    own: Option<Range<u32>>,
    access: Access<'_>,
) -> Read {
    (parts.agenda).accessed_at(All::<C>::INTERCEPTS, access.instant());
    finished::<C, I, _>(parts.wired::<C>()?, Woke::NONE, (done, own), access).0
}

/// The end of a watched access at `access` whose callback answered `done`, stored `own`, and set no output: its model's
/// slot lies after the access's instant; where the agenda's head now lies before the run's end, or the callback set a range of an
/// interceptor, the end flag is set, also where the callback refused, and the answer carries the end.
#[inline]
fn ending<C: Chip, const I: usize>(
    parts: Parts<'_, C::State>,
    done: Result<u32, BusFault>,
    own: Option<Range<u32>>,
    access: Access<'_>,
) -> Read {
    let Parts {
        changed, agenda, ..
    } = parts;
    after_callback::<C, I>(agenda, access);
    let ends = agenda.moved;
    agenda.accessed_at(All::<C>::INTERCEPTS & ends, access.instant());
    agenda.ended |= ends;
    let value = done?;
    let id = Leaf::<C, I>::ID;
    let change = answer_of(own, access, (Leaf::<C, I>::TARGET.base, id), changed);
    Ok((value, ended(change, ends, id, changed)))
}

/// The read of [`read_watched`] where a slot lies before the run's end, out of the leaf's line:
/// [`watched_general`]'s, through [`read_wired`].
#[cold]
#[inline(never)]
fn read_general<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    leaf: ReadLeaf<'_, C, A>,
) -> Result<(u32, Option<Change>), BusFault> {
    read_wired::<C, I, A>(leaf)
}

/// The write of [`write_watched`] where a slot lies before the run's end, as [`read_general`]'s.
#[cold]
#[inline(never)]
fn write_general<'m, C: Chip, const I: usize, A: Fn() -> AccessInstant<'m>>(
    leaf: WriteLeaf<'_, C, A>,
) -> Result<Option<Change>, BusFault> {
    write_wired::<C, I, A>(leaf)
}

/// After a callback of the leaf `I` at `access`: its model's slot lies after the access's instant, its master's at or
/// after it (specs/architecture/agenda.md, "Decisions": a model never sets a wake-up at or before the instant of the
/// callback it runs; a master starts at the instant of the write that starts it).
#[inline]
fn after_callback<C: Chip, const I: usize>(agenda: &mut Agenda, access: Access) {
    // invariant-not-enforced: wake-not-before-now (specs/architecture/agenda.md): a callback sets its model's slot
    // after its instant; a debug build panics, and a release build computes no instant here.
    debug_assert!(
        Leaf::<C, I>::MASTER
            | !due(
                agenda.slots().get(usize::from(Leaf::<C, I>::MODEL)),
                access.instant().into()
            ),
        "a callback sets its model's slot after its instant"
    );
    // invariant-not-enforced: wake-not-before-now (specs/architecture/agenda.md): and its master's at or after it.
    debug_assert!(
        !Leaf::<C, I>::MASTER
            | agenda
                .slots()
                .get(usize::from(Leaf::<C, I>::MODEL))
                .is_none_or(|slot| slot >= access.instant().into()),
        "a callback sets its master's slot at or after its instant"
    );
}

/// The answer `change` of an access of the target `id`, by an access that ended the run where `ends`: the same, with
/// the end; where it changed nothing, a recorded change of an empty record.
#[inline]
fn ended(
    change: Option<Change>,
    ends: bool,
    id: TargetId,
    changed: &mut Range<u64>,
) -> Option<Change> {
    match (change, ends) {
        (change, false) => change,
        (Some(change), true) => Some(change.ending()),
        (None, true) => {
            // #[gamma::skip(stmt.delete_assign, reason = "the record is written again before any read")]
            // #[gamma::skip(literal.int_increment, reason = "the record is written again before any read")]
            // #[gamma::skip(range.exclusive_to_inclusive, reason = "the record is written again before any read")]
            *changed = 0..0;
            Some(Change::recorded_of(id).ending())
        }
    }
}

/// An access of a target with connections, or a watched one ([`read_watched`]) where a slot lies before the run's end:
/// the models and the masters due at or before the access's instant wake first, where `WAKES`, then the callback, then
/// the delivery ([`delivered`]). A master's transfer wakes none: its wake-up runs already, and wakes the models itself.
/// The record is the hull of every store of the wake-ups, the callback, and the reactions, also where the callback
/// refused; where the wake-ups or the reactions stored, the answer is a recorded change. On a chip whose accesses end
/// no run ([`Bus::ENDS_RUNS`]), the wake-ups and the end fold away: nothing wakes, and nothing ends a run. With the
/// answer, whether an input of the core changed ([`finished`]).
#[inline]
fn watched_general<C: Chip, const I: usize, T, const WAKES: bool>(
    parts: Wired<'_, C::State>,
    (access, write): (Access, bool),
    call: impl FnOnce(&mut C::State, &mut View<'_>) -> Result<T, BusFault>,
) -> (Result<(T, Option<Change>), BusFault>, bool) {
    let Wired {
        state,
        region,
        changed,
        now,
        agenda,
    } = parts;
    let at = access.instant().into();
    // #[gamma::skip(cond.always_true, reason = "a wake-up check with nothing due wakes nothing; a chip with no model and no master has no head")]
    // #[gamma::skip(logical.and_remove_left, reason = "a wake-up check with nothing due wakes nothing; a chip with no model and no master has no head")]
    // #[gamma::skip(logical.and_remove_right, reason = "a wake-up check with nothing due wakes nothing; a chip with no model and no master has no head")]
    // #[gamma::skip(logical.and_to_or, reason = "a wake-up check with nothing due wakes nothing; a chip with no model and no master has no head")]
    let wakes = WAKES && Bus::<C>::ENDS_RUNS && due(agenda.head(), at);
    let woke = if wakes {
        wake_through::<C>((&mut *state, &mut *region, &mut *agenda), now, at)
    } else {
        Woke::NONE
    };
    if All::<C>::INTERCEPTS
        && let Some(on) = intercepting::<C>(agenda)
    {
        let accessing = Accessing {
            slot: usize::from(Leaf::<C, I>::MODEL),
            woken: wakes.then(|| Leaf::<C, I>::range(access, write)),
            by_master: !WAKES,
        };
        let reach = (&mut *state, &mut *region, &mut *agenda);
        (on.general)(reach, accessing, at);
    }
    let mut view = View::in_region(region, Leaf::<C, I>::AT, Leaf::<C, I>::LEN)
        .holding(agenda.slots(), Leaf::<C, I>::MODEL);
    let done = call(state, &mut view);
    let own = view.changed();
    let parts = Wired {
        state,
        region,
        changed,
        now,
        agenda,
    };
    finished::<C, I, T>(parts, woke, (done, own), access)
}

/// The end of an access at `access` after the wake-ups before it, `woke`, and its callback, which answered `done`,
/// stored `own`: the delivery ([`delivered`]), the record, the end of the run,
/// and the answer. Beside it, whether a wake-up or the delivery changed an input of the core, also where the callback
/// refused: a master's wake-ups end the core's sleep by it ([`Bus::wake_each`]), and a refusal carries no change.
#[inline]
fn finished<C: Chip, const I: usize, T>(
    parts: Wired<'_, C::State>,
    woke: Woke,
    (done, own): (Result<T, BusFault>, Option<Range<u32>>),
    access: Access<'_>,
) -> (Result<(T, Option<Change>), BusFault>, bool) {
    let Wired {
        state,
        region,
        changed,
        now,
        agenda,
    } = parts;
    let (base, id) = (Leaf::<C, I>::TARGET.base, Leaf::<C, I>::ID);
    after_callback::<C, I>(agenda, access);
    let at = access.instant().into();
    let delivered = delivered::<C, Leaf<C, I>>((state, region, agenda), at, now);
    let stored = woke.stored.join(delivered.stored);
    *changed = Hull::of(base, own.clone()).join(stored).range();
    let core = woke.core | delivered.core;
    // #[gamma::skip(logical.and_remove_left, reason = "only a chip whose runs end sets an end bit or an end flag, so the other operand is false where ENDS_RUNS is")]
    let ends = Bus::<C>::ENDS_RUNS && (agenda.moved | core);
    agenda.ended |= ends;
    let answer = done.map(|value| {
        let change = if stored.is_empty() {
            answer_of(own, access, (base, id), changed)
        } else {
            Some(Change::recorded_of(id))
        };
        (value, ended(change, ends, id, changed))
    });
    (answer, core)
}

/// The value of `width` at `addr` in the region `region` that a fetch reads, at the arm of its target: its target's bytes,
/// and its target's id.
struct FetchLeaf<'a, C: Chip> {
    region: &'a [u8],
    addr: u32,
    width: Width,
    chip: PhantomData<C>,
}

impl<C: Chip> table::Visit<C> for FetchLeaf<'_, C> {
    type Out = Result<(u32, TargetId), BusFault>;

    fn access(&self) -> (u32, Width) {
        (self.addr, self.width)
    }

    fn leaf<const I: usize>(self) -> Self::Out {
        let target = &Leaf::<C, I>::TARGET;
        let at = Leaf::<C, I>::AT as usize;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: region-is-the-layout (specs/architecture/memory.md): the target's bytes \
                      lie in the region, which the bus allocates at the layout's size"
        )]
        let bytes = self
            .region
            .get(at..at + Leaf::<C, I>::LEN as usize)
            .expect("the bus's region is the layout's size");
        fetch_at(
            (Window::of(target), target.shape.ranges),
            bytes,
            (self.addr, self.width),
        )
        .map(|word| (word, Leaf::<C, I>::ID))
    }

    fn none(self) -> Self::Out {
        Err(BusFault(()))
    }
}

/// What an access at `access` changed of the target `id` at `base`, by the record of its `view` ([`answer_of`]).
#[inline]
fn answer(
    view: &View<'_>,
    access: Access,
    target: (u32, TargetId),
    changed: &mut Range<u64>,
) -> Option<Change> {
    answer_of(view.changed(), access, target, changed)
}

/// What an access at `access` changed of the target `id` at `base`, by `record`, the offsets its target's view stored:
/// none where nothing was stored, the transfer's bytes where the record is them, else the record, written to `changed`
/// as addresses. Not generic: it takes no state, so one test chip's targets take every arm.
#[inline]
fn answer_of(
    record: Option<Range<u32>>,
    access: Access,
    (base, id): (u32, TargetId),
    changed: &mut Range<u64>,
) -> Option<Change> {
    let record = record?;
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
    if is_called(ranges, (offset, end), |range| range.read) {
        return Err(BusFault(()));
    }
    view::load(bytes, offset as usize, width)
}

/// Whether any of the bytes `offset` to `end` lies in a range of `ranges` with a callback, of the direction that `of`
/// asks.
#[inline]
fn is_called(
    ranges: &[CallbackRange],
    (offset, end): (u32, u64),
    of: impl Fn(&CallbackRange) -> bool,
) -> bool {
    ranges
        .iter()
        .any(|range| of(range) && u64::from(range.start) < end && offset < range.end)
}

/// The access of `transfer` at `at` in the window of `target`, which holds it: the page whose route led the transfer here
/// lies wholly in the window, and a transfer, naturally aligned and at most 4 bytes, never crosses a page; on a page a
/// window edge splits, the tree's leaf checked the window first. Every way to a target goes through it.
#[inline]
fn access_at<'m, S>(
    target: &Target<S>,
    transfer: Transfer,
    at: &impl Fn() -> AccessInstant<'m>,
) -> Access<'m> {
    // invariant-not-enforced: page-in-window (specs/architecture/route.md): a route names a window only for a page
    // wholly inside it, so the offset lies in the window.
    let size = target.shape.size;
    // In a window of a power of two bytes at a multiple of it, the offset is the address's low bits. The compiler then
    // knows that it lies below the size, and drops the compare with the end of a callback range that ends there.
    // #[gamma::skip(cond.always_false, reason = "the subtraction gives the same offset, and only costs")]
    let offset = if size.is_power_of_two() && target.base.is_multiple_of(size) {
        transfer.addr & (size - 1)
    } else {
        transfer.addr.wrapping_sub(target.base)
    };
    Access {
        at: at(),
        offset,
        width: transfer.width,
    }
}

/// The bus of a chip of the type `C`: it leads each transfer by its address to a target of `C`'s description.
///
/// It holds the chip's state struct, which holds the models of its targets, and one region of every target's bytes.
///
/// The route is a page table of `C`'s windows, one per chip type, which every bus of `C` shares until an interceptor
/// configures a range on it ([`Interceptor`]), which gives it one of its own. A
/// transfer no window holds, or its target's refusal, is a bus fault. The region lays the targets' bytes out in
/// guest-address order, at offsets the compiler computes from the description; it never moves while the bus lives. It
/// holds nothing of the core that issues the transfers. A temporary crate interface, until the public API for building
/// machines.
pub struct Bus<C: Chip> {
    state: C::State,
    region: Box<[u8]>,
    /// The record: the addresses from the lowest to past the highest that the last access answered with a recorded
    /// [`Change`] stored, or the stores of the reactions of an access that faulted; written by each access to a target
    /// that delivers ([`read_wired`]).
    changed: Range<u64>,
    /// The latest instant the bus delivered a change at, woke a model or a master at, or was advanced to.
    now: Instant,
    /// The agenda: the slots of the chip's models and masters, the end of the core's run, and whether an operation
    /// ended it; the route; and the ranges of the chip's interceptors.
    agenda: Agenda,
}

impl<C: Chip> Bus<C> {
    /// Whether the chip has a model ([`Chip::MODELS`]) or a master ([`Chip::MASTERS`]), whose wake-ups may store. A crate
    /// interface.
    pub const WAKES: bool = !C::MODELS.is_empty() || !C::MASTERS.is_empty();

    /// Whether an access of a target may end the core's run early: the chip has a model, a master ([`Bus::WAKES`]), or a
    /// connection to a consumer with no model, the core. Where not, no leaf and no helper of a target tests for it;
    /// the blocks' code has the path all the same where the core's architecture answers registers itself
    /// ([`Translate::OWN`](crate::Translate::OWN)).
    pub const ENDS_RUNS: bool = Self::WAKES || All::<C>::TO_CORE;

    /// Whether a read may change bytes a fetch reads in a run that goes on after it: a target of `C` that backs bytes
    /// has a range with a read callback, or a connection's producer has a target with a read callback and a
    /// connection's consumer a target that backs bytes. A fetch reads only a target's bytes, and a callback of a
    /// target that backs none stores none. A read inside which a model or a master wakes may change such bytes too,
    /// but it ends the run ([`Change::ends_run`]), and the next one's check of the code finds the change; so it
    /// doesn't count here, and a chip pays nothing in its loads for a master.
    pub const READS_CHANGE: bool = {
        let (targets, wiring, models) = (C::TARGETS, All::<C>::WIRING, All::<C>::MODELS);
        let (mut reads, mut produces, mut consumes) = (false, false, false);
        let mut index = 0;
        while index < targets.len() {
            let target = &targets[index];
            let (from, to) = (wiring.from[models.places[index] as usize], index);
            let mut k = 0;
            while k < target.shape.ranges.len() {
                let read = target.shape.ranges[k].read;
                reads |= target.shape.backed > 0 && read;
                produces |= from.0 < from.1 && read;
                k += 1;
            }
            let mut c = 0;
            while c < C::CONNECTIONS.len() {
                consumes |= C::CONNECTIONS[c].consumer as usize == to && target.shape.backed > 0;
                c += 1;
            }
            index += 1;
        }
        reads || produces && consumes
    };

    /// The bus of `state`, with every target's bytes zero, in one region the bus allocates, every slot of its agenda
    /// empty and the end of the core's run the last instant, and delivers along every connection at instant 0, its now,
    /// in waves, so that each input starts with its producer's value.
    #[must_use]
    pub fn new(state: C::State) -> Self {
        let _ = All::<C>::WIRING;
        let _ = All::<C>::MODELS;
        let _ = All::<C>::COUNTS;
        let _ = All::<C>::INTERCEPTORS;
        let mut bus = Self {
            state,
            // Zeroed by the allocator, so that pages no access touches cost nothing, and no value of the region's
            // size is built on the stack.
            region: vec![0; All::<C>::LAYOUT.size].into_boxed_slice(),
            changed: 0..0,
            now: Instant::from_ps(0),
            agenda: Agenda::new(C::MODELS.len() + C::MASTERS.len(), Table::of::<C>()),
        };
        // invariant-not-enforced: one-producer-per-model (specs/architecture/signals.md): the bus takes the marks of a
        // model's outputs through one of its connections, so all of them have one producer.
        debug_assert!(
            one_producer_per_model::<C>(&mut bus.state),
            "a model has one set of outputs"
        );
        // invariant-not-enforced: one-connection-per-input (specs/architecture/signals.md): two connections into one
        // input would each give it their own line's value.
        debug_assert!(
            one_connection_per_input::<C>(&mut bus.state),
            "an input has one connection"
        );
        bus.deliver_all();
        bus
    }

    /// The state struct.
    #[must_use]
    pub const fn state(&self) -> &C::State {
        &self.state
    }

    /// The state struct, to change it without a transfer. A value set through it reaches no consumer: host code sets
    /// outputs through [`Bus::drive`].
    pub const fn state_mut(&mut self) -> &mut C::State {
        &mut self.state
    }

    /// Host code's operation on the chip at the bus's now ([`Bus::now`]), between runs: `drive` sets outputs in the
    /// state, as a model's operation does; then the bus delivers along every connection, in waves ([`Connection`]).
    pub fn drive(&mut self, drive: impl FnOnce(&mut C::State)) {
        drive(&mut self.state);
        self.deliver_all();
    }

    /// The bus's now: the latest instant it delivered a change at or was advanced to; instant 0 after [`Bus::new`].
    #[must_use]
    pub const fn now(&self) -> Instant {
        self.now
    }

    /// Moves the bus's now to `to`, the instant its core reached, where `to` is later; an earlier `to` changes nothing.
    pub fn advance(&mut self, to: Instant) {
        self.now = self.now.max(to);
    }

    /// Delivers along every connection at the bus's now; nothing where the region ends before the layout
    /// (`region-is-the-layout`).
    fn deliver_all(&mut self) {
        // A delivery at the bus's now leaves the now as it was.
        if let Some(region) = self.region.get_mut(..All::<C>::LAYOUT.size) {
            (All::<C>::DELIVER_EVERY)((&mut self.state, region, &mut self.agenda), self.now);
        }
    }

    /// The head of the agenda: the earliest slot of the chip's models and masters; `None` where every slot is empty.
    #[must_use]
    pub fn head(&self) -> Option<Instant> {
        self.agenda.head()
    }

    /// Wakes every model and every master due at or before `through`, in the order of their instants: the models due at
    /// one instant wake in the list's order, each with its slot emptied first, and then the bus delivers along the
    /// connections from all of them, in waves, at that instant, its now. The record ([`Bus::changed`]) holds every byte
    /// they stored. A wake-up at `w` sets its own slot after `w` or empties it; a debug build panics otherwise. After
    /// the models due at an instant wake the masters due at it, one after the other in the list's order, and the bus
    /// makes each one's transfers there ([`Master`]), whose stores the record holds too. Then host code goes on, so each
    /// interceptor with a range is caught up through `through` ([`Interceptor`]).
    pub fn wake(&mut self, through: Instant) {
        let mut all = Hull::EMPTY;
        let join = |stored: Range<u64>| all = all.join(Hull::over(&stored));
        self.wake_each(through, WakeUntil::Due, join);
        self.changed = all.range();
        self.settle(through);
    }

    /// [`Bus::wake`] up to where `until` ends it: the stores of each transfer and of each instant's models go to
    /// `stored`, each their own range, and the record is left empty. The instant it reached: `through`, or an earlier
    /// one that changed an input of the core. A crate interface.
    #[doc(hidden)]
    #[expect(
        clippy::inline_always,
        reason = "measured: a call here costs each turn of the core's loop about 11 host instructions, and its caller \
                  is out of the loop's line"
    )]
    #[inline(always)]
    pub fn wake_each(
        &mut self,
        through: Instant,
        until: WakeUntil,
        mut stored: impl FnMut(Range<u64>),
    ) -> Instant {
        self.changed = 0..0;
        // Nothing where the region ends before the layout (`region-is-the-layout`).
        let Some(region) = self.region.get_mut(..All::<C>::LAYOUT.size) else {
            return through;
        };
        let reach = (&mut self.state, region, &mut self.agenda);
        let (reached, _) = wakes::<C>(reach, &mut self.now, (through, until), |one| {
            stored(one.range());
        });
        reached
    }

    /// The catch-up of each interceptor with a range through `at`, the instant that the wake-ups or the core reached,
    /// before host code looks at the bus. It makes no wake-up, and keeps what was translated from the bytes that it
    /// writes. A crate interface.
    #[doc(hidden)]
    pub fn settle(&mut self, at: Instant) {
        let on = All::<C>::INTERCEPTING.into_iter();
        on.for_each(|on| (on.settle)(self.reach(), at));
    }

    /// Sets the end of the core's next run and clears the end an access reported: an operation that moves a slot
    /// before `end`, sets a range of an interceptor ([`View::intercept`]), or changes an input of the core, ends the run
    /// ([`Change::ends_run`]). At [`Bus::new`] the end is [`Instant::MAX`].
    pub fn end_run_at(&mut self, end: Instant) {
        self.agenda.end_at(end);
    }

    /// Whether an operation ended the core's run since the last [`Bus::end_run_at`] or call of this, which clears
    /// it: what a faulted access's helper reads, whose answer carries no [`Change`], and what the engine reads where an
    /// instruction whose access ended the run left.
    pub const fn take_end(&mut self) -> bool {
        core::mem::replace(&mut self.agenda.ended, false)
    }

    /// The bytes of the target whose window holds `addr`; none where no target does or it backs none.
    ///
    /// # Panics
    /// Where the region ends before the layout does: a bug of sim, since the bus allocates it at the layout's size
    /// (`region-is-the-layout`).
    #[must_use]
    pub fn view(&self, addr: u32) -> Option<&[u8]> {
        let bytes = self.bytes(addr)?;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: region-is-the-layout (specs/architecture/memory.md): a target's bytes \
                      lie in the region, which the bus allocates at the layout's size"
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
        let bytes = self.bytes(addr)?;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: region-is-the-layout (specs/architecture/memory.md): as in Bus::view"
        )]
        let bytes = self
            .region
            .get_mut(bytes)
            .expect("the bus's region is the layout's size");
        Some(bytes).filter(|bytes| !bytes.is_empty())
    }

    /// The place in the region of the bytes of the target whose window holds `addr`, its layout's; none where no window
    /// holds it.
    fn bytes(&self, addr: u32) -> Option<Range<usize>> {
        table::find::<C, _>(self.route(addr), BytesLeaf::<C>(addr, PhantomData))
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
    /// stored; what the core tests against its translated code where the change is recorded. A record holds the bytes
    /// that the reactions of an access stored in other targets as well, also of an access that faults.
    #[must_use]
    pub const fn changed(&self) -> &Range<u64> {
        &self.changed
    }

    /// Whether the chip lists an interceptor: the translator's limits then follow the ranges. A crate interface.
    #[doc(hidden)]
    pub const INTERCEPTS: bool = All::<C>::INTERCEPTS;

    /// The number of sets and releases of a range so far, by which a translator sees that its limits are older than the
    /// ranges; no part of `==`. A crate interface.
    #[doc(hidden)]
    #[must_use]
    pub const fn range_changes(&self) -> u64 {
        self.agenda.ranges.changes()
    }

    /// Whether a range is set whose reads call since the last [`Bus::take_outputs`]: code translated from it is to be
    /// discarded before the next run. A crate interface.
    #[doc(hidden)]
    #[inline]
    #[must_use]
    pub const fn has_outputs(&self) -> bool {
        !self.agenda.outputs.is_empty()
    }

    /// Since the last call: the hull of the ranges set whose reads call, and that of the bytes that the catch-ups stored.
    /// A crate interface.
    #[doc(hidden)]
    pub fn take_outputs(&mut self) -> [Range<u64>; 2] {
        [&mut self.agenda.outputs, &mut self.agenda.late]
            .map(|hull| core::mem::replace(hull, Hull::EMPTY).range())
    }

    /// Whether an interceptor has a range. A crate interface.
    #[doc(hidden)]
    #[must_use]
    pub const fn has_ranges(&self) -> bool {
        self.agenda.ranges.stand()
    }

    /// The bytes from `base` on, of the `len` of a memory, below the lowest range that an interceptor configured there for
    /// writes, where `write`, else for reads: all where none touches the memory. A crate interface.
    #[doc(hidden)]
    #[must_use]
    pub fn free(&self, (base, len): (u32, u32), write: bool) -> u32 {
        self.agenda.ranges.free((base, len), write)
    }

    /// What a catch-up reaches.
    fn reach(&mut self) -> Reach<'_, C::State> {
        (&mut self.state, &mut self.region, &mut self.agenda)
    }

    /// The parts a leaf reaches. The record is as the last operation left it: an access to a target that delivers
    /// empties it first ([`read_wired`]), and every other records only its own change, and the wake-ups' stores of an
    /// access of a watched target, which records them itself.
    fn parts(&mut self) -> Parts<'_, C::State> {
        Parts {
            state: &mut self.state,
            region: &mut self.region,
            changed: &mut self.changed,
            now: &mut self.now,
            agenda: &mut self.agenda,
        }
    }

    /// The value of `transfer`, zero-extended, read at the instant `at` gives, an access's or an [`Instant`], in the
    /// bus's byte lanes: the byte at offset `k` of the transfer is the value's bits 8k to 8k + 7; what its target
    /// answers above its width is dropped. With it, `Some` where a read callback changed its target's bytes, the
    /// [`Change`] saying which; host code ignores it.
    ///
    /// The page table of `C`'s windows leads the transfer to its target, whose window and functions are constants the
    /// compiler builds in. After a callback, before its answer, the bus delivers along each connection from its target
    /// at the access's instant, in waves ([`Connection`]); where a reaction stored bytes, the answer is a recorded
    /// [`Change`] whose record holds them.
    ///
    /// # Errors
    /// A [`BusFault`] where no window holds the transfer or its target answers one.
    #[inline]
    pub fn read<'m, M: Into<AccessInstant<'m>>>(
        &mut self,
        transfer: Transfer,
        at: impl Fn() -> M,
    ) -> Result<(u32, Option<Change>), BusFault> {
        let route = self.route(transfer.addr);
        // #[gamma::skip(logical.and_remove_left, reason = "a constant that leaves the test out on a chip that lists no interceptor, which marks no page")]
        if All::<C>::INTERCEPTS
            && route >= ROUTES
            && let Some(on) = All::<C>::INTERCEPTING
        {
            (on.first)(self.reach(), (transfer, false), at().into().into());
        }
        let leaf = ReadLeaf::<C, _> {
            parts: self.parts(),
            transfer,
            at: || at().into(),
        };
        table::find::<C, _>(route, leaf)
    }

    /// Writes the low bytes of `value`, of `transfer`'s width, at the instant `at`, in the bus's byte lanes: the byte at
    /// offset `k` of the transfer is the value's bits 8k to 8k + 7; its target sees nothing above them.
    ///
    /// The page table leads the transfer as for [`Bus::read`]. The answer is `Some` where the write changed bytes, its
    /// [`Change`] saying which: the transfer's, or a record the bus holds, [`Bus::changed`]; `None` where it stored
    /// nothing: what the core tests against the code it translated from that target. After a callback, before its
    /// answer, the bus delivers along each connection from its target at the access's instant, in waves
    /// ([`Connection`]); where a reaction stored bytes, the answer is a recorded [`Change`] whose record holds them.
    ///
    /// # Errors
    /// As [`Bus::read`]'s.
    #[inline]
    pub fn write<'m, M: Into<AccessInstant<'m>>>(
        &mut self,
        transfer: Transfer,
        value: u32,
        at: impl Fn() -> M,
    ) -> Result<Option<Change>, BusFault> {
        let route = self.route(transfer.addr);
        // #[gamma::skip(logical.and_remove_left, reason = "a constant that leaves the test out on a chip that lists no interceptor, which marks no page")]
        if All::<C>::INTERCEPTS
            && route >= ROUTES
            && let Some(on) = All::<C>::INTERCEPTING
        {
            (on.first)(self.reach(), (transfer, true), at().into().into());
        }
        let leaf = WriteLeaf::<C, _> {
            parts: self.parts(),
            transfer,
            bits: value & mask(transfer.width),
            at: || at().into(),
        };
        table::find::<C, _>(route, leaf)
    }

    /// The read that an engine's helper makes before [`Bus::read`]: finished here, in the caller's line,
    /// where nothing is left to do after the target's callback. A crate interface.
    ///
    /// Where something is left, it answers [`General`], and what the caller does next depends on it: at
    /// [`General::Whole`] no transfer was made, and it makes the access by [`Bus::read`]; at [`General::Delivery`]
    /// the transfer is made, its callback ran, and the caller goes on by [`Bus::deliver_quick`]. A second
    /// [`Bus::read`] there would make the transfer twice. Both ways lie out of the helper's line, so that it keeps no
    /// frame for them (specs/architecture/route.md, "The frameless helper").
    ///
    /// # Errors
    /// [`General`], as above; inside `Ok`, [`Bus::read`]'s.
    ///
    /// ```
    /// use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Model, Shape, Target, Transfer, View, Width};
    /// use sim::time::{Instant, SimDuration};
    ///
    /// /// A word whose write of a value other than 0 wakes its model `value` picoseconds later.
    /// #[derive(Clone, Debug, PartialEq)]
    /// struct Alarm;
    ///
    /// impl MemoryView for Alarm {
    ///     const SIZE: u32 = 4;
    ///     const BACKED: u32 = 4;
    ///     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: true, write: true }];
    ///
    ///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
    ///         Ok(7)
    ///     }
    ///
    ///     fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
    ///         if value != 0 {
    ///             view.wake_at(Some(access.instant() + SimDuration::from_ps(u64::from(value))));
    ///         }
    ///         Ok(())
    ///     }
    /// }
    ///
    /// /// The alarm at 0x100, with a model, and a plain one at 0x200, with none.
    /// struct Board;
    ///
    /// impl Chip for Board {
    ///     type State = Alarm;
    ///     const TARGETS: &'static [Target<Alarm>] = &[
    ///         Target { base: 0x100, shape: Shape::of::<Alarm>(), read: sim::memory::read, write: sim::memory::write },
    ///         Target { base: 0x200, shape: Shape::of::<Alarm>(), read: sim::memory::read, write: sim::memory::write },
    ///     ];
    ///     const MODELS: &'static [Model<Alarm>] = &[Model::at(&[0x100], |_, _, _| {})];
    /// }
    ///
    /// let mut bus = Bus::<Board>::new(Alarm);
    /// let (word, ps) = (|addr| Transfer::new(addr, Width::W32).ok_or("aligned"), Instant::from_ps);
    /// // The plain target answers in the caller's line; the one with a model takes the general path, where it answers.
    /// assert_eq!(bus.read_quick(word(0x200)?, || ps(10)), Ok(Ok((7, None))));
    /// assert!(bus.read_quick(word(0x100)?, || ps(10)).is_err());
    /// assert_eq!(bus.read(word(0x100)?, || ps(10)), Ok((7, None)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[doc(hidden)]
    #[inline]
    pub fn read_quick<'m, M: Into<AccessInstant<'m>>>(
        &mut self,
        transfer: Transfer,
        at: impl Fn() -> M,
    ) -> Result<Result<(u32, Option<Change>), BusFault>, General> {
        let route = self.route(transfer.addr);
        if route >= ROUTES {
            return Err(General::Whole);
        }
        let leaf = ReadLeaf::<C, _> {
            parts: self.parts(),
            transfer,
            at: || at().into(),
        };
        table::find::<C, _>(route, QuickRead::<C, _, false>(leaf))
    }

    /// The write that an engine's helper makes before [`Bus::write`], as [`Bus::read_quick`]: at [`General::Whole`]
    /// the caller makes the access by [`Bus::write`], and at [`General::Delivery`], where the transfer is made, it
    /// goes on by [`Bus::deliver_quick`]. A crate interface.
    ///
    /// # Errors
    /// As [`Bus::read_quick`]'s.
    ///
    /// ```
    /// use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Model, Shape, Target, Transfer, View, Width};
    /// use sim::time::{Instant, SimDuration};
    ///
    /// /// A word whose write of a value other than 0 wakes its model `value` picoseconds later.
    /// #[derive(Clone, Debug, PartialEq)]
    /// struct Alarm;
    ///
    /// impl MemoryView for Alarm {
    ///     const SIZE: u32 = 4;
    ///     const BACKED: u32 = 4;
    ///     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: true, write: true }];
    ///
    ///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
    ///         Ok(7)
    ///     }
    ///
    ///     fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
    ///         if value != 0 {
    ///             view.wake_at(Some(access.instant() + SimDuration::from_ps(u64::from(value))));
    ///         }
    ///         Ok(())
    ///     }
    /// }
    ///
    /// /// The alarm at 0x100, with a model, and a plain one at 0x200, with none.
    /// struct Board;
    ///
    /// impl Chip for Board {
    ///     type State = Alarm;
    ///     const TARGETS: &'static [Target<Alarm>] = &[
    ///         Target { base: 0x100, shape: Shape::of::<Alarm>(), read: sim::memory::read, write: sim::memory::write },
    ///         Target { base: 0x200, shape: Shape::of::<Alarm>(), read: sim::memory::read, write: sim::memory::write },
    ///     ];
    ///     const MODELS: &'static [Model<Alarm>] = &[Model::at(&[0x100], |_, _, _| {})];
    /// }
    ///
    /// let mut bus = Bus::<Board>::new(Alarm);
    /// let (word, ps) = (|addr| Transfer::new(addr, Width::W32).ok_or("aligned"), Instant::from_ps);
    /// // The plain target answers in the caller's line; the one with a model takes the general path, where it answers.
    /// assert_eq!(bus.write_quick(word(0x200)?, 0, || ps(10)), Ok(Ok(None)));
    /// assert!(bus.write_quick(word(0x100)?, 5, || ps(10)).is_err());
    /// assert_eq!(bus.head(), None);
    /// // Its slot set before the run's end, the answer ends the run.
    /// assert!(bus.write(word(0x100)?, 5, || ps(10))?.is_some_and(|change| change.ends_run()));
    /// assert_eq!(bus.head(), Some(ps(15)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[doc(hidden)]
    #[inline]
    pub fn write_quick<'m, M: Into<AccessInstant<'m>>>(
        &mut self,
        transfer: Transfer,
        value: u32,
        at: impl Fn() -> M,
    ) -> Result<Result<Option<Change>, BusFault>, General> {
        let route = self.route(transfer.addr);
        if route >= ROUTES {
            return Err(General::Whole);
        }
        let leaf = WriteLeaf::<C, _> {
            parts: self.parts(),
            transfer,
            bits: value & mask(transfer.width),
            at: || at().into(),
        };
        table::find::<C, _>(route, QuickWrite(leaf))
    }

    /// The page table that the bus routes by: the chip type's, or from its first range of an interceptor on one of its own,
    /// which the bus frees and whose marks each set and each release of a range writes. The engine's helpers read it by
    /// [`route_in`] and reach their target by the route, through a table of functions. A crate interface.
    #[doc(hidden)]
    #[inline]
    #[must_use]
    pub fn routes(&self) -> &Routes {
        self.agenda.table.routes()
    }

    /// The route of `addr` in the bus's page table ([`route_in`]).
    #[inline]
    fn route(&self, addr: u32) -> usize {
        All::<C>::route(&self.agenda.table, addr)
    }

    /// Whether the target `I` answers a read by a second function where its listed count isn't one to one with the
    /// core's clock: `BY_CALL` of [`Bus::read_quick_at`]. A crate interface.
    #[doc(hidden)]
    #[must_use]
    pub const fn reads_by_call<const I: usize>() -> bool {
        Leaf::<C, I>::QUICK_WATCHED && Leaf::<C, I>::COUNT.is_some()
    }

    /// [`Bus::read_quick`] at the target `I` of `C`'s description, whose window holds the transfer's page: its leaf, with
    /// no route. Where `BY_CALL`, a watched target's listed count answers at any ratio, once it has its constants for
    /// this stretch of the core's clock: its callback asks the count by a call, which gives the caller a frame. A crate
    /// interface.
    ///
    /// # Errors
    /// As [`Bus::read_quick`]'s.
    #[doc(hidden)]
    #[inline]
    pub fn read_quick_at<'m, const I: usize, const BY_CALL: bool, M: Into<AccessInstant<'m>>>(
        &mut self,
        transfer: Transfer,
        at: impl Fn() -> M,
    ) -> Result<Result<(u32, Option<Change>), BusFault>, General> {
        let leaf = ReadLeaf::<C, _> {
            parts: self.parts(),
            transfer,
            at: || at().into(),
        };
        table::Visit::<C>::leaf::<I>(QuickRead::<C, _, BY_CALL>(leaf))
    }

    /// [`Bus::write_quick`] at the target `I`, as [`Bus::read_quick_at`]. A crate interface.
    ///
    /// # Errors
    /// As [`Bus::read_quick`]'s.
    #[doc(hidden)]
    #[inline]
    pub fn write_quick_at<'m, const I: usize, M: Into<AccessInstant<'m>>>(
        &mut self,
        transfer: Transfer,
        value: u32,
        at: impl Fn() -> M,
    ) -> Result<Result<Option<Change>, BusFault>, General> {
        let leaf = WriteLeaf::<C, _> {
            parts: self.parts(),
            transfer,
            bits: value & mask(transfer.width),
            at: || at().into(),
        };
        table::Visit::<C>::leaf::<I>(QuickWrite(leaf))
    }

    /// The rest of a quick access of `width` at `addr` that answered [`General::Delivery`], which made the transfer:
    /// the delivery along its target's connections and the end of the run, at the instant `at` of the access, and the
    /// access's answer, a write's value 0. A crate interface.
    ///
    /// # Errors
    /// The [`BusFault`] with which the access's callback refused it; its changes are delivered all the same.
    #[doc(hidden)]
    pub fn deliver_quick<'m, M: Into<AccessInstant<'m>>>(
        &mut self,
        (addr, width, answer): (u32, Width, Undelivered),
        at: impl Fn() -> M,
    ) -> Result<(u32, Option<Change>), BusFault> {
        let route = self.route(addr);
        let leaf = DeliverLeaf::<C, _> {
            parts: self.parts(),
            transfer: Transfer { addr, width },
            answer,
            at: || at().into(),
        };
        table::find::<C, _>(route, leaf)
    }

    /// The answer of an access whose route is 0, which no window holds: a bus fault, the record emptied on a chip with
    /// connections, as [`Bus::read`]'s. A crate interface.
    #[doc(hidden)]
    #[inline]
    pub fn unrouted(&mut self) -> BusFault {
        unrouted(&mut self.changed, !C::CONNECTIONS.is_empty());
        BusFault(())
    }

    /// The value of `width` at `addr` as a fetch reads it, zero-extended, in the bus's byte lanes: the bytes of the
    /// target whose window holds it, with no instant, and no code of a model run. A translator reads code through it, and
    /// host code reads a chip's bytes.
    ///
    /// # Errors
    /// A [`BusFault`] where no window holds the value, it lies in a range with a read callback, or the target's bytes
    /// end before it does.
    pub fn fetch(&self, addr: u32, width: Width) -> Result<u32, BusFault> {
        self.fetch_held(addr, width).map(|(word, _)| word)
    }

    /// [`Bus::fetch`]'s value, and the target whose window holds it, from one lookup.
    fn fetch_held(&self, addr: u32, width: Width) -> Result<(u32, TargetId), BusFault> {
        let leaf = FetchLeaf::<C> {
            region: &self.region,
            addr,
            width,
            chip: PhantomData,
        };
        table::find::<C, _>(self.route(addr), leaf)
    }
}

impl<C: Chip> sealed::Sealed for Bus<C> {}

/// The bus's fetch, without the chip's type.
impl<C: Chip> Code for Bus<C> {
    fn fetch(&self, addr: u32, width: Width) -> Result<u32, BusFault> {
        Self::fetch(self, addr, width)
    }

    fn fetch_held(&self, addr: u32, width: Width) -> Result<(u32, TargetId), BusFault> {
        Self::fetch_held(self, addr, width)
    }

    fn meets_output(&self, addr: u32, width: Width) -> bool {
        let start = u64::from(addr);
        self.agenda.ranges.touch(AddressRange {
            start,
            end: start + u64::from(width.bytes()),
            read: true,
            write: false,
        })
    }

    fn take_end(&mut self) -> bool {
        Self::take_end(self)
    }
}

/// A clone with a state and a region of its own.
impl<C: Chip> Clone for Bus<C> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
            region: self.region.clone(),
            changed: self.changed.clone(),
            now: self.now,
            agenda: self.agenda.clone(),
        }
    }
}

/// Equal states, equal bytes, equal nows, which decide the instant of the next drive, equal slots of the agenda, and
/// equal ranges of the interceptors; the windows are the type's, and the marks follow from the ranges. The end of the
/// core's run and its flag are not compared: they are run state, not chip state, which the next run sets
/// ([`Bus::end_run_at`]), so that runs split anywhere leave equal buses.
impl<C: Chip> PartialEq for Bus<C> {
    fn eq(&self, other: &Self) -> bool {
        self.state == other.state
            && self.region == other.region
            && self.now == other.now
            && self.agenda.slots_eq(&other.agenda)
            && self.agenda.ranges == other.agenda.ranges
    }
}

/// The state, the region's length, the last record, the now, and the agenda; the page table, the type's, left out.
impl<C: Chip> Debug for Bus<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Bus")
            .field("state", &self.state)
            .field("region", &self.region.len())
            .field("changed", &self.changed)
            .field("now", &self.now)
            .field("agenda", &self.agenda)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Access, Bus, BusFault, CallbackRange, Chip, MapAccess, MemoryView, ModelId, Shape, Target,
        Transfer, View, Width,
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

    /// A producer of no bytes whose write sets its line; a consumer of bytes whose reaction stores its word.
    #[derive(Clone, Debug, PartialEq)]
    struct Pair {
        line: crate::signal::Outputs<crate::signal::Digital, 1>,
        input: crate::signal::Input<crate::signal::Digital>,
        /// The calls of the line's input accessor: the bus's commit, and the reaction's read of the change, one each.
        calls: u32,
    }

    /// The outputs of the pair's producer: its line.
    struct FromPair;

    impl super::Producer<PairChip> for FromPair {
        type Outputs = crate::signal::Outputs<crate::signal::Digital, 1>;
        const MODEL: Option<ModelId> = Some(ModelId::Target(0x100));
        const OUTPUTS: fn(&mut Pair) -> &mut Self::Outputs = |p| &mut p.line;
    }

    /// The pair's line, from 0x100 to 0x200.
    struct PairLine;

    impl super::Consumer<PairChip> for PairLine {
        type Value = crate::signal::Digital;
        const MODEL: Option<ModelId> = Some(ModelId::Target(0x200));
        const INPUT: fn(&mut Pair) -> &mut crate::signal::Input<crate::signal::Digital> = |p| {
            p.calls += 1;
            &mut p.input
        };
        const REACTION: fn(
            &mut Pair,
            &mut View<'_>,
            crate::signal::Change<crate::signal::Digital>,
        ) = |_, view, _| {
            let _ = view.store(0, Width::W32, 1);
        };
    }

    /// A chip of the producer at 0x100, four bytes of no backing, and the consumer at 0x200, a [`Word`].
    struct PairChip;

    impl Chip for PairChip {
        type State = Pair;
        const TARGETS: &'static [Target<Pair>] = &[
            Target {
                base: 0x100,
                shape: Shape::of::<Quiet>(),
                read: |_, view, access| super::read(&mut Quiet, view, access),
                write: |p: &mut Pair, _, _, value| {
                    p.line.set(0, crate::signal::Level::from(value != 0).into());
                    Ok(())
                },
            },
            Target {
                base: 0x200,
                shape: Shape::of::<Word>(),
                read: |_, view, access| super::read(&mut Word, view, access),
                write: |_, view, access, value| super::write(&mut Word, view, access, value),
            },
        ];
        const CONNECTIONS: &'static [super::Connection<Self>] =
            &[super::Connection::of::<FromPair, 0, PairLine>()];
    }

    /// A fault at a gap empties the record on a chip with connections ([`Bus::unrouted`]), and an access to the plain
    /// consumer keeps it: a write that delivers and stores records the consumer's word; a later write and read past
    /// the producer's window, in a gap, fault and leave the record empty.
    #[test]
    fn a_fault_at_a_gap_empties_the_record_and_a_plain_access_keeps_it() {
        let new = || Pair {
            line: crate::signal::Outputs::new([crate::signal::Digital::LOW]),
            input: crate::signal::Input::new(crate::signal::Digital::LOW),
            calls: 0,
        };
        let mut bus = Bus::<PairChip>::new(new());
        let recorded = |bus: &mut Bus<PairChip>| {
            assert!(bus.write(word(0x100), 1, at).is_ok_and(|c| c.is_some()));
            assert_eq!(*bus.changed(), 0x200..0x204);
            let _ = bus.write(word(0x100), 0, at);
        };
        recorded(&mut bus);
        let _ = bus.write(word(0x100), 1, at);
        assert_eq!(*bus.changed(), 0x200..0x204);
        assert_eq!(bus.read(word(0x200), at), Ok((1, None)));
        assert_eq!(*bus.changed(), 0x200..0x204);
        assert_eq!(bus.write(word(0x104), 1, at), Err(BusFault::new()));
        assert_eq!(*bus.changed(), 0..0);
        let _ = bus.write(word(0x100), 0, at);
        let _ = bus.write(word(0x100), 1, at);
        assert_eq!(bus.read(word(0x104), at), Err(BusFault::new()));
        assert_eq!(*bus.changed(), 0..0);
        assert_eq!(bus.read(word(0x100), at), Err(BusFault::new()));
        assert!(bus.write(word(0x200), 2, at).is_ok());
    }

    /// The pair chip at reset, the line low.
    fn pair() -> Bus<PairChip> {
        Bus::<PairChip>::new(Pair {
            line: crate::signal::Outputs::new([crate::signal::Digital::LOW]),
            input: crate::signal::Input::new(crate::signal::Digital::LOW),
            calls: 0,
        })
    }

    /// A producer's callback that sets no output delivers nothing, counted from outside by the calls of the line's
    /// input accessor: none on a read of the producer, whose callback refuses and sets nothing; on a write that sets
    /// the line, the commit and the reaction's read of the change.
    #[test]
    fn a_callback_that_sets_no_output_delivers_nothing() {
        let mut bus = pair();
        let calls = |bus: &Bus<PairChip>| bus.state().calls;
        let start = calls(&bus);
        assert_eq!(bus.read(word(0x100), at), Err(BusFault::new()));
        assert_eq!(calls(&bus), start);
        assert!(bus.write(word(0x100), 1, at).is_ok_and(|c| c.is_some()));
        assert_eq!(calls(&bus), start + 2);
        assert_eq!(bus.read(word(0x100), at), Err(BusFault::new()));
        assert_eq!(calls(&bus), start + 2);
    }

    /// A callback that sets the value the line holds delivers, but its commit changes no input: no reaction runs, and
    /// the answer records nothing.
    #[test]
    fn a_set_output_that_holds_its_value_reaches_no_reaction() {
        let mut bus = pair();
        assert!(bus.write(word(0x100), 1, at).is_ok_and(|c| c.is_some()));
        let start = bus.state().calls;
        let _ = bus.view_mut(0x200).map(|bytes| bytes[0] = 0);
        assert_eq!(bus.write(word(0x100), 1, at), Ok(None));
        assert_eq!(bus.state().calls, start + 1);
        assert_eq!(bus.fetch(0x200, Width::W32), Ok(0));
    }

    /// A chip of 135 connections, more than two words of a wave: the producer A's 65 into the consumer C, B's 65 into
    /// C, and C's 5 into D; C's reaction to its first input of each wave turns its line over, a second wave; D has a
    /// line no connection takes.
    #[derive(Clone, Debug, PartialEq)]
    struct Many {
        lines: [crate::signal::Outputs<crate::signal::Digital, 1>; 4],
        inputs: [crate::signal::Input<crate::signal::Digital>; 135],
        reactions: [u32; 135],
    }

    /// The connection `K` of [`ManyChip`].
    struct Fan<const K: usize>;

    impl<const K: usize> super::Consumer<ManyChip> for Fan<K> {
        type Value = crate::signal::Digital;
        const MODEL: Option<ModelId> = Some(ModelId::Target(if K < 130 { 0x300 } else { 0x400 }));
        const INPUT: fn(&mut Many) -> &mut crate::signal::Input<crate::signal::Digital> =
            |m| &mut m.inputs[K];
        const REACTION: fn(
            &mut Many,
            &mut View<'_>,
            crate::signal::Change<crate::signal::Digital>,
        ) = |m, _, _| {
            m.reactions[K] += 1;
            let high = m.lines[2].values()[0] == crate::signal::Digital::HIGH;
            let level = crate::signal::Level::from(high != (K == 0 || K == 65));
            m.lines[2].set(0, level.into());
        };
    }

    impl<const K: usize> super::Producer<ManyChip> for Fan<K> {
        type Outputs = crate::signal::Outputs<crate::signal::Digital, 1>;
        const MODEL: Option<ModelId> = Some(ModelId::Target(Self::BASES[Self::PRODUCER]));
        const OUTPUTS: fn(&mut Many) -> &mut Self::Outputs = |m| &mut m.lines[Self::PRODUCER];
    }

    impl<const K: usize> Fan<K> {
        /// The producers' bases: A, B, and C.
        const BASES: [u32; 3] = [0x100, 0x200, 0x300];
        /// The producer: A for the first 65, B for the next 65, C for the last 5.
        const PRODUCER: usize = if K < 65 {
            0
        } else if K < 130 {
            1
        } else {
            2
        };
    }

    /// The target of A, B, C, or D (`N` 0 to 3) of [`ManyChip`], whose write sets its line. A constant, which only
    /// the compiler evaluates.
    struct ManyTarget<const N: usize>;

    impl<const N: usize> ManyTarget<N> {
        const TARGET: Target<Many> = Target {
            base: [0x100, 0x200, 0x300, 0x400][N],
            shape: Shape::of::<Quiet>(),
            read: |_, view, access| super::read(&mut Quiet, view, access),
            write: |m: &mut Many, _, _, value| {
                m.lines[N].set(0, crate::signal::Level::from(value != 0).into());
                Ok(())
            },
        };
    }

    /// The chip of [`Many`].
    struct ManyChip;

    impl Chip for ManyChip {
        type State = Many;
        const TARGETS: &'static [Target<Many>] = &[
            ManyTarget::<0>::TARGET,
            ManyTarget::<1>::TARGET,
            ManyTarget::<2>::TARGET,
            ManyTarget::<3>::TARGET,
        ];
        const CONNECTIONS: &'static [super::Connection<Self>] = &[
            super::Connection::of::<Fan<0>, 0, Fan<0>>(),
            super::Connection::of::<Fan<1>, 0, Fan<1>>(),
            super::Connection::of::<Fan<2>, 0, Fan<2>>(),
            super::Connection::of::<Fan<3>, 0, Fan<3>>(),
            super::Connection::of::<Fan<4>, 0, Fan<4>>(),
            super::Connection::of::<Fan<5>, 0, Fan<5>>(),
            super::Connection::of::<Fan<6>, 0, Fan<6>>(),
            super::Connection::of::<Fan<7>, 0, Fan<7>>(),
            super::Connection::of::<Fan<8>, 0, Fan<8>>(),
            super::Connection::of::<Fan<9>, 0, Fan<9>>(),
            super::Connection::of::<Fan<10>, 0, Fan<10>>(),
            super::Connection::of::<Fan<11>, 0, Fan<11>>(),
            super::Connection::of::<Fan<12>, 0, Fan<12>>(),
            super::Connection::of::<Fan<13>, 0, Fan<13>>(),
            super::Connection::of::<Fan<14>, 0, Fan<14>>(),
            super::Connection::of::<Fan<15>, 0, Fan<15>>(),
            super::Connection::of::<Fan<16>, 0, Fan<16>>(),
            super::Connection::of::<Fan<17>, 0, Fan<17>>(),
            super::Connection::of::<Fan<18>, 0, Fan<18>>(),
            super::Connection::of::<Fan<19>, 0, Fan<19>>(),
            super::Connection::of::<Fan<20>, 0, Fan<20>>(),
            super::Connection::of::<Fan<21>, 0, Fan<21>>(),
            super::Connection::of::<Fan<22>, 0, Fan<22>>(),
            super::Connection::of::<Fan<23>, 0, Fan<23>>(),
            super::Connection::of::<Fan<24>, 0, Fan<24>>(),
            super::Connection::of::<Fan<25>, 0, Fan<25>>(),
            super::Connection::of::<Fan<26>, 0, Fan<26>>(),
            super::Connection::of::<Fan<27>, 0, Fan<27>>(),
            super::Connection::of::<Fan<28>, 0, Fan<28>>(),
            super::Connection::of::<Fan<29>, 0, Fan<29>>(),
            super::Connection::of::<Fan<30>, 0, Fan<30>>(),
            super::Connection::of::<Fan<31>, 0, Fan<31>>(),
            super::Connection::of::<Fan<32>, 0, Fan<32>>(),
            super::Connection::of::<Fan<33>, 0, Fan<33>>(),
            super::Connection::of::<Fan<34>, 0, Fan<34>>(),
            super::Connection::of::<Fan<35>, 0, Fan<35>>(),
            super::Connection::of::<Fan<36>, 0, Fan<36>>(),
            super::Connection::of::<Fan<37>, 0, Fan<37>>(),
            super::Connection::of::<Fan<38>, 0, Fan<38>>(),
            super::Connection::of::<Fan<39>, 0, Fan<39>>(),
            super::Connection::of::<Fan<40>, 0, Fan<40>>(),
            super::Connection::of::<Fan<41>, 0, Fan<41>>(),
            super::Connection::of::<Fan<42>, 0, Fan<42>>(),
            super::Connection::of::<Fan<43>, 0, Fan<43>>(),
            super::Connection::of::<Fan<44>, 0, Fan<44>>(),
            super::Connection::of::<Fan<45>, 0, Fan<45>>(),
            super::Connection::of::<Fan<46>, 0, Fan<46>>(),
            super::Connection::of::<Fan<47>, 0, Fan<47>>(),
            super::Connection::of::<Fan<48>, 0, Fan<48>>(),
            super::Connection::of::<Fan<49>, 0, Fan<49>>(),
            super::Connection::of::<Fan<50>, 0, Fan<50>>(),
            super::Connection::of::<Fan<51>, 0, Fan<51>>(),
            super::Connection::of::<Fan<52>, 0, Fan<52>>(),
            super::Connection::of::<Fan<53>, 0, Fan<53>>(),
            super::Connection::of::<Fan<54>, 0, Fan<54>>(),
            super::Connection::of::<Fan<55>, 0, Fan<55>>(),
            super::Connection::of::<Fan<56>, 0, Fan<56>>(),
            super::Connection::of::<Fan<57>, 0, Fan<57>>(),
            super::Connection::of::<Fan<58>, 0, Fan<58>>(),
            super::Connection::of::<Fan<59>, 0, Fan<59>>(),
            super::Connection::of::<Fan<60>, 0, Fan<60>>(),
            super::Connection::of::<Fan<61>, 0, Fan<61>>(),
            super::Connection::of::<Fan<62>, 0, Fan<62>>(),
            super::Connection::of::<Fan<63>, 0, Fan<63>>(),
            super::Connection::of::<Fan<64>, 0, Fan<64>>(),
            super::Connection::of::<Fan<65>, 0, Fan<65>>(),
            super::Connection::of::<Fan<66>, 0, Fan<66>>(),
            super::Connection::of::<Fan<67>, 0, Fan<67>>(),
            super::Connection::of::<Fan<68>, 0, Fan<68>>(),
            super::Connection::of::<Fan<69>, 0, Fan<69>>(),
            super::Connection::of::<Fan<70>, 0, Fan<70>>(),
            super::Connection::of::<Fan<71>, 0, Fan<71>>(),
            super::Connection::of::<Fan<72>, 0, Fan<72>>(),
            super::Connection::of::<Fan<73>, 0, Fan<73>>(),
            super::Connection::of::<Fan<74>, 0, Fan<74>>(),
            super::Connection::of::<Fan<75>, 0, Fan<75>>(),
            super::Connection::of::<Fan<76>, 0, Fan<76>>(),
            super::Connection::of::<Fan<77>, 0, Fan<77>>(),
            super::Connection::of::<Fan<78>, 0, Fan<78>>(),
            super::Connection::of::<Fan<79>, 0, Fan<79>>(),
            super::Connection::of::<Fan<80>, 0, Fan<80>>(),
            super::Connection::of::<Fan<81>, 0, Fan<81>>(),
            super::Connection::of::<Fan<82>, 0, Fan<82>>(),
            super::Connection::of::<Fan<83>, 0, Fan<83>>(),
            super::Connection::of::<Fan<84>, 0, Fan<84>>(),
            super::Connection::of::<Fan<85>, 0, Fan<85>>(),
            super::Connection::of::<Fan<86>, 0, Fan<86>>(),
            super::Connection::of::<Fan<87>, 0, Fan<87>>(),
            super::Connection::of::<Fan<88>, 0, Fan<88>>(),
            super::Connection::of::<Fan<89>, 0, Fan<89>>(),
            super::Connection::of::<Fan<90>, 0, Fan<90>>(),
            super::Connection::of::<Fan<91>, 0, Fan<91>>(),
            super::Connection::of::<Fan<92>, 0, Fan<92>>(),
            super::Connection::of::<Fan<93>, 0, Fan<93>>(),
            super::Connection::of::<Fan<94>, 0, Fan<94>>(),
            super::Connection::of::<Fan<95>, 0, Fan<95>>(),
            super::Connection::of::<Fan<96>, 0, Fan<96>>(),
            super::Connection::of::<Fan<97>, 0, Fan<97>>(),
            super::Connection::of::<Fan<98>, 0, Fan<98>>(),
            super::Connection::of::<Fan<99>, 0, Fan<99>>(),
            super::Connection::of::<Fan<100>, 0, Fan<100>>(),
            super::Connection::of::<Fan<101>, 0, Fan<101>>(),
            super::Connection::of::<Fan<102>, 0, Fan<102>>(),
            super::Connection::of::<Fan<103>, 0, Fan<103>>(),
            super::Connection::of::<Fan<104>, 0, Fan<104>>(),
            super::Connection::of::<Fan<105>, 0, Fan<105>>(),
            super::Connection::of::<Fan<106>, 0, Fan<106>>(),
            super::Connection::of::<Fan<107>, 0, Fan<107>>(),
            super::Connection::of::<Fan<108>, 0, Fan<108>>(),
            super::Connection::of::<Fan<109>, 0, Fan<109>>(),
            super::Connection::of::<Fan<110>, 0, Fan<110>>(),
            super::Connection::of::<Fan<111>, 0, Fan<111>>(),
            super::Connection::of::<Fan<112>, 0, Fan<112>>(),
            super::Connection::of::<Fan<113>, 0, Fan<113>>(),
            super::Connection::of::<Fan<114>, 0, Fan<114>>(),
            super::Connection::of::<Fan<115>, 0, Fan<115>>(),
            super::Connection::of::<Fan<116>, 0, Fan<116>>(),
            super::Connection::of::<Fan<117>, 0, Fan<117>>(),
            super::Connection::of::<Fan<118>, 0, Fan<118>>(),
            super::Connection::of::<Fan<119>, 0, Fan<119>>(),
            super::Connection::of::<Fan<120>, 0, Fan<120>>(),
            super::Connection::of::<Fan<121>, 0, Fan<121>>(),
            super::Connection::of::<Fan<122>, 0, Fan<122>>(),
            super::Connection::of::<Fan<123>, 0, Fan<123>>(),
            super::Connection::of::<Fan<124>, 0, Fan<124>>(),
            super::Connection::of::<Fan<125>, 0, Fan<125>>(),
            super::Connection::of::<Fan<126>, 0, Fan<126>>(),
            super::Connection::of::<Fan<127>, 0, Fan<127>>(),
            super::Connection::of::<Fan<128>, 0, Fan<128>>(),
            super::Connection::of::<Fan<129>, 0, Fan<129>>(),
            super::Connection::of::<Fan<130>, 0, Fan<130>>(),
            super::Connection::of::<Fan<131>, 0, Fan<131>>(),
            super::Connection::of::<Fan<132>, 0, Fan<132>>(),
            super::Connection::of::<Fan<133>, 0, Fan<133>>(),
            super::Connection::of::<Fan<134>, 0, Fan<134>>(),
        ];
    }

    /// Each wave reaches every connection of its range, across the words of 64 connections: a write of A reaches
    /// connections 0 to 64, a write of B 65 to 129, and the reactions' turn of C's line, a second wave, 130 to 134.
    #[test]
    fn a_wave_reaches_its_connections_across_its_words() {
        let low = crate::signal::Digital::LOW;
        let mut bus = Bus::<ManyChip>::new(Many {
            lines: core::array::from_fn(|_| crate::signal::Outputs::new([low])),
            inputs: core::array::from_fn(|_| crate::signal::Input::new(low)),
            reactions: [0; 135],
        });
        let _ = bus.write(word(0x100), 1, at);
        let after_a: Vec<u32> = (0..135)
            .map(|k| u32::from(!(65..130).contains(&k)))
            .collect();
        assert_eq!(bus.state().reactions[..], after_a[..]);
        let _ = bus.write(word(0x200), 1, at);
        let after_b: Vec<u32> = (0..135).map(|k| if k < 130 { 1 } else { 2 }).collect();
        assert_eq!(bus.state().reactions[..], after_b[..]);
        // Each target refuses a read; D's line, which no connection takes, delivers nothing.
        for base in [0x100, 0x200, 0x300, 0x400] {
            assert_eq!(bus.read(word(base), at), Err(BusFault::new()));
        }
        assert_eq!(bus.write(word(0x400), 1, at), Ok(None));
        assert_eq!(bus.state().reactions[..], after_b[..]);
    }

    /// Two buses are equal where their states, regions, nows, and slots are: one advanced, or one whose model's slot is
    /// set, differs.
    #[test]
    fn two_buses_differ_in_their_now_and_their_slots() {
        let bus = Bus::<Waker>::new(());
        let mut later = bus.clone();
        later.advance(Instant::from_ps(5));
        assert_ne!(bus, later);
        let mut woken = bus.clone();
        assert!(woken.write(word(0x200), 1, at).is_ok());
        assert_eq!(woken.head(), Some(Instant::from_ps(1)));
        assert_ne!(bus, woken);
        assert_eq!(bus, bus.clone());
        assert_eq!(woken.read(word(0x200), at), Err(BusFault::new()));
        assert_eq!(woken.read(word(0x100), at), Err(BusFault::new()));
        woken.wake(Instant::from_ps(1));
        assert_eq!(woken.head(), None);
    }

    /// A watched target's callback, its target delivering nothing, that sets its model's slot at its own instant: a
    /// debug build panics after the callback (`wake-not-before-now`).
    #[test]
    #[should_panic(expected = "a callback sets its model's slot after its instant")]
    fn a_watched_target_s_callback_that_wakes_at_its_instant_panics() {
        let mut bus = Bus::<Waker>::new(());
        let _ = bus.write(word(0x200), 0, || Instant::from_ps(10));
    }

    /// A view of a target with no model, on a chip with one, holds no slot: told to wake, a debug build panics.
    #[test]
    #[should_panic(expected = "a view that holds no slot is told to wake")]
    fn a_view_of_a_target_with_no_model_holds_no_slot() {
        let mut bus = Bus::<Waker>::new(());
        let _ = bus.write(word(0x100), 1, at);
    }

    /// A target whose write sets its model's slot 1 ps on, or at the write's instant for a value of 0.
    struct Setter;

    impl MemoryView for Setter {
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

        fn write(
            &mut self,
            view: &mut View<'_>,
            _: usize,
            access: Access,
            value: u32,
        ) -> Result<(), BusFault> {
            let delay = crate::time::SimDuration::from_ps(u64::from(value != 0));
            view.wake_at(Some(access.instant() + delay));
            Ok(())
        }
    }

    /// A chip of a [`Setter`] at 0x100 with no model, and one at 0x200 with a model, whose wake-up does nothing.
    struct Waker;

    impl Chip for Waker {
        type State = ();
        const TARGETS: &'static [Target<()>] = &[
            Target {
                base: 0x100,
                shape: Shape::of::<Setter>(),
                read: |(), view, access| super::read(&mut Setter, view, access),
                write: |(), view, access, value| super::write(&mut Setter, view, access, value),
            },
            Target {
                base: 0x200,
                shape: Shape::of::<Setter>(),
                read: |(), view, access| super::read(&mut Setter, view, access),
                write: |(), view, access, value| super::write(&mut Setter, view, access, value),
            },
        ];
        const MODELS: &'static [super::Model<()>] =
            &[super::Model::at(&[0x200], |(), _, _: Instant| {})];
    }

    /// Two producers of a line each into the other: A at 0x100 with a model, whose write sets its slot the value's
    /// picoseconds after the write, and B at 0x200 with none, whose write tells its view to wake.
    #[derive(Clone, Debug, PartialEq)]
    struct Ring {
        lines: [crate::signal::Outputs<crate::signal::Digital, 1>; 2],
        inputs: [crate::signal::Input<crate::signal::Digital>; 2],
    }

    /// The line of `N` into the other.
    struct RingLine<const N: usize>;

    impl<const N: usize> super::Consumer<RingChip> for RingLine<N> {
        type Value = crate::signal::Digital;
        const MODEL: Option<ModelId> = Some(ModelId::Target([0x200, 0x100][N]));
        const INPUT: fn(&mut Ring) -> &mut crate::signal::Input<crate::signal::Digital> =
            |r| &mut r.inputs[1 - N];
    }

    impl<const N: usize> super::Producer<RingChip> for RingLine<N> {
        type Outputs = crate::signal::Outputs<crate::signal::Digital, 1>;
        const MODEL: Option<ModelId> = Some(ModelId::Target([0x100, 0x200][N]));
        const OUTPUTS: fn(&mut Ring) -> &mut Self::Outputs = |r| &mut r.lines[N];
    }

    /// The chip of [`Ring`].
    struct RingChip;

    impl Chip for RingChip {
        type State = Ring;
        const TARGETS: &'static [Target<Ring>] = &[
            Target {
                base: 0x100,
                shape: Shape::of::<Quiet>(),
                read: |_, view, access| super::read(&mut Quiet, view, access),
                write: |_, view, access, value| {
                    view.wake_at(Some(
                        access.instant() + crate::time::SimDuration::from_ps(value.into()),
                    ));
                    Ok(())
                },
            },
            Target {
                base: 0x200,
                shape: Shape::of::<Quiet>(),
                read: |_, view, access| super::read(&mut Quiet, view, access),
                write: |_, view, access, _| {
                    view.wake_at(Some(access.instant().into()));
                    Ok(())
                },
            },
        ];
        const CONNECTIONS: &'static [super::Connection<Self>] = &[
            super::Connection::of::<RingLine<0>, 0, RingLine<0>>(),
            super::Connection::of::<RingLine<1>, 0, RingLine<1>>(),
        ];
        const MODELS: &'static [super::Model<Ring>] =
            &[super::Model::at(&[0x100], |_, _, _: Instant| {})];
    }

    /// The ring at reset.
    fn ring() -> Bus<RingChip> {
        let low = crate::signal::Digital::LOW;
        Bus::<RingChip>::new(Ring {
            lines: core::array::from_fn(|_| crate::signal::Outputs::new([low])),
            inputs: [crate::signal::Input::new(low); 2],
        })
    }

    /// A callback of a delivering target with a model that sets its slot after its instant wakes there; one that sets it
    /// at its own instant: a debug build panics after the callback (`wake-not-before-now`).
    #[test]
    #[should_panic(expected = "a callback sets its model's slot after its instant")]
    fn a_delivering_target_s_callback_that_wakes_at_its_instant_panics() {
        let mut bus = ring();
        assert_eq!(bus.read(word(0x100), at), Err(BusFault::new()));
        assert!(bus.write(word(0x100), 5, at).is_ok());
        bus.wake(Instant::from_ps(5));
        assert_eq!(bus.head(), None);
        let _ = bus.write(word(0x100), 0, || Instant::from_ps(10));
    }

    /// The view of a delivering target with no model holds no slot: told to wake, a debug build panics.
    #[test]
    #[should_panic(expected = "a view that holds no slot is told to wake")]
    fn a_delivering_target_with_no_model_holds_no_slot() {
        let mut bus = ring();
        assert_eq!(bus.read(word(0x200), at), Err(BusFault::new()));
        let _ = bus.write(word(0x200), 1, at);
    }

    /// On a chip of no target, the quick read and write answer a bus fault, as the plain ones do.
    #[test]
    fn a_quick_access_to_a_chip_of_no_target_faults() {
        let mut bus = Bus::<Nothing>::new(());
        assert_eq!(bus.read_quick(word(0), at), Ok(Err(BusFault::new())));
        assert_eq!(bus.write_quick(word(0), 1, at), Ok(Err(BusFault::new())));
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

    /// A wave's mark of a range of connections sets exactly its bits, one by one, for every range of the first 192
    /// connections, three words, and the ranges that end at the last: each word's mask, the step from word to word,
    /// and a range starting at a word's last bits (126, 127).
    #[test]
    fn a_mark_sets_exactly_its_range() {
        const LAST: u16 = 1024;
        const _: () = assert!(LAST as usize == super::MAX_CONNECTIONS);
        let ranges = (0..=192_u16)
            .flat_map(|first| (first..=192).map(move |past| (first, past)))
            .chain((0..=LAST).map(|first| (first, LAST)));
        for (first, past) in ranges {
            let mut wave = [0; super::WORDS];
            super::mark(&mut wave, (first, past));
            let mut each = [0_u64; super::WORDS];
            for k in usize::from(first)..usize::from(past) {
                each[k / 64] |= 1 << (k % 64);
            }
            assert_eq!(wave, each, "{first}..{past}");
        }
    }
}
