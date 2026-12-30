//! The fields the files share: numbers, a state's registers, the monitor, and an outcome.
//!
//! Every number is lower-case hex without a prefix. An outcome is `!<exception>`, or the completed state's
//! differences from the state it ran from: `r<n>=` (R0 to R14), `pc=` where it isn't the next instruction's, `xpsr=`,
//! `msp=`, `psp=`, `primask=`, `faultmask=`, `basepri=`, `control=`, `msplim=`, `psplim=`, and a `w=<addr>:<bytes>` per run of changed
//! bytes, separated by spaces; nothing where only the pc moved on. A case of an FP class has the FP registers' changes
//! after them, `s<n>=`, `fpscr=`, and `fpca=`, also behind an exception but a lockup or a sleep, whose registers nobody
//! reads.

use super::{
    Block, Exception, Exclusive, Final, FormatError, Insn, Outcome, State, from_hex, to_hex,
};
use crate::{Fp, FpEnd};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// The names of the special registers in the order of a line, with their values in a state and a final state.
const SPECIAL: [&str; 9] = [
    "xpsr",
    "msp",
    "psp",
    "primask",
    "faultmask",
    "basepri",
    "control",
    "msplim",
    "psplim",
];

/// The exceptions by their names.
const EXCEPTIONS: [(&str, Exception); 14] = [
    ("undef_instr", Exception::UndefInstr),
    ("inv_state", Exception::InvState),
    ("inv_pc", Exception::InvPc),
    ("no_cp", Exception::NoCp),
    ("unaligned", Exception::Unaligned),
    ("div_by_zero", Exception::DivByZero),
    ("stack_overflow", Exception::StackOverflow),
    ("bus_fault", Exception::BusFault),
    ("mem_manage", Exception::MemManage),
    ("secure_fault", Exception::SecureFault),
    ("svc", Exception::Svc),
    ("bkpt", Exception::Bkpt),
    ("lockup", Exception::Lockup),
    ("sleep", Exception::Sleep),
];

impl Exception {
    /// Its name in the files, after `!`; none for [`Exception::Other`], which carries its own text.
    #[must_use]
    pub fn name(&self) -> Option<&'static str> {
        EXCEPTIONS.iter().find(|(_, x)| x == self).map(|(n, _)| *n)
    }
}

/// `text`, if it has no separator and no line break.
pub(crate) fn plain(text: &str) -> Result<&str, FormatError> {
    if text.bytes().any(|b| matches!(b, b'|' | b'\n' | b'\r')) {
        Err(FormatError::Text(text.into()))
    } else {
        Ok(text)
    }
}

/// The header `<kind>|<fields>` of a file, its fields checked.
pub(crate) fn header(kind: char, fields: &[&str]) -> Result<String, FormatError> {
    let fields: Vec<&str> = fields.iter().map(|f| plain(f)).collect::<Result<_, _>>()?;
    Ok(format!("{kind}|{}\n", fields.join("|")))
}

/// The fields after `<kind>|` of the header `first` of a file of `name`, `n` of them.
pub(crate) fn header_fields<'t>(
    name: &'static str,
    kind: char,
    first: &'t str,
    n: usize,
) -> Result<Vec<&'t str>, FormatError> {
    let bad = || FormatError::Header(name, first.into());
    let rest = first
        .strip_prefix(kind)
        .and_then(|r| r.strip_prefix('|'))
        .ok_or_else(bad)?;
    let fields: Vec<&str> = rest.split('|').collect();
    if fields.len() == n {
        Ok(fields)
    } else {
        Err(bad())
    }
}

/// A block's text: its address and its bytes.
pub(crate) fn block(b: &Block) -> String {
    format!("{:x}:{}", b.addr, to_hex(&b.data))
}

/// The special registers of `s` in the order of [`SPECIAL`].
const fn specials(s: &State) -> [u32; 9] {
    [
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

/// The special registers of `f` in the order of [`SPECIAL`].
const fn final_specials(f: &Final) -> [u32; 9] {
    [
        f.xpsr,
        f.msp,
        f.psp,
        f.primask,
        f.faultmask,
        f.basepri,
        f.control,
        f.msplim,
        f.psplim,
    ]
}

/// The text of `o`, the outcome of `insn` from `s`.
pub(super) fn outcome(o: &Outcome, s: &State, insn: Insn) -> Result<String, FormatError> {
    match (o, &s.fp) {
        (Outcome::Exception(e), Some(_)) if !without_registers(e) => Err(FormatError::Fp),
        (Outcome::Exception(Exception::Other(text)), _) => Ok(format!("!other:{}", plain(text)?)),
        (Outcome::Exception(e), _) => Ok(format!("!{}", e.name().unwrap_or_default())),
        (Outcome::FpException(e, end), Some(fp)) => {
            let name = e.name().ok_or(FormatError::Fp)?;
            let mut text = format!("!{name}");
            for change in fp_changes(end, fp) {
                text.push(' ');
                text.push_str(&change);
            }
            Ok(text)
        }
        (Outcome::Final(end), fp) if end.fp.is_some() == fp.is_some() => {
            Ok(changes(end, s, s.regs[15].wrapping_add(insn.size())).join(" "))
        }
        (Outcome::FpException(..) | Outcome::Final(_), _) => Err(FormatError::Fp),
    }
}

/// Whether nobody reads the registers after `e`: the core locks up or sleeps.
const fn without_registers(e: &Exception) -> bool {
    matches!(e, Exception::Lockup | Exception::Sleep)
}

/// What of the FP registers `end` differs from `fp`, in the order of a line.
fn fp_changes(end: &FpEnd, fp: &Fp) -> Vec<String> {
    let singles = end.s.iter().zip(fp.s).enumerate();
    let mut out: Vec<String> = singles
        .filter(|(_, (now, was))| *now != was)
        .map(|(n, (now, _))| format!("s{n}={now:x}"))
        .collect();
    for (name, now, was) in [("fpscr", end.fpscr, fp.fpscr), ("fpca", end.fpca, fp.fpca)] {
        if now != was {
            out.push(format!("{name}={now:x}"));
        }
    }
    out
}

/// What of `end` differs from `s`, the pc from `next`: each change `name=value`, in the order of a line.
pub(crate) fn changes(end: &Final, s: &State, next: u32) -> Vec<String> {
    let mut out = Vec::new();
    for r in (0..15).filter(|&r| end.regs[r] != s.regs[r]) {
        out.push(format!("r{r}={:x}", end.regs[r]));
    }
    if end.regs[15] != next {
        out.push(format!("pc={:x}", end.regs[15]));
    }
    let changed = SPECIAL.iter().zip(specials(s)).zip(final_specials(end));
    for ((name, _), value) in changed.filter(|((_, a), b)| a != b) {
        out.push(format!("{name}={value:x}"));
    }
    out.extend(end.writes.iter().map(|b| format!("w={}", block(b))));
    if let (Some(end), Some(fp)) = (&end.fp, &s.fp) {
        out.extend(fp_changes(end, fp));
    }
    out
}

/// A number in lower-case hex: no sign, no upper case.
pub(crate) fn number(text: &str) -> Result<u32, String> {
    if !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(format!("{text:?}: not lower-case hex"));
    }
    u32::from_str_radix(text, 16).map_err(|e| format!("{text:?}: {e}"))
}

/// The `n` numbers of the field `text`.
pub(super) fn numbers<const N: usize>(text: &str) -> Result<[u32; N], String> {
    let values: Vec<u32> = text.split(' ').map(number).collect::<Result<_, _>>()?;
    values
        .try_into()
        .map_err(|v: Vec<u32>| format!("{} numbers, not {N}", v.len()))
}

/// The block `<addr>:<bytes>`.
fn parse_block(text: &str) -> Result<Block, String> {
    let (addr, data) = text
        .split_once(':')
        .ok_or_else(|| format!("{text:?}: no address"))?;
    let data = from_hex(data).map_err(|e| e.to_string())?;
    Ok(Block {
        addr: number(addr)?,
        data,
    })
}

/// The monitor `<addr>:<size>`, none where empty.
pub(super) fn parse_exclusive(text: &str) -> Result<Option<Exclusive>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    let (addr, size) = text
        .split_once(':')
        .ok_or_else(|| format!("{text:?}: no size"))?;
    let size = size.parse().map_err(|e| format!("{size:?}: {e}"))?;
    Ok(Some(Exclusive {
        addr: number(addr)?,
        size,
    }))
}

/// The outcome of `insn` from `s` of its text.
pub(super) fn parse_outcome(text: &str, s: &State, insn: Insn) -> Result<Outcome, String> {
    if let Some(name) = text.strip_prefix('!') {
        let (name, changes) = match &s.fp {
            Some(_) => name.split_once(' ').unwrap_or((name, "")),
            None => (name, ""),
        };
        if let Some(other) = name.strip_prefix("other:") {
            return Ok(Outcome::Exception(Exception::Other(other.into())));
        }
        let found = EXCEPTIONS.iter().find(|(n, _)| *n == name);
        let (_, e) = found.ok_or_else(|| format!("no exception {name:?}"))?;
        return match s.fp {
            Some(fp) if !without_registers(e) => {
                let end = parse_fp_changes(changes, fp)?;
                Ok(Outcome::FpException(e.clone(), Box::new(end)))
            }
            _ if changes.is_empty() => Ok(Outcome::Exception(e.clone())),
            _ => Err(format!("{name}: registers that nobody reads")),
        };
    }
    let end = parse_changes(text, s, s.regs[15].wrapping_add(insn.size()))?;
    Ok(Outcome::Final(Box::new(end)))
}

/// The FP registers after an exception that differ from `fp` by the changes of `text`.
fn parse_fp_changes(text: &str, fp: Fp) -> Result<FpEnd, String> {
    let mut end = FpEnd::from(fp);
    let mut named = Vec::new();
    for change in text.split(' ').filter(|c| !c.is_empty()) {
        let (name, value) = change
            .split_once('=')
            .ok_or_else(|| format!("{change:?}: no value"))?;
        if named.contains(&name) {
            return Err(format!("{name} named twice"));
        }
        named.push(name);
        let slot = fp_register(&mut end, name);
        *slot.ok_or_else(|| format!("{change:?}: no such register"))? = number(value)?;
    }
    Ok(end)
}

/// The FP register `name` of `end`.
fn fp_register<'e>(end: &'e mut FpEnd, name: &str) -> Option<&'e mut u32> {
    match name {
        "fpscr" => Some(&mut end.fpscr),
        "fpca" => Some(&mut end.fpca),
        s => end.s.get_mut(register(s, 's')?),
    }
}

/// The number of the register `name` of the bank `bank`, in decimal as written: no sign, no leading zero.
fn register(name: &str, bank: char) -> Option<usize> {
    let n = name.strip_prefix(bank)?;
    n.parse().ok().filter(|k: &usize| k.to_string() == n)
}

/// The state that differs from `s`, its pc from `next`, by the changes of `text`.
pub(crate) fn parse_changes(text: &str, s: &State, next: u32) -> Result<Final, String> {
    let mut end = Final {
        regs: s.regs,
        xpsr: s.xpsr,
        msp: s.msp,
        psp: s.psp,
        primask: s.primask,
        faultmask: s.faultmask,
        basepri: s.basepri,
        control: s.control,
        msplim: s.msplim,
        psplim: s.psplim,
        writes: Vec::new(),
        fp: s.fp.map(FpEnd::from),
    };
    end.regs[15] = next;
    let mut named = Vec::new();
    for change in text.split(' ').filter(|c| !c.is_empty()) {
        let name = change.split_once('=').map_or(change, |(n, _)| n);
        if name != "w" && named.contains(&name) {
            return Err(format!("{name} named twice"));
        }
        named.push(name);
        apply(&mut end, change)?;
    }
    Ok(end)
}

/// Applies one change `name=value` to `end`.
fn apply(end: &mut Final, change: &str) -> Result<(), String> {
    let (name, value) = change
        .split_once('=')
        .ok_or_else(|| format!("{change:?}: no value"))?;
    if name == "w" {
        end.writes.push(parse_block(value)?);
        return Ok(());
    }
    let v = number(value)?;
    if let Some(slot) = end.fp.as_mut().and_then(|fp| fp_register(fp, name)) {
        *slot = v;
        return Ok(());
    }
    let slot = match name {
        "pc" => &mut end.regs[15],
        "xpsr" => &mut end.xpsr,
        "msp" => &mut end.msp,
        "psp" => &mut end.psp,
        "primask" => &mut end.primask,
        "faultmask" => &mut end.faultmask,
        "basepri" => &mut end.basepri,
        "control" => &mut end.control,
        "msplim" => &mut end.msplim,
        "psplim" => &mut end.psplim,
        r => {
            let n = register(r, 'r')
                .filter(|&n| n < 15)
                .ok_or_else(|| format!("{change:?}: no such register"))?;
            &mut end.regs[n]
        }
    };
    *slot = v;
    Ok(())
}

/// The decoded instruction of its text.
pub(super) fn parse_insn(text: &str) -> Result<Insn, String> {
    text.parse().map_err(|e: FormatError| e.to_string())
}
