//! The ELF loader on files the tests write with `object`'s writer (no binary fixtures): segments at their physical
//! addresses, a load address apart from the run address, segments without file bytes, segments outside one region,
//! the header's checks, and the symbols. The ELF constants are the System V ABI's, as `object::elf` names them.

use object::Endianness;
use object::elf::{
    EM_ARM, EM_RISCV, ET_DYN, ET_EXEC, ET_REL, PF_R, PT_LOAD, PT_NOTE, SHF_ALLOC, SHF_EXECINSTR,
    SHN_ABS, SHN_UNDEF, SHT_PROGBITS, STB_GLOBAL, STB_LOCAL, STB_WEAK, STT_FUNC, STT_NOTYPE,
    STT_OBJECT,
};
use object::write::StringId;
use object::write::elf::{FileHeader, ProgramHeader, SectionHeader, Sym, Writer};
use sim::elf::{ElfError, Image, Region, load};

/// A program header and its file bytes.
#[derive(Clone)]
struct Segment {
    p_type: u32,
    vaddr: u32,
    paddr: u32,
    bytes: Vec<u8>,
    memsz: u32,
    /// `p_offset`, when it isn't where the bytes are written.
    offset: Option<u32>,
}

impl Segment {
    /// A `PT_LOAD` segment run at `vaddr`, loaded at `paddr`.
    fn load(vaddr: u32, paddr: u32, bytes: &[u8], memsz: u32) -> Self {
        Self {
            p_type: PT_LOAD,
            vaddr,
            paddr,
            bytes: bytes.to_vec(),
            memsz,
            offset: None,
        }
    }
}

/// A symbol: its name, value, type (`STT_*`), section index (1, the file's one section, `SHN_UNDEF`, or `SHN_ABS`),
/// and binding (`STB_*`).
struct Symbol {
    name: &'static str,
    value: u32,
    kind: u8,
    shndx: u16,
    bind: u8,
}

impl Symbol {
    /// A global symbol.
    const fn global(name: &'static str, value: u32, kind: u8, shndx: u16) -> Self {
        Self {
            name,
            value,
            kind,
            shndx,
            bind: STB_GLOBAL,
        }
    }
}

/// What the test writes: the class and endianness of the file, its type and machine, its segments and symbols.
struct File {
    is_64: bool,
    endian: Endianness,
    e_type: u16,
    machine: u16,
    segments: Vec<Segment>,
    symbols: Vec<Symbol>,
}

impl File {
    /// An ELF32 little-endian Arm executable of `segments`, without symbols.
    fn arm(segments: Vec<Segment>) -> Self {
        Self {
            is_64: false,
            endian: Endianness::Little,
            e_type: ET_EXEC,
            machine: EM_ARM,
            segments,
            symbols: Vec::new(),
        }
    }

    /// The file's bytes: the header, the program headers, the segments' bytes, then the sections `.text` (empty, the
    /// symbols' section), `.symtab`, `.strtab`, and `.shstrtab`.
    fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut w = Writer::new(self.endian, self.is_64, &mut out);
        w.reserve_file_header();
        w.reserve_program_headers(u32::try_from(self.segments.len()).unwrap());
        let offsets: Vec<usize> = self
            .segments
            .iter()
            .map(|s| w.reserve(s.bytes.len(), 4))
            .collect();
        let text_name = w.add_section_name(b".text");
        w.reserve_null_section_index();
        w.reserve_section_index();
        let names: Vec<_> = self
            .symbols
            .iter()
            .map(|s| w.add_string(s.name.as_bytes()))
            .collect();
        w.reserve_null_symbol_index();
        for _ in &self.symbols {
            w.reserve_symbol_index(None);
        }
        w.reserve_symtab_section_index();
        w.reserve_strtab_section_index();
        w.reserve_shstrtab_section_index();
        w.reserve_symtab();
        w.reserve_strtab();
        w.reserve_shstrtab();
        w.reserve_section_headers();

        w.write_file_header(&FileHeader {
            os_abi: 0,
            abi_version: 0,
            e_type: self.e_type,
            e_machine: self.machine,
            e_entry: 0,
            e_flags: 0,
        })
        .unwrap();
        self.write_segments(&mut w, &offsets);
        self.write_symbols(&mut w, &names);
        w.write_strtab();
        w.write_shstrtab();
        w.write_null_section_header();
        w.write_section_header(&SectionHeader {
            name: Some(text_name),
            sh_type: SHT_PROGBITS,
            sh_flags: (SHF_ALLOC | SHF_EXECINSTR).into(),
            sh_addr: 0,
            sh_offset: 0,
            sh_size: 0,
            sh_link: 0,
            sh_info: 0,
            sh_addralign: 2,
            sh_entsize: 0,
        });
        // sh_info: one past the last local symbol, the null symbol counted.
        let locals = self.symbols.iter().filter(|s| s.bind == STB_LOCAL).count();
        w.write_symtab_section_header(1 + u32::try_from(locals).unwrap());
        w.write_strtab_section_header();
        w.write_shstrtab_section_header();
        out
    }

    /// The program headers, then the segments' bytes at `offsets`.
    fn write_segments(&self, w: &mut Writer<'_>, offsets: &[usize]) {
        w.write_align_program_headers();
        for (s, &offset) in self.segments.iter().zip(offsets) {
            w.write_program_header(&ProgramHeader {
                p_type: s.p_type,
                p_flags: PF_R,
                p_offset: s.offset.map_or(offset as u64, u64::from),
                p_vaddr: s.vaddr.into(),
                p_paddr: s.paddr.into(),
                p_filesz: s.bytes.len() as u64,
                p_memsz: s.memsz.into(),
                p_align: 4,
            });
        }
        for s in &self.segments {
            w.write_align(4);
            w.write(&s.bytes);
        }
    }

    /// The symbol table, the symbols' names at `names`.
    fn write_symbols(&self, w: &mut Writer<'_>, names: &[StringId]) {
        w.write_null_symbol();
        for (s, &name) in self.symbols.iter().zip(names) {
            w.write_symbol(&Sym {
                name: Some(name),
                section: None,
                st_info: (s.bind << 4) | s.kind,
                st_other: 0,
                st_shndx: s.shndx,
                st_value: s.value.into(),
                st_size: 0,
            });
        }
    }
}

const FLASH: u32 = 0x0800_0000;
const RAM: u32 = 0x2000_0000;

/// The bytes of a flash, 0x100, and of a RAM, 0x40.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Memory {
    flash: Vec<u8>,
    ram: Vec<u8>,
}

/// The flash and the RAM, both zero.
fn memory() -> Memory {
    Memory {
        flash: vec![0; 0x100],
        ram: vec![0; 0x40],
    }
}

/// Loads `elf` for `machine` into the regions of `memory`.
fn load_into(elf: &[u8], machine: u16, memory: &mut Memory) -> Result<Image, ElfError> {
    let mut regions = [
        Region {
            base: FLASH,
            bytes: &mut memory.flash,
        },
        Region {
            base: RAM,
            bytes: &mut memory.ram,
        },
    ];
    load(elf, machine, &mut regions)
}

fn word(memory: &Memory, addr: u32) -> u32 {
    let (bytes, at) = if addr >= RAM {
        (&memory.ram, addr - RAM)
    } else {
        (&memory.flash, addr - FLASH)
    };
    let at = at as usize;
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// Loads `file` into `memory()`.
fn loaded(file: &File) -> Memory {
    let mut memory = memory();
    load_into(&file.write(), EM_ARM, &mut memory).unwrap();
    memory
}

/// The error of loading `file` into `memory()`.
fn error(file: &File) -> ElfError {
    load_into(&file.write(), EM_ARM, &mut memory()).unwrap_err()
}

#[test]
fn a_segment_is_written_at_its_physical_address_also_into_a_read_only_region() {
    let file = File::arm(vec![
        Segment::load(FLASH, FLASH, &[1, 2, 3, 4, 5], 8),
        Segment::load(RAM + 0x20, RAM + 0x20, &[9, 9], 8),
    ]);
    let space = loaded(&file);
    assert_eq!(word(&space, FLASH), 0x0403_0201);
    assert_eq!(word(&space, FLASH + 4), 0x05);
    assert_eq!(word(&space, RAM + 0x20), 0x0909);
    assert_eq!(word(&space, RAM + 0x24), 0);
}

/// `.data` runs in RAM and is loaded in flash after the code (the benchmarks' `sections.ld`, `>RAM AT>FLASH`): its
/// bytes go to its load address, the physical one, and the RAM stays zero until the startup code copies them.
#[test]
fn a_load_address_apart_from_the_run_address_gets_the_bytes() {
    let file = File::arm(vec![
        Segment::load(FLASH, FLASH, &[1, 2, 3, 4], 4),
        Segment::load(RAM, FLASH + 4, &[5, 6, 7, 8], 0x10),
    ]);
    let space = loaded(&file);
    assert_eq!(word(&space, FLASH), 0x0403_0201);
    assert_eq!(word(&space, FLASH + 4), 0x0807_0605);
    for addr in (RAM..RAM + 0x40).step_by(4) {
        assert_eq!(word(&space, addr), 0, "{addr:#x}");
    }
}

/// A segment without file bytes, `.bss` or a heap, is skipped wherever its load address is: GNU ld may give it one
/// outside every region.
#[test]
fn a_segment_without_file_bytes_is_skipped() {
    let file = File::arm(vec![
        Segment::load(RAM, 0x9000_0000, &[], 0x100),
        Segment::load(RAM, RAM, &[], 0x40),
    ]);
    assert_eq!(loaded(&file), memory());
}

#[test]
fn only_load_segments_are_loaded() {
    let mut note = Segment::load(0, 0x9000_0000, &[1, 2, 3, 4], 4);
    note.p_type = PT_NOTE;
    let file = File::arm(vec![note, Segment::load(RAM, RAM, &[7], 1)]);
    let space = loaded(&file);
    assert_eq!(word(&space, RAM), 7);
}

#[test]
fn a_segment_across_two_regions_is_an_error() {
    let file = File::arm(vec![
        Segment::load(FLASH, FLASH, &[1], 1),
        Segment::load(FLASH + 0xFC, FLASH + 0xFC, &[0; 8], 8),
    ]);
    let (mut low, mut high) = (vec![0; 0x100], vec![0; 0x100]);
    let mut regions = [
        Region {
            base: FLASH,
            bytes: &mut low,
        },
        Region {
            base: FLASH + 0x100,
            bytes: &mut high,
        },
    ];
    assert_eq!(
        load(&file.write(), EM_ARM, &mut regions),
        Err(ElfError::OutsideRegions {
            index: 1,
            addr: FLASH + 0xFC
        })
    );
}

#[test]
fn a_segment_outside_every_region_is_an_error() {
    for addr in [0x1000_0000, RAM + 0x3E, FLASH - 1] {
        let file = File::arm(vec![Segment::load(addr, addr, &[0; 4], 4)]);
        assert_eq!(
            error(&file),
            ElfError::OutsideRegions { index: 0, addr },
            "{addr:#x}"
        );
    }
}

#[test]
fn a_segment_with_more_bytes_in_the_file_than_in_memory_is_an_error() {
    let file = File::arm(vec![
        Segment::load(RAM, RAM, &[1], 1),
        Segment::load(RAM, RAM, &[1, 2, 3, 4], 2),
    ]);
    assert_eq!(error(&file), ElfError::FileSizeExceedsMemSize { index: 1 });
}

#[test]
fn a_segment_outside_the_file_is_an_error() {
    let mut segment = Segment::load(RAM, RAM, &[1, 2, 3, 4], 4);
    segment.offset = Some(0x10_0000);
    assert_eq!(
        error(&File::arm(vec![segment])),
        ElfError::SegmentOutsideFile { index: 0 }
    );
}

/// The header's checks: an ELF file (the magic number), ELF32 (`ELFCLASS32`), little-endian (`ELFDATA2LSB`), an
/// executable (`ET_EXEC`).
#[test]
fn a_bad_header_is_an_error() {
    let not_elf = load_into(b"not an ELF file at all, just text", EM_ARM, &mut memory());
    assert!(
        matches!(not_elf, Err(ElfError::Malformed(_))),
        "{not_elf:?}"
    );
    let mut elf64 = File::arm(Vec::new());
    elf64.is_64 = true;
    let elf64 = load_into(&elf64.write(), EM_ARM, &mut memory());
    assert!(matches!(elf64, Err(ElfError::Malformed(_))), "{elf64:?}");
    let mut big = File::arm(Vec::new());
    big.endian = Endianness::Big;
    assert_eq!(error(&big), ElfError::BigEndian);
    for e_type in [ET_REL, ET_DYN] {
        let mut file = File::arm(Vec::new());
        file.e_type = e_type;
        assert_eq!(error(&file), ElfError::NotExecutable(e_type));
    }
}

#[test]
fn a_file_for_another_machine_is_an_error() {
    let mut file = File::arm(vec![Segment::load(RAM, RAM, &[1], 1)]);
    file.machine = EM_RISCV;
    assert_eq!(
        error(&file),
        ElfError::Machine {
            expected: EM_ARM,
            found: EM_RISCV
        }
    );
    let mut memory = memory();
    assert!(load_into(&file.write(), EM_RISCV, &mut memory).is_ok());
    assert_eq!(word(&memory, RAM), 1);
}

/// A function symbol's value has the Thumb bit, bit 0, set for Thumb code (the Arm ELF ABI, aaelf32, "Symbol
/// Values"; not in sources/manifest.toml); the image gives the address, bit 0 clear (the note's `Image::symbol`).
/// Other symbols keep their value; undefined ones aren't there.
#[test]
fn symbols_give_their_value_and_a_function_its_address() {
    let mut file = File::arm(Vec::new());
    file.symbols = vec![
        Symbol::global("main", FLASH + 0x101, STT_FUNC, 1),
        Symbol::global("table", RAM + 1, STT_OBJECT, 1),
        Symbol::global("_estack", RAM + 0x8000, STT_NOTYPE, SHN_ABS),
        Symbol::global("puts", 0, STT_FUNC, SHN_UNDEF),
    ];
    let image = load_into(&file.write(), EM_ARM, &mut memory()).unwrap();
    assert_eq!(image.symbol("main"), Some(FLASH + 0x100));
    assert_eq!(image.symbol("table"), Some(RAM + 1));
    assert_eq!(image.symbol("_estack"), Some(RAM + 0x8000));
    assert_eq!(image.symbol("puts"), None);
    assert_eq!(image.symbol("absent"), None);
}

/// The symbol table holds the local symbols before the others (System V gABI, "Symbol Table"), so a `static` of a
/// name a global or weak symbol also has comes first; the image gives the global or weak one. A local symbol alone
/// is given.
#[test]
fn a_global_or_weak_symbol_wins_over_a_local_one_of_its_name() {
    let local = |name, value| Symbol {
        bind: STB_LOCAL,
        ..Symbol::global(name, value, STT_OBJECT, 1)
    };
    let mut file = File::arm(Vec::new());
    file.symbols = vec![
        local("counter", RAM),
        local("handler", FLASH + 0x10),
        local("only_local", RAM + 8),
        Symbol::global("counter", RAM + 4, STT_OBJECT, 1),
        Symbol {
            bind: STB_WEAK,
            ..Symbol::global("handler", FLASH + 0x21, STT_FUNC, 1)
        },
    ];
    let image = load_into(&file.write(), EM_ARM, &mut memory()).unwrap();
    assert_eq!(image.symbol("counter"), Some(RAM + 4));
    assert_eq!(image.symbol("handler"), Some(FLASH + 0x20));
    assert_eq!(image.symbol("only_local"), Some(RAM + 8));
}

#[test]
fn errors_say_what_is_wrong() {
    let cases = [
        (ElfError::BigEndian, "a big-endian ELF file"),
        (ElfError::NotExecutable(1), "ELF type 1, not an executable"),
        (
            ElfError::Machine {
                expected: 40,
                found: 243,
            },
            "ELF machine 243, not 40",
        ),
        (
            ElfError::SegmentOutsideFile { index: 2 },
            "the segment of program header 2 lies outside the file",
        ),
        (
            ElfError::FileSizeExceedsMemSize { index: 2 },
            "the segment of program header 2 has more bytes in the file than in memory",
        ),
        (
            ElfError::OutsideRegions {
                index: 2,
                addr: 0x10,
            },
            "the segment of program header 2 at 0x00000010 isn't inside one region",
        ),
    ];
    for (error, text) in cases {
        assert_eq!(error.to_string(), text);
    }
    let not_elf = load_into(b"no", EM_ARM, &mut memory()).unwrap_err();
    assert!(
        not_elf.to_string().starts_with("malformed ELF32 file: "),
        "{not_elf}"
    );
}

/// Writes `value` little-endian at `offset` of `bytes`.
fn patch(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

/// The offset of field `field` of section header `index`: `e_shoff`, at offset 32 of the ELF32 header, plus 40
/// bytes a header (the System V ABI's ELF32 header and section header).
fn section_field(bytes: &[u8], index: usize, field: usize) -> usize {
    let shoff = u32::from_le_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]);
    shoff as usize + 40 * index + field
}

/// A file whose program headers, section headers, symbol table, or symbol names lie outside the file is malformed:
/// `e_phoff` (offset 28) and `e_shoff` (offset 32) past the end; the symbol table's `sh_offset` (field 16 of
/// section 2) past the end; the string table's `sh_size` (field 20 of section 3) 1, short of the names.
#[test]
fn tables_outside_the_file_are_malformed() {
    let mut file = File::arm(vec![Segment::load(RAM, RAM, &[1], 1)]);
    file.symbols = vec![Symbol::global("main", FLASH + 1, STT_FUNC, 1)];
    let bytes = file.write();
    let symtab = section_field(&bytes, 2, 16);
    let strtab = section_field(&bytes, 3, 20);
    for (offset, value) in [
        (28, 0x10_0000),
        (32, 0x10_0000),
        (symtab, 0x10_0000),
        (strtab, 1),
    ] {
        let mut broken = bytes.clone();
        patch(&mut broken, offset, value);
        let result = load_into(&broken, EM_ARM, &mut memory());
        assert!(
            matches!(result, Err(ElfError::Malformed(_))),
            "{offset}: {result:?}"
        );
    }
    assert!(load_into(&bytes, EM_ARM, &mut memory()).is_ok());
}

/// The loader checks every segment's place before it writes one: a segment outside every region after one that fits
/// leaves the regions as they were.
#[test]
fn an_error_leaves_the_regions_untouched() {
    let file = File::arm(vec![
        Segment::load(FLASH, FLASH, &[1, 2, 3, 4], 4),
        Segment::load(RAM, RAM, &[5, 6, 7, 8], 4),
        Segment::load(0x1000_0000, 0x1000_0000, &[9], 1),
    ]);
    let mut memory = memory();
    assert_eq!(
        load_into(&file.write(), EM_ARM, &mut memory),
        Err(ElfError::OutsideRegions {
            index: 2,
            addr: 0x1000_0000
        })
    );
    assert_eq!(memory, self::memory());
}
