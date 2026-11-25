//! The address space: plain memory regions, each read-only or read-write, accessed little-endian by width.
//!
//! ```
//! use sim::memory::{Access, AccessKind, AddressSpaceBuilder, Align, Fault, FaultKind, Width};
//!
//! let mut space = AddressSpaceBuilder::new()
//!     .region(0x0, Access::ReadOnly, vec![0x78, 0x56, 0x34, 0x12])?
//!     .region(0x2000_0000, Access::ReadWrite, vec![0; 4])?
//!     .build();
//! assert_eq!(space.read(0x0, Width::W32, Align::Natural), Ok(0x1234_5678));
//! assert_eq!(space.write(0x2000_0002, Width::W16, 0xBEEF, Align::Natural), Ok(()));
//! assert_eq!(space.read(0x2000_0000, Width::W32, Align::Natural), Ok(0xBEEF_0000));
//! assert_eq!(
//!     space.write(0x0, Width::W8, 1, Align::Any),
//!     Err(Fault { kind: FaultKind::ReadOnly, addr: 0x0, access: AccessKind::Write })
//! );
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

/// The width of an access.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// Whether an access checks its alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    /// Any address: no check.
    Any,
    /// The address is a multiple of the width, else the access faults with [`FaultKind::Unaligned`].
    Natural,
}

/// What a region allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Access {
    /// Reads and fetches; a write faults with [`FaultKind::ReadOnly`]. Code runs only from here.
    ReadOnly,
    /// Reads and writes; a fetch faults with [`FaultKind::NotExecutable`].
    ReadWrite,
}

/// Why an access failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FaultKind {
    /// The access lies outside every region, or across two.
    Unmapped,
    /// A write to a read-only region.
    ReadOnly,
    /// An access with [`Align::Natural`] at an address that isn't a multiple of its width.
    Unaligned,
    /// A fetch from a read-write region: code runs only from read-only regions.
    NotExecutable,
}

/// What an access does: an ISA tells an instruction fault from a data fault by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessKind {
    /// An instruction fetch, [`Code::fetch`].
    Fetch,
    /// A data read, [`AddressSpace::read`].
    Read,
    /// A data write, [`AddressSpace::write`].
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

/// A region the builder can't take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RegionError {
    /// The region at `base` overlaps a region taken before.
    #[error("the region at {base:#010x} overlaps another region")]
    Overlap {
        /// The base of the rejected region.
        base: u32,
    },
    /// The region at `base` ends past the 4 GiB of the address space.
    #[error("the region at {base:#010x} ends past the address space")]
    PastEnd {
        /// The base of the rejected region.
        base: u32,
    },
}

/// The source of a unit's instruction words: what an ISA's translation reads.
pub trait Code {
    /// The little-endian word of `width` at `addr`, zero-extended; only read-only regions hold code.
    ///
    /// # Errors
    /// The [`Fault`] of the fetch.
    fn fetch(&self, addr: u32, width: Width) -> Result<u32, Fault>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Region {
    pub(crate) base: u32,
    pub(crate) access: Access,
    pub(crate) bytes: Vec<u8>,
}

impl Region {
    /// The first address past the region, in `u64` so that a region may end at 4 GiB.
    fn end(&self) -> u64 {
        u64::from(self.base) + self.bytes.len() as u64
    }
}

/// Collects the regions of an [`AddressSpace`].
#[derive(Clone, Debug, Default)]
pub struct AddressSpaceBuilder {
    regions: Vec<Region>,
}

impl AddressSpaceBuilder {
    /// A builder without regions.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the region at `base` with its initial `bytes`.
    ///
    /// # Errors
    /// [`RegionError::Overlap`] if it overlaps a region added before, [`RegionError::PastEnd`] if it ends past 4 GiB.
    pub fn region(
        mut self,
        base: u32,
        access: Access,
        bytes: Vec<u8>,
    ) -> Result<Self, RegionError> {
        let region = Region {
            base,
            access,
            bytes,
        };
        if region.end() > 1 << 32 {
            return Err(RegionError::PastEnd { base });
        }
        let at = self.regions.partition_point(|r| r.base < base);
        let overlaps_before = at > 0 && self.regions[at - 1].end() > u64::from(base);
        let overlaps_after = self
            .regions
            .get(at)
            .is_some_and(|r| u64::from(r.base) < region.end());
        if overlaps_before || overlaps_after {
            return Err(RegionError::Overlap { base });
        }
        self.regions.insert(at, region);
        Ok(self)
    }

    /// The address space of the regions.
    #[must_use]
    pub fn build(self) -> AddressSpace {
        AddressSpace {
            regions: self.regions,
        }
    }
}

/// Plain memory: non-overlapping regions, sorted by base. Nothing writes a read-only region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddressSpace {
    pub(crate) regions: Vec<Region>,
}

impl AddressSpace {
    /// The little-endian value of `width` at `addr`, zero-extended.
    ///
    /// # Errors
    /// [`FaultKind::Unaligned`] for an unaligned address under [`Align::Natural`], [`FaultKind::Unmapped`] outside
    /// every region or across two.
    pub fn read(&self, addr: u32, width: Width, align: Align) -> Result<u32, Fault> {
        let (index, offset) = self.locate(addr, width, align, AccessKind::Read)?;
        Ok(load(&self.regions[index].bytes[offset..], width))
    }

    /// Writes the low `width` bytes of `value` at `addr`, little-endian.
    ///
    /// # Errors
    /// As [`AddressSpace::read`], and [`FaultKind::ReadOnly`] in a read-only region.
    pub fn write(
        &mut self,
        addr: u32,
        width: Width,
        value: u32,
        align: Align,
    ) -> Result<(), Fault> {
        let (index, offset) = self.locate(addr, width, align, AccessKind::Write)?;
        let region = &mut self.regions[index];
        if region.access == Access::ReadOnly {
            return Err(Fault {
                kind: FaultKind::ReadOnly,
                addr,
                access: AccessKind::Write,
            });
        }
        let n = width.bytes() as usize;
        region.bytes[offset..offset + n].copy_from_slice(&value.to_le_bytes()[..n]);
        Ok(())
    }

    /// The index of the region that holds the whole access, and the access's offset in it.
    fn locate(
        &self,
        addr: u32,
        width: Width,
        align: Align,
        access: AccessKind,
    ) -> Result<(usize, usize), Fault> {
        if align == Align::Natural && !addr.is_multiple_of(width.bytes()) {
            return Err(Fault {
                kind: FaultKind::Unaligned,
                addr,
                access,
            });
        }
        let unmapped = Fault {
            kind: FaultKind::Unmapped,
            addr,
            access,
        };
        let index = self
            .regions
            .partition_point(|r| r.base <= addr)
            .checked_sub(1)
            .ok_or(unmapped)?;
        let region = &self.regions[index];
        if u64::from(addr) + u64::from(width.bytes()) > region.end() {
            return Err(unmapped);
        }
        Ok((index, (addr - region.base) as usize))
    }
}

impl Code for AddressSpace {
    fn fetch(&self, addr: u32, width: Width) -> Result<u32, Fault> {
        let (index, offset) = self.locate(addr, width, Align::Any, AccessKind::Fetch)?;
        let region = &self.regions[index];
        if region.access == Access::ReadWrite {
            return Err(Fault {
                kind: FaultKind::NotExecutable,
                addr,
                access: AccessKind::Fetch,
            });
        }
        Ok(load(&region.bytes[offset..], width))
    }
}

/// The little-endian value of the first `width` bytes of `bytes`.
fn load(bytes: &[u8], width: Width) -> u32 {
    let mut word = [0; 4];
    let n = width.bytes() as usize;
    word[..n].copy_from_slice(&bytes[..n]);
    u32::from_le_bytes(word)
}
