//! An input's line: `enc=<encoding>,i=<row>,insn=<halfwords>`, then a `key=value` for each part of the state that isn't
//! its default ([`DEFAULT`], [`DEFAULT_MEMORY`]), in a fixed order: `r0` to `r12`, `r14`, `r15`, `xpsr`, `msp`, `psp`,
//! `primask`, `faultmask`, `basepri`, `control`, `msplim`, `psplim`, `mem` (the pattern's token), `mon` (the monitor,
//! `<addr>:<size>`); every number lower-case hex.
//!
//! ```text
//!  enc=T2,i=0c5,insn=f102 0301,r0=24,r15=2000a5ac,xpsr=1000000,msplim=2001b848,mem=f2/sp
//! ```
//!
//! A line of an FP class has the FP keys after them, `s0` to `s31`, `fpscr`, `fpdscr`, `cp10`, and `fpca`, each where it
//! isn't [`FP_DEFAULT`]'s; no other class's line has one.
//!
//! A row's name may hold `,` and `=` (a triple's does): it runs to `,insn=`, which no name holds. The hash of an input
//! is that of its filled state: of its full line, every key written, its default too, and R13, and of an FP class every FP
//! key, so that an FP default is in no other class's hash. R13 has no key of the line: it is the stack pointer
//! CONTROL.SPSEL selects, which the reader derives and the writer rejects another of.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;

use super::text::{number, parse_exclusive, parse_insn, plain};
use super::{Exclusive, FormatError, Input, State};
use crate::{FP_DEFAULT, FPDSCR_BITS, FPSCR_BITS, Fp, Memory, Pattern, input_hash, layout};

/// The registers a row sets nothing of, R0 to R14; the default state's but R13, the stack pointer.
///
/// Byte n of them, R0's lowest first, is the n-th of 5, 58, 111, ...
/// (steps of 53 modulo 256) but 0, 1, 0x7F, 0x80, 0xFF, and those of low nibble 6. So no two bytes of all are equal: a
/// register read or written for another, a byte lane, and a byte in place of a word each show. 7 words are negative, and
/// 7 or 8 bytes of every lane; the low two bits take each value.
pub const MARKERS: [u32; 15] = [
    0xA46F_3A05,
    0x7843_0ED9,
    0x4C17_E2AD,
    0x5520_EB81,
    0x29F4_BF8A,
    0xFDC8_935E,
    0xD19C_6732,
    0xDAA5_703B,
    0xAE79_440F,
    0x824D_18E3,
    0x8B21_ECB7,
    0x5F2A_F5C0,
    0x33FE_C994,
    0x07D2_9D68,
    0x10DB_713C,
];

/// The default state of a line, which its fields change.
///
/// R0 to R12 and R14 the [`MARKERS`], R13 MSP, which SPSEL 0 selects, R15 0; MSP and PSP the stack window's two
/// values, different in many bits, a multiple of 8 and one of 4, at its middle, which a load or store at an offset of SP
/// stays around; the limits 0, their reset value; the rest 0, the monitor open.
pub const DEFAULT: State = State {
    regs: [
        MARKERS[0],
        MARKERS[1],
        MARKERS[2],
        MARKERS[3],
        MARKERS[4],
        MARKERS[5],
        MARKERS[6],
        MARKERS[7],
        MARKERS[8],
        MARKERS[9],
        MARKERS[10],
        MARKERS[11],
        MARKERS[12],
        layout::STACK + 0x840,
        MARKERS[14],
        0,
    ],
    xpsr: 0,
    msp: layout::STACK + 0x840,
    psp: layout::STACK + 0x984,
    primask: 0,
    faultmask: 0,
    basepri: 0,
    control: 0,
    msplim: 0,
    psplim: 0,
    mem: Vec::new(),
    exclusive: None,
    fp: None,
};

/// The default memory of a line: every word 0.
pub const DEFAULT_MEMORY: Pattern = Pattern {
    memory: Memory::Word(0),
    sp: false,
};

/// The keys after the instruction, in the order of a line.
const KEYS: [&str; 27] = [
    "r0",
    "r1",
    "r2",
    "r3",
    "r4",
    "r5",
    "r6",
    "r7",
    "r8",
    "r9",
    "r10",
    "r11",
    "r12",
    "r13",
    "r14",
    "r15",
    "xpsr",
    "msp",
    "psp",
    "primask",
    "faultmask",
    "basepri",
    "control",
    "msplim",
    "psplim",
    "mem",
    "mon",
];

/// The keys of the FP state, after those of [`KEYS`].
const FP_KEYS: [&str; 36] = [
    "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "s12", "s13", "s14",
    "s15", "s16", "s17", "s18", "s19", "s20", "s21", "s22", "s23", "s24", "s25", "s26", "s27",
    "s28", "s29", "s30", "s31", "fpscr", "fpdscr", "cp10", "fpca",
];

/// The number of the key `k` of [`FP_KEYS`] in `fp`.
const fn fp_slot(fp: &mut Fp, k: usize) -> &mut u32 {
    match k {
        0..32 => &mut fp.s[k],
        32 => &mut fp.fpscr,
        33 => &mut fp.fpdscr,
        34 => &mut fp.cp10,
        _ => &mut fp.fpca,
    }
}

/// The numbers of `s` in the order of [`KEYS`], up to the limits.
const fn numbers(s: &State) -> [u32; 25] {
    let r = &s.regs;
    [
        r[0],
        r[1],
        r[2],
        r[3],
        r[4],
        r[5],
        r[6],
        r[7],
        r[8],
        r[9],
        r[10],
        r[11],
        r[12],
        r[13],
        r[14],
        r[15],
        s.xpsr,
        s.msp,
        s.psp,
        s.primask,
        s.faultmask,
        s.basepri,
        s.control,
        s.msplim,
        s.psplim,
    ]
}

/// The number of the key `k` of [`KEYS`] in `s`, up to the limits.
const fn slot(s: &mut State, k: usize) -> &mut u32 {
    match k {
        0..16 => &mut s.regs[k],
        16 => &mut s.xpsr,
        17 => &mut s.msp,
        18 => &mut s.psp,
        19 => &mut s.primask,
        20 => &mut s.faultmask,
        21 => &mut s.basepri,
        22 => &mut s.control,
        23 => &mut s.msplim,
        _ => &mut s.psplim,
    }
}

/// The monitor's text: `<addr>:<size>`, empty where it is open.
fn monitor(e: Option<Exclusive>) -> String {
    e.map(|e| format!("{:x}:{}", e.addr, e.size))
        .unwrap_or_default()
}

/// The line of `input` in its inputs file, without the line break: the fields that differ from the default.
///
/// # Errors
/// [`FormatError::Text`] for an encoding or a row with a separator, a line break, or `,insn=`, or an encoding with `,`;
/// [`FormatError::Stack`] for an R13 that isn't the stack pointer CONTROL.SPSEL selects, which no line holds.
pub fn input_line(input: &Input) -> Result<String, FormatError> {
    line(input, false)
}

/// The full line of `input`: every key written, its default too; the canonical text of its filled state, which
/// [`Input::hash`] hashes.
///
/// # Errors
/// As [`input_line`].
pub(super) fn full_line(input: &Input) -> Result<String, FormatError> {
    line(input, true)
}

/// The line of `input`, every key where `full`, else those whose value isn't the default.
fn line(input: &Input, full: bool) -> Result<String, FormatError> {
    let bad = || FormatError::Text(input.id());
    let encoding = plain(&input.encoding)?;
    let row = plain(&input.row)?;
    if encoding.contains(',') || row.contains(",insn=") {
        return Err(bad());
    }
    // R13 has no key: the reader derives it, so a line holds only the stack pointer SPSEL selects.
    if !input.state.sp_is_selected() {
        return Err(FormatError::Stack(input.id()));
    }
    let mut out = format!("enc={encoding},i={row},insn={}", input.insn);
    let (now, was) = (numbers(&input.state), numbers(&DEFAULT));
    for ((key, v), d) in KEYS.iter().zip(now).zip(was) {
        if full || v != d && *key != "r13" {
            let _ = write!(out, ",{key}={v:x}");
        }
    }
    if full || input.pattern != DEFAULT_MEMORY {
        let _ = write!(out, ",mem={}", input.pattern);
    }
    if full || input.state.exclusive.is_some() {
        let _ = write!(out, ",mon={}", monitor(input.state.exclusive));
    }
    if let Some(mut fp) = input.state.fp {
        let mut was = FP_DEFAULT;
        for (k, key) in FP_KEYS.iter().enumerate() {
            let (v, d) = (*fp_slot(&mut fp, k), *fp_slot(&mut was, k));
            if full || v != d {
                let _ = write!(out, ",{key}={v:x}");
            }
        }
    }
    Ok(out)
}

impl Input {
    /// The hash of its filled state ([`input_hash`] of its full line): a line written another way hashes the same, and
    /// a changed default changes every hash.
    ///
    /// # Errors
    /// As [`input_line`].
    pub fn hash(&self) -> Result<u64, FormatError> {
        full_line(self).map(|line| input_hash(line.as_bytes()))
    }
}

/// The input of a line.
pub(super) fn parse_input(line: &str) -> Result<Input, String> {
    parse(line, None)
}

/// The input of a line of an FP class.
pub(super) fn parse_fp_input(line: &str) -> Result<Input, String> {
    parse(line, Some(FP_DEFAULT))
}

/// The input of a line whose FP state, if it has one, is `fp` but for its FP keys.
fn parse(line: &str, mut fp: Option<Fp>) -> Result<Input, String> {
    let rest = line.strip_prefix("enc=").ok_or("no enc= first")?;
    let (encoding, rest) = rest.split_once(",i=").ok_or("no i= after enc=")?;
    let (row, rest) = rest.split_once(",insn=").ok_or("no insn= after i=")?;
    if encoding.contains(',') {
        return Err(format!("{encoding:?}: an encoding with a comma"));
    }
    let mut fields = rest.split(',');
    let insn = parse_insn(fields.next().unwrap_or_default())?;
    let mut state = DEFAULT.clone();
    let mut pattern = DEFAULT_MEMORY;
    let mut next = 0;
    for field in fields {
        let (key, value) = field
            .split_once('=')
            .ok_or_else(|| format!("{field:?}: no value"))?;
        let k = KEYS
            .iter()
            .chain(FP_KEYS.iter().filter(|_| fp.is_some()))
            .position(|&n| n == key && n != "r13")
            .ok_or_else(|| format!("{key:?}: no such key"))?;
        if k < next {
            return Err(format!("{key:?} repeated or out of order"));
        }
        next = k + 1;
        if let Some(fp) = fp.as_mut().filter(|_| k >= KEYS.len()) {
            *fp_slot(fp, k - KEYS.len()) = number(value)?;
            continue;
        }
        match key {
            "mem" => pattern = value.parse()?,
            "mon" => state.exclusive = parse_exclusive(value)?,
            _ => *slot(&mut state, k) = number(value)?,
        }
    }
    state.fp = fp;
    check(&state)?;
    state.regs[13] = state.selected_sp();
    Ok(Input {
        encoding: encoding.into(),
        row: row.into(),
        insn,
        state,
        pattern,
    })
}

/// Fails for a limit not a multiple of 8 [DDI0553 rB.z §D1.2.177 p.1757], and for a bit or a value the FP registers don't
/// hold: a reserved bit of FPSCR or FPDSCR, CP10 10, which is UNPREDICTABLE [§D1.2.14 p.1483], or an FPCA above 1.
fn check(state: &State) -> Result<(), String> {
    for (name, limit) in [("msplim", state.msplim), ("psplim", state.psplim)] {
        if !limit.is_multiple_of(8) {
            return Err(format!("{name} {limit:x}: not a multiple of 8"));
        }
    }
    let Some(fp) = &state.fp else {
        return Ok(());
    };
    for (name, v, held) in [
        ("fpscr", fp.fpscr, fp.fpscr & !FPSCR_BITS == 0),
        ("fpdscr", fp.fpdscr, fp.fpdscr & !FPDSCR_BITS == 0),
        ("cp10", fp.cp10, matches!(fp.cp10, 0 | 1 | 3)),
        ("fpca", fp.fpca, fp.fpca <= 1),
    ] {
        if !held {
            return Err(format!("{name} {v:x}: no value of the register"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
