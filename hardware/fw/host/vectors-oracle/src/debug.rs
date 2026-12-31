//! The debugger's raw accesses over fw-host's [`Target`] port: `DHCSR`, `DCRSR`, `DCRDR`, `DEMCR`, and `AIRCR` as words, never
//! probe-rs's core state machine; the halt at reset, the release, and the board's guard.

use crate::Error;
use crate::wall::Deadline;
use fw_host::hardware_test::swd::Target;
use std::time::Duration;

pub(crate) const DHCSR: u32 = 0xE000_EDF0;
pub(crate) const DCRSR: u32 = 0xE000_EDF4;
pub(crate) const DCRDR: u32 = 0xE000_EDF8;
pub(crate) const DEMCR: u32 = 0xE000_EDFC;
pub(crate) const AIRCR: u32 = 0xE000_ED0C;
pub(crate) const ICSR: u32 = 0xE000_ED04;
/// `FLASH_OPTR`, read only: TZEN (bit 31) and RDP (bits 7:0) [RM0456 r7 §7.9.13 p.342].
pub(crate) const FLASH_OPTR: u32 = 0x4002_2040;
pub(crate) const DBGMCU_IDCODE: u32 = 0xE004_4000;

pub(crate) const DBGKEY: u32 = 0xA05F << 16;
pub(crate) const C_DEBUGEN: u32 = 1;
pub(crate) const C_HALT: u32 = 1 << 1;
pub(crate) const C_STEP: u32 = 1 << 2;
pub(crate) const C_MASKINTS: u32 = 1 << 3;
pub(crate) const S_REGRDY: u32 = 1 << 16;
pub(crate) const S_HALT: u32 = 1 << 17;
/// `DHCSR.S_SLEEP`: the PE sleeps [DDI0553 rB.z §D1.2.39 p.1534].
pub(crate) const S_SLEEP: u32 = 1 << 18;
pub(crate) const S_LOCKUP: u32 = 1 << 19;
pub(crate) const S_RESET_ST: u32 = 1 << 25;
pub(crate) const VC_CORERESET: u32 = 1;
/// `AIRCR`'s key and `SYSRESETREQ`.
pub(crate) const SYSRESETREQ: u32 = 0x05FA_0004;

/// `DCRSR`'s REGSEL values [DDI0553 rB.z §D1.2.34].
pub(crate) mod reg {
    pub(crate) const SP: u32 = 13;
    pub(crate) const PC: u32 = 15;
    pub(crate) const XPSR: u32 = 0x10;
    /// CONTROL, `FAULTMASK`, `BASEPRI`, `PRIMASK`.
    pub(crate) const EXTRA: u32 = 0x14;
    pub(crate) const MSPLIM: u32 = 0x1E;
    pub(crate) const PSPLIM: u32 = 0x1F;
    pub(crate) const FPSCR: u32 = 0x21;
    /// S0; the others follow it.
    pub(crate) const S0: u32 = 0x40;
}

/// How long a halt, a reset, or a register transfer may take.
pub(crate) const TIMEOUT: Duration = Duration::from_millis(500);

/// The raw accesses to an attachment.
pub(crate) struct Debug<'t, T: Target> {
    pub(crate) t: &'t mut T,
}

fn port<E: Into<Box<dyn std::error::Error + Send + Sync>>>(e: E) -> Error {
    Error::Port(e.into().to_string())
}

impl<T: Target> Debug<'_, T> {
    pub(crate) fn r32(&mut self, a: u32) -> Result<u32, Error> {
        self.t.read_u32(a).map_err(port)
    }

    pub(crate) fn w32(&mut self, a: u32, v: u32) -> Result<(), Error> {
        self.t.write(a, &v.to_le_bytes()).map_err(port)
    }

    pub(crate) fn write(&mut self, a: u32, data: &[u8]) -> Result<(), Error> {
        self.t.write(a, data).map_err(port)
    }

    /// `n` words from `a`, in one block.
    pub(crate) fn words(&mut self, a: u32, n: usize) -> Result<Vec<u32>, Error> {
        let mut b = vec![0; 4 * n];
        self.t.read(a, &mut b).map_err(port)?;
        Ok(b.chunks(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect())
    }

    pub(crate) fn write_words(&mut self, a: u32, w: &[u32]) -> Result<(), Error> {
        let b: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
        self.write(a, &b)
    }

    /// `DHCSR`, `DCRSR`, and `DCRDR` in one read.
    pub(crate) fn status(&mut self) -> Result<[u32; 3], Error> {
        let w = self.words(DHCSR, 3)?;
        Ok([w[0], w[1], w[2]])
    }

    /// Writes a core register: `DCRDR`, then `DCRSR`; the next transaction comes after the transfer.
    pub(crate) fn reg_write(&mut self, sel: u32, v: u32) -> Result<(), Error> {
        self.w32(DCRDR, v)?;
        self.w32(DCRSR, 1 << 16 | sel)
    }

    /// Reads a core register: `DCRSR`, then `DHCSR` to `DCRDR` in one read; with `DHCSR`.
    pub(crate) fn reg_read(&mut self, sel: u32) -> Result<(u32, u32), Error> {
        self.w32(DCRSR, sel)?;
        let s = self.status()?;
        if s[0] & S_REGRDY == 0 {
            return Err(Error::Board(format!(
                "register {sel:#x}: no S_REGRDY, DHCSR {:#010x}",
                s[0]
            )));
        }
        Ok((s[2], s[0]))
    }

    /// Halts the core, then sets `C_MASKINTS`.
    pub(crate) fn halt(&mut self) -> Result<(), Error> {
        self.w32(DHCSR, DBGKEY | C_DEBUGEN | C_HALT)?;
        let t = Deadline::after(TIMEOUT);
        while self.r32(DHCSR)? & S_HALT == 0 {
            if t.passed() {
                return Err(Error::Board("the core doesn't halt".into()));
            }
        }
        self.w32(DHCSR, DBGKEY | C_DEBUGEN | C_HALT | C_MASKINTS)
    }

    /// A system reset by `AIRCR.SYSRESETREQ` with `DEMCR.VC_CORERESET`: the core halts before its first instruction, the
    /// flash image not run.
    pub(crate) fn reset_halt(&mut self) -> Result<(), Error> {
        self.w32(DHCSR, DBGKEY | C_DEBUGEN | C_HALT)?;
        self.w32(DEMCR, VC_CORERESET)?;
        // The reset may cut the write's acknowledge.
        let _ = self.w32(AIRCR, SYSRESETREQ);
        let t = Deadline::after(TIMEOUT);
        let mut reset = false;
        loop {
            let d = self.r32(DHCSR).unwrap_or(0);
            reset |= d & S_RESET_ST != 0;
            if reset && d & S_RESET_ST == 0 && d & S_HALT != 0 {
                break;
            }
            if t.passed() {
                return Err(Error::Board("no halt after the reset".into()));
            }
        }
        self.w32(DHCSR, DBGKEY | C_DEBUGEN | C_HALT | C_MASKINTS)?;
        self.w32(DEMCR, 0)
    }

    /// Leaves the board as found: no vector catch, a system reset of the halted core, halting debug off; the flash
    /// image runs from its reset vector.
    pub(crate) fn release(&mut self) -> Result<(), Error> {
        self.w32(DEMCR, 0)?;
        let _ = self.w32(AIRCR, SYSRESETREQ);
        std::thread::sleep(Duration::from_millis(20));
        self.w32(DHCSR, DBGKEY)?;
        std::thread::sleep(Duration::from_millis(20));
        if self.r32(DHCSR)? & (S_HALT | S_LOCKUP) != 0 {
            return Err(Error::Board("the core didn't run after the release".into()));
        }
        Ok(())
    }

    /// Refuses a board with TZEN 1 or an RDP level other than 0 (0xAA), before any write; the `DBGMCU_IDCODE`.
    pub(crate) fn guard(&mut self) -> Result<u32, Error> {
        let optr = self.r32(FLASH_OPTR)?;
        if optr >> 31 != 0 || optr & 0xFF != 0xAA {
            return Err(Error::Refused(optr));
        }
        self.r32(DBGMCU_IDCODE)
    }
}

/// ELF's `e_machine` of ARM.
const EM_ARM: u32 = 40;

/// The runner's image of an ELF32 little-endian ARM file: its loaded segments (address, bytes) and the addresses of the
/// four symbols the oracle needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    /// The bytes of each `PT_LOAD` segment at its physical address.
    pub segments: Vec<(u32, Vec<u8>)>,
    /// `reset_entry`: where the runner starts after its load.
    pub reset_entry: u32,
    /// `thread_entry`: where a batch starts.
    pub thread_entry: u32,
    /// `LAUNCH`: the launch record, its mailbox of a wild SP at +108.
    pub launch: u32,
    /// `SCRATCH_TOP`: the top of the gate's scratch stack.
    pub scratch_top: u32,
}

impl Image {
    /// The image of the ELF file `b`, the Thumb bit of each symbol cleared.
    ///
    /// # Errors
    /// [`Error::Image`] for a file that isn't an ELF32 little-endian ARM file, one cut short, or one that lacks a needed
    /// symbol.
    pub fn parse(b: &[u8]) -> Result<Self, Error> {
        if b.get(..6) != Some(&[0x7F, b'E', b'L', b'F', 1, 1]) {
            return Err(bad("not an ELF32 little-endian file"));
        }
        if half(b, 18)? != EM_ARM {
            return Err(bad("not an ARM file"));
        }
        let (phoff, shoff) = (word(b, 28, "short header")?, word(b, 32, "short header")?);
        let [phentsize, phnum, shentsize, shnum] = [42, 44, 46, 48].map(|at| half(b, at));
        let ph = (phoff as usize, phentsize? as usize, phnum? as usize);
        let sh = (shoff as usize, shentsize? as usize, shnum? as usize);
        let segments = segments(b, ph)?;
        let symbols = symbols(b, sh)?;
        let find = |name: &str| {
            symbols
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v & !1)
                .ok_or_else(|| bad(&format!("no symbol {name}")))
        };
        Ok(Self {
            segments,
            reset_entry: find("reset_entry")?,
            thread_entry: find("thread_entry")?,
            launch: find("LAUNCH")?,
            scratch_top: find("SCRATCH_TOP")?,
        })
    }
}

/// The error of an image that isn't one: `why`.
fn bad(why: &str) -> Error {
    Error::Image(why.to_owned())
}

/// The word of `b` at `at`, else the error `short`.
fn word(b: &[u8], at: usize, short: &str) -> Result<u32, Error> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| bad(short))
}

/// The halfword of the header of `b` at `at`.
fn half(b: &[u8], at: usize) -> Result<u32, Error> {
    b.get(at..at + 2)
        .map(|s| u32::from(u16::from_le_bytes([s[0], s[1]])))
        .ok_or_else(|| bad("short header"))
}

/// The loaded segments of `b`: each `PT_LOAD` program header's bytes at its physical address, of the program headers
/// at `phoff`, `phentsize` bytes each, `phnum` of them.
fn segments(
    b: &[u8],
    (phoff, phentsize, phnum): (usize, usize, usize),
) -> Result<Vec<(u32, Vec<u8>)>, Error> {
    let mut out = Vec::new();
    for n in 0..phnum {
        let at = phoff + n * phentsize;
        let [kind, offset, paddr, filesz] =
            [0, 4, 12, 16].map(|o| word(b, at + o, "short program header"));
        let (kind, offset, paddr, filesz) = (kind?, offset? as usize, paddr?, filesz? as usize);
        if kind == 1 && filesz > 0 {
            let data = b
                .get(offset..offset + filesz)
                .ok_or_else(|| bad("short segment"))?;
            out.push((paddr, data.to_vec()));
        }
    }
    Ok(out)
}

/// The symbols of the symbol tables of `b`: each entry's name and value, of the section headers at `shoff`,
/// `shentsize` bytes each, `shnum` of them.
fn symbols(
    b: &[u8],
    (shoff, shentsize, shnum): (usize, usize, usize),
) -> Result<Vec<(&str, u32)>, Error> {
    let short = "short section header";
    let mut out = Vec::new();
    for at in (0..shnum).map(|n| shoff + n * shentsize) {
        if word(b, at + 4, short)? != 2 {
            continue;
        }
        let [offset, size, link, entsize] = [16, 20, 24, 36].map(|o| word(b, at + o, short));
        let (offset, size, link) = (offset? as usize, size? as usize, link? as usize);
        let strtab = word(b, shoff + link * shentsize + 16, short)? as usize;
        for s in (offset..offset + size).step_by((entsize? as usize).max(16)) {
            let name = word(b, s, "short symbol table")? as usize;
            out.push((
                c_string(b, strtab + name),
                word(b, s + 4, "short symbol table")?,
            ));
        }
    }
    Ok(out)
}

/// The NUL-terminated string of `b` at `start`; none where it isn't one.
fn c_string(b: &[u8], start: usize) -> &str {
    let tail = b.get(start..).unwrap_or_default();
    let end = tail.iter().position(|c| *c == 0).unwrap_or(0);
    std::str::from_utf8(&tail[..end]).unwrap_or_default()
}
