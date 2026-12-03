//! Memory: the peripheral API, RAM and flash as models of it, and the chip that leads accesses to them.
//!
//! Every target answers [`MemoryMapped`], and what can be executed [`ExecutableMemory`] too, with an [`Access`] and
//! its answers; a [`Soc`] leads the core's accesses to the targets of its description
//! (specs/planned/memory-access/concept.md).
//!
//! ```
//! use sim::memory::{
//!     AccessKind, Code, ExecutableMemory, Fault, FaultKind, Flash, MemoryMapped, Pieces, Ram, Soc, Target, Width,
//! };
//! use sim::time::Instant;
//!
//! #[derive(Clone, Debug, PartialEq)]
//! struct Chip {
//!     flash: Flash,
//!     ram: Ram,
//! }
//!
//! const CHIP: &[Target<Chip>] = &[
//!     Target {
//!         base: 0x0,
//!         size: 4,
//!         peek: Some(|c, offset, width| c.flash.peek(offset, width)),
//!         read: |c, access| c.flash.read(access),
//!         write: |c, access, value| c.flash.write(access, value),
//!     },
//!     Target {
//!         base: 0x2000_0000,
//!         size: 4,
//!         peek: None,
//!         read: |c, access| c.ram.read(access),
//!         write: |c, access, value| c.ram.write(access, value),
//!     },
//! ];
//!
//! let chip = Chip { flash: Flash::new(vec![0x78, 0x56, 0x34, 0x12]), ram: Ram::new(vec![0; 4]) };
//! let mut soc = Soc::new(CHIP, chip);
//! let at = Instant::from_ps(0);
//! assert_eq!(soc.read(Pieces::split(0x0, Width::W32), at), Ok(0x1234_5678));
//! assert_eq!(soc.write(Pieces::split(0x2000_0002, Width::W16), 0xBEEF, at), Ok(()));
//! assert_eq!(soc.read(Pieces::split(0x2000_0000, Width::W32), at), Ok(0xBEEF_0000));
//! // The flash ignores a write; the RAM isn't executable; nothing is at 0x1000.
//! assert_eq!(soc.write(Pieces::split(0x0, Width::W8), 1, at), Ok(()));
//! assert_eq!(soc.fetch(0x0, Width::W8), Ok(0x78));
//! let fetch = Fault { kind: FaultKind::NotExecutable, addr: 0x2000_0000, access: AccessKind::Fetch };
//! assert_eq!(soc.fetch(0x2000_0000, Width::W16), Err(fetch));
//! let read = Fault { kind: FaultKind::Bus, addr: 0x1000, access: AccessKind::Read };
//! assert_eq!(soc.read(Pieces::split(0x1000, Width::W8), at), Err(read));
//! assert_eq!(soc.state::<Chip>().map(|c| c.ram.bytes()), Some(&[0, 0, 0xEF, 0xBE][..]));
//! ```

use core::any::Any;
use core::fmt::Debug;
use core::ops::Range;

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
    /// A fetch from a target that isn't [`ExecutableMemory`].
    NotExecutable,
    /// A fetch from an address the core doesn't execute from, refused before the route.
    ExecuteNever,
}

/// What an access does: an ISA tells an instruction fault from a data fault by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessKind {
    /// An instruction fetch, [`Code::fetch`].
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

/// The source of a block's instruction words: what an ISA's translation reads.
pub trait Code {
    /// The little-endian word of `width` at `addr`, zero-extended, from executable memory.
    ///
    /// # Errors
    /// The [`Fault`] of the fetch.
    fn fetch(&self, addr: u32, width: Width) -> Result<u32, Fault>;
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

/// The bytes of an access of `width` at `offset` in `len` bytes, or a bus fault past them.
fn range(len: usize, offset: u32, width: Width) -> Result<Range<usize>, BusFault> {
    let start = offset as usize;
    let end = start + width.bytes() as usize;
    if end <= len {
        Ok(start..end)
    } else {
        Err(BusFault::new())
    }
}

/// The little-endian value of `width` at `offset` of `bytes`.
fn load(bytes: &[u8], offset: u32, width: Width) -> Result<u32, BusFault> {
    range(bytes.len(), offset, width).map(|range| {
        let mut word = [0; 4];
        word[..range.len()].copy_from_slice(&bytes[range]);
        u32::from_le_bytes(word)
    })
}

/// RAM: bytes that reads and writes reach, little-endian; past them a bus fault. It isn't executable until code runs
/// from RAM.
///
/// ```
/// use sim::memory::{Access, MemoryMapped, Ram, ReadResponse, Width};
/// use sim::time::Instant;
///
/// let mut ram = Ram::new(vec![0; 4]);
/// let at = Instant::from_ps(0);
/// ram.write(Access::new(2, Width::W16, at), 0xBEEF)?;
/// assert_eq!(ram.read(Access::new(0, Width::W32, at)), Ok(ReadResponse::new(0xBEEF_0000)));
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
        range(self.bytes.len(), access.offset, access.width).map(|range| {
            let n = range.len();
            self.bytes[range].copy_from_slice(&value.to_le_bytes()[..n]);
            WriteResponse::new()
        })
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
        range(self.bytes.len(), access.offset, access.width).map(|_| WriteResponse::new())
    }
}

impl ExecutableMemory for Flash {
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault> {
        load(&self.bytes, offset, width)
    }
}

/// A target of a chip as its author describes it: its window, and the functions of the chip's state `S` that reach its
/// model.
///
/// A description is a slice of them, constant data, sorted by base, the windows apart, each window's base and size
/// even (models.md and helper.md, "Invariants not enforced by types"). A temporary crate interface, until the public
/// API for building machines.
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

/// A description and its state, without their type: one method per function of a target, by the target's index.
trait SocState: Debug {
    fn read(&mut self, index: usize, access: Access) -> Result<ReadResponse, BusFault>;
    fn write(
        &mut self,
        index: usize,
        access: Access,
        value: u32,
    ) -> Result<WriteResponse, BusFault>;
    /// The target's content, `None` if it isn't executable.
    fn peek(&self, index: usize, offset: u32, width: Width) -> Option<Result<u32, BusFault>>;
    fn clone_box(&self) -> Box<dyn SocState>;
    /// The state.
    fn as_any(&self) -> &dyn Any;
    /// The state.
    fn as_any_mut(&mut self) -> &mut dyn Any;
    /// Whether `other`'s state is of the same type and equal; never a function of a description.
    fn eq_state(&self, other: &dyn SocState) -> bool;
}

/// The description of a chip and its state.
#[derive(Clone, Debug)]
struct Described<S: 'static> {
    targets: &'static [Target<S>],
    state: S,
}

impl<S: Clone + Debug + PartialEq + 'static> Described<S> {
    /// Target `index` of the description.
    fn target(&self, index: usize) -> Target<S> {
        // invariant-not-enforced: route-index (the route's index names a target of this description: `Soc::new` builds
        // the table and the description from one slice)
        self.targets[index]
    }
}

impl<S: Clone + Debug + PartialEq + 'static> SocState for Described<S> {
    fn read(&mut self, index: usize, access: Access) -> Result<ReadResponse, BusFault> {
        (self.target(index).read)(&mut self.state, access)
    }

    fn write(
        &mut self,
        index: usize,
        access: Access,
        value: u32,
    ) -> Result<WriteResponse, BusFault> {
        (self.target(index).write)(&mut self.state, access, value)
    }

    fn peek(&self, index: usize, offset: u32, width: Width) -> Option<Result<u32, BusFault>> {
        let state = &self.state;
        self.target(index)
            .peek
            .map(|peek| peek(state, offset, width))
    }

    fn clone_box(&self) -> Box<dyn SocState> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        &self.state
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        &mut self.state
    }

    fn eq_state(&self, other: &dyn SocState) -> bool {
        other.as_any().downcast_ref::<S>() == Some(&self.state)
    }
}

/// The parts of one access in the order the bus takes them.
///
/// At most three naturally aligned pieces in ascending address order, then the core's fault at which the access stops,
/// if any. What the core's alignment gives ([`Translate::align`](crate::Translate::align)) and [`Soc::read`] and
/// [`Soc::write`] take. Two are equal when their parts are.
///
/// ```
/// use sim::memory::{AccessKind, Fault, FaultKind, MemoryMapped, Pieces, Ram, Soc, Target, Width};
/// use sim::time::Instant;
///
/// const RAM: &[Target<Ram>] = &[Target { base: 0x1000, size: 8, peek: None, read: Ram::read, write: Ram::write }];
/// let mut soc = Soc::new(RAM, Ram::new(vec![0; 8]));
/// let at = Instant::from_ps(0);
/// // A byte, a halfword, and a byte.
/// let word = Pieces::split(0x1001, Width::W32);
/// assert_eq!(soc.write(word, 0x4433_2211, at), Ok(()));
/// // Kept up to the first piece at 0x1004 or above, then the fault: the byte and the halfword written.
/// let stopped = word.until(FaultKind::Unaligned, |addr| addr >= 0x1004);
/// let unaligned = Fault { kind: FaultKind::Unaligned, addr: 0x1001, access: AccessKind::Write };
/// assert_eq!(soc.write(stopped, 0x8877_6655, at), Err(unaligned));
/// assert_eq!(soc.state::<Ram>().map(Ram::bytes), Some(&[0, 0x55, 0x66, 0x77, 0x44, 0, 0, 0][..]));
/// // Stopped at its first piece, it is refused.
/// let refused = Pieces::refused(0x1001, FaultKind::Unaligned);
/// assert_eq!(word.until(FaultKind::Unaligned, |_| true), refused);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Pieces {
    /// The address of the access, its first piece's.
    addr: u32,
    /// The widths of the pieces, the first `len` of them.
    widths: [Width; 3],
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
        let mut pieces = Self {
            addr,
            widths: [width; 3],
            len: 0,
            fault: None,
        };
        let mut done = 0;
        while done < width.bytes() {
            let piece = largest(addr.wrapping_add(done), width.bytes() - done);
            pieces.widths[pieces.len] = piece;
            pieces.len += 1;
            done += piece.bytes();
        }
        pieces
    }

    /// No piece of the access at `addr`: the core refuses it with `kind`.
    #[must_use]
    pub const fn refused(addr: u32, kind: FaultKind) -> Self {
        Self {
            addr,
            widths: [Width::W8; 3],
            len: 0,
            fault: Some(kind),
        }
    }

    /// The pieces before the first whose address `stop` holds, then the fault `kind`; all of them as they are if
    /// `stop` holds for none.
    #[must_use]
    pub fn until(self, kind: FaultKind, stop: fn(u32) -> bool) -> Self {
        match self.pieces().position(|(addr, _)| stop(addr)) {
            Some(len) => Self {
                len,
                fault: Some(kind),
                ..self
            },
            None => self,
        }
    }

    /// The address and the width of each piece.
    fn pieces(self) -> impl Iterator<Item = (u32, Width)> {
        let mut addr = self.addr;
        self.widths.into_iter().take(self.len).map(move |width| {
            let piece = (addr, width);
            addr = addr.wrapping_add(width.bytes());
            piece
        })
    }
}

/// Equal parts: the address, the pieces, and the fault; the widths past the pieces aren't compared.
impl PartialEq for Pieces {
    fn eq(&self, other: &Self) -> bool {
        self.addr == other.addr && self.fault == other.fault && self.pieces().eq(other.pieces())
    }
}

impl Eq for Pieces {}

/// The widest access at `addr` that is naturally aligned and at most `left` bytes.
const fn largest(addr: u32, left: u32) -> Width {
    if addr.is_multiple_of(4) && left >= 4 {
        Width::W32
    } else if addr.is_multiple_of(2) && left >= 2 {
        Width::W16
    } else {
        Width::W8
    }
}

/// The bits of a value of `width`.
const fn mask(width: Width) -> u32 {
    u32::MAX >> (32 - 8 * width.bytes())
}

/// A chip: the targets of its description and its state struct, which holds their models.
///
/// It knows no chip's type: the description and the state sit behind a private trait object, and the route searches a
/// table of the windows. A temporary crate interface, until the public API for building machines.
#[derive(Debug)]
pub struct Soc {
    windows: Vec<Window>,
    state: Box<dyn SocState>,
}

impl Soc {
    /// The chip of the description `targets` with the state `state`.
    #[must_use]
    pub fn new<S: Clone + Debug + PartialEq + 'static>(
        targets: &'static [Target<S>],
        state: S,
    ) -> Self {
        let windows = targets
            .iter()
            .map(|t| Window {
                base: t.base,
                size: t.size,
            })
            .collect();
        Self {
            windows,
            state: Box::new(Described { targets, state }),
        }
    }

    /// The state struct, if it is an `S`.
    #[must_use]
    pub fn state<S: 'static>(&self) -> Option<&S> {
        self.state.as_any().downcast_ref()
    }

    /// The state struct, if it is an `S`.
    pub fn state_mut<S: 'static>(&mut self) -> Option<&mut S> {
        self.state.as_any_mut().downcast_mut()
    }

    /// The little-endian value of the access of `pieces`, zero-extended, read at the instant `at`: each piece routed
    /// alone and read, in their order, until a fault.
    ///
    /// # Errors
    /// The fault of the first part that fails, at the access's address: [`FaultKind::Bus`] for a piece no window holds
    /// or one its target answers a [`BusFault`]; the core's fault of `pieces`.
    pub fn read(&mut self, pieces: Pieces, at: Instant) -> Result<u32, Fault> {
        let fault = |kind| Fault {
            kind,
            addr: pieces.addr,
            access: AccessKind::Read,
        };
        let mut value = 0;
        for (addr, width) in pieces.pieces() {
            let (index, offset) = self.route(addr, width).ok_or(fault(FaultKind::Bus))?;
            let read = self
                .state
                .read(index, Access::new(offset, width, at))
                .map_err(|BusFault(())| fault(FaultKind::Bus))?;
            value |= (read.value() & mask(width)) << (8 * addr.wrapping_sub(pieces.addr));
        }
        pieces.fault.map_or(Ok(value), |kind| Err(fault(kind)))
    }

    /// Writes the low bytes of `value` of the access of `pieces`, little-endian, at the instant `at`: each piece routed
    /// alone and written, in their order, until a fault. The pieces written before a fault stay written.
    ///
    /// # Errors
    /// As [`Soc::read`]'s.
    pub fn write(&mut self, pieces: Pieces, value: u32, at: Instant) -> Result<(), Fault> {
        let fault = |kind| Fault {
            kind,
            addr: pieces.addr,
            access: AccessKind::Write,
        };
        for (addr, width) in pieces.pieces() {
            let (index, offset) = self.route(addr, width).ok_or(fault(FaultKind::Bus))?;
            let bits = value >> (8 * addr.wrapping_sub(pieces.addr)) & mask(width);
            self.state
                .write(index, Access::new(offset, width, at), bits)
                .map_err(|BusFault(())| fault(FaultKind::Bus))?;
        }
        pieces.fault.map_or(Ok(()), |kind| Err(fault(kind)))
    }

    /// The index of the target whose window holds the whole access, and the access's offset in it.
    fn route(&self, addr: u32, width: Width) -> Option<(usize, u32)> {
        let index = self
            .windows
            .partition_point(|w| w.base <= addr)
            .checked_sub(1)?;
        let window = self.windows[index];
        let end = u64::from(window.base) + u64::from(window.size);
        (u64::from(addr) + u64::from(width.bytes()) <= end).then_some((index, addr - window.base))
    }
}

/// A clone with a state of its own.
impl Clone for Soc {
    fn clone(&self) -> Self {
        Self {
            windows: self.windows.clone(),
            state: self.state.clone_box(),
        }
    }
}

/// Equal windows and equal states of one type; the functions of the descriptions aren't compared.
impl PartialEq for Soc {
    fn eq(&self, other: &Self) -> bool {
        self.windows == other.windows && self.state.eq_state(&*other.state)
    }
}

impl Code for Soc {
    fn fetch(&self, addr: u32, width: Width) -> Result<u32, Fault> {
        let fault = |kind| Fault {
            kind,
            addr,
            access: AccessKind::Fetch,
        };
        let (index, offset) = self
            .route(addr, width)
            .ok_or_else(|| fault(FaultKind::Bus))?;
        match self.state.peek(index, offset, width) {
            Some(Ok(word)) => Ok(word),
            Some(Err(BusFault(()))) => Err(fault(FaultKind::Bus)),
            None => Err(fault(FaultKind::NotExecutable)),
        }
    }
}
