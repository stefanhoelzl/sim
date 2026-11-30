//! The vector files, format 3 (tests/vectors/README.md), and the disagreement records.
//!
//! A file is a header and one vector per line, each one instruction run from a given state with the outcome both
//! oracles produced, or that a rule of the generator set where they disagree.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The format version this generator writes and reads.
pub const FORMAT: u32 = 3;

/// The architecture profile of the vectors.
pub const ISA: &str = "armv8m.main+dsp";

/// xPSR.T, bit 24.
pub const XPSR_T: u32 = 1 << 24;

/// CONTROL.SPSEL, bit 1: the process stack is R13 in Thread mode.
pub const SPSEL: u32 = 1 << 1;

/// Why a text isn't a vector file, an instruction, or hex.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    /// Malformed JSON or a field of the wrong type.
    #[error("{0}")]
    Json(String),
    /// A format version other than [`FORMAT`].
    #[error("unsupported vector format {0}")]
    Version(u32),
    /// A state whose R13 isn't the stack pointer CONTROL.SPSEL selects.
    #[error("vector {0}: r13 isn't the stack pointer CONTROL.SPSEL selects")]
    StackPointer(String),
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

impl Serialize for Insn {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Insn {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// Bytes of memory from `addr` upwards, stored as hex.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    /// The address of the first byte.
    pub addr: u32,
    /// The bytes.
    #[serde(with = "hex_bytes")]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exclusive {
    /// The address.
    pub addr: u32,
    /// The size in bytes, 1, 2, or 4.
    pub size: u8,
}

/// The state before an instruction: the registers, the special registers, the memory it touches, and the monitor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// The memory the instruction reads or writes, widened to aligned words; the rest is zero.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mem: Vec<Block>,
    /// The monitor; absent, Open Access.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclusive: Option<Exclusive>,
}

/// The state after an instruction that completed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub writes: Vec<Block>,
}

/// The exception an instruction raised, as raised, before any escalation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// It completed.
    Final(Box<Final>),
    /// It raised an exception; the state after the exception entry isn't compared.
    Exception(Exception),
}

/// One vector.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vector {
    /// `<class>/<index> <encoding> <insn>`, unique in its file.
    pub name: String,
    /// The encoding's name in the decode tables, `T1` and so on.
    pub encoding: String,
    /// The instruction.
    pub insn: Insn,
    /// The state before it.
    pub initial: State,
    /// What both oracles gave, or what a rule of the generator set ([`Vector::ruled`]).
    pub outcome: Outcome,
    /// The rule that set the outcome, where the oracles disagree; absent, both oracles gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ruled: Option<Ruled>,
}

/// An outcome a rule of the generator set from DDI0553 where the oracles disagree: one oracle gave it, the others
/// gave what their entries hold, also recorded as a disagreement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ruled {
    /// The rule: `<instruction> <encoding>`, then its reason with DDI0553's section.
    pub rule: String,
    /// The outcome of each oracle that doesn't give the rule's.
    pub others: BTreeMap<String, Outcome>,
}

/// A file of vectors of one class.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorFile {
    /// [`FORMAT`].
    pub format: u32,
    /// The class: a described instruction's name, or `undefined`.
    pub class: String,
    /// [`ISA`].
    pub isa: String,
    /// The generator's seed.
    pub seed: u64,
    /// The oracles that agreed on every outcome, but where a rule set it ([`Vector::ruled`]).
    pub oracles: Vec<String>,
    /// The vectors.
    pub tests: Vec<Vector>,
}

/// A case on which the oracles disagree, shrunk: the input of a hardware capture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disagreement {
    /// `<class>-s<seed>-<encoding>-<n>`, also its file's name.
    pub id: String,
    /// The class.
    pub class: String,
    /// The encoding.
    pub encoding: String,
    /// The instruction.
    pub insn: Insn,
    /// The state before it, shrunk.
    pub initial: State,
    /// Each oracle's outcome.
    pub outcomes: BTreeMap<String, Outcome>,
}

impl VectorFile {
    /// The file's text: the header, then one vector per line.
    ///
    /// # Errors
    /// A value JSON can't hold.
    pub fn to_json(&self) -> Result<String, FormatError> {
        let empty = Self {
            tests: Vec::new(),
            ..self.clone()
        };
        let tests: Result<Vec<String>, FormatError> = self.tests.iter().map(json).collect();
        json(&empty).and_then(|header| tests.map(|tests| assemble(&header, &tests)))
    }

    /// The file of `text`.
    ///
    /// # Errors
    /// Malformed JSON, a format other than [`FORMAT`], or a state whose R13 isn't the selected stack pointer.
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        #[derive(Deserialize)]
        struct Version {
            format: u32,
        }
        let version: Version = serde_json::from_str(text).map_err(FormatError::from)?;
        if version.format != FORMAT {
            return Err(FormatError::Version(version.format));
        }
        let file: Self = serde_json::from_str(text).map_err(FormatError::from)?;
        match file.tests.iter().find(|t| !t.initial.sp_is_selected()) {
            Some(t) => Err(FormatError::StackPointer(t.name.clone())),
            None => Ok(file),
        }
    }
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
}

impl Disagreement {
    /// The record's text, pretty-printed.
    ///
    /// # Errors
    /// A value JSON can't hold.
    pub fn to_json(&self) -> Result<String, FormatError> {
        serde_json::to_string_pretty(self).map_err(FormatError::from)
    }
}

/// A file's text of the `header` of an empty file and the vectors' `tests`, one per line.
fn assemble(header: &str, tests: &[String]) -> String {
    let head = header.strip_suffix("[]}").unwrap_or(header);
    let last = if tests.is_empty() { "" } else { "\n" };
    format!("{head}[\n{}{last}]}}\n", tests.join(",\n"))
}

/// `value` as compact JSON.
fn json<T: Serialize>(value: &T) -> Result<String, FormatError> {
    serde_json::to_string(value).map_err(FormatError::from)
}

impl From<serde_json::Error> for FormatError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e.to_string())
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

/// Serde of a byte string as hex.
mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::to_hex(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        super::from_hex(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests;
