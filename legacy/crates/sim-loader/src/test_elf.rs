//! Test fixture (feature `test-elf`): a minimal ELF32 little-endian executable writer.
//!
//! It has knobs for malformed files. Program headers follow the ELF header; segment data follows the program headers back
//! to back.

pub use object::elf::EM_ARM;
use object::elf::{ET_EXEC, PT_LOAD, SHT_STRTAB, SHT_SYMTAB};

const EHDR: usize = 52;
const PHDR: usize = 32;
const SHDR: usize = 40;
const SYM: usize = 16;
const SHSTRTAB: &[u8] = b"\0.symtab\0.strtab\0.shstrtab\0";

/// One program header.
#[derive(Debug)]
pub struct Ph {
    /// `p_type`.
    pub p_type: u32,
    /// `p_vaddr`.
    pub vaddr: u32,
    /// `p_paddr`.
    pub paddr: u32,
    /// Segment bytes in the file.
    pub data: Vec<u8>,
    /// `p_filesz` if it should differ from `data.len()`.
    pub filesz: Option<u32>,
    /// `p_memsz`.
    pub memsz: u32,
}

impl Ph {
    /// A `PT_LOAD` segment.
    #[must_use]
    pub fn load(vaddr: u32, paddr: u32, data: &[u8], memsz: u32) -> Self {
        Self {
            p_type: PT_LOAD,
            vaddr,
            paddr,
            data: data.to_vec(),
            filesz: None,
            memsz,
        }
    }
}

/// One `.symtab` entry.
#[derive(Debug)]
pub struct Sym {
    name: &'static str,
    value: u32,
    size: u32,
    info: u8,
    shndx: u16,
}

impl Sym {
    /// A symbol: `st_name` (as text), `st_value`, `st_size`, `st_info`, `st_shndx`.
    #[must_use]
    pub fn new(name: &'static str, value: u32, size: u32, info: u8, shndx: u16) -> Self {
        Self {
            name,
            value,
            size,
            info,
            shndx,
        }
    }
}

/// An ELF file under construction.
///
/// Section layout when `with_sections`: null, `.symtab` (link → 2),
/// `.strtab`, `.shstrtab` (`e_shstrndx`). Lengths and offsets saturate at `u32::MAX` (`u16::MAX` for the
/// program header count): a test file never comes close.
#[derive(Debug)]
pub struct ElfBuilder {
    /// `e_machine`.
    pub machine: u16,
    /// `e_type` (default `ET_EXEC`).
    pub e_type: u16,
    /// `e_entry`.
    pub entry: u32,
    /// Program headers.
    pub phs: Vec<Ph>,
    /// `.symtab` entries after the null symbol.
    pub syms: Vec<Sym>,
    /// Append the section headers and tables (default `true`).
    pub with_sections: bool,
    /// `e_phoff` if it should differ from the real offset.
    pub phoff: Option<u32>,
    /// `e_shoff` if it should differ from the real offset.
    pub shoff: Option<u32>,
    /// `.symtab` `sh_link` if it should differ from the `.strtab` index.
    pub strtab_link: Option<u32>,
    /// `st_name` of every symbol if it should differ from the real offset.
    pub name_offset: Option<u32>,
}

impl ElfBuilder {
    /// An empty executable for `machine`: no segments, no symbols, with sections.
    #[must_use]
    pub fn new(machine: u16) -> Self {
        Self {
            machine,
            e_type: ET_EXEC,
            entry: 0,
            phs: vec![],
            syms: vec![],
            with_sections: true,
            phoff: None,
            shoff: None,
            strtab_link: None,
            name_offset: None,
        }
    }

    /// The file bytes.
    #[must_use]
    pub fn build(&self) -> Vec<u8> {
        let mut out = vec![0u8; EHDR + PHDR * self.phs.len()];
        out[..4].copy_from_slice(b"\x7fELF");
        out[4] = 1; // ELFCLASS32
        out[5] = 1; // ELFDATA2LSB
        out[6] = 1; // EV_CURRENT
        put16(&mut out, 16, self.e_type);
        put16(&mut out, 18, self.machine);
        put32(&mut out, 20, 1);
        put32(&mut out, 24, self.entry);
        put32(&mut out, 28, self.phoff.unwrap_or(len32(EHDR)));
        put16(&mut out, 40, 52);
        put16(&mut out, 42, 32);
        put16(
            &mut out,
            44,
            u16::try_from(self.phs.len()).unwrap_or(u16::MAX),
        );
        for (i, ph) in self.phs.iter().enumerate() {
            let at = EHDR + PHDR * i;
            let offset = len32(out.len());
            put32(&mut out, at, ph.p_type);
            put32(&mut out, at + 4, offset);
            put32(&mut out, at + 8, ph.vaddr);
            put32(&mut out, at + 12, ph.paddr);
            put32(&mut out, at + 16, ph.filesz.unwrap_or(len32(ph.data.len())));
            put32(&mut out, at + 20, ph.memsz);
            put32(&mut out, at + 24, 7);
            put32(&mut out, at + 28, 4);
            out.extend_from_slice(&ph.data);
        }
        if self.with_sections {
            self.append_sections(&mut out);
        }
        out
    }

    fn append_sections(&self, out: &mut Vec<u8>) {
        let mut strtab = vec![0u8];
        let mut symtab = vec![0u8; SYM]; // null symbol
        for s in &self.syms {
            let mut e = [0u8; SYM];
            put32(&mut e, 0, self.name_offset.unwrap_or(len32(strtab.len())));
            put32(&mut e, 4, s.value);
            put32(&mut e, 8, s.size);
            e[12] = s.info;
            put16(&mut e, 14, s.shndx);
            symtab.extend_from_slice(&e);
            strtab.extend_from_slice(s.name.as_bytes());
            strtab.push(0);
        }
        out.resize(out.len().next_multiple_of(4), 0);
        let symtab_off = len32(out.len());
        out.extend_from_slice(&symtab);
        let strtab_off = len32(out.len());
        out.extend_from_slice(&strtab);
        let shstrtab_off = len32(out.len());
        out.extend_from_slice(SHSTRTAB);
        out.resize(out.len().next_multiple_of(4), 0);
        let shoff = len32(out.len());
        put32(out, 32, self.shoff.unwrap_or(shoff));
        put16(out, 46, 40);
        put16(out, 48, 4);
        put16(out, 50, 3);
        let mut sh = [0u8; 4 * SHDR];
        let sym = SHDR;
        put32(&mut sh, sym, 1);
        put32(&mut sh, sym + 4, SHT_SYMTAB);
        put32(&mut sh, sym + 16, symtab_off);
        put32(&mut sh, sym + 20, len32(symtab.len()));
        put32(&mut sh, sym + 24, self.strtab_link.unwrap_or(2));
        put32(&mut sh, sym + 28, 1);
        put32(&mut sh, sym + 32, 4);
        put32(&mut sh, sym + 36, len32(SYM));
        let str_ = 2 * SHDR;
        put32(&mut sh, str_, 9);
        put32(&mut sh, str_ + 4, SHT_STRTAB);
        put32(&mut sh, str_ + 16, strtab_off);
        put32(&mut sh, str_ + 20, len32(strtab.len()));
        put32(&mut sh, str_ + 32, 1);
        let shstr = 3 * SHDR;
        put32(&mut sh, shstr, 17);
        put32(&mut sh, shstr + 4, SHT_STRTAB);
        put32(&mut sh, shstr + 16, shstrtab_off);
        put32(&mut sh, shstr + 20, len32(SHSTRTAB.len()));
        put32(&mut sh, shstr + 32, 1);
        out.extend_from_slice(&sh);
    }
}

fn len32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn put16(buf: &mut [u8], at: usize, v: u16) {
    buf[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put32(buf: &mut [u8], at: usize, v: u32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
