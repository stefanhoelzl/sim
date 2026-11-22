//! The target as GDB sees it: the Cortex-M33 register set with its FPU, described to GDB in our own target
//! description (`target.xml`, [GDB manual, Target Descriptions], features `org.gnu.gdb.arm.m-profile`,
//! `org.gnu.gdb.arm.m-system` and `org.gnu.gdb.arm.vfp` of "ARM Features"), and reached through the Debug
//! Control Block like a real probe: a register transfer is a `DCRSR` write (`REGSEL` [6:0], `REGWnR` [16])
//! and a `DCRDR` read or write [DDI0553 rB.z §D1.2.34 p.1513-1514]; the core completes it at the `DCRSR` write
//! (debug.md "Run control"). One table gives both the description and the register numbers of `g`/`p` (GDB numbers
//! the registers of a description in order).

use sim_types::{DebugAccess, MemFault};

/// Debug Control Block and FPB registers [DDI0553 rB.z §D1.2.34, §D1.2.38, §D1.2.39] (debug.md §1, §4).
pub(crate) const DHCSR: u32 = 0xE000_EDF0;
pub(crate) const DFSR: u32 = 0xE000_ED30;
pub(crate) const FP_CTRL: u32 = 0xE000_2000;
pub(crate) const FP_COMP0: u32 = 0xE000_2008;
/// Where a GDB register lives among the core's `DCRSR` register selections [DDI0553 rB.z §D1.2.34 p.1514].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// One 32-bit selection.
    Word(u8),
    /// Byte `n` of the packed `{CONTROL, FAULTMASK, BASEPRI, PRIMASK}` selection (0x14).
    Special(u8),
    /// A double register: two single-precision selections, the low word first (`D<n>` = `S<2n+1>:S<2n>`).
    Double(u8),
}

impl Source {
    /// The register's size in bytes.
    const fn bytes(self) -> usize {
        match self {
            Self::Word(_) => 4,
            Self::Special(_) => 1,
            Self::Double(_) => 8,
        }
    }
}

/// `{CONTROL, FAULTMASK, BASEPRI, PRIMASK}`, one byte each [DDI0553 rB.z §D1.2.34 p.1514].
const SPECIAL: u8 = 0x14;

/// One register of the description.
#[derive(Debug)]
struct Reg {
    name: &'static str,
    ty: &'static str,
    source: Source,
}

const fn word(name: &'static str, ty: &'static str, regsel: u8) -> Reg {
    Reg {
        name,
        ty,
        source: Source::Word(regsel),
    }
}

const fn special(name: &'static str, byte: u8) -> Reg {
    Reg {
        name,
        ty: "int",
        source: Source::Special(byte),
    }
}

const fn double(name: &'static str, n: u8) -> Reg {
    Reg {
        name,
        ty: "ieee_double",
        source: Source::Double(0x40 + 2 * n),
    }
}

/// The M-profile core registers: R0-R12, SP, LR, `DebugReturnAddress` (the PC), XPSR.
const CORE: [Reg; 17] = [
    word("r0", "int", 0),
    word("r1", "int", 1),
    word("r2", "int", 2),
    word("r3", "int", 3),
    word("r4", "int", 4),
    word("r5", "int", 5),
    word("r6", "int", 6),
    word("r7", "int", 7),
    word("r8", "int", 8),
    word("r9", "int", 9),
    word("r10", "int", 10),
    word("r11", "int", 11),
    word("r12", "int", 12),
    word("sp", "data_ptr", 13),
    word("lr", "int", 14),
    word("pc", "code_ptr", 15),
    word("xpsr", "int", 0x10),
];

/// The stack pointers, the mask and control registers and the stack limits.
const SYSTEM: [Reg; 8] = [
    word("msp", "data_ptr", 0x11),
    word("psp", "data_ptr", 0x12),
    special("primask", 0),
    special("basepri", 1),
    special("faultmask", 2),
    special("control", 3),
    word("msplim", "data_ptr", 0x1E),
    word("psplim", "data_ptr", 0x1F),
];

/// The FPU: D0-D15 over S0-S31, FPSCR.
const VFP: [Reg; 17] = [
    double("d0", 0),
    double("d1", 1),
    double("d2", 2),
    double("d3", 3),
    double("d4", 4),
    double("d5", 5),
    double("d6", 6),
    double("d7", 7),
    double("d8", 8),
    double("d9", 9),
    double("d10", 10),
    double("d11", 11),
    double("d12", 12),
    double("d13", 13),
    double("d14", 14),
    double("d15", 15),
    word("fpscr", "int", 0x21),
];

/// The description's features in order.
const FEATURES: [(&str, &[Reg]); 3] = [
    ("org.gnu.gdb.arm.m-profile", &CORE),
    ("org.gnu.gdb.arm.m-system", &SYSTEM),
    ("org.gnu.gdb.arm.vfp", &VFP),
];

/// The registers in GDB's numbering.
fn registers() -> impl Iterator<Item = &'static Reg> {
    FEATURES.iter().flat_map(|(_, regs)| regs.iter())
}

/// The target description (`target.xml`).
pub(crate) fn description() -> String {
    let reg = |r: &Reg| {
        let bits = r.source.bytes() * 8;
        format!(
            "<reg name=\"{}\" bitsize=\"{bits}\" type=\"{}\"/>\n",
            r.name, r.ty
        )
    };
    let features = FEATURES
        .iter()
        .map(|(name, regs)| {
            let regs = regs.iter().map(reg).collect::<Vec<_>>().concat();
            format!("<feature name=\"{name}\">\n{regs}</feature>\n")
        })
        .collect::<Vec<_>>()
        .concat();
    format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE target SYSTEM \"gdb-target.dtd\">\n<target version=\"1.0\">\n\
         <architecture>arm</architecture>\n{features}</target>\n"
    )
}

/// Register `n` in GDB's numbering.
fn source(n: usize) -> Option<Source> {
    registers().nth(n).map(|r| r.source)
}

/// Reads register `n`: its little-endian bytes, `None` for no such register.
///
/// # Errors
/// A fault of the debug access port.
pub(crate) fn read_register(
    t: &mut dyn DebugAccess,
    n: usize,
) -> Result<Option<Vec<u8>>, MemFault> {
    source(n).map(|s| read_source(t, s)).transpose()
}

fn read_source(t: &mut dyn DebugAccess, s: Source) -> Result<Vec<u8>, MemFault> {
    Ok(match s {
        Source::Word(sel) => t.read_core_register(u32::from(sel))?.to_le_bytes().to_vec(),
        Source::Special(byte) => {
            vec![t.read_core_register(u32::from(SPECIAL))?.to_le_bytes()[usize::from(byte)]]
        }
        Source::Double(lo) => {
            let mut v = t.read_core_register(u32::from(lo))?.to_le_bytes().to_vec();
            v.extend(t.read_core_register(u32::from(lo + 1))?.to_le_bytes());
            v
        }
    })
}

/// Writes register `n` from its little-endian bytes; `false` for no such register or a wrong size.
///
/// # Errors
/// A fault of the debug access port.
pub(crate) fn write_register(
    t: &mut dyn DebugAccess,
    n: usize,
    bytes: &[u8],
) -> Result<bool, MemFault> {
    match source(n) {
        Some(s) if s.bytes() == bytes.len() => write_source(t, s, bytes).map(|()| true),
        _ => Ok(false),
    }
}

fn write_source(t: &mut dyn DebugAccess, s: Source, bytes: &[u8]) -> Result<(), MemFault> {
    match s {
        Source::Word(sel) => t.write_core_register(u32::from(sel), le_word(bytes)),
        Source::Special(byte) => {
            let mut packed = t.read_core_register(u32::from(SPECIAL))?.to_le_bytes();
            packed[usize::from(byte)] = bytes[0];
            t.write_core_register(u32::from(SPECIAL), u32::from_le_bytes(packed))
        }
        Source::Double(lo) => {
            t.write_core_register(u32::from(lo), le_word(&bytes[..4]))?;
            t.write_core_register(u32::from(lo + 1), le_word(&bytes[4..]))
        }
    }
}

/// All registers in order, each in its little-endian bytes (the `g` packet's data).
///
/// # Errors
/// A fault of the debug access port.
pub(crate) fn read_all(t: &mut dyn DebugAccess) -> Result<Vec<u8>, MemFault> {
    let mut out = Vec::new();
    for r in registers() {
        out.extend(read_source(t, r.source)?);
    }
    Ok(out)
}

/// Writes all registers from the `G` packet's data; `false` if its size is not the register set's.
///
/// # Errors
/// A fault of the debug access port.
pub(crate) fn write_all(t: &mut dyn DebugAccess, mut bytes: &[u8]) -> Result<bool, MemFault> {
    if bytes.len() != registers().map(|r| r.source.bytes()).sum::<usize>() {
        return Ok(false);
    }
    for r in registers() {
        let (value, rest) = bytes.split_at(r.source.bytes());
        write_source(t, r.source, value)?;
        bytes = rest;
    }
    Ok(true)
}

/// The word in four little-endian bytes.
fn le_word(bytes: &[u8]) -> u32 {
    let mut w = [0; 4];
    w.copy_from_slice(bytes);
    u32::from_le_bytes(w)
}

/// The register number of the PC (`DebugReturnAddress`).
pub(crate) const PC: usize = 15;

#[cfg(test)]
#[path = "target/tests.rs"]
mod tests;
