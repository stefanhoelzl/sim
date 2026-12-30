//! The files of the three steps (tests/vectors/README.md): the inputs, the board's results, and the expected outcomes,
//! and what they hold.
//!
//! Every file is a header line and one line per case, its fields separated by `|`, every number in hex. An input is
//! an instruction, the state it runs from, and the pattern its memory holds ([`Pattern`]); an outcome is format A's
//! field 7, what differs from the state it ran from.

mod files;
mod line;
mod route;
pub(crate) mod text;

use alloc::borrow::ToOwned;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use core::str::FromStr;

pub use files::{Expected, ExpectedFile, Fills, Input, InputFile, ORACLE, Recorded, ResultFile};
pub use line::{DEFAULT, DEFAULT_MEMORY, MARKERS, input_line};
pub use route::{frame_bytes, is_bkpt, is_executed_wfi, near_sp, route};

use crate::{Fp, FpEnd, Memory, Pattern};

/// The architecture profile of the vectors.
pub const ISA: &str = "armv8m.main+dsp";

/// The architecture profile of the FP classes, whose cases have an FP state ([`State::fp`]).
pub const ISA_FP: &str = "armv8m.main+dsp+fp";

/// xPSR.T, bit 24.
pub const XPSR_T: u32 = 1 << 24;

/// CONTROL.SPSEL, bit 1: the process stack is R13 in Thread mode.
pub const SPSEL: u32 = 1 << 1;

/// Why a text isn't one of the files, an instruction, or hex.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    /// A first line that isn't the header of its file.
    #[error("not a header of {0}: {1:?}")]
    Header(&'static str, String),
    /// A line that isn't one of its file, with its number from 1 and why.
    #[error("line {0}: {1}")]
    Line(usize, String),
    /// A file whose lines aren't one for each input, in the inputs' order.
    #[error("{0}")]
    Inputs(String),
    /// A text the format can't hold: one with the separator `|` or a line break.
    #[error("{0:?} has a separator or a line break")]
    Text(String),
    /// An instruction that isn't one or two halfwords of four hex digits.
    #[error("instruction {0:?}: one or two halfwords of four hex digits")]
    Insn(String),
    /// Hex text of odd length or with a character that isn't a hex digit.
    #[error("bad hex string {0:?}")]
    Hex(String),
    /// An input whose R13, the input's id, isn't the stack pointer CONTROL.SPSEL selects, which a line can't hold.
    #[error("{0}: R13 isn't the stack pointer SPSEL selects")]
    Stack(String),
    /// An outcome with FP registers of a case without an FP state, or one without them of a case with one.
    #[error("an outcome's FP registers and its case's FP state: one without the other")]
    Fp,
}

/// One instruction: a 16-bit one, or the two halfwords of a 32-bit one, the first at the lower address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Insn {
    /// A 16-bit instruction.
    Narrow(u16),
    /// A 32-bit instruction, `hw1` then `hw2`.
    Wide(u16, u16),
}

impl Insn {
    /// The bytes in memory order: each halfword little-endian, the first at the lower address.
    #[must_use]
    pub fn bytes(self) -> Vec<u8> {
        match self {
            Self::Narrow(hw) => hw.to_le_bytes().to_vec(),
            Self::Wide(hw1, hw2) => [hw1.to_le_bytes(), hw2.to_le_bytes()].concat(),
        }
    }

    /// The length in bytes, 2 or 4.
    #[must_use]
    pub const fn size(self) -> u32 {
        match self {
            Self::Narrow(_) => 2,
            Self::Wide(..) => 4,
        }
    }

    /// The instruction of `word`: its low halfword if `wide` is false, else `hw1:hw2`.
    #[must_use]
    // Compiled in its caller's crate: the plan of `sim-vectors`, optimized where this crate isn't, asks it of every word
    // it probes.
    #[inline]
    pub fn from_word(word: u32, wide: bool) -> Self {
        // Each halfword alone, without an array's map: the plan asks this of every word it probes.
        let hw1 = u16::try_from(word >> 16).unwrap_or_default();
        let hw2 = u16::try_from(word & 0xFFFF).unwrap_or_default();
        if wide {
            Self::Wide(hw1, hw2)
        } else {
            Self::Narrow(hw2)
        }
    }

    /// The instruction as one word: the halfword, or `hw1:hw2`.
    #[must_use]
    pub const fn word(self) -> u32 {
        match self {
            Self::Narrow(hw) => hw as u32,
            Self::Wide(hw1, hw2) => (hw1 as u32) << 16 | hw2 as u32,
        }
    }
}

impl fmt::Display for Insn {
    /// The halfwords in hex, the first first: `4408`, `f102 0301`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Narrow(hw) => write!(f, "{hw:04x}"),
            Self::Wide(hw1, hw2) => write!(f, "{hw1:04x} {hw2:04x}"),
        }
    }
}

impl FromStr for Insn {
    type Err = FormatError;

    fn from_str(text: &str) -> Result<Self, FormatError> {
        let bad = || FormatError::Insn(text.to_owned());
        let halfword = |h: &str| {
            (h.len() == 4 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| u16::from_str_radix(h, 16).ok())
                .flatten()
                .ok_or_else(bad)
        };
        match text.split(' ').collect::<Vec<_>>()[..] {
            [hw] => Ok(Self::Narrow(halfword(hw)?)),
            [hw1, hw2] => Ok(Self::Wide(halfword(hw1)?, halfword(hw2)?)),
            _ => Err(bad()),
        }
    }
}

/// Bytes of memory from `addr` upwards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The address of the first byte.
    pub addr: u32,
    /// The bytes.
    pub data: Vec<u8>,
}

impl Block {
    /// The address after the last byte.
    #[must_use]
    pub fn end(&self) -> u64 {
        u64::from(self.addr) + self.data.len() as u64
    }

    /// Whether the block holds the `len` bytes from `addr`.
    #[must_use]
    pub fn contains(&self, addr: u32, len: u32) -> bool {
        addr >= self.addr && u64::from(addr) + u64::from(len) <= self.end()
    }
}

/// The local exclusive monitor in Exclusive Access state, as after a load-exclusive of `size` bytes from `addr`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exclusive {
    /// The address.
    pub addr: u32,
    /// The size in bytes, 1, 2, or 4.
    pub size: u8,
}

/// The state before an instruction: the registers, the special registers, the memory, and the monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// R0 to R15; R13 is the stack pointer CONTROL.SPSEL selects, R15 the instruction's address.
    pub regs: [u32; 16],
    /// APSR, EPSR (T and ITSTATE), and IPSR 0.
    pub xpsr: u32,
    /// The main stack pointer.
    pub msp: u32,
    /// The process stack pointer.
    pub psp: u32,
    /// PRIMASK.PM, bit 0.
    pub primask: u32,
    /// FAULTMASK.FM, bit 0.
    pub faultmask: u32,
    /// BASEPRI, bits 7:4.
    pub basepri: u32,
    /// CONTROL.nPRIV (bit 0) and CONTROL.SPSEL (bit 1).
    pub control: u32,
    /// MSPLIM, a multiple of 8.
    pub msplim: u32,
    /// PSPLIM, a multiple of 8.
    pub psplim: u32,
    /// The memory an oracle writes before the step and compares after it; the rest is zero.
    pub mem: Vec<Block>,
    /// The monitor; absent, Open Access.
    pub exclusive: Option<Exclusive>,
    /// The FP state, of a case of an FP class.
    pub fp: Option<Fp>,
}

/// The state after an instruction that completed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Final {
    /// R0 to R15; R15 the next instruction's address.
    pub regs: [u32; 16],
    /// The xPSR.
    pub xpsr: u32,
    /// The main stack pointer.
    pub msp: u32,
    /// The process stack pointer.
    pub psp: u32,
    /// PRIMASK.PM.
    pub primask: u32,
    /// FAULTMASK.FM.
    pub faultmask: u32,
    /// BASEPRI.
    pub basepri: u32,
    /// CONTROL.nPRIV and CONTROL.SPSEL.
    pub control: u32,
    /// MSPLIM.
    pub msplim: u32,
    /// PSPLIM.
    pub psplim: u32,
    /// The bytes of the initial blocks whose value changed, as runs.
    pub writes: Vec<Block>,
    /// The FP registers, of a case of an FP class.
    pub fp: Option<FpEnd>,
}

/// The exception an instruction raised, as raised, before any escalation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exception {
    /// `UsageFault`, UNDEFINSTR.
    UndefInstr,
    /// `UsageFault`, INVSTATE.
    InvState,
    /// `UsageFault`, INVPC.
    InvPc,
    /// `UsageFault`, NOCP.
    NoCp,
    /// `UsageFault`, UNALIGNED.
    Unaligned,
    /// `UsageFault`, DIVBYZERO.
    DivByZero,
    /// `UsageFault`, STKOF.
    StackOverflow,
    /// `BusFault`.
    BusFault,
    /// `MemManage`.
    MemManage,
    /// `SecureFault`.
    SecureFault,
    /// `SVCall`.
    Svc,
    /// A BKPT.
    Bkpt,
    /// A lockup: the step ended with the pc at `0xEFFF_FFFE` (a fault that can't escalate, as with FAULTMASK set).
    Lockup,
    /// A sleeping core: a WFI that, run without a step, put the core to sleep with no interrupt pending.
    Sleep,
    /// What an oracle reported that is none of the others.
    Other(String),
}

/// What an instruction did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It completed.
    Final(Box<Final>),
    /// It raised an exception; the state after the exception entry isn't compared.
    Exception(Exception),
    /// A case of an FP class raised an exception, which left these FP registers; a lockup, whose registers no handler
    /// reads, is an [`Outcome::Exception`] there too.
    FpException(Exception, Box<FpEnd>),
}

impl Outcome {
    /// The exception it raised, if any.
    #[must_use]
    pub const fn exception(&self) -> Option<&Exception> {
        match self {
            Self::Final(_) => None,
            Self::Exception(e) | Self::FpException(e, _) => Some(e),
        }
    }
}

impl State {
    /// The stack pointer CONTROL.SPSEL selects in Thread mode, R13: MSP or PSP.
    #[must_use]
    pub const fn selected_sp(&self) -> u32 {
        if self.control & SPSEL == 0 {
            self.msp
        } else {
            self.psp
        }
    }

    /// Whether R13 is the stack pointer CONTROL.SPSEL selects.
    #[must_use]
    pub const fn sp_is_selected(&self) -> bool {
        self.regs[13] == self.selected_sp()
    }

    /// The state with PRIMASK and FAULTMASK `masks`.
    #[must_use]
    pub fn with_masks(&self, (primask, faultmask): (u32, u32)) -> Self {
        Self {
            primask,
            faultmask,
            ..self.clone()
        }
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sp = if self.sp { "/sp" } else { "" };
        match self.memory {
            Memory::Word(word) => write!(f, "w{word:x}{sp}"),
            Memory::Function(k) => write!(f, "f{k}{sp}"),
            Memory::Targets(bits) => write!(f, "t{bits:x}{sp}"),
            Memory::Store => write!(f, "s{sp}"),
        }
    }
}

impl FromStr for Pattern {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let (token, sp) = text
            .strip_suffix("/sp")
            .map_or((text, false), |t| (t, true));
        let (kind, value) = token.split_at_checked(1).unwrap_or_default();
        let memory = match kind {
            "w" => Memory::Word(text::number(value)?),
            "f" if matches!(value, "0" | "1" | "2" | "3") => {
                Memory::Function(value.parse().unwrap_or_default())
            }
            "t" if matches!(value, "0" | "1" | "2" | "3") => {
                Memory::Targets(value.parse().unwrap_or_default())
            }
            "s" if value.is_empty() => Memory::Store,
            _ => return Err(format!("{text:?}: no memory pattern")),
        };
        Ok(Self { memory, sp })
    }
}

/// The runs of bytes of the blocks `before` whose value in `after` (the same blocks) differs.
#[must_use]
pub fn changed_runs(before: &[Block], after: &[Block]) -> Vec<Block> {
    let mut out = Vec::new();
    let changed = |(b, a): &(&Block, &Block)| b.data != a.data;
    for (b, a) in before.iter().zip(after).filter(changed) {
        let mut run: Option<Block> = None;
        for ((addr, old), new) in (b.addr..).zip(&b.data).zip(&a.data) {
            if old == new {
                out.extend(run.take());
            } else {
                run.get_or_insert_with(|| Block {
                    addr,
                    data: Vec::new(),
                })
                .data
                .push(*new);
            }
        }
        out.extend(run);
    }
    out
}

/// The hex digits.
const HEX: &[u8; 16] = b"0123456789abcdef";

/// The bytes as lower-case hex.
#[must_use]
pub fn to_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            s.push(char::from(HEX[usize::from(b >> 4)]));
            s.push(char::from(HEX[usize::from(b & 0xF)]));
            s
        })
}

/// The bytes of hex `text`.
///
/// # Errors
/// [`FormatError::Hex`] for odd length or a character that isn't a hex digit.
pub fn from_hex(text: &str) -> Result<Vec<u8>, FormatError> {
    let nibble = |b: &u8| {
        char::from(*b)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    text.as_bytes()
        .chunks(2)
        .map(|pair| match pair {
            [high, low] => Some(nibble(high)? << 4 | nibble(low)?),
            _ => None,
        })
        .collect::<Option<Vec<u8>>>()
        .ok_or_else(|| FormatError::Hex(text.to_owned()))
}

// The files of the FP classes.
#[cfg(test)]
mod fp_tests;
#[cfg(test)]
mod tests;
