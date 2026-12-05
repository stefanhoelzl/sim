//! Memory: the peripheral API, RAM and flash as models of it, and the bus that leads transfers to them.
//!
//! Every target answers [`MemoryMapped`], and what can be executed [`ExecutableMemory`] too, with an [`Access`] and
//! its answers; the [`Bus`] of a [`Chip`] type leads each naturally aligned [`Transfer`] by its address to a target of
//! the chip's description, each of the first eight by an arm the compiler builds it into, and gives the content at an
//! address by its target's `peek`. A route miss or a target's refusal is a bus fault. The core that issues the transfers
//! keeps the alignment, the split into transfers ([`Transfers`](crate::Transfers)), and the tracking of translated code
//! (specs/planned/memory-access/bus.md, concept.md, chip-type.md).
//!
//! ```
//! use sim::memory::{Bus, BusFault, Chip, ExecutableMemory, Flash, MemoryMapped, Ram, Target, Transfer, Width};
//! use sim::time::Instant;
//! use sim::{AccessKind, Fault, FaultKind, Transfers};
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
//! let mut bus = Bus::<MyChip>::new(chip);
//! let at = Instant::from_ps(0);
//! let word = |addr| Transfer::new(addr, Width::W32).unwrap();
//! assert_eq!(bus.read(word(0x0), || at), Ok(0x1234_5678));
//! // Host code splits an access as the core does: a halfword in the RAM.
//! let split = Transfers::split(0x2000_0002, Width::W16);
//! assert_eq!(split.write(0xBEEF, |t, value| bus.write(t, value, || at)), Ok(()));
//! assert_eq!(bus.read(word(0x2000_0000), || at), Ok(0xBEEF_0000));
//! // The flash ignores a write; nothing is at 0x1000.
//! assert_eq!(bus.write(word(0x0), 1, || at), Ok(()));
//! assert_eq!(bus.peek(0x0, Width::W8), Ok(0x78));
//! assert_eq!(bus.peek(0x1000, Width::W8), Err(BusFault::new()));
//! let read = Fault { kind: FaultKind::Bus, addr: 0x1001, access: AccessKind::Read };
//! assert_eq!(Transfers::split(0x1001, Width::W16).read(|t| bus.read(t, || at)), Err(read));
//! assert_eq!(bus.state().ram.bytes(), [0, 0, 0xEF, 0xBE]);
//! ```

use core::fmt::Debug;
use core::ops::{Range, RangeInclusive};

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
/// chip's bus ([`Bus`]). `State` is a type of its own, so that a marker type describes a `Ram`, a `Flash`, or any
/// other state without a wrapper. A temporary crate interface, until the public API for building machines.
pub trait Chip: 'static {
    /// The state struct, which holds the models.
    type State: Clone + Debug + PartialEq + 'static;
    /// The targets.
    const TARGETS: &'static [Target<Self::State>];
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
}

/// The bytes of the window of `size` bytes at `base` in each 16 MB it touches, in ascending order.
///
/// Each part runs from its first byte to its last, inclusive, its 16 MB the first byte's top 8 bits; an empty window
/// has none. A window that reaches past 2^32 ends at its last address (the clamp of bounds.md). It cuts a window for the bus's route and for the core's marks of translated code alike.
///
/// ```
/// use sim::memory::parts;
///
/// let across: Vec<_> = parts(0x01FF_FFF0, 0x20).collect();
/// assert_eq!(across, [0x01FF_FFF0..=0x01FF_FFFF, 0x0200_0000..=0x0200_000F]);
/// assert_eq!(parts(0xFFFF_FFFC, 8).collect::<Vec<_>>(), [0xFFFF_FFFC..=0xFFFF_FFFF]);
/// assert_eq!(parts(0x100, 0).count(), 0);
/// ```
pub fn parts(base: u32, size: u32) -> impl Iterator<Item = RangeInclusive<u32>> {
    let last = base.saturating_add(size.saturating_sub(1));
    let regions = (base >> 24..=last >> 24).take(if size == 0 { 0 } else { 256 });
    regions.map(move |region| (region << 24).max(base)..=(region << 24 | 0x00FF_FFFF).min(last))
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
            for part in parts(window.base, window.size) {
                let region = (part.start() >> 24) as usize;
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

/// The route of a chip without its type: a table of the windows, by a slot per 16 MB of the address space where one
/// window alone has bytes there. [`Bus::new`] builds it from the chip's description.
#[derive(Debug)]
struct Routes {
    windows: Vec<Window>,
    /// Of `windows`, per 16 MB.
    slots: [Slot; 256],
}

impl Routes {
    /// The routes of `windows`.
    fn new(windows: Vec<Window>) -> Self {
        Self {
            slots: Slot::table(&windows),
            windows,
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
    // invariant-not-enforced: route-index (the route's index names a target of the chip's description: `Bus::new`
    // builds the routes from it)
    &C::TARGETS[index]
}

/// The read of `transfer` at `at` from `target` of the state `state`: the window's check, the access, and the value
/// masked to the transfer's width. Every way to a target reads through it.
#[inline]
fn read_at<S>(
    state: &mut S,
    target: &Target<S>,
    transfer: Transfer,
    at: &impl Fn() -> Instant,
) -> Result<u32, BusFault> {
    let window = Window {
        base: target.base,
        size: target.size,
    };
    let offset = window
        .offset(transfer.addr, transfer.width)
        .ok_or(BusFault(()))?;
    let access = Access::new(offset, transfer.width, at());
    (target.read)(state, access).map(|read| read.value() & mask(transfer.width))
}

/// The write of the masked `bits` of `transfer` at `at` to `target` of the state `state`: the window's check and the
/// access. Every way to a target writes through it.
#[inline]
fn write_at<S>(
    state: &mut S,
    target: &Target<S>,
    (transfer, bits): (Transfer, u32),
    at: &impl Fn() -> Instant,
) -> Result<(), BusFault> {
    let window = Window {
        base: target.base,
        size: target.size,
    };
    let offset = window
        .offset(transfer.addr, transfer.width)
        .ok_or(BusFault(()))?;
    let access = Access::new(offset, transfer.width, at());
    (target.write)(state, access, bits).map(|WriteResponse(())| ())
}

/// The bus of a chip of the type `C`: it leads each transfer by its address to a target of `C`'s description, and holds
/// the chip's state struct, which holds the models of its targets.
///
/// The route searches a table of the windows of `C`'s description, and calls the target's functions, which the
/// compiler knows. A route miss or a target's refusal is a bus fault. It holds nothing of the core that issues the
/// transfers. A temporary crate interface, until the public API for building machines.
pub struct Bus<C: Chip> {
    routes: Routes,
    state: C::State,
}

impl<C: Chip> Bus<C> {
    /// The bus of the chip with the state `state`.
    #[must_use]
    pub fn new(state: C::State) -> Self {
        let windows = C::TARGETS
            .iter()
            .map(|t| Window {
                base: t.base,
                size: t.size,
            })
            .collect();
        Self {
            routes: Routes::new(windows),
            state,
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

    /// The little-endian value of `transfer`, zero-extended, read at the instant `at`; what its target answers above
    /// its width is dropped.
    ///
    /// The slot of the transfer's 16 MB names its target: one of the first eight by an arm of its own, whose window and
    /// functions are constants the compiler builds in; another, in a chip of more than eight targets, by its function
    /// pointer; none or several, out of this path.
    ///
    /// # Errors
    /// A [`BusFault`] where no window holds the transfer or its target answers one.
    #[inline]
    pub fn read(&mut self, transfer: Transfer, at: impl Fn() -> Instant) -> Result<u32, BusFault> {
        let slot = self.routes.slot(transfer.addr);
        let state = &mut self.state;
        if let Some(target) = At::<C, 0>::TARGET
            && slot.is(0)
        {
            return read_at(state, &target, transfer, &at);
        }
        if let Some(target) = At::<C, 1>::TARGET
            && slot.is(1)
        {
            return read_at(state, &target, transfer, &at);
        }
        if let Some(target) = At::<C, 2>::TARGET
            && slot.is(2)
        {
            return read_at(state, &target, transfer, &at);
        }
        if let Some(target) = At::<C, 3>::TARGET
            && slot.is(3)
        {
            return read_at(state, &target, transfer, &at);
        }
        if let Some(target) = At::<C, 4>::TARGET
            && slot.is(4)
        {
            return read_at(state, &target, transfer, &at);
        }
        if let Some(target) = At::<C, 5>::TARGET
            && slot.is(5)
        {
            return read_at(state, &target, transfer, &at);
        }
        if let Some(target) = At::<C, 6>::TARGET
            && slot.is(6)
        {
            return read_at(state, &target, transfer, &at);
        }
        if let Some(target) = At::<C, 7>::TARGET
            && slot.is(7)
        {
            return read_at(state, &target, transfer, &at);
        }
        if At::<C, ARMS>::TARGET.is_some()
            && let Region::One(index) = slot.region()
        {
            return read_at(state, target::<C>(index), transfer, &at);
        }
        self.read_rare(slot, transfer, at())
    }

    /// Writes the low bytes of `value`, of `transfer`'s width, little-endian, at the instant `at`; its target sees
    /// nothing above them.
    ///
    /// The slot of the transfer's 16 MB names its target as for [`Bus::read`].
    ///
    /// # Errors
    /// As [`Bus::read`]'s.
    #[inline]
    pub fn write(
        &mut self,
        transfer: Transfer,
        value: u32,
        at: impl Fn() -> Instant,
    ) -> Result<(), BusFault> {
        let slot = self.routes.slot(transfer.addr);
        let bits = value & mask(transfer.width);
        let state = &mut self.state;
        if let Some(target) = At::<C, 0>::TARGET
            && slot.is(0)
        {
            return write_at(state, &target, (transfer, bits), &at);
        }
        if let Some(target) = At::<C, 1>::TARGET
            && slot.is(1)
        {
            return write_at(state, &target, (transfer, bits), &at);
        }
        if let Some(target) = At::<C, 2>::TARGET
            && slot.is(2)
        {
            return write_at(state, &target, (transfer, bits), &at);
        }
        if let Some(target) = At::<C, 3>::TARGET
            && slot.is(3)
        {
            return write_at(state, &target, (transfer, bits), &at);
        }
        if let Some(target) = At::<C, 4>::TARGET
            && slot.is(4)
        {
            return write_at(state, &target, (transfer, bits), &at);
        }
        if let Some(target) = At::<C, 5>::TARGET
            && slot.is(5)
        {
            return write_at(state, &target, (transfer, bits), &at);
        }
        if let Some(target) = At::<C, 6>::TARGET
            && slot.is(6)
        {
            return write_at(state, &target, (transfer, bits), &at);
        }
        if let Some(target) = At::<C, 7>::TARGET
            && slot.is(7)
        {
            return write_at(state, &target, (transfer, bits), &at);
        }
        if At::<C, ARMS>::TARGET.is_some()
            && let Region::One(index) = slot.region()
        {
            return write_at(state, target::<C>(index), (transfer, bits), &at);
        }
        self.write_rare(slot, transfer, bits, at())
    }

    /// The read of `transfer` at `at` whose slot `slot` names no arm's target: no window, or several in its 16 MB, which
    /// the bisection decides.
    #[cold]
    #[inline(never)]
    fn read_rare(&mut self, slot: Slot, transfer: Transfer, at: Instant) -> Result<u32, BusFault> {
        let index = self.routes.index(slot, transfer.addr).ok_or(BusFault(()))?;
        read_at(&mut self.state, target::<C>(index), transfer, &|| at)
    }

    /// The write of the masked `bits` of `transfer` at `at` whose slot `slot` names no arm's target, as
    /// [`Bus::read_rare`]'s.
    #[cold]
    #[inline(never)]
    fn write_rare(
        &mut self,
        slot: Slot,
        transfer: Transfer,
        bits: u32,
        at: Instant,
    ) -> Result<(), BusFault> {
        let index = self.routes.index(slot, transfer.addr).ok_or(BusFault(()))?;
        write_at(
            &mut self.state,
            target::<C>(index),
            (transfer, bits),
            &|| at,
        )
    }
}

/// The content at an address: the route of the address, then its target's `peek`; an offset on the bus is an address.
/// No window that holds the access, a target without `peek`, and a `peek` that answers one are a [`BusFault`].
impl<C: Chip> ExecutableMemory for Bus<C> {
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault> {
        let (index, offset) = self.routes.route(offset, width).ok_or(BusFault(()))?;
        let peek = target::<C>(index).peek.ok_or(BusFault(()))?;
        peek(&self.state, offset, width)
    }
}

/// A clone with a state of its own.
impl<C: Chip> Clone for Bus<C> {
    fn clone(&self) -> Self {
        Self::new(self.state.clone())
    }
}

/// Equal states; the windows are the type's.
impl<C: Chip> PartialEq for Bus<C> {
    fn eq(&self, other: &Self) -> bool {
        self.state == other.state
    }
}

/// The routes and the state.
impl<C: Chip> Debug for Bus<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Bus")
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
