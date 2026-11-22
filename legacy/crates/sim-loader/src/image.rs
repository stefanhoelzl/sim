//! The validated, machine-independent firmware image and how it is copied into guest memory.

use std::ops::Range;

use sim_types::Addr;

/// The load image of one `PT_LOAD` segment at its physical (load) address.
///
/// Occupies `size` bytes from `paddr`: the file bytes, then zeros up to `size`. Zeros are present only
/// for segments loaded where they run (`p_paddr == p_vaddr`); see [`Image::from_elf`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    paddr: Addr,
    data: Vec<u8>,
    size: u32,
}

impl Segment {
    /// A segment; `None` if `data` is longer than `size` or the segment leaves the 32-bit address space.
    pub(crate) fn new(paddr: Addr, data: Vec<u8>, size: u32) -> Option<Self> {
        let fits = u32::try_from(data.len()).is_ok_and(|len| len <= size);
        let in_space = u64::from(paddr.get()) + u64::from(size) <= 1 << 32;
        (fits && in_space).then_some(Self { paddr, data, size })
    }

    /// Load (physical) address: where the bytes are at reset, e.g. `.data` initializers in flash.
    #[must_use]
    pub fn paddr(&self) -> Addr {
        self.paddr
    }

    /// Bytes taken from the file; at most [`Segment::size`] long.
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Bytes written at [`Segment::paddr`]; those after [`Segment::data`] are zero.
    #[must_use]
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Exclusive end address as a 33-bit value (a segment may end exactly at 2^32).
    fn end(&self) -> u64 {
        u64::from(self.paddr.get()) + u64::from(self.size)
    }

    fn zero_fill(&self) -> (Addr, u32) {
        // `data.len() <= size` (constructor), so both conversions are exact.
        let file = u32::try_from(self.data.len()).unwrap_or(self.size);
        (self.paddr.wrapping_add(file), self.size - file)
    }
}

/// What a defined symbol names (ELF `STT_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    /// `STT_FUNC`. On Arm, bit 0 of a Thumb function's address is set (AAELF32).
    Function,
    /// `STT_OBJECT` (data).
    Object,
    /// Any other type, e.g. `STT_NOTYPE` linker symbols such as `_estack`.
    Other,
}

/// A defined, named symbol from the ELF symbol table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// Symbol name.
    pub name: String,
    /// Value (`st_value`): the virtual address for code and data.
    pub addr: Addr,
    /// Size in bytes (`st_size`); 0 if unknown.
    pub size: u32,
    /// Symbol type.
    pub kind: SymbolKind,
}

/// A guest memory range `[base, base + size)`, e.g. one flash or RAM bank of a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    base: Addr,
    size: u32,
}

impl Region {
    /// The range of `size` bytes from `base` (ranges reaching past 2^32 are clipped by containment checks).
    #[must_use]
    pub const fn new(base: Addr, size: u32) -> Self {
        Self { base, size }
    }

    fn contains(self, s: &Segment) -> bool {
        s.paddr >= self.base && s.end() <= u64::from(self.base.get()) + u64::from(self.size)
    }
}

/// Why an ELF file is not a loadable image, or does not fit a memory map.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    /// Not a well-formed ELF32 file (header, program headers or symbol table).
    #[error("malformed ELF32 file: {0}")]
    Malformed(String),
    /// A big-endian ELF file.
    #[error("big-endian ELF files are not supported")]
    BigEndian,
    /// `e_machine` is not `EM_ARM`.
    #[error("unsupported ELF machine {0}")]
    UnsupportedMachine(u16),
    /// `e_type` is not `ET_EXEC` (relocatable and shared objects cannot be loaded).
    #[error("ELF type {0} is not an executable")]
    NotExecutable(u16),
    /// A program header's file range lies outside the file.
    #[error("program header {index}: file range outside the file")]
    SegmentOutsideFile {
        /// Program header index.
        index: usize,
    },
    /// A program header's file size exceeds its memory size.
    #[error("program header {index}: file size exceeds memory size")]
    FileSizeExceedsMemSize {
        /// Program header index.
        index: usize,
    },
    /// A segment extends past the end of the 32-bit address space.
    #[error("program header {index}: segment extends past 0xFFFF_FFFF")]
    AddressOverflow {
        /// Program header index.
        index: usize,
    },
    /// Two segments overlap at their load addresses.
    #[error("program headers {first} and {second} overlap at their load addresses")]
    Overlap {
        /// Program header index of the lower segment.
        first: usize,
        /// Program header index of the higher segment.
        second: usize,
    },
    /// A segment is not fully inside one of the given memory regions.
    #[error("segment at {:#010x} ({size} bytes) is outside the memory map", paddr.get())]
    OutOfRange {
        /// Load address of the segment.
        paddr: Addr,
        /// Size of the segment in memory.
        size: u32,
    },
}

/// A validated firmware image: entry point, non-overlapping loadable segments, defined symbols.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    entry: Addr,
    segments: Vec<Segment>,
    symbols: Vec<Symbol>,
    build_id: Option<Vec<u8>>,
}

impl Image {
    /// An image from segments tagged with their program header index; rejects overlapping segments.
    pub(crate) fn new(
        entry: Addr,
        mut segments: Vec<(usize, Segment)>,
        symbols: Vec<Symbol>,
    ) -> Result<Self, LoadError> {
        segments.sort_by_key(|(_, s)| s.paddr);
        if let Some(pair) = segments
            .windows(2)
            .find(|w| w[0].1.end() > u64::from(w[1].1.paddr.get()))
        {
            return Err(LoadError::Overlap {
                first: pair[0].0,
                second: pair[1].0,
            });
        }
        Ok(Self {
            entry,
            segments: segments.into_iter().map(|(_, s)| s).collect(),
            symbols,
            build_id: None,
        })
    }

    /// The image with the build-id note of its ELF file.
    pub(crate) fn with_build_id(mut self, build_id: Option<Vec<u8>>) -> Self {
        self.build_id = build_id;
        self
    }

    /// ELF entry point (`e_entry`). Cortex-M resets through the vector table; this is informational there.
    #[must_use]
    pub fn entry(&self) -> Addr {
        self.entry
    }

    /// Loadable segments with a non-zero memory size, sorted by load address, non-overlapping.
    #[must_use]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// The addresses the image occupies, from the first segment's load address to the end of the last one;
    /// `None` for an image without segments. The end is a 33-bit value (a segment may end at 2^32).
    #[must_use]
    pub fn span(&self) -> Option<Range<u64>> {
        let (first, last) = self.segments.first().zip(self.segments.last())?;
        Some(u64::from(first.paddr.get())..last.end())
    }

    /// The GNU build-id (`NT_GNU_BUILD_ID` note) of the ELF file, if it has one.
    #[must_use]
    pub fn build_id(&self) -> Option<&[u8]> {
        self.build_id.as_deref()
    }

    /// Defined symbols with a name, in symbol table order.
    #[must_use]
    pub fn symbols(&self) -> &[Symbol] {
        &self.symbols
    }

    /// Checks that every segment lies entirely inside one of `regions`.
    ///
    /// # Errors
    /// [`LoadError::OutOfRange`] for the first (lowest) segment that does not.
    pub fn check_within(&self, regions: &[Region]) -> Result<(), LoadError> {
        match self
            .segments
            .iter()
            .find(|s| !regions.iter().any(|r| r.contains(s)))
        {
            Some(s) => Err(LoadError::OutOfRange {
                paddr: s.paddr,
                size: s.size,
            }),
            None => Ok(()),
        }
    }

    /// Copies the image into `target` by load address: file bytes, then zeros up to each segment's
    /// memory size. Segments are written in address order.
    ///
    /// # Errors
    /// The first error `target` reports; later segments are not written.
    pub fn load_into<T: LoadTarget + ?Sized>(&self, target: &mut T) -> Result<(), T::Error> {
        for s in &self.segments {
            if !s.data.is_empty() {
                target.write(s.paddr, &s.data)?;
            }
            let (at, len) = s.zero_fill();
            if len > 0 {
                target.zero(at, len)?;
            }
        }
        Ok(())
    }
}

/// Guest memory an [`Image`] is copied into (implemented by the machine; setup time only).
pub trait LoadTarget {
    /// Why a write failed (e.g. no memory at the address).
    type Error;

    /// Writes `bytes` starting at `addr`.
    ///
    /// # Errors
    /// Implementation-defined, e.g. the range is not backed by writable-at-load memory.
    fn write(&mut self, addr: Addr, bytes: &[u8]) -> Result<(), Self::Error>;

    /// Writes `len` zero bytes starting at `addr`. The default writes a zero buffer in chunks.
    ///
    /// # Errors
    /// As [`LoadTarget::write`].
    fn zero(&mut self, addr: Addr, len: u32) -> Result<(), Self::Error> {
        const CHUNK: u32 = 256;
        static ZEROS: [u8; CHUNK as usize] = [0; CHUNK as usize];
        let mut done = 0;
        while done < len {
            let n = (len - done).min(CHUNK);
            self.write(addr.wrapping_add(done), &ZEROS[..n as usize])?;
            done += n;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(paddr: u32, data: &[u8], size: u32) -> Segment {
        Segment::new(Addr::new(paddr), data.to_vec(), size).unwrap()
    }

    fn image(segments: Vec<Segment>) -> Image {
        Image::new(
            Addr::new(0),
            segments.into_iter().enumerate().collect(),
            vec![],
        )
        .unwrap()
    }

    /// Records writes; `zero` uses the trait's default.
    #[derive(Default)]
    struct Recorder {
        writes: Vec<(u32, Vec<u8>)>,
        fail_at: Option<u32>,
    }

    impl LoadTarget for Recorder {
        type Error = u32;
        fn write(&mut self, addr: Addr, bytes: &[u8]) -> Result<(), u32> {
            if self.fail_at == Some(addr.get()) {
                return Err(addr.get());
            }
            self.writes.push((addr.get(), bytes.to_vec()));
            Ok(())
        }
    }

    #[test]
    fn segment_rejects_file_part_larger_than_memory() {
        assert!(Segment::new(Addr::new(0), vec![0; 5], 4).is_none());
        assert!(Segment::new(Addr::new(0), vec![0; 4], 4).is_some());
    }

    #[test]
    fn segment_may_end_exactly_at_the_top_of_the_address_space() {
        assert!(Segment::new(Addr::new(0xFFFF_FFF0), vec![], 0x10).is_some());
        assert!(Segment::new(Addr::new(0xFFFF_FFF0), vec![], 0x11).is_none());
    }

    #[test]
    fn segments_are_sorted_by_load_address() {
        let img = image(vec![seg(0x2000, &[1], 1), seg(0x1000, &[2], 1)]);
        let addrs: Vec<u32> = img.segments().iter().map(|s| s.paddr().get()).collect();
        assert_eq!(addrs, [0x1000, 0x2000]);
    }

    #[test]
    fn overlapping_segments_are_rejected_with_their_header_indices() {
        let err = Image::new(
            Addr::new(0),
            vec![(3, seg(0x1004, &[], 4)), (7, seg(0x1000, &[], 5))],
            vec![],
        );
        assert_eq!(
            err,
            Err(LoadError::Overlap {
                first: 7,
                second: 3
            })
        );
    }

    #[test]
    fn the_span_runs_from_the_first_load_address_to_the_end_of_the_last_segment() {
        assert_eq!(image(vec![]).span(), None);
        let img = image(vec![seg(0x2000, &[1], 0x30), seg(0x1000, &[2], 0x10)]);
        assert_eq!(img.span(), Some(0x1000..0x2030));
        let top = image(vec![seg(0xFFFF_FFF0, &[], 0x10)]);
        assert_eq!(top.span(), Some(0xFFFF_FFF0..1 << 32));
    }

    #[test]
    fn the_build_id_is_what_the_elf_reader_found() {
        let img = image(vec![]);
        assert_eq!(img.build_id(), None);
        let img = img.with_build_id(Some(vec![0xab, 0xcd]));
        assert_eq!(img.build_id(), Some([0xab, 0xcd].as_slice()));
    }

    #[test]
    fn adjacent_segments_do_not_overlap() {
        let img = image(vec![seg(0x1000, &[], 4), seg(0x1004, &[], 4)]);
        assert_eq!(img.segments().len(), 2);
    }

    #[test]
    fn load_writes_file_bytes_then_zero_fills_bss_in_chunks() {
        let img = image(vec![seg(0x100, &[1, 2, 3], 3 + 300), seg(0x10, &[9], 1)]);
        let mut r = Recorder::default();
        img.load_into(&mut r).unwrap();
        let summary: Vec<(u32, usize, bool)> = r
            .writes
            .iter()
            .map(|(a, b)| (*a, b.len(), b.iter().all(|&x| x == 0)))
            .collect();
        assert_eq!(
            summary,
            [
                (0x10, 1, false),
                (0x100, 3, false),
                (0x103, 256, true),
                (0x203, 44, true)
            ]
        );
        assert_eq!(r.writes[1].1, [1, 2, 3]);
    }

    #[test]
    fn pure_bss_segment_is_only_zero_filled() {
        let img = image(vec![seg(0x2000_0000, &[], 8)]);
        let mut r = Recorder::default();
        img.load_into(&mut r).unwrap();
        assert_eq!(r.writes, [(0x2000_0000, vec![0; 8])]);
    }

    #[test]
    fn load_stops_at_the_first_target_error() {
        let img = image(vec![seg(0x10, &[1], 1), seg(0x20, &[2], 1)]);
        let mut r = Recorder {
            fail_at: Some(0x10),
            ..Recorder::default()
        };
        assert_eq!(img.load_into(&mut r), Err(0x10));
        assert_eq!(r.writes, []);
        let img = image(vec![seg(0x10, &[1], 2)]);
        let mut r = Recorder {
            fail_at: Some(0x11),
            ..Recorder::default()
        };
        assert_eq!(img.load_into(&mut r), Err(0x11));
    }

    #[test]
    fn check_within_requires_each_segment_inside_one_region() {
        let img = image(vec![
            seg(0x0800_0000, &[0; 4], 4),
            seg(0x2000_0000, &[], 16),
        ]);
        let flash = Region::new(Addr::new(0x0800_0000), 0x10_0000);
        let sram = Region::new(Addr::new(0x2000_0000), 16);
        assert_eq!(img.check_within(&[flash, sram]), Ok(()));
        let small = Region::new(Addr::new(0x2000_0000), 15);
        assert_eq!(
            img.check_within(&[flash, small]),
            Err(LoadError::OutOfRange {
                paddr: Addr::new(0x2000_0000),
                size: 16
            })
        );
        let above = Region::new(Addr::new(0x2000_0001), 0x100);
        assert!(img.check_within(&[flash, above]).is_err());
        assert!(img.check_within(&[]).is_err());
    }

    #[test]
    fn accessors() {
        let sym = Symbol {
            name: "main".into(),
            addr: Addr::new(0x0800_0101),
            size: 12,
            kind: SymbolKind::Function,
        };
        let img = Image::new(Addr::new(0x80), vec![], vec![sym.clone()]).unwrap();
        assert_eq!(img.entry(), Addr::new(0x80));
        assert_eq!(img.symbols(), [sym]);
        let s = seg(0x10, &[1, 2], 4);
        assert_eq!(
            (s.paddr(), s.data(), s.size()),
            (Addr::new(0x10), &[1, 2][..], 4)
        );
    }

    #[test]
    fn errors_render_their_context() {
        let e = LoadError::OutOfRange {
            paddr: Addr::new(0x2000_0000),
            size: 16,
        };
        assert_eq!(
            e.to_string(),
            "segment at 0x20000000 (16 bytes) is outside the memory map"
        );
    }
}
