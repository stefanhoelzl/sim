//! The fields the files share: numbers, a state's registers, the monitor, an outcome, and accesses.
//!
//! Every number is lower-case hex without a prefix. An outcome is `!<exception>`, or the completed state's
//! differences from the state it ran from: `r<n>=` (R0 to R14), `pc=` where it isn't the next instruction's, `xpsr=`,
//! `msp=`, `psp=`, `primask=`, `faultmask=`, `basepri=`, `control=`, and a `w=<addr>:<bytes>` per run of changed
//! bytes, separated by spaces; nothing where only the pc moved on.

use super::{
    Block, Exception, Exclusive, Final, FormatError, Insn, Outcome, State, from_hex, to_hex,
};
use crate::oracle::Access;

/// The names of the special registers in the order of a line, with their values in a state and a final state.
const SPECIAL: [&str; 7] = [
    "xpsr",
    "msp",
    "psp",
    "primask",
    "faultmask",
    "basepri",
    "control",
];

/// The exceptions by their names.
const EXCEPTIONS: [(&str, Exception); 12] = [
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
];

/// `text`, if it has no separator and no line break.
pub(super) fn plain(text: &str) -> Result<&str, FormatError> {
    if text.contains(['|', '\n', '\r']) {
        Err(FormatError::Text(text.into()))
    } else {
        Ok(text)
    }
}

/// The header `<kind>|<fields>` of a file, its fields checked.
pub(super) fn header(kind: char, fields: &[&str]) -> Result<String, FormatError> {
    let fields: Vec<&str> = fields.iter().map(|f| plain(f)).collect::<Result<_, _>>()?;
    Ok(format!("{kind}|{}\n", fields.join("|")))
}

/// The fields after `<kind>|` of the header `first` of a file of `name`, `n` of them.
pub(super) fn header_fields<'t>(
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
pub(super) fn block(b: &Block) -> String {
    format!("{:x}:{}", b.addr, to_hex(&b.data))
}

/// The special registers of `s` in the order of [`SPECIAL`].
const fn specials(s: &State) -> [u32; 7] {
    [
        s.xpsr,
        s.msp,
        s.psp,
        s.primask,
        s.faultmask,
        s.basepri,
        s.control,
    ]
}

/// The special registers of `f` in the order of [`SPECIAL`].
const fn final_specials(f: &Final) -> [u32; 7] {
    [
        f.xpsr,
        f.msp,
        f.psp,
        f.primask,
        f.faultmask,
        f.basepri,
        f.control,
    ]
}

/// The fields of the registers, the special registers, and the monitor of `s`.
pub(super) fn state_fields(s: &State) -> [String; 3] {
    let regs: Vec<String> = s.regs.iter().map(|r| format!("{r:x}")).collect();
    let special: Vec<String> = specials(s).iter().map(|r| format!("{r:x}")).collect();
    let exclusive = s
        .exclusive
        .map(|e| format!("{:x}:{}", e.addr, e.size))
        .unwrap_or_default();
    [regs.join(" "), special.join(" "), exclusive]
}

/// The state of the fields of its registers, its special registers, and its monitor, without memory.
pub(super) fn parse_state(regs: &str, special: &str, exclusive: &str) -> Result<State, String> {
    let [xpsr, msp, psp, primask, faultmask, basepri, control] = numbers::<7>(special)?;
    let state = State {
        regs: numbers::<16>(regs)?,
        xpsr,
        msp,
        psp,
        primask,
        faultmask,
        basepri,
        control,
        mem: Vec::new(),
        exclusive: parse_exclusive(exclusive)?,
    };
    if state.sp_is_selected() {
        Ok(state)
    } else {
        Err("r13 isn't the stack pointer CONTROL.SPSEL selects".into())
    }
}

/// The text of `o`, the outcome of `insn` from `s`.
pub(super) fn outcome(o: &Outcome, s: &State, insn: Insn) -> Result<String, FormatError> {
    let end = match o {
        Outcome::Exception(Exception::Other(text)) => {
            return Ok(format!("!other:{}", plain(text)?));
        }
        Outcome::Exception(e) => {
            let name = EXCEPTIONS
                .iter()
                .find(|(_, x)| x == e)
                .map_or("", |(n, _)| n);
            return Ok(format!("!{name}"));
        }
        Outcome::Final(end) => end,
    };
    let mut out = Vec::new();
    for r in (0..15).filter(|&r| end.regs[r] != s.regs[r]) {
        out.push(format!("r{r}={:x}", end.regs[r]));
    }
    if end.regs[15] != s.regs[15].wrapping_add(insn.size()) {
        out.push(format!("pc={:x}", end.regs[15]));
    }
    let changed = SPECIAL.iter().zip(specials(s)).zip(final_specials(end));
    for ((name, _), value) in changed.filter(|((_, a), b)| a != b) {
        out.push(format!("{name}={value:x}"));
    }
    out.extend(end.writes.iter().map(|b| format!("w={}", block(b))));
    Ok(out.join(" "))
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
fn parse_exclusive(text: &str) -> Result<Option<Exclusive>, String> {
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
        if let Some(other) = name.strip_prefix("other:") {
            return Ok(Outcome::Exception(Exception::Other(other.into())));
        }
        let found = EXCEPTIONS.iter().find(|(n, _)| *n == name);
        return found
            .map(|(_, e)| Outcome::Exception(e.clone()))
            .ok_or_else(|| format!("no exception {name:?}"));
    }
    let mut end = Final {
        regs: s.regs,
        xpsr: s.xpsr,
        msp: s.msp,
        psp: s.psp,
        primask: s.primask,
        faultmask: s.faultmask,
        basepri: s.basepri,
        control: s.control,
        writes: Vec::new(),
    };
    end.regs[15] = s.regs[15].wrapping_add(insn.size());
    let mut named = Vec::new();
    for change in text.split(' ').filter(|c| !c.is_empty()) {
        let name = change.split_once('=').map_or(change, |(n, _)| n);
        if name != "w" && named.contains(&name) {
            return Err(format!("{name} named twice"));
        }
        named.push(name);
        apply(&mut end, change)?;
    }
    Ok(Outcome::Final(Box::new(end)))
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
    let slot = match name {
        "pc" => &mut end.regs[15],
        "xpsr" => &mut end.xpsr,
        "msp" => &mut end.msp,
        "psp" => &mut end.psp,
        "primask" => &mut end.primask,
        "faultmask" => &mut end.faultmask,
        "basepri" => &mut end.basepri,
        "control" => &mut end.control,
        r => {
            // Decimal, as written: no sign, no leading zero.
            let n: usize = r
                .strip_prefix('r')
                .and_then(|n| n.parse().ok().filter(|k: &usize| k.to_string() == n))
                .filter(|&n| n < 15)
                .ok_or_else(|| format!("{change:?}: no such register"))?;
            &mut end.regs[n]
        }
    };
    *slot = v;
    Ok(())
}

/// The text of `accesses`: `r<addr>:<size>` or `w<addr>:<size>`, separated by spaces.
pub(super) fn accesses(accesses: &[Access]) -> String {
    let one = |a: &Access| {
        let kind = if a.write { 'w' } else { 'r' };
        format!("{kind}{:x}:{:x}", a.addr, a.size)
    };
    accesses.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// The accesses of their text.
pub(super) fn parse_accesses(text: &str) -> Result<Vec<Access>, String> {
    let one = |a: &str| {
        let (kind, rest) = a.split_at_checked(1).unwrap_or_default();
        let write = match kind {
            "r" => false,
            "w" => true,
            _ => return Err(format!("{a:?}: not an access")),
        };
        let (addr, size) = rest
            .split_once(':')
            .ok_or_else(|| format!("{a:?}: no size"))?;
        Ok(Access {
            addr: number(addr)?,
            size: number(size)?,
            write,
        })
    };
    text.split(' ').filter(|a| !a.is_empty()).map(one).collect()
}

/// The decoded instruction of its text.
pub(super) fn parse_insn(text: &str) -> Result<Insn, String> {
    text.parse().map_err(|e: FormatError| e.to_string())
}
