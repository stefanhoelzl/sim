//! Format A's text: a header line `A|<class>|<isa>|<oracles>`, then a line per vector of fields separated by `|`:
//!
//! ```text
//!  <encoding> <row> | <insn> | R0..R15 | xPSR MSP PSP PRIMASK FAULTMASK BASEPRI CONTROL | <addr>:<bytes> ...
//!    | <addr>:<size> | <outcome> [| <rule> | <oracle>=<outcome> ...]
//! ```
//!
//! Every number is lower-case hex without a prefix. An outcome is `!<exception>`, or the completed state's
//! differences from the state before: `r<n>=` (R0 to R14), `pc=` where it isn't the next instruction's, `xpsr=`,
//! `msp=`, `psp=`, `primask=`, `faultmask=`, `basepri=`, `control=`, and a `w=<addr>:<bytes>` per run of changed
//! bytes, separated by spaces; nothing where only the pc moved on.

use std::collections::BTreeMap;

use super::{
    Block, Exception, Exclusive, Final, FormatError, ISA, Insn, Outcome, Ruled, State, Vector,
    VectorFile, from_hex, to_hex,
};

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

impl VectorFile {
    /// The file's text: the header, then a line per vector.
    ///
    /// # Errors
    /// [`FormatError::Text`] for a text with a separator or a line break: a class, an oracle's name, a rule, an
    /// exception's.
    pub fn to_text(&self) -> Result<String, FormatError> {
        let oracles = self.oracles.join(" ");
        let mut out = format!("A|{}|{ISA}|{}\n", plain(&self.class)?, plain(&oracles)?);
        for v in &self.tests {
            out.push_str(&line(v)?);
            out.push('\n');
        }
        Ok(out)
    }

    /// The file of `text`.
    ///
    /// # Errors
    /// [`FormatError::Header`] for another first line, [`FormatError::Line`] for a line that isn't a vector or whose
    /// R13 isn't the stack pointer CONTROL.SPSEL selects.
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        let mut lines = text.lines();
        let first = lines.next().unwrap_or_default();
        let header: Vec<&str> = first.split('|').collect();
        let [format, class, isa, oracles] = header[..] else {
            return Err(FormatError::Header(first.into()));
        };
        if format != super::FORMAT || isa != ISA {
            return Err(FormatError::Header(first.into()));
        }
        let tests = (2..)
            .zip(lines)
            .map(|(n, l)| vector(l).map_err(|e| FormatError::Line(n, e)))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            class: class.into(),
            oracles: oracles
                .split(' ')
                .filter(|o| !o.is_empty())
                .map(String::from)
                .collect(),
            tests,
        })
    }
}

/// `text`, if it has no separator and no line break.
fn plain(text: &str) -> Result<&str, FormatError> {
    if text.contains(['|', '\n', '\r']) {
        Err(FormatError::Text(text.into()))
    } else {
        Ok(text)
    }
}

/// The line of `v`.
fn line(v: &Vector) -> Result<String, FormatError> {
    let s = &v.initial;
    let regs: Vec<String> = s.regs.iter().map(|r| format!("{r:x}")).collect();
    let special: Vec<String> = specials(s).iter().map(|r| format!("{r:x}")).collect();
    let mem: Vec<String> = s.mem.iter().map(block).collect();
    let exclusive = s
        .exclusive
        .map(|e| format!("{:x}:{}", e.addr, e.size))
        .unwrap_or_default();
    let mut fields = vec![
        format!("{} {}", plain(&v.encoding)?, plain(&v.name)?),
        v.insn.to_string(),
        regs.join(" "),
        special.join(" "),
        mem.join(" "),
        exclusive,
        outcome(&v.outcome, s, v.insn)?,
    ];
    if let Some(ruled) = &v.ruled {
        fields.push(plain(&ruled.rule)?.into());
        for (oracle, o) in &ruled.others {
            fields.push(format!("{}={}", plain(oracle)?, outcome(o, s, v.insn)?));
        }
    }
    Ok(fields.join("|"))
}

/// A block's text: its address and its bytes.
fn block(b: &Block) -> String {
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

/// The text of `o`, the outcome of `insn` from `s`.
fn outcome(o: &Outcome, s: &State, insn: Insn) -> Result<String, FormatError> {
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
fn number(text: &str) -> Result<u32, String> {
    if !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(format!("{text:?}: not lower-case hex"));
    }
    u32::from_str_radix(text, 16).map_err(|e| format!("{text:?}: {e}"))
}

/// The `n` numbers of the field `text`.
fn numbers<const N: usize>(text: &str) -> Result<[u32; N], String> {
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

/// The encoding, the row, and the instruction of a vector's line.
pub(crate) fn instruction(text: &str) -> Result<(&str, &str, Insn), String> {
    let mut fields = text.split('|');
    let (encoding, name) = fields
        .next()
        .and_then(|f| f.split_once(' '))
        .ok_or("no encoding and row")?;
    let insn = fields.next().unwrap_or_default();
    let insn = insn.parse().map_err(|e: FormatError| e.to_string())?;
    Ok((encoding, name, insn))
}

/// The vector of a line.
fn vector(text: &str) -> Result<Vector, String> {
    let fields: Vec<&str> = text.split('|').collect();
    let [_, _, regs, special, mem, exclusive, end, ruled @ ..] = &fields[..] else {
        return Err(format!("{} fields, not 7 or more", fields.len()));
    };
    let (encoding, name, insn) = instruction(text)?;
    let [xpsr, msp, psp, primask, faultmask, basepri, control] = numbers::<7>(special)?;
    let initial = State {
        regs: numbers::<16>(regs)?,
        xpsr,
        msp,
        psp,
        primask,
        faultmask,
        basepri,
        control,
        mem: mem
            .split(' ')
            .filter(|b| !b.is_empty())
            .map(parse_block)
            .collect::<Result<_, _>>()?,
        exclusive: parse_exclusive(exclusive)?,
    };
    if !initial.sp_is_selected() {
        return Err("r13 isn't the stack pointer CONTROL.SPSEL selects".into());
    }
    let outcome = parse_outcome(end, &initial, insn)?;
    let ruled = parse_ruled(ruled, &initial, insn)?;
    Ok(Vector {
        name: name.into(),
        encoding: encoding.into(),
        insn,
        initial,
        outcome,
        ruled,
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

/// The ruled fields: the rule, then each other oracle's outcome.
fn parse_ruled(fields: &[&str], s: &State, insn: Insn) -> Result<Option<Ruled>, String> {
    let Some((rule, others)) = fields.split_first() else {
        return Ok(None);
    };
    if others.is_empty() {
        return Err("a rule without the others' outcomes".into());
    }
    let mut out = BTreeMap::new();
    for other in others {
        let (oracle, o) = other
            .split_once('=')
            .ok_or_else(|| format!("{other:?}: no oracle"))?;
        out.insert(oracle.to_owned(), parse_outcome(o, s, insn)?);
    }
    Ok(Some(Ruled {
        rule: (*rule).into(),
        others: out,
    }))
}

/// The outcome of `insn` from `s` of its text.
fn parse_outcome(text: &str, s: &State, insn: Insn) -> Result<Outcome, String> {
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
