//! The firmware loader, an adapter at the edge: an ELF32 little-endian executable's loadable segments and symbols.
//!
//! The segments go into the caller's [`Region`]s, the bytes of its models, at their physical addresses.

use object::LittleEndian as LE;
use object::elf::{ET_EXEC, FileHeader32, PT_LOAD, SHN_UNDEF, SHT_SYMTAB, STB_LOCAL, STT_FUNC};
use object::read::elf::{FileHeader, ProgramHeader, Sym};

/// Bytes the loader writes into: a model's, at the guest address `base`.
#[derive(Debug)]
pub struct Region<'a> {
    /// The guest address of the first byte.
    pub base: u32,
    /// The bytes, as the model holds them.
    pub bytes: &'a mut [u8],
}

impl Region<'_> {
    /// The offset in the region of the `len` bytes at `addr`, if it holds all of them.
    fn holds(&self, addr: u32, len: usize) -> Option<usize> {
        let offset = addr.checked_sub(self.base)? as usize;
        (offset + len <= self.bytes.len()).then_some(offset)
    }
}

/// The symbols of a loaded image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    symbols: Vec<(String, u32)>,
}

impl Image {
    /// The value of the defined symbol `name`, a function's with its Thumb bit, bit 0, clear. A global or weak symbol
    /// wins over a local one of the same name (a `static` in some file); of several, the first in the table wins.
    #[must_use]
    pub fn symbol(&self, name: &str) -> Option<u32> {
        self.symbols
            .iter()
            .find(|(symbol, _)| symbol == name)
            .map(|&(_, value)| value)
    }
}

/// Why a file can't be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ElfError {
    /// Not an ELF32 file, or a part of it is malformed or lies outside the file.
    #[error("malformed ELF32 file: {0}")]
    Malformed(object::read::Error),
    /// A big-endian file: memory is little-endian.
    #[error("a big-endian ELF file")]
    BigEndian,
    /// The file's type, `e_type`, isn't an executable, `ET_EXEC`.
    #[error("ELF type {0}, not an executable")]
    NotExecutable(u16),
    /// The file is for another machine than the caller's.
    #[error("ELF machine {found}, not {expected}")]
    Machine {
        /// The caller's machine.
        expected: u16,
        /// The file's `e_machine`.
        found: u16,
    },
    /// The file bytes of the program header at `index` lie outside the file.
    #[error("the segment of program header {index} lies outside the file")]
    SegmentOutsideFile {
        /// The index of the program header.
        index: usize,
    },
    /// The program header at `index` has more bytes in the file than in memory.
    #[error("the segment of program header {index} has more bytes in the file than in memory")]
    FileSizeExceedsMemSize {
        /// The index of the program header.
        index: usize,
    },
    /// No region holds all of the file bytes of the program header at `index`.
    #[error("the segment of program header {index} at {addr:#010x} isn't inside one region")]
    OutsideRegions {
        /// The index of the program header.
        index: usize,
        /// The segment's physical address.
        addr: u32,
    },
}

/// Loads the ELF32 little-endian executable `elf` for the machine `machine` into `regions`.
///
/// The machine is the file's `e_machine`, for example `EM_ARM`. The loader writes the file bytes of each `PT_LOAD`
/// segment at its physical address into the first of `regions` that holds all of them, and returns the symbols. A
/// segment without file bytes is skipped; the zeros of `.bss` are the regions' bytes as they were.
///
/// # Errors
/// An [`ElfError`] for a file that isn't an ELF32 little-endian executable for `machine`, a malformed program
/// header, or a segment that no region holds. The loader checks the file and every segment's place before it writes
/// the first byte, so an error leaves `regions` as they were.
pub fn load(elf: &[u8], machine: u16, regions: &mut [Region<'_>]) -> Result<Image, ElfError> {
    let header = FileHeader32::<LE>::parse(elf).map_err(ElfError::Malformed)?;
    if header.is_big_endian() {
        return Err(ElfError::BigEndian);
    }
    let e_type = header.e_type(LE);
    if e_type != ET_EXEC {
        return Err(ElfError::NotExecutable(e_type));
    }
    let found = header.e_machine(LE);
    if found != machine {
        return Err(ElfError::Machine {
            expected: machine,
            found,
        });
    }
    let segments = segments(header, elf)?;
    let symbols = symbols(header, elf)?;
    let mut places = Vec::with_capacity(segments.len());
    for &Segment { index, addr, bytes } in &segments {
        let place = regions
            .iter()
            .enumerate()
            .find_map(|(k, region)| region.holds(addr, bytes.len()).map(|offset| (k, offset)))
            .ok_or(ElfError::OutsideRegions { index, addr })?;
        places.push(place);
    }
    for ((k, offset), segment) in places.into_iter().zip(&segments) {
        let end = offset + segment.bytes.len();
        regions[k].bytes[offset..end].copy_from_slice(segment.bytes);
    }
    Ok(Image { symbols })
}

/// The file bytes of a `PT_LOAD` segment, the index of its program header, and its physical address.
struct Segment<'a> {
    index: usize,
    addr: u32,
    bytes: &'a [u8],
}

/// Each `PT_LOAD` segment that has file bytes, every `PT_LOAD` header checked first.
fn segments<'a>(header: &FileHeader32<LE>, elf: &'a [u8]) -> Result<Vec<Segment<'a>>, ElfError> {
    let headers = header
        .program_headers(LE, elf)
        .map_err(ElfError::Malformed)?;
    let mut segments = Vec::new();
    for (index, ph) in headers.iter().enumerate() {
        if ph.p_type(LE) != PT_LOAD {
            continue;
        }
        if ph.p_filesz(LE) > ph.p_memsz(LE) {
            return Err(ElfError::FileSizeExceedsMemSize { index });
        }
        let bytes = ph
            .data(LE, elf)
            .map_err(|()| ElfError::SegmentOutsideFile { index })?;
        if !bytes.is_empty() {
            segments.push(Segment {
                index,
                addr: ph.p_paddr(LE),
                bytes,
            });
        }
    }
    Ok(segments)
}

/// The defined symbols of the symbol table, a function's value with its Thumb bit clear (the Arm ELF ABI, aaelf32,
/// "Symbol Values"); the global and weak ones first, each group in table order.
fn symbols(header: &FileHeader32<LE>, elf: &[u8]) -> Result<Vec<(String, u32)>, ElfError> {
    let sections = header.sections(LE, elf).map_err(ElfError::Malformed)?;
    let table = sections
        .symbols(LE, elf, SHT_SYMTAB)
        .map_err(ElfError::Malformed)?;
    let mut symbols = Vec::new();
    for symbol in table.iter() {
        if symbol.st_shndx(LE) == SHN_UNDEF {
            continue;
        }
        let name = symbol
            .name(LE, table.strings())
            .map_err(ElfError::Malformed)?;
        let thumb = u32::from(symbol.st_type() == STT_FUNC);
        let value = symbol.st_value(LE) & !thumb;
        let local = symbol.st_bind() == STB_LOCAL;
        symbols.push((local, String::from_utf8_lossy(name).into_owned(), value));
    }
    symbols.sort_by_key(|&(local, ..)| local);
    Ok(symbols
        .into_iter()
        .map(|(_, name, value)| (name, value))
        .collect())
}
