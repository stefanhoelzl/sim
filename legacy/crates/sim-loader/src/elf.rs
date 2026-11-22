//! ELF32 little-endian parsing (`object`) into an [`Image`].

use object::LittleEndian as LE;
use object::elf::{
    ELF_NOTE_GNU, EM_ARM, ET_EXEC, FileHeader32, NT_GNU_BUILD_ID, PT_LOAD, ProgramHeader32,
    SHN_UNDEF, SHT_SYMTAB, STT_FILE, STT_FUNC, STT_OBJECT, STT_SECTION, Sym32,
};
use object::read::StringTable;
use object::read::elf::{FileHeader, ProgramHeader, Sym};
use sim_types::Addr;

use crate::image::{Image, LoadError, Segment, Symbol, SymbolKind};

impl Image {
    /// Parses an ELF32 little-endian Arm executable.
    ///
    /// RV32 images differ only in `e_machine` (`EM_RISCV`); accepting them, and telling the machine which
    /// architecture an image is for, is left to the RISC-V machine work.
    ///
    /// Takes the load image of every `PT_LOAD` program header as a [`Segment`] at its physical address
    /// `p_paddr` (LMA; see `segment` below for what is written), and every named symbol defined in a section (not `STT_SECTION`/`STT_FILE`)
    /// from `.symtab` as a [`Symbol`].
    ///
    /// # Errors
    /// [`LoadError`] if the file is not a well-formed little-endian Arm executable or its segments
    /// are inconsistent (outside the file, larger in the file than in memory, past 2^32, overlapping).
    pub fn from_elf(bytes: &[u8]) -> Result<Self, LoadError> {
        let header: &FileHeader32<LE> = FileHeader32::parse(bytes).map_err(malformed)?;
        if header.is_big_endian() {
            return Err(LoadError::BigEndian);
        }
        if header.e_machine(LE) != EM_ARM {
            return Err(LoadError::UnsupportedMachine(header.e_machine(LE)));
        }
        if header.e_type(LE) != ET_EXEC {
            return Err(LoadError::NotExecutable(header.e_type(LE)));
        }
        let phs = header.program_headers(LE, bytes).map_err(malformed)?;
        let segments = segments(phs, bytes)?;
        let symbols = symbols(header, bytes)?;
        let build_id = build_id(phs, bytes)?;
        Self::new(Addr::new(header.e_entry(LE)), segments, symbols)
            .map(|image| image.with_build_id(build_id))
    }
}

/// The descriptor of the first GNU build-id note in a `PT_NOTE` segment (where `ld` puts `.note.gnu.build-id`),
/// if there is one.
fn build_id(phs: &[ProgramHeader32<LE>], bytes: &[u8]) -> Result<Option<Vec<u8>>, LoadError> {
    for ph in phs {
        let Some(mut notes) = ph.notes(LE, bytes).map_err(malformed)? else {
            continue;
        };
        while let Some(note) = notes.next().map_err(malformed)? {
            if note.name() == ELF_NOTE_GNU && note.n_type(LE) == NT_GNU_BUILD_ID {
                return Ok(Some(note.desc().to_vec()));
            }
        }
    }
    Ok(None)
}

fn malformed(e: object::read::Error) -> LoadError {
    LoadError::Malformed(e.to_string())
}

fn segments(phs: &[ProgramHeader32<LE>], bytes: &[u8]) -> Result<Vec<(usize, Segment)>, LoadError> {
    let mut out = Vec::new();
    for (index, ph) in phs.iter().enumerate() {
        if ph.p_type(LE) == PT_LOAD
            && let Some(segment) = segment(index, ph, bytes)?
        {
            out.push((index, segment));
        }
    }
    Ok(out)
}

/// The part of one `PT_LOAD` header that is written at its LMA, if any.
///
/// The load image is what a flash programmer writes: the file bytes at `p_paddr`. The zeros up to
/// `p_memsz` (`.bss`) belong to the run-time address `p_vaddr`, where startup code clears them, so they
/// are part of the image only for a segment loaded where it runs (`p_paddr == p_vaddr`, e.g. a RAM-loaded
/// image). Hence a `.data` image in flash is `p_filesz` bytes long and a pure `.bss` segment whose LMA
/// differs from its VMA (GNU ld assigns such segments a flash LMA) is not loaded at all.
fn segment(
    index: usize,
    ph: &ProgramHeader32<LE>,
    bytes: &[u8],
) -> Result<Option<Segment>, LoadError> {
    let data = ph
        .data(LE, bytes)
        .map_err(|()| LoadError::SegmentOutsideFile { index })?;
    if ph.p_filesz(LE) > ph.p_memsz(LE) {
        return Err(LoadError::FileSizeExceedsMemSize { index });
    }
    let in_place = ph.p_paddr(LE) == ph.p_vaddr(LE);
    let size = if in_place {
        ph.p_memsz(LE)
    } else {
        ph.p_filesz(LE)
    };
    if size == 0 {
        return Ok(None);
    }
    Segment::new(Addr::new(ph.p_paddr(LE)), data.to_vec(), size)
        .map(Some)
        .ok_or(LoadError::AddressOverflow { index })
}

fn symbols(header: &FileHeader32<LE>, bytes: &[u8]) -> Result<Vec<Symbol>, LoadError> {
    let sections = header.sections(LE, bytes).map_err(malformed)?;
    let table = sections.symbols(LE, bytes, SHT_SYMTAB).map_err(malformed)?;
    let mut out = Vec::new();
    for sym in table.iter() {
        if let Some(s) = symbol(sym, table.strings())? {
            out.push(s);
        }
    }
    Ok(out)
}

fn symbol(sym: &Sym32<LE>, strings: StringTable<'_>) -> Result<Option<Symbol>, LoadError> {
    let kind = match sym.st_type() {
        STT_SECTION | STT_FILE => return Ok(None),
        STT_FUNC => SymbolKind::Function,
        STT_OBJECT => SymbolKind::Object,
        _ => SymbolKind::Other,
    };
    if sym.st_shndx(LE) == SHN_UNDEF {
        return Ok(None);
    }
    let name = sym.name(LE, strings).map_err(malformed)?;
    if name.is_empty() {
        return Ok(None);
    }
    Ok(Some(Symbol {
        name: String::from_utf8_lossy(name).into_owned(),
        addr: Addr::new(sym.st_value(LE)),
        size: sym.st_size(LE),
        kind,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_elf::{ElfBuilder, Ph, Sym as TSym};
    use object::elf::{EM_RISCV, ET_DYN, PT_NOTE, SHN_ABS, STB_GLOBAL, STB_LOCAL, STT_NOTYPE};

    /// Whether parsing failed as malformed (by message: `matches!` would leave an uncovered arm).
    fn malformed_err(r: Result<Image, LoadError>) -> bool {
        r.unwrap_err()
            .to_string()
            .starts_with("malformed ELF32 file: ")
    }

    fn arm() -> ElfBuilder {
        ElfBuilder::new(EM_ARM)
    }

    #[test]
    fn parses_entry_and_load_segments_at_their_physical_address() {
        let mut b = arm();
        b.entry = 0x0800_0199;
        // GNU ld layout: .text in flash; .data+.bss run in SRAM, initializers at a flash LMA; a second
        // RW segment right behind it in flash; two pure .bss/heap segments that share one flash LMA.
        b.phs = vec![
            Ph::load(0x0800_0000, 0x0800_0000, &[1, 2, 3, 4], 4),
            Ph::load(0x2000_0000, 0x0800_0004, &[5, 6], 40),
            Ph::load(0x2000_0100, 0x0800_0006, &[7, 8], 4),
            Ph::load(0x2000_0200, 0x0800_0008, &[], 64),
            Ph::load(0x2000_0300, 0x0800_0008, &[], 512),
        ];
        let img = Image::from_elf(&b.build()).unwrap();
        assert_eq!(img.entry(), Addr::new(0x0800_0199));
        let segs: Vec<(u32, &[u8], u32)> = img
            .segments()
            .iter()
            .map(|s| (s.paddr().get(), s.data(), s.size()))
            .collect();
        assert_eq!(
            segs,
            [
                (0x0800_0000, &[1, 2, 3, 4][..], 4),
                (0x0800_0004, &[5, 6][..], 2),
                (0x0800_0006, &[7, 8][..], 2),
            ]
        );
    }

    #[test]
    fn segments_loaded_where_they_run_keep_their_zero_fill() {
        let mut b = arm();
        // A RAM-loaded image: code plus .bss at the same LMA and VMA, and an in-place pure .bss.
        b.phs = vec![
            Ph::load(0x2000_0000, 0x2000_0000, &[1, 2], 8),
            Ph::load(0x2000_0010, 0x2000_0010, &[], 16),
        ];
        let img = Image::from_elf(&b.build()).unwrap();
        let segs: Vec<(u32, usize, u32)> = img
            .segments()
            .iter()
            .map(|s| (s.paddr().get(), s.data().len(), s.size()))
            .collect();
        assert_eq!(segs, [(0x2000_0000, 2, 8), (0x2000_0010, 0, 16)]);
    }

    #[test]
    fn skips_non_load_and_empty_segments() {
        let mut b = arm();
        let abi_tag = note(b"GNU\0", 1, &[0; 4]);
        b.phs = vec![note_ph(&abi_tag), Ph::load(0x100, 0x100, &[], 0)];
        assert_eq!(Image::from_elf(&b.build()).unwrap().segments(), []);
    }

    /// A `PT_NOTE` segment with `data`.
    fn note_ph(data: &[u8]) -> Ph {
        let mut ph = Ph::load(0, 0, data, 0);
        ph.p_type = PT_NOTE;
        ph
    }

    /// One note: name (with its NUL), type and descriptor, each padded to 4 bytes.
    fn note(name: &[u8], n_type: u32, desc: &[u8]) -> Vec<u8> {
        let pad = |v: &[u8]| [v, &[0; 3][..(4 - v.len() % 4) % 4]].concat();
        let word = |n: usize| u32::try_from(n).unwrap().to_le_bytes();
        let sizes = [word(name.len()), word(desc.len()), n_type.to_le_bytes()];
        [sizes.concat(), pad(name), pad(desc)].concat()
    }

    #[test]
    fn the_build_id_is_the_gnu_build_id_note_among_the_notes_of_the_file() {
        let id = [0xde, 0xad, 0xbe, 0xef, 0x01];
        let abi_tag = note(b"GNU\0", 1, &[0; 16]);
        let foreign = note(b"ABC\0", 3, &[9, 9, 9, 9]);
        let build_id = note(b"GNU\0", 3, &id);
        let mut b = arm();
        b.phs = vec![
            Ph::load(0x100, 0x100, &[7; 4], 4),
            note_ph(&[abi_tag, foreign, build_id].concat()),
        ];
        let image = Image::from_elf(&b.build()).unwrap();
        assert_eq!(image.build_id(), Some(id.as_slice()));
        b.phs.truncate(1);
        assert_eq!(Image::from_elf(&b.build()).unwrap().build_id(), None);
    }

    #[test]
    fn a_malformed_note_segment_is_malformed() {
        let mut b = arm();
        b.phs = vec![note_ph(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12])];
        assert!(malformed_err(Image::from_elf(&b.build())));
        b.phs = vec![note_ph(&[1, 2, 3])];
        assert!(malformed_err(Image::from_elf(&b.build())));
        let mut outside = note_ph(&[]);
        outside.filesz = Some(0x1000);
        b.phs = vec![outside];
        assert!(malformed_err(Image::from_elf(&b.build())));
    }

    #[test]
    fn collects_named_defined_symbols_with_kind() {
        let mut b = arm();
        let global = |t| (STB_GLOBAL << 4) | t;
        b.syms = vec![
            TSym::new("main", 0x0800_0101, 16, global(STT_FUNC), 1),
            TSym::new("counter", 0x2000_0000, 4, global(STT_OBJECT), 2),
            TSym::new("_estack", 0x2004_0000, 0, global(STT_NOTYPE), SHN_ABS),
            TSym::new("puts", 0, 0, global(STT_FUNC), SHN_UNDEF),
            TSym::new("", 0x10, 0, global(STT_OBJECT), 1),
            TSym::new("", 0x0800_0000, 0, (STB_LOCAL << 4) | STT_SECTION, 1),
            TSym::new("main.c", 0, 0, (STB_LOCAL << 4) | STT_FILE, SHN_ABS),
        ];
        let img = Image::from_elf(&b.build()).unwrap();
        let syms: Vec<(&str, u32, u32, SymbolKind)> = img
            .symbols()
            .iter()
            .map(|s| (s.name.as_str(), s.addr.get(), s.size, s.kind))
            .collect();
        assert_eq!(
            syms,
            [
                ("main", 0x0800_0101, 16, SymbolKind::Function),
                ("counter", 0x2000_0000, 4, SymbolKind::Object),
                ("_estack", 0x2004_0000, 0, SymbolKind::Other),
            ]
        );
    }

    #[test]
    fn file_without_section_headers_has_no_symbols() {
        let mut b = arm();
        b.with_sections = false;
        assert_eq!(Image::from_elf(&b.build()).unwrap().symbols(), []);
    }

    #[test]
    fn rejects_non_elf32_input() {
        assert!(malformed_err(Image::from_elf(b"not an elf")));
        let mut elf64 = arm().build();
        elf64[4] = 2; // ELFCLASS64
        assert!(malformed_err(Image::from_elf(&elf64)));
        let mut bad_data = arm().build();
        bad_data[5] = 3; // invalid EI_DATA
        assert!(malformed_err(Image::from_elf(&bad_data)));
    }

    #[test]
    fn rejects_big_endian_files() {
        let mut be = arm().build();
        be[5] = 2; // ELFDATA2MSB
        assert_eq!(Image::from_elf(&be), Err(LoadError::BigEndian));
    }

    #[test]
    fn rejects_other_machines_and_non_executables() {
        assert_eq!(
            Image::from_elf(&ElfBuilder::new(EM_RISCV).build()),
            Err(LoadError::UnsupportedMachine(EM_RISCV))
        );
        let mut b = arm();
        b.e_type = ET_DYN;
        assert_eq!(
            Image::from_elf(&b.build()),
            Err(LoadError::NotExecutable(ET_DYN))
        );
    }

    #[test]
    fn rejects_program_headers_outside_the_file() {
        let mut b = arm();
        b.phs = vec![Ph::load(0, 0, &[0; 4], 4)];
        b.phoff = Some(0xFFFF);
        assert!(malformed_err(Image::from_elf(&b.build())));
    }

    #[test]
    fn rejects_segment_data_outside_the_file() {
        let mut b = arm();
        let mut ph = Ph::load(0, 0, &[0; 4], 4);
        ph.filesz = Some(0x10_0000);
        ph.memsz = 0x10_0000;
        b.phs = vec![Ph::load(0x100, 0x100, &[], 4), ph];
        assert_eq!(
            Image::from_elf(&b.build()),
            Err(LoadError::SegmentOutsideFile { index: 1 })
        );
    }

    #[test]
    fn rejects_file_size_larger_than_memory_size() {
        let mut b = arm();
        b.phs = vec![Ph::load(0, 0, &[0; 8], 4)];
        assert_eq!(
            Image::from_elf(&b.build()),
            Err(LoadError::FileSizeExceedsMemSize { index: 0 })
        );
    }

    #[test]
    fn rejects_segments_past_the_address_space() {
        let mut b = arm();
        b.phs = vec![Ph::load(0xFFFF_FFF0, 0xFFFF_FFF0, &[], 0x20)];
        assert_eq!(
            Image::from_elf(&b.build()),
            Err(LoadError::AddressOverflow { index: 0 })
        );
    }

    #[test]
    fn rejects_overlapping_load_addresses() {
        let mut b = arm();
        b.phs = vec![
            Ph::load(0x0800_0000, 0x0800_0000, &[0; 8], 8),
            Ph::load(0x2000_0000, 0x0800_0004, &[0; 4], 4),
        ];
        assert_eq!(
            Image::from_elf(&b.build()),
            Err(LoadError::Overlap {
                first: 0,
                second: 1
            })
        );
    }

    #[test]
    fn rejects_malformed_section_and_symbol_tables() {
        let mut b = arm();
        b.shoff = Some(0xFFFF);
        assert!(malformed_err(Image::from_elf(&b.build())));
        let mut b = arm();
        b.strtab_link = Some(9); // .symtab sh_link names a missing section
        assert!(malformed_err(Image::from_elf(&b.build())));
        let mut b = arm();
        b.syms = vec![TSym::new("x", 0, 0, STT_OBJECT, 1)];
        b.name_offset = Some(0xFFFF); // st_name beyond .strtab
        assert!(malformed_err(Image::from_elf(&b.build())));
    }

    #[test]
    fn input_need_not_be_aligned() {
        let mut b = arm();
        b.phs = vec![Ph::load(0x100, 0x100, &[7], 1)];
        b.syms = vec![TSym::new("x", 4, 0, STT_OBJECT, 1)];
        let mut shifted = vec![0u8];
        shifted.extend(b.build());
        let img = Image::from_elf(&shifted[1..]).unwrap();
        assert_eq!(img.segments()[0].data(), [7]);
        assert_eq!(img.symbols()[0].name, "x");
    }
}
