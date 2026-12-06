//! The test machines' memories: RAM and flash as plain bytes, models of sim's `MemoryMapped` and `Peek`.
//!
//! RAM and flash are concepts every chip has, but their behavior differs per chip; these are the CPU-only machine's,
//! which the bench machine and the tests reuse (specs/planned/memory-access/code-tracking.md, "RAM, flash, and the
//! loader").

use core::ops::Range;

use sim::memory::{Access, BusFault, MemoryMapped, Peek, ReadResponse, Width, WriteResponse};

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
///
/// Outside sim `Width` is `#[non_exhaustive]`, so a `match` needs a wildcard arm that no test reaches: a byte, a
/// halfword, else a word, the widths there are. "Else a word" is sound: every value of `MemoryMapped` and `Peek` is a
/// `u32`, so no wider width can appear without changing those signatures and revisiting every model.
fn load(bytes: &[u8], offset: u32, width: Width) -> Result<u32, BusFault> {
    if width == Width::W8 {
        array(bytes, offset).map(u8::from_le_bytes).map(u32::from)
    } else if width == Width::W16 {
        array(bytes, offset).map(u16::from_le_bytes).map(u32::from)
    } else {
        array(bytes, offset).map(u32::from_le_bytes)
    }
}

/// Writes the low bytes of `value`, of `width`, little-endian, at `offset` of `bytes`; the widths as [`load`]'s.
fn store(bytes: &mut [u8], offset: u32, width: Width, value: u32) -> Result<(), BusFault> {
    let word @ [low, high, ..] = value.to_le_bytes();
    if width == Width::W8 {
        set(bytes, offset, [low])
    } else if width == Width::W16 {
        set(bytes, offset, [low, high])
    } else {
        set(bytes, offset, word)
    }
}

/// RAM: bytes that reads and writes reach, little-endian; past them a bus fault. It accepts every write it holds
/// ([`WriteResponse::Accepted`]), and a peek gives its bytes as a read does.
///
/// ```
/// use sim::memory::{Access, Peek, MemoryMapped, ReadResponse, Width};
/// use sim::time::Instant;
/// use sim_model_bench::memory::Ram;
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
        load(&self.bytes, access.offset(), access.width()).map(ReadResponse::new)
    }

    fn write(&mut self, access: Access, value: u32) -> Result<WriteResponse, BusFault> {
        store(&mut self.bytes, access.offset(), access.width(), value)
            .map(|()| WriteResponse::Accepted)
    }
}

impl Peek for Ram {
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault> {
        load(&self.bytes, offset, width)
    }
}

/// Flash: a generic model of read-only memory.
///
/// Reads and peeks give its bytes, little-endian; a write is ignored ([`WriteResponse::Ignored`]) and leaves them;
/// past them a bus fault. It keeps no state of programming: a flash controller's model that enables programming would
/// accept the writes it programs, and only those.
///
/// ```
/// use sim::memory::{Access, Peek, MemoryMapped, ReadResponse, Width, WriteResponse};
/// use sim::time::Instant;
/// use sim_model_bench::memory::Flash;
///
/// let mut flash = Flash::new(vec![0x78, 0x56, 0x34, 0x12]);
/// let at = Instant::from_ps(0);
/// assert_eq!(flash.read(Access::new(0, Width::W32, at)), Ok(ReadResponse::new(0x1234_5678)));
/// assert_eq!(flash.peek(2, Width::W16), Ok(0x1234));
/// assert_eq!(flash.write(Access::new(0, Width::W8, at), 0), Ok(WriteResponse::Ignored));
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
        self.peek(access.offset(), access.width())
            .map(ReadResponse::new)
    }

    fn write(&mut self, access: Access, _: u32) -> Result<WriteResponse, BusFault> {
        // invariant-not-enforced: ignored-keeps-content (code-tracking.md): the write changes no byte, so every byte
        // `peek` gives stays as it was.
        load(&self.bytes, access.offset(), access.width()).map(|_| WriteResponse::Ignored)
    }
}

impl Peek for Flash {
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault> {
        load(&self.bytes, offset, width)
    }
}
