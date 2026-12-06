//! The files of the three steps (tests/vectors/README.md): the inputs, an oracle's results, the expected outcomes, and
//! the disagreements, and what they hold.
//!
//! Every file is a header line and one line per case, its fields separated by `|`, every number in hex. An input is
//! an instruction, the state it runs from, and the pattern its memory holds ([`Pattern`]); an outcome is format A's
//! field 7, what differs from the state it ran from.

mod files;
pub(crate) mod text;

use std::fmt;
use std::str::FromStr;

pub use files::{
    DisagreementFile, Expected, ExpectedFile, ExpectedLine, ExpectedOutcome, Fills, Input,
    InputFile, Reason, Recorded, ResultFile, Ruled,
};

use crate::oracle::layout;

/// The architecture profile of the vectors.
pub const ISA: &str = "armv8m.main+dsp";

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
    pub fn from_word(word: u32, wide: bool) -> Self {
        let [hw1, hw2] = [word >> 16, word & 0xFFFF].map(|h| u16::try_from(h).unwrap_or_default());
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
    /// The memory an oracle writes before the step and compares after it; the rest is zero.
    pub mem: Vec<Block>,
    /// The monitor; absent, Open Access.
    pub exclusive: Option<Exclusive>,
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
    /// The bytes of the initial blocks whose value changed, as runs.
    pub writes: Vec<Block>,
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
}

impl State {
    /// Whether R13 is the stack pointer CONTROL.SPSEL selects.
    #[must_use]
    pub const fn sp_is_selected(&self) -> bool {
        let selected = if self.control & SPSEL == 0 {
            self.msp
        } else {
            self.psp
        };
        self.regs[13] == selected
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

/// What the words of memory hold, the pattern's function of the address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Memory {
    /// Every word this.
    Word(u32),
    /// Every byte of the function of this number: 0 odd, 1 even, 2 half, 3 word.
    Function(usize),
    /// Words that are branch targets in the code window, their low two bits these.
    Targets(u32),
    /// The bytes no store writes: low nibble 6, the high nibble stepping by 5 from byte to byte.
    Store,
}

impl Memory {
    /// The byte at `addr`; without its low two bits where a word of it is loaded to SP (`sp`), so that the word is a
    /// multiple of 4 at any alignment.
    #[must_use]
    pub fn byte(self, addr: u32, sp: bool) -> u8 {
        let lane = |word: u32| word.to_le_bytes()[addr as usize % 4];
        let byte = match self {
            Self::Word(word) => lane(word),
            Self::Function(k) => {
                let sign = match k {
                    0 => addr,
                    1 => addr + 1,
                    2 => addr >> 1,
                    _ => addr >> 2,
                } & 1;
                // Below 128.
                let low = u8::try_from(2 + u64::from(addr) * 37 % 125).unwrap_or(0);
                if sign == 1 { low | 0x80 } else { low }
            }
            Self::Targets(bits) => lane(layout::CODE + 0x4000 + ((addr >> 2 & 0xFF) << 6) + bits),
            Self::Store => u8::try_from(((addr % 16 * 5 + 3) % 16) << 4 | 6).unwrap_or(0),
        };
        if sp { byte & !3 } else { byte }
    }
}

/// The memory of an input: a [`Memory`], each byte without its low two bits where `sp` is set.
///
/// Its token: `w<word>` every word that word, `f<k>` the function `k`, `t<bits>` the branch-target words, `s` the
/// store bytes, and a `/sp` suffix where `sp` is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pattern {
    /// What the words hold.
    pub memory: Memory,
    /// Whether the low two bits of every byte are clear.
    pub sp: bool,
}

impl Pattern {
    /// The byte at `addr`.
    #[must_use]
    pub fn byte(self, addr: u32) -> u8 {
        self.memory.byte(addr, self.sp)
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let token = match self.memory {
            Memory::Word(word) => format!("w{word:x}"),
            Memory::Function(k) => format!("f{k}"),
            Memory::Targets(bits) => format!("t{bits:x}"),
            Memory::Store => "s".into(),
        };
        let suffix = if self.sp { "/sp" } else { "" };
        f.write_str(&(token + suffix))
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

#[cfg(test)]
mod tests;
