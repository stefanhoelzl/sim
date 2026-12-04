//! Memory: the peripheral API, RAM and flash as models of it, and the chip that leads accesses to them.
//!
//! Every target answers [`MemoryMapped`], and what can be executed [`ExecutableMemory`] too, with an [`Access`] and
//! its answers; a [`Soc`] of a [`Chip`] type leads the core's accesses to the targets of the chip's description, each
//! of the first eight by an arm the compiler builds it into, and marks the halfwords the translator fetched, so that a
//! write that changes them gives the chip a fresh [`CodeKey`] (specs/planned/memory-access/concept.md, code-in-ram.md,
//! chip-type.md).
//!
//! ```
//! use sim::memory::{
//!     AccessKind, Chip, ExecutableMemory, Fault, FaultKind, Flash, MemoryMapped, Pieces, Ram, Soc, Target,
//!     Width,
//! };
//! use sim::time::Instant;
//!
//! #[derive(Clone, Debug, PartialEq)]
//! struct MyChip {
//!     flash: Flash,
//!     ram: Ram,
//! }
//!
//! impl Chip for MyChip {
//!     type State = Self;
//!     const TARGETS: &'static [Target<Self>] = &[
//!         Target {
//!             base: 0x0,
//!             size: 4,
//!             peek: Some(|c, offset, width| c.flash.peek(offset, width)),
//!             read: |c, access| c.flash.read(access),
//!             write: |c, access, value| c.flash.write(access, value),
//!         },
//!         Target {
//!             base: 0x2000_0000,
//!             size: 4,
//!             peek: Some(|c, offset, width| c.ram.peek(offset, width)),
//!             read: |c, access| c.ram.read(access),
//!             write: |c, access, value| c.ram.write(access, value),
//!         },
//!     ];
//! }
//!
//! let chip = MyChip { flash: Flash::new(vec![0x78, 0x56, 0x34, 0x12]), ram: Ram::new(vec![0; 4]) };
//! let mut soc = Soc::<MyChip>::new(chip);
//! let at = Instant::from_ps(0);
//! assert_eq!(soc.read(Pieces::split(0x0, Width::W32), at), Ok(0x1234_5678));
//! assert_eq!(soc.write(Pieces::split(0x2000_0002, Width::W16), 0xBEEF, at), Ok(()));
//! assert_eq!(soc.read(Pieces::split(0x2000_0000, Width::W32), at), Ok(0xBEEF_0000));
//! // The flash ignores a write; nothing is at 0x1000.
//! assert_eq!(soc.write(Pieces::split(0x0, Width::W8), 1, at), Ok(()));
//! assert_eq!(soc.peek(0x0, Width::W8), Ok(0x78));
//! let read = Fault { kind: FaultKind::Bus, addr: 0x1000, access: AccessKind::Read };
//! assert_eq!(soc.read(Pieces::split(0x1000, Width::W8), at), Err(read));
//! // Code in the RAM: the translator's fetch marks it, and a write that changes it changes the chip's code.
//! let code = soc.code();
//! assert_eq!(soc.fetch(0x2000_0002, Width::W16), Ok(0xBEEF));
//! assert!(soc.marked(0x2000_0002) && !soc.marked(0x2000_0000));
//! assert_eq!(soc.write(Pieces::split(0x2000_0000, Width::W16), 0x1234, at), Ok(()));
//! assert_eq!(soc.code(), code);
//! assert_eq!(soc.write(Pieces::split(0x2000_0002, Width::W8), 0, at), Ok(()));
//! assert_ne!(soc.code(), code);
//! assert!(!soc.marked(0x2000_0002));
//! assert_eq!(soc.state().ram.bytes(), [0x34, 0x12, 0, 0xBE]);
//! ```

use core::fmt::Debug;
use core::ops::{Range, RangeInclusive};
use core::sync::atomic::{AtomicU64, Ordering};

use crate::time::Instant;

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

/// Whether an access checks its alignment: what an instruction asks of the core's alignment
/// ([`Translate::align`](crate::Translate::align)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    /// Any address: an unaligned access is split into aligned pieces.
    Any,
    /// The address is a multiple of the width, else the access faults with [`FaultKind::Unaligned`].
    Natural,
}

/// Why an access failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FaultKind {
    /// A piece of the access that no window holds, or that its target answered a [`BusFault`].
    Bus,
    /// The core's alignment refused the access, or a piece of it.
    Unaligned,
    /// A fetch from an address the core doesn't execute from, refused before the route.
    ExecuteNever,
}

/// What an access does: an ISA tells an instruction fault from a data fault by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessKind {
    /// An instruction fetch, [`Soc::fetch`], or a read of content, [`Soc::peek`].
    Fetch,
    /// A data read, [`Soc::read`].
    Read,
    /// A data write, [`Soc::write`].
    Write,
}

/// A failed access: its kind, its address, and what the access did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fault {
    /// Why the access failed.
    pub kind: FaultKind,
    /// The address of the access.
    pub addr: u32,
    /// Whether the access was a fetch, a read, or a write.
    pub access: AccessKind,
}

/// What a target of the bus answers: a read and a write, each at an offset in its window, naturally aligned, at the
/// instant it reaches the target.
///
/// ```
/// use sim::memory::{Access, BusFault, MemoryMapped, ReadResponse, Width, WriteResponse};
/// use sim::time::Instant;
///
/// /// Two registers: a counter at offset 0, which a write leaves, and its reload value at offset 4.
/// #[derive(Debug, Default)]
/// struct Timer {
///     counter: u32,
///     reload: u32,
/// }
///
/// impl MemoryMapped for Timer {
///     fn read(&mut self, access: Access) -> Result<ReadResponse, BusFault> {
///         match access.offset() {
///             0 => Ok(ReadResponse::new(self.counter)),
///             4 => Ok(ReadResponse::new(self.reload)),
///             _ => Err(BusFault::new()),
///         }
///     }
///
///     fn write(&mut self, access: Access, value: u32) -> Result<WriteResponse, BusFault> {
///         match access.offset() {
///             0 => Ok(WriteResponse::new()),
///             4 => {
///                 self.reload = value;
///                 Ok(WriteResponse::new())
///             }
///             _ => Err(BusFault::new()),
///         }
///     }
/// }
///
/// let mut timer = Timer::default();
/// let at = Instant::from_ps(0);
/// timer.write(Access::new(4, Width::W32, at), 1000)?;
/// assert_eq!(timer.read(Access::new(4, Width::W32, at)), Ok(ReadResponse::new(1000)));
/// assert_eq!(timer.read(Access::new(8, Width::W32, at)), Err(BusFault::new()));
/// # Ok::<(), BusFault>(())
/// ```
pub trait MemoryMapped {
    /// The value at `access`, zero-extended from its width.
    ///
    /// # Errors
    /// A [`BusFault`] where the target answers none.
    fn read(&mut self, access: Access) -> Result<ReadResponse, BusFault>;

    /// Writes the low bytes of `value`, of the access's width, at `access`.
    ///
    /// # Errors
    /// A [`BusFault`] where the target takes no write.
    fn write(&mut self, access: Access, value: u32) -> Result<WriteResponse, BusFault>;
}

/// What can be executed: its content, which a translator reads ahead of the run, with no instant and no effect.
///
/// ```
/// use sim::memory::{ExecutableMemory, Flash, Width};
///
/// let flash = Flash::new(vec![0x2A, 0x20, 0x00, 0xBE]);
/// assert_eq!(flash.peek(0, Width::W16), Ok(0x202A));
/// assert_eq!(flash.peek(0, Width::W32), Ok(0xBE00_202A));
/// assert!(flash.peek(4, Width::W8).is_err());
/// ```
pub trait ExecutableMemory {
    /// The little-endian value of `width` at `offset`, zero-extended.
    ///
    /// # Errors
    /// A [`BusFault`] where there is no content.
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault>;
}

/// An access as a target sees it: its offset in the target's window, its width, and the instant it reaches the
/// target.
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

/// A target's answer to a read: the value.
///
/// ```
/// use sim::memory::ReadResponse;
///
/// assert_eq!(ReadResponse::new(7), ReadResponse::from(7));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadResponse {
    value: u32,
}

impl ReadResponse {
    /// The answer `value`.
    #[must_use]
    pub const fn new(value: u32) -> Self {
        Self { value }
    }

    /// The value the read answers.
    pub(crate) const fn value(self) -> u32 {
        self.value
    }
}

impl From<u32> for ReadResponse {
    fn from(value: u32) -> Self {
        Self::new(value)
    }
}

/// A target's answer to a write that it takes.
///
/// ```
/// use sim::memory::WriteResponse;
///
/// assert_eq!(WriteResponse::new(), WriteResponse::default());
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteResponse(());

impl WriteResponse {
    /// The answer.
    #[must_use]
    pub const fn new() -> Self {
        Self(())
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

/// The indices of the `N` bytes at `offset`.
fn range<const N: usize>(offset: u32) -> Range<usize> {
    offset as usize..offset as usize + N
}

/// The `N` bytes at `offset` of `bytes`, or a bus fault past them.
fn array<const N: usize>(bytes: &[u8], offset: u32) -> Result<[u8; N], BusFault> {
    bytes
        .get(range::<N>(offset))
        .and_then(<[u8]>::first_chunk)
        .copied()
        .ok_or(BusFault::new())
}

/// Writes `value` over the `N` bytes at `offset` of `bytes`, or gives a bus fault past them.
fn set<const N: usize>(bytes: &mut [u8], offset: u32, value: [u8; N]) -> Result<(), BusFault> {
    bytes
        .get_mut(range::<N>(offset))
        .and_then(<[u8]>::first_chunk_mut)
        .map(|at| *at = value)
        .ok_or(BusFault::new())
}

/// The little-endian value of `width` at `offset` of `bytes`.
fn load(bytes: &[u8], offset: u32, width: Width) -> Result<u32, BusFault> {
    match width {
        Width::W8 => array(bytes, offset).map(u8::from_le_bytes).map(u32::from),
        Width::W16 => array(bytes, offset).map(u16::from_le_bytes).map(u32::from),
        Width::W32 => array(bytes, offset).map(u32::from_le_bytes),
    }
}

/// Writes the low bytes of `value`, of `width`, little-endian, at `offset` of `bytes`.
fn store(bytes: &mut [u8], offset: u32, width: Width, value: u32) -> Result<(), BusFault> {
    let word @ [low, high, ..] = value.to_le_bytes();
    match width {
        Width::W8 => set(bytes, offset, [low]),
        Width::W16 => set(bytes, offset, [low, high]),
        Width::W32 => set(bytes, offset, word),
    }
}

/// RAM: bytes that reads and writes reach, little-endian; past them a bus fault. It is executable: a peek gives its
/// bytes as a read does.
///
/// ```
/// use sim::memory::{Access, ExecutableMemory, MemoryMapped, Ram, ReadResponse, Width};
/// use sim::time::Instant;
///
/// let mut ram = Ram::new(vec![0; 4]);
/// let at = Instant::from_ps(0);
/// ram.write(Access::new(2, Width::W16, at), 0xBEEF)?;
/// assert_eq!(ram.read(Access::new(0, Width::W32, at)), Ok(ReadResponse::new(0xBEEF_0000)));
/// assert_eq!(ram.peek(2, Width::W16), Ok(0xBEEF));
/// assert_eq!(ram.bytes(), [0, 0, 0xEF, 0xBE]);
/// assert!(ram.read(Access::new(4, Width::W8, at)).is_err());
/// # Ok::<(), sim::memory::BusFault>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ram {
    bytes: Vec<u8>,
}

impl Ram {
    /// The RAM of `bytes`.
    #[must_use]
    pub const fn new(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    /// The bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The bytes, to load or change them without an access.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

impl MemoryMapped for Ram {
    fn read(&mut self, access: Access) -> Result<ReadResponse, BusFault> {
        load(&self.bytes, access.offset, access.width).map(ReadResponse::new)
    }

    fn write(&mut self, access: Access, value: u32) -> Result<WriteResponse, BusFault> {
        store(&mut self.bytes, access.offset, access.width, value).map(|()| WriteResponse::new())
    }
}

impl ExecutableMemory for Ram {
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault> {
        load(&self.bytes, offset, width)
    }
}

/// Flash: a generic model of read-only memory, executable. Reads and peeks give its bytes, little-endian; a write
/// answers and leaves them; past them a bus fault. It keeps no state of programming.
///
/// ```
/// use sim::memory::{Access, ExecutableMemory, Flash, MemoryMapped, ReadResponse, Width, WriteResponse};
/// use sim::time::Instant;
///
/// let mut flash = Flash::new(vec![0x78, 0x56, 0x34, 0x12]);
/// let at = Instant::from_ps(0);
/// assert_eq!(flash.read(Access::new(0, Width::W32, at)), Ok(ReadResponse::new(0x1234_5678)));
/// assert_eq!(flash.peek(2, Width::W16), Ok(0x1234));
/// assert_eq!(flash.write(Access::new(0, Width::W8, at), 0), Ok(WriteResponse::new()));
/// assert_eq!(flash.bytes(), [0x78, 0x56, 0x34, 0x12]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flash {
    bytes: Vec<u8>,
}

impl Flash {
    /// The flash of `bytes`.
    #[must_use]
    pub const fn new(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    /// The bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The bytes, to load or change them without an access.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

impl MemoryMapped for Flash {
    fn read(&mut self, access: Access) -> Result<ReadResponse, BusFault> {
        self.peek(access.offset, access.width)
            .map(ReadResponse::new)
    }

    fn write(&mut self, access: Access, _: u32) -> Result<WriteResponse, BusFault> {
        load(&self.bytes, access.offset, access.width).map(|_| WriteResponse::new())
    }
}

impl ExecutableMemory for Flash {
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault> {
        load(&self.bytes, offset, width)
    }
}

/// A chip as a type: its state struct, which holds the models, and its description, the targets that lead accesses to
/// them.
///
/// The description is constant data, sorted by base, the windows apart, each window's base and size a multiple of 4
/// (models.md and helper.md, "Invariants not enforced by types"). The compiler builds each target's functions into the
/// chip's access ([`Soc`]). `State` is a type of its own, so that a marker type describes a `Ram`, a `Flash`, or any
/// other state without a wrapper. A temporary crate interface, until the public API for building machines.
pub trait Chip: 'static {
    /// The state struct, which holds the models.
    type State: Clone + Debug + PartialEq + 'static;
    /// The targets.
    const TARGETS: &'static [Target<Self::State>];
}

/// The chip as the translator and the reset see it: the key of its code, its content, and the translator's fetch.
///
/// [`Soc`] implements it by its methods of these names, which mark what a fetch reads. A call through `dyn` happens
/// at a translated halfword and at each return of a run to Rust, never at an access.
pub trait Code {
    /// The key of the code the chip holds: [`Soc::code`].
    fn code(&self) -> CodeKey;

    /// The content of `width` at `addr`: [`Soc::peek`].
    ///
    /// # Errors
    /// As [`Soc::peek`]'s.
    fn peek(&self, addr: u32, width: Width) -> Result<u32, Fault>;

    /// The translator's fetch: [`Soc::fetch`].
    ///
    /// # Errors
    /// As [`Soc::fetch`]'s.
    fn fetch(&mut self, addr: u32, width: Width) -> Result<u32, Fault>;
}

/// A target of a chip as its author describes it: its window, and the functions of the chip's state `S` that reach its
/// model. A temporary crate interface, until the public API for building machines.
#[derive(Debug)]
pub struct Target<S> {
    /// The address of the window's first byte.
    pub base: u32,
    /// The bytes of the window.
    pub size: u32,
    /// The content at an offset, if the target is executable memory.
    pub peek: Option<Peek<S>>,
    /// A read.
    pub read: fn(&mut S, Access) -> Result<ReadResponse, BusFault>,
    /// A write.
    pub write: fn(&mut S, Access, u32) -> Result<WriteResponse, BusFault>,
}

impl<S> Clone for Target<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for Target<S> {}

/// A target's content at an offset, of a width, in the chip's state `S`: its [`ExecutableMemory::peek`].
pub type Peek<S> = fn(&S, u32, Width) -> Result<u32, BusFault>;

/// The window of a target, as the route searches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    base: u32,
    size: u32,
}

impl Window {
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

    /// The parts of 16 MB the window has a byte in, none if it is empty.
    fn regions(self) -> Option<RangeInclusive<usize>> {
        let last = self.base.saturating_add(self.size.checked_sub(1)?);
        Some((self.base >> 24) as usize..=(last >> 24) as usize)
    }
}

/// The windows that have a byte in 16 MB of the address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    /// One, of this index.
    One(usize),
    /// None.
    None,
    /// Several, or one whose index a [`Slot`] doesn't hold: the bisection decides.
    Several,
}

/// A [`Region`] in a byte: the index of one window, 0 to 253, or one of the two other cases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot(u8);

impl Slot {
    const NONE: Self = Self(254);
    const SEVERAL: Self = Self(255);

    /// One window, of `index`: [`Slot::SEVERAL`] past what a slot holds, never another index.
    fn one(index: usize) -> Self {
        match u8::try_from(index) {
            Ok(index) if index < Self::NONE.0 => Self(index),
            _ => Self::SEVERAL,
        }
    }

    /// The slots of `windows`, one per 16 MB of the address space.
    fn table(windows: &[Window]) -> [Self; 256] {
        let mut slots = [Self::NONE; 256];
        for (index, window) in windows.iter().enumerate() {
            for region in window.regions().into_iter().flatten() {
                slots[region] = match slots[region].region() {
                    Region::None => Self::one(index),
                    Region::One(_) | Region::Several => Self::SEVERAL,
                };
            }
        }
        slots
    }

    /// The region.
    fn region(self) -> Region {
        match self {
            Self::NONE => Region::None,
            Self::SEVERAL => Region::Several,
            Self(index) => Region::One(usize::from(index)),
        }
    }

    /// Whether the slot names the one window of `index`, an index of an arm.
    const fn is(self, index: u8) -> bool {
        self.0 == index
    }
}

/// The targets the chip's access reaches by an arm of their own, each built in; the targets past them by their function
/// pointer.
const ARMS: usize = 8;

/// The target `I` of the chip `C`, as a constant: `None` past its description, so that the arm of `I` is no code.
struct At<C, const I: usize>(core::marker::PhantomData<C>);

impl<C: Chip, const I: usize> At<C, I> {
    const TARGET: Option<Target<C::State>> = if I < C::TARGETS.len() {
        Some(C::TARGETS[I])
    } else {
        None
    };
}

/// One naturally aligned piece of an access, its address a multiple of its width: what one access of a target takes.
///
/// ```
/// use sim::memory::{Piece, Width};
///
/// assert!(Piece::new(0x1002, Width::W16).is_some());
/// assert!(Piece::new(0x1002, Width::W32).is_none());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    addr: u32,
    width: Width,
}

impl Piece {
    /// The piece of `width` at `addr`, `None` if it isn't naturally aligned.
    #[must_use]
    pub const fn new(addr: u32, width: Width) -> Option<Self> {
        if addr.is_multiple_of(width.bytes()) {
            Some(Self { addr, width })
        } else {
            None
        }
    }

    /// The widest piece at `addr` of at most `left` bytes, which is a byte, if no wider one.
    const fn widest(addr: u32, left: u32) -> Self {
        let width = if addr.is_multiple_of(4) && left >= 4 {
            Width::W32
        } else if addr.is_multiple_of(2) && left >= 2 {
            Width::W16
        } else {
            Width::W8
        };
        Self { addr, width }
    }

    /// The widest piece after this one of at most `left` bytes.
    const fn next(self, left: u32) -> Self {
        Self::widest(self.addr.wrapping_add(self.width.bytes()), left)
    }
}

/// What the core's alignment gives of an access ([`Translate::align`](crate::Translate::align)): the one piece it makes,
/// or every other access.
///
/// Its tag is a byte of its own, so that the engine's access branches on it once: in a niche of `Pieces`, it would be
/// read back from the pieces the core's cold path wrote.
///
/// ```
/// use sim::memory::{FaultKind, Parts, Piece, Pieces, Width};
///
/// let one = Piece::new(0x1000, Width::W32).map(Parts::One);
/// assert_ne!(one, Some(Parts::Split(Pieces::split(0x1000, Width::W32))));
/// let refused = Parts::Split(Pieces::refused(0x1001, FaultKind::Unaligned));
/// assert_ne!(refused, Parts::Split(Pieces::split(0x1001, Width::W32)));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Parts {
    /// An access the core makes one piece.
    One(Piece),
    /// The pieces of a split one, or a refused one, [`Pieces::refused`].
    Split(Pieces),
}

/// The pieces of one access in the order the bus takes them.
///
/// At most three naturally aligned pieces in ascending address order, then the core's fault at which the access stops,
/// if any. The pieces of an access the core splits, or of a host's access, [`Pieces::split`], and the core's fault;
/// what the core gives is [`Parts`]. [`Soc::read`] and [`Soc::write`] take them. Two are equal when their parts are.
///
/// ```
/// use sim::memory::{AccessKind, Chip, Fault, FaultKind, MemoryMapped, Pieces, Ram, Soc, Target, Width};
/// use sim::time::Instant;
///
/// struct OneRam;
/// impl Chip for OneRam {
///     type State = Ram;
///     const TARGETS: &'static [Target<Ram>] =
///         &[Target { base: 0x1000, size: 8, peek: None, read: Ram::read, write: Ram::write }];
/// }
/// let mut soc = Soc::<OneRam>::new(Ram::new(vec![0; 8]));
/// let at = Instant::from_ps(0);
/// // A byte, a halfword, and a byte.
/// let word = Pieces::split(0x1001, Width::W32);
/// assert_eq!(soc.write(word, 0x4433_2211, at), Ok(()));
/// // Kept up to the first piece at 0x1004 or above, then the fault: the byte and the halfword written.
/// let stopped = word.until(FaultKind::Unaligned, |addr| addr >= 0x1004);
/// let unaligned = Fault { kind: FaultKind::Unaligned, addr: 0x1001, access: AccessKind::Write };
/// assert_eq!(soc.write(stopped, 0x8877_6655, at), Err(unaligned));
/// assert_eq!(soc.state().bytes(), [0, 0x55, 0x66, 0x77, 0x44, 0, 0, 0]);
/// // Stopped at its first piece, it is refused.
/// let refused = Pieces::refused(0x1001, FaultKind::Unaligned);
/// assert_eq!(word.until(FaultKind::Unaligned, |_| true), refused);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Pieces {
    /// The address of the access, its first piece's.
    addr: u32,
    /// The pieces, the first `len` of them.
    list: [Piece; 3],
    len: usize,
    fault: Option<FaultKind>,
}

impl Pieces {
    /// The largest naturally aligned pieces of the access of `width` at `addr`, in ascending address order: one piece
    /// for an aligned access; for an unaligned one, bytes and halfwords.
    ///
    /// A halfword piece crosses no end of a window or of a model, `Ram`'s or `Flash`'s, since every one is even: the
    /// invariant `even-ends` (helper.md, "Invariants not enforced by types"), which each description's test checks.
    /// Were one odd, the model would fault the whole halfword where the architecture accesses its first byte.
    #[must_use]
    pub const fn split(addr: u32, width: Width) -> Self {
        // What each piece leaves; a piece made of none is past the first `len`.
        let first = Piece::widest(addr, width.bytes());
        let left = width.bytes() - first.width.bytes();
        let second = first.next(left);
        let last = left.saturating_sub(second.width.bytes());
        Self {
            addr,
            list: [first, second, second.next(last)],
            len: 1 + (left > 0) as usize + (last > 0) as usize,
            fault: None,
        }
    }

    /// No piece of the access at `addr`: the core refuses it with `kind`.
    #[must_use]
    pub const fn refused(addr: u32, kind: FaultKind) -> Self {
        Self {
            addr,
            list: [Piece::widest(addr, 1); 3],
            len: 0,
            fault: Some(kind),
        }
    }

    /// The pieces before the first whose address `stop` holds, then the fault `kind`; all of them as they are if
    /// `stop` holds for none.
    #[must_use]
    pub fn until(self, kind: FaultKind, stop: fn(u32) -> bool) -> Self {
        let mut pieces = self;
        for (len, piece) in self.pieces().enumerate() {
            if stop(piece.addr) {
                pieces.len = len;
                pieces.fault = Some(kind);
                break;
            }
        }
        pieces
    }

    /// Each piece.
    fn pieces(&self) -> impl Iterator<Item = Piece> {
        self.list.iter().take(self.len).copied()
    }
}

/// Equal parts: the address, the pieces, and the fault; what is past the pieces isn't compared.
impl PartialEq for Pieces {
    fn eq(&self, other: &Self) -> bool {
        self.addr == other.addr && self.fault == other.fault && self.pieces().eq(other.pieces())
    }
}

impl Eq for Pieces {}

/// The bits of a value of `width`.
const fn mask(width: Width) -> u32 {
    u32::MAX >> (32 - 8 * width.bytes())
}

/// The next number a [`CodeKey`] takes, one counter for the process.
static NEXT_KEY: AtomicU64 = AtomicU64::new(0);

/// The key of the code a [`Soc`] holds, which it keeps while that code stays.
///
/// A new chip, a clone, a write that changes translated code, and [`Soc::state_mut`] take a fresh one, so no two chips
/// hold one key; a translator keeps the key its blocks were translated for. Firmware never observes it, so the
/// counter's values don't break determinism.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CodeKey(u64);

impl CodeKey {
    /// A key no chip held before.
    fn fresh() -> Self {
        Self(NEXT_KEY.fetch_add(1, Ordering::Relaxed))
    }
}

/// What a write of one piece, [`Soc::write_piece`], did to the chip's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[must_use]
pub enum Written {
    /// The code stays: the piece covers no marked halfword, or leaves its bytes as they were.
    Same,
    /// The piece changed a marked halfword's bytes: the chip took a fresh [`CodeKey`].
    CodeChanged,
}

/// The marks of one target: a bit per halfword of its window that the translator fetched, and whether any is set. A
/// target without `peek` has no bits.
#[derive(Debug)]
struct Marks {
    bits: Vec<u64>,
    any: bool,
}

impl Marks {
    /// No mark, for a window of `size` bytes, executable if `executable`.
    fn new(size: u32, executable: bool) -> Self {
        let halfwords = if executable { size.div_ceil(2) } else { 0 };
        Self {
            bits: vec![0; halfwords.div_ceil(64) as usize],
            any: false,
        }
    }

    /// The halfwords of the access of `width` at `offset`.
    fn halfwords(offset: u32, width: Width) -> Range<usize> {
        (offset / 2) as usize..(offset + width.bytes()).div_ceil(2) as usize
    }

    /// Whether halfword `h` is marked.
    fn get(&self, h: usize) -> bool {
        self.bits
            .get(h / 64)
            .is_some_and(|bits| bits >> (h % 64) & 1 == 1)
    }

    /// Marks the halfwords of the access of `width` at `offset`.
    fn mark(&mut self, offset: u32, width: Width) {
        for h in Self::halfwords(offset, width) {
            self.bits[h / 64] |= 1 << (h % 64);
        }
        self.any = true;
    }

    /// Whether a halfword of the piece of `width` at `offset` is marked. A piece is naturally aligned and its window's
    /// base a multiple of 4 (invariant `even-ends`, helper.md, "Invariants not enforced by types"), so its offset is
    /// aligned too and its one or two halfwords lie in one word of the bits: one load and one mask.
    fn covers(&self, offset: u32, width: Width) -> bool {
        let first = (offset / 2) as usize;
        let halfwords = width.bytes().div_ceil(2);
        let bits = self.bits.get(first / 64).copied().unwrap_or(0);
        bits >> (first % 64) & ((1 << halfwords) - 1) != 0
    }

    /// Clears every mark.
    fn clear(&mut self) {
        if self.any {
            self.bits.fill(0);
            self.any = false;
        }
    }
}

/// The route of a chip without its type: a table of the windows, by a slot per 16 MB of the address space where one
/// window alone has bytes there; the marks of the halfwords the translator fetched, per target; and the key of the
/// chip's code. [`Soc::new`] builds it from the chip's description.
#[derive(Debug)]
struct Routes {
    windows: Vec<Window>,
    /// Of `windows`, per 16 MB.
    slots: [Slot; 256],
    /// Per target of an arm, by its index; no bits past the description.
    arm_marks: [Marks; ARMS],
    /// Per target past the arms, by its index less [`ARMS`].
    more_marks: Vec<Marks>,
    code: CodeKey,
}

impl Routes {
    /// The routes of `windows`, with the marks `marks`, a fresh key.
    fn new(windows: Vec<Window>, marks: Vec<Marks>) -> Self {
        let mut marks = marks.into_iter();
        let arm_marks =
            core::array::from_fn(|_| marks.next().unwrap_or_else(|| Marks::new(0, false)));
        Self {
            slots: Slot::table(&windows),
            windows,
            arm_marks,
            more_marks: marks.collect(),
            code: CodeKey::fresh(),
        }
    }

    /// The marks of target `index`.
    fn marks(&self, index: usize) -> &Marks {
        match index.checked_sub(ARMS) {
            None => &self.arm_marks[index],
            Some(past) => &self.more_marks[past],
        }
    }

    /// The marks of target `index`, to mark.
    fn marks_mut(&mut self, index: usize) -> &mut Marks {
        match index.checked_sub(ARMS) {
            None => &mut self.arm_marks[index],
            Some(past) => &mut self.more_marks[past],
        }
    }

    /// A change of the code: a fresh key, and every mark and flag cleared, since no translation is kept.
    fn code_changed(&mut self) {
        self.code = CodeKey::fresh();
        for marks in self.arm_marks.iter_mut().chain(&mut self.more_marks) {
            marks.clear();
        }
    }

    /// The index of the target whose window holds the whole access, and the access's offset in it. A window that holds
    /// the access holds its first byte, so the slot of `addr` names it, or leaves it to the bisection.
    fn route(&self, addr: u32, width: Width) -> Option<(usize, u32)> {
        let index = self.index(self.slot(addr), addr)?;
        self.windows[index]
            .offset(addr, width)
            .map(|offset| (index, offset))
    }

    /// The slot of the 16 MB that holds `addr`.
    fn slot(&self, addr: u32) -> Slot {
        self.slots[(addr >> 24) as usize]
    }

    /// The index of the window that the slot `slot` of `addr` names, or that the bisection finds; none for no window.
    fn index(&self, slot: Slot, addr: u32) -> Option<usize> {
        match slot.region() {
            Region::One(index) => Some(index),
            Region::None => None,
            Region::Several => self.bisect(addr),
        }
    }

    /// The index of the last window that starts at `addr` or below.
    #[cold]
    fn bisect(&self, addr: u32) -> Option<usize> {
        self.windows
            .partition_point(|w| w.base <= addr)
            .checked_sub(1)
    }
}

/// Target `index` of the chip `C`.
fn target<C: Chip>(index: usize) -> &'static Target<C::State> {
    // invariant-not-enforced: route-index (the route's index names a target of the chip's description: `Soc::new`
    // builds the routes from it)
    &C::TARGETS[index]
}

/// The read of `piece` at `at` from `target` of the state `state`: the window's check, the access, and the value masked
/// to the piece's width. Every way to a target reads through it.
#[inline]
fn read_at<S>(
    state: &mut S,
    target: &Target<S>,
    piece: Piece,
    at: &impl Fn() -> Instant,
) -> Result<u32, BusFault> {
    let window = Window {
        base: target.base,
        size: target.size,
    };
    let offset = window.offset(piece.addr, piece.width).ok_or(BusFault(()))?;
    let access = Access::new(offset, piece.width, at());
    (target.read)(state, access).map(|read| read.value() & mask(piece.width))
}

/// A chip of the type `C`: its state struct, which holds the models of its targets; the marks of the halfwords the
/// translator fetched, and the key of its code.
///
/// The route searches a table of the windows of `C`'s description, and calls the target's functions, which the
/// compiler knows. A temporary crate interface, until the public API for building machines.
pub struct Soc<C: Chip> {
    routes: Routes,
    state: C::State,
}

impl<C: Chip> Soc<C> {
    /// The chip with the state `state`, no halfword marked, a fresh key.
    #[must_use]
    pub fn new(state: C::State) -> Self {
        let windows = C::TARGETS
            .iter()
            .map(|t| Window {
                base: t.base,
                size: t.size,
            })
            .collect();
        let marks = C::TARGETS
            .iter()
            .map(|t| Marks::new(t.size, t.peek.is_some()))
            .collect();
        Self {
            routes: Routes::new(windows, marks),
            state,
        }
    }

    /// The state struct.
    #[must_use]
    pub const fn state(&self) -> &C::State {
        &self.state
    }

    /// The state struct. The chip takes a fresh key and forgets its marks: a change through it is seen by no mark.
    pub fn state_mut(&mut self) -> &mut C::State {
        self.routes.code_changed();
        &mut self.state
    }

    /// The key of the code the chip holds.
    #[must_use]
    pub const fn code(&self) -> CodeKey {
        self.routes.code
    }

    /// The content of `width` at `addr`, zero-extended, little-endian, from the target's `peek`; no mark. For reads
    /// ahead of a run: the reset's vector table, the harnesses.
    ///
    /// # Errors
    /// [`FaultKind::Bus`] of a [`AccessKind::Fetch`] where no window holds the access, its target has no `peek`, or
    /// its `peek` answers a [`BusFault`].
    pub fn peek(&self, addr: u32, width: Width) -> Result<u32, Fault> {
        self.peeked(addr, width).map(|(word, _, _)| word)
    }

    /// The translator's fetch: [`Soc::peek`], and the halfwords read marked, so that a write that changes them changes
    /// the chip's key.
    ///
    /// # Correctness
    /// invariant-not-enforced: marks-cover-cache (code-in-ram.md, "Invariants not enforced by types"): every halfword
    /// of a block a translator caches is marked in the chip whose key the translator holds; only the translator calls
    /// this, for every halfword it translates. No type carries it: the cache and the marks live in two crates.
    ///
    /// # Errors
    /// As [`Soc::peek`]'s.
    pub fn fetch(&mut self, addr: u32, width: Width) -> Result<u32, Fault> {
        let (word, index, offset) = self.peeked(addr, width)?;
        self.routes.marks_mut(index).mark(offset, width);
        Ok(word)
    }

    /// Whether the halfword at `addr` is marked: the read-only seam of the marks.
    #[must_use]
    pub fn marked(&self, addr: u32) -> bool {
        self.routes
            .route(addr, Width::W8)
            .is_some_and(|(index, offset)| self.routes.marks(index).get((offset / 2) as usize))
    }

    /// The content of `width` at `addr`, the target's index, and the offset in its window.
    fn peeked(&self, addr: u32, width: Width) -> Result<(u32, usize, u32), Fault> {
        let bus = Fault {
            kind: FaultKind::Bus,
            addr,
            access: AccessKind::Fetch,
        };
        let (index, offset) = self.routes.route(addr, width).ok_or(bus)?;
        let peek = target::<C>(index).peek.ok_or(bus)?;
        let word = peek(&self.state, offset, width).map_err(|BusFault(())| bus)?;
        Ok((word, index, offset))
    }

    /// The little-endian value of the access of `pieces`, zero-extended, read at the instant `at`: each piece routed
    /// alone and read, in their order, until a fault.
    ///
    /// # Errors
    /// The fault of the first part that fails, at the access's address: [`FaultKind::Bus`] for a piece that answers a
    /// [`BusFault`]; the core's fault of `pieces`.
    pub fn read(&mut self, pieces: Pieces, at: Instant) -> Result<u32, Fault> {
        let fault = |kind| Fault {
            kind,
            addr: pieces.addr,
            access: AccessKind::Read,
        };
        let mut value = 0;
        for piece in pieces.pieces() {
            let read = self
                .read_piece(piece, || at)
                .map_err(|BusFault(())| fault(FaultKind::Bus))?;
            value |= read << (8 * piece.addr.wrapping_sub(pieces.addr));
        }
        pieces.fault.map_or(Ok(value), |kind| Err(fault(kind)))
    }

    /// The little-endian value of `piece`, zero-extended, read at the instant `at`; what its target answers above its
    /// width is dropped.
    ///
    /// The slot of the piece's 16 MB names its target: one of the first eight by an arm of its own, whose window and
    /// functions are constants the compiler builds in; another, in a chip of more than eight targets, by its function
    /// pointer; none or several, out of this path.
    ///
    /// # Errors
    /// A [`BusFault`] where no window holds the piece or its target answers one.
    #[inline]
    pub fn read_piece(&mut self, piece: Piece, at: impl Fn() -> Instant) -> Result<u32, BusFault> {
        let slot = self.routes.slot(piece.addr);
        let state = &mut self.state;
        if let Some(target) = At::<C, 0>::TARGET
            && slot.is(0)
        {
            return read_at(state, &target, piece, &at);
        }
        if let Some(target) = At::<C, 1>::TARGET
            && slot.is(1)
        {
            return read_at(state, &target, piece, &at);
        }
        if let Some(target) = At::<C, 2>::TARGET
            && slot.is(2)
        {
            return read_at(state, &target, piece, &at);
        }
        if let Some(target) = At::<C, 3>::TARGET
            && slot.is(3)
        {
            return read_at(state, &target, piece, &at);
        }
        if let Some(target) = At::<C, 4>::TARGET
            && slot.is(4)
        {
            return read_at(state, &target, piece, &at);
        }
        if let Some(target) = At::<C, 5>::TARGET
            && slot.is(5)
        {
            return read_at(state, &target, piece, &at);
        }
        if let Some(target) = At::<C, 6>::TARGET
            && slot.is(6)
        {
            return read_at(state, &target, piece, &at);
        }
        if let Some(target) = At::<C, 7>::TARGET
            && slot.is(7)
        {
            return read_at(state, &target, piece, &at);
        }
        if At::<C, ARMS>::TARGET.is_some()
            && let Region::One(index) = slot.region()
        {
            return read_at(state, target::<C>(index), piece, &at);
        }
        self.read_rare(slot, piece, at())
    }

    /// Writes the low bytes of `value` of the access of `pieces`, little-endian, at the instant `at`: each piece routed
    /// alone and written, in their order, until a fault. The pieces written before a fault stay written. A piece over
    /// a marked halfword whose bytes the write changes changes the chip's code: a fresh key, and no mark left.
    ///
    /// # Errors
    /// As [`Soc::read`]'s.
    pub fn write(&mut self, pieces: Pieces, value: u32, at: Instant) -> Result<(), Fault> {
        let fault = |kind| Fault {
            kind,
            addr: pieces.addr,
            access: AccessKind::Write,
        };
        for piece in pieces.pieces() {
            let bits = value >> (8 * piece.addr.wrapping_sub(pieces.addr));
            let _: Written = self
                .write_piece(piece, bits, || at)
                .map_err(|BusFault(())| fault(FaultKind::Bus))?;
        }
        pieces.fault.map_or(Ok(()), |kind| Err(fault(kind)))
    }

    /// Writes the low bytes of `value`, of `piece`'s width, little-endian, at the instant `at`; its target sees nothing
    /// above them. Over a marked halfword whose bytes the write changes, a change of the chip's code, which it answers.
    ///
    /// The slot of the piece's 16 MB names its target as for [`Soc::read_piece`].
    ///
    /// # Errors
    /// As [`Soc::read_piece`]'s.
    #[inline]
    pub fn write_piece(
        &mut self,
        piece: Piece,
        value: u32,
        at: impl Fn() -> Instant,
    ) -> Result<Written, BusFault> {
        let slot = self.routes.slot(piece.addr);
        let bits = value & mask(piece.width);
        if let Some(target) = At::<C, 0>::TARGET
            && slot.is(0)
        {
            return self.write_at(0, &target, (piece, bits), &at);
        }
        if let Some(target) = At::<C, 1>::TARGET
            && slot.is(1)
        {
            return self.write_at(1, &target, (piece, bits), &at);
        }
        if let Some(target) = At::<C, 2>::TARGET
            && slot.is(2)
        {
            return self.write_at(2, &target, (piece, bits), &at);
        }
        if let Some(target) = At::<C, 3>::TARGET
            && slot.is(3)
        {
            return self.write_at(3, &target, (piece, bits), &at);
        }
        if let Some(target) = At::<C, 4>::TARGET
            && slot.is(4)
        {
            return self.write_at(4, &target, (piece, bits), &at);
        }
        if let Some(target) = At::<C, 5>::TARGET
            && slot.is(5)
        {
            return self.write_at(5, &target, (piece, bits), &at);
        }
        if let Some(target) = At::<C, 6>::TARGET
            && slot.is(6)
        {
            return self.write_at(6, &target, (piece, bits), &at);
        }
        if let Some(target) = At::<C, 7>::TARGET
            && slot.is(7)
        {
            return self.write_at(7, &target, (piece, bits), &at);
        }
        if At::<C, ARMS>::TARGET.is_some()
            && let Region::One(index) = slot.region()
        {
            return self.write_at(index, target::<C>(index), (piece, bits), &at);
        }
        self.write_rare(slot, piece, bits, at())
    }

    /// The read of `piece` at `at` whose slot `slot` names no arm's target: no window, or several in its 16 MB, which
    /// the bisection decides.
    #[cold]
    #[inline(never)]
    fn read_rare(&mut self, slot: Slot, piece: Piece, at: Instant) -> Result<u32, BusFault> {
        let index = self.routes.index(slot, piece.addr).ok_or(BusFault(()))?;
        read_at(&mut self.state, target::<C>(index), piece, &|| at)
    }

    /// The write of the masked `bits` of `piece` at `at` whose slot `slot` names no arm's target, as
    /// [`Soc::read_rare`]'s.
    #[cold]
    #[inline(never)]
    fn write_rare(
        &mut self,
        slot: Slot,
        piece: Piece,
        bits: u32,
        at: Instant,
    ) -> Result<Written, BusFault> {
        let index = self.routes.index(slot, piece.addr).ok_or(BusFault(()))?;
        self.write_at(index, target::<C>(index), (piece, bits), &|| at)
    }

    /// The write of the masked `bits` of `piece` at `at` to `target`, of index `index`: the window's check, the access,
    /// and the test of the target's marks. Every way to a target writes through it.
    #[inline]
    fn write_at(
        &mut self,
        index: usize,
        target: &Target<C::State>,
        (piece, bits): (Piece, u32),
        at: &impl Fn() -> Instant,
    ) -> Result<Written, BusFault> {
        let window = Window {
            base: target.base,
            size: target.size,
        };
        let offset = window.offset(piece.addr, piece.width).ok_or(BusFault(()))?;
        let access = Access::new(offset, piece.width, at());
        let marks = self.routes.marks(index);
        if marks.any && marks.covers(offset, piece.width) {
            self.write_marked(index, access, bits)
        } else {
            (target.write)(&mut self.state, access, bits).map(|WriteResponse(())| Written::Same)
        }
    }

    /// The write of `bits` at `access` to target `index` over a marked halfword: if the write changes its bytes, a
    /// change of the code. Out of [`Soc::write_piece`], which tests the target's flag, then the piece's marks.
    #[cold]
    #[inline(never)]
    fn write_marked(
        &mut self,
        index: usize,
        access: Access,
        bits: u32,
    ) -> Result<Written, BusFault> {
        let target = target::<C>(index);
        let (offset, width) = (access.offset, access.width);
        let peek = |state: &C::State| target.peek.map(|peek| peek(state, offset, width));
        let before = peek(&self.state);
        let WriteResponse(()) = (target.write)(&mut self.state, access, bits)?;
        if before == peek(&self.state) {
            return Ok(Written::Same);
        }
        self.routes.code_changed();
        Ok(Written::CodeChanged)
    }
}

impl<C: Chip> Code for Soc<C> {
    fn code(&self) -> CodeKey {
        self.code()
    }

    fn peek(&self, addr: u32, width: Width) -> Result<u32, Fault> {
        self.peek(addr, width)
    }

    fn fetch(&mut self, addr: u32, width: Width) -> Result<u32, Fault> {
        self.fetch(addr, width)
    }
}

/// A clone with a state of its own, a fresh key, and no mark: no translation is kept for it yet.
impl<C: Chip> Clone for Soc<C> {
    fn clone(&self) -> Self {
        Self::new(self.state.clone())
    }
}

/// Equal states; the windows are the type's, and the marks and the key aren't compared.
impl<C: Chip> PartialEq for Soc<C> {
    fn eq(&self, other: &Self) -> bool {
        self.state == other.state
    }
}

/// The routes and the state.
impl<C: Chip> Debug for Soc<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Soc")
            .field("routes", &self.routes)
            .field("state", &self.state)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slot holds the indices 0 to 253; 254 and any above, which a byte doesn't hold, are several windows, never
    /// another index.
    #[test]
    fn a_slot_holds_the_indices_below_254() {
        for index in 0..=253 {
            assert_eq!(Slot::one(index).region(), Region::One(index));
        }
        for index in [254, 255, 256, 257, 510, 512, usize::MAX] {
            assert_eq!(Slot::one(index).region(), Region::Several, "{index}");
        }
        assert_eq!(Slot::NONE.region(), Region::None);
        assert_eq!(Slot::SEVERAL.region(), Region::Several);
    }

    /// The slots of two windows in one 16 MB, one over the next two, an empty one, and one that ends at 2^32.
    #[test]
    fn the_table_names_the_one_window_of_each_16_mb() {
        let window = |base, size| Window { base, size };
        let slots = Slot::table(&[
            window(0x10, 0x10),
            window(0x20, 0x10),
            window(0x01FF_FFFE, 0x100_0004),
            window(0x2000_0010, 0),
            window(0xFFFF_FFFE, 2),
        ]);
        for (k, slot) in slots.into_iter().enumerate() {
            let expected = match k {
                0 => Region::Several,
                1..=3 => Region::One(2),
                0xFF => Region::One(4),
                _ => Region::None,
            };
            assert_eq!(slot.region(), expected, "{k}");
        }
    }
}
