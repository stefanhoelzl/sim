//! The firmware loader, an adapter at the edge: an ELF32 little-endian executable's loadable segments and symbols.
//!
//! [`parse`] checks the file and hands out its segments, each at its physical address with its file bytes, borrowed
//! from the file; a machine's constructor copies each into the model that holds it.

use object::LittleEndian as LE;
use object::elf::{ET_EXEC, FileHeader32, PT_LOAD, SHN_UNDEF, SHT_SYMTAB, STB_LOCAL, STT_FUNC};
use object::read::elf::{FileHeader, ProgramHeader, Sym};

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

/// A `PT_LOAD` segment with file bytes: the index of its program header, its physical address, and its file bytes,
/// borrowed from the ELF file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment<'a> {
    index: usize,
    addr: u32,
    bytes: &'a [u8],
}

impl<'a> Segment<'a> {
    /// The index of its program header.
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// Its physical address, where its bytes are loaded.
    #[must_use]
    pub const fn addr(&self) -> u32 {
        self.addr
    }

    /// Its file bytes.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }
}

/// A parsed firmware: its segments, borrowed from the ELF file, and its image of symbols.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Firmware<'a> {
    segments: Vec<Segment<'a>>,
    image: Image,
}

impl<'a> Firmware<'a> {
    /// Each `PT_LOAD` segment that has file bytes, in the order of the program headers.
    #[must_use]
    pub fn segments(&self) -> &[Segment<'a>] {
        &self.segments
    }

    /// The symbols.
    #[must_use]
    pub const fn image(&self) -> &Image {
        &self.image
    }
}

/// Why a file can't be parsed.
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
}

/// Parses the ELF32 little-endian executable `elf` for the machine `machine`: its loadable segments and its symbols.
///
/// The machine is the file's `e_machine`, for example `EM_ARM`. The firmware has the file bytes of each `PT_LOAD`
/// segment at its physical address; a segment without file bytes is skipped, since the zeros of `.bss` are a model's
/// bytes as they are.
///
/// # Errors
/// An [`ElfError`] for a file that isn't an ELF32 little-endian executable for `machine`, or whose program headers or
/// symbol table are malformed.
pub fn parse(elf: &[u8], machine: u16) -> Result<Firmware<'_>, ElfError> {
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
    Ok(Firmware {
        segments,
        image: Image { symbols },
    })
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
