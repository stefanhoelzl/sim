//! The rules of a program's text: a list of what a line may be, everything else refused.
//!
//! No instruction of the list reaches memory, and no operand names R10, R11, a stack pointer, or the pc: a program
//! reaches the log, the built registers by their names, the line of interrupt 49, and its counter by the macros of
//! `common.inc`, `accesses.inc`, and `fp.inc` alone, which hold the barriers. Nothing but this list keeps a program from
//! the System Control Space. The lines of `fp.inc` and the FP instructions ([`FP_LINES`]) are an FP program's alone.

use std::collections::BTreeSet;

use super::registers::{block, numbered};
use crate::format::layout;
use crate::format::programs::Need;

/// What a program's text says of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    /// The blocks whose registers and instructions it names.
    pub(crate) needs: BTreeSet<Need>,
    /// Whether it moves a stack out of the stack window, by `PSP_AT`.
    pub(crate) leaves_stack: bool,
}

/// What an operand may be.
#[derive(Clone, Copy, Debug)]
enum Operand {
    /// R0 to R9 or R12.
    Register,
    /// A register, or LR.
    RegisterOrLr,
    /// `#` and a number.
    Immediate,
    /// A number, or numbers joined by `|` and `<<`.
    Value,
    /// An offset in the stack window, with room for the frames below it.
    StackOffset,
    /// A built register.
    Built,
    /// A handler's name.
    Handler,
    /// A numbered label, before or behind.
    Label,
    /// A word that an access stores, any number: no line can take it as an address.
    Stored,
    /// One of S0 to S31.
    Single,
    /// The number of one.
    SingleNumber,
    /// An offset in `fp.inc`'s page of the data window.
    PageOffset,
    /// One of these words.
    One(&'static [&'static str]),
}

use Operand::{
    Built, Handler, Immediate, Label, One, PageOffset, Register, RegisterOrLr, Single,
    SingleNumber, StackOffset, Stored, Value,
};

/// The flags of CPSID, CPSIE, and `UNMASK`.
const FLAGS: Operand = One(&["i", "f"]);

/// The place of an access in its register.
const OFFSET: Operand = One(&["0", "1", "2", "3"]);

/// The first of two built registers, one behind the other.
const PAIR: Operand = One(&["SHPR1", "SHPR2"]);

/// What a line may be: the first word, then its operands. The directive and the macros of `common.inc`, those
/// of `accesses.inc`, then the instructions.
const LINES: [(&str, &[Operand]); 50] = [
    (
        ".include",
        &[One(&["\"common.inc\"", "\"accesses.inc\"", FP_FILE])],
    ),
    ("PROGRAM", &[]),
    ("HANDLER", &[Handler]),
    ("END", &[Value]),
    ("VALUE", &[RegisterOrLr, Value]),
    ("LOG", &[RegisterOrLr]),
    ("MARK", &[Value]),
    ("LOGREG", &[Built]),
    ("LOAD", &[Register, Built]),
    ("STORE", &[Built, Value]),
    ("LINE", &[One(&["0", "1"])]),
    ("UNMASK", &[FLAGS]),
    ("SPECIAL", &[One(&WRITTEN), Value]),
    ("STACK", &[One(&["msp", "psp"]), StackOffset]),
    ("PSP_AT", &[Built]),
    ("LOGFRAME", &[]),
    ("COUNT", &[Register]),
    ("COUNTED", &[Register]),
    ("CLEAR_EVENT", &[]),
    ("STOP_TIMER", &[]),
    (
        "READ",
        &[One(&["ldr.w", "ldrh.w", "ldrb.w"]), Built, OFFSET],
    ),
    (
        "WRITE",
        &[One(&["str.w", "strh.w", "strb.w"]), Built, OFFSET, Stored],
    ),
    (
        "READ_UNPRIVILEGED",
        &[
            One(&["ldrt", "ldrht", "ldrbt", "ldrsht", "ldrsbt"]),
            Built,
            OFFSET,
        ],
    ),
    (
        "WRITE_UNPRIVILEGED",
        &[One(&["strt", "strht", "strbt"]), Built, OFFSET, Stored],
    ),
    ("LDM_TWO", &[PAIR]),
    ("LDRD_TWO", &[PAIR]),
    ("STM_TWO", &[PAIR, Stored, Stored]),
    ("STRD_TWO", &[PAIR, Stored, Stored]),
    ("STEP_OVER", &[]),
    ("WRAP", &[]),
    ("HOLD_COUNT", &[]),
    ("NONZERO", &[Built]),
    ("movw", &[Register, Immediate]),
    ("mvn", &[Register, Register]),
    ("adds", &[Register, Register, Immediate]),
    ("subs", &[Register, Register, Immediate]),
    ("cmp", &[Register, Immediate]),
    ("tst", &[Register, Immediate]),
    ("b", &[Label]),
    ("beq", &[Label]),
    ("bne", &[Label]),
    ("bx", &[One(&["lr"])]),
    ("svc", &[Immediate]),
    ("udf", &[Immediate]),
    ("sev", &[]),
    ("wfe", &[]),
    ("wfi", &[]),
    ("cpsid", &[FLAGS]),
    ("mrs", &[Register, One(&READ)]),
    ("msr", &[One(&["apsr_nzcvq"]), Register]),
];

/// The shared file of an FP program, as its `.include` names it.
const FP_FILE: &str = "\"fp.inc\"";

/// The operands of a run of S registers: the first one's number and the last one's.
const RUN: [Operand; 2] = [SingleNumber, SingleNumber];

/// What a line of an FP program may be besides: the macros of `fp.inc`, then the FP instructions, none of which reaches
/// memory.
const FP_LINES: [(&str, &[Operand]); 37] = [
    ("SINGLES", &[RUN[0], RUN[1], Value]),
    ("LOGSINGLES", &RUN),
    ("LOGSINGLE", &[Single]),
    ("STATUS", &[Value]),
    ("LOGSTATUS", &[]),
    ("LOGCONTROL", &[]),
    ("LOGFPFRAME", &[]),
    ("LOGBEHIND", &[]),
    ("STACK_WORD", &[StackOffset, Stored]),
    ("FPCAR_PAGE", &[PageOffset]),
    ("FPCAR_AT", &[Built]),
    ("LOGPAGE", &[PageOffset, Value]),
    ("LOGSTACK", &[StackOffset, Value]),
    ("LIMIT", &[One(&["msplim", "psplim"]), StackOffset]),
    ("RETURN", &[One(&RETURNS)]),
    ("FRAME", &[StackOffset, Label, Value, Value]),
    ("FPFRAME", &[StackOffset, Value, Stored]),
    ("VLDR_PAGE", &[Single, PageOffset]),
    ("VSTR_PAGE", &[Single, PageOffset]),
    ("VLDM_PAGE", &[PageOffset, RUN[0], RUN[1]]),
    ("VSTM_PAGE", &[PageOffset, RUN[0], RUN[1]]),
    ("VPUSH_PAGE", &[PageOffset, RUN[0], RUN[1]]),
    ("VPOP_PAGE", &[PageOffset, RUN[0], RUN[1]]),
    ("VMOV_IF", &[One(&["eq", "ne"]), Single, Register]),
    ("FP_WORD", &[One(&WORDS)]),
    ("THREAD", &[StackOffset, Label]),
    ("SWITCH", &[]),
    ("vmov", &[Single, Register]),
    ("vmov.f32", &[Single, Single]),
    ("vadd.f32", &[Single, Single, Single]),
    ("vdiv.f32", &[Single, Single, Single]),
    ("vcmp.f32", &[Single, Single]),
    ("vcvt.s32.f32", &[Single, Single]),
    ("vseleq.f32", &[Single, Single, Single]),
    ("vrintz.f32", &[Single, Single]),
    ("vmrs", &[Register, One(&["fpscr"])]),
    ("vmsr", &[One(&["fpscr"]), Register]),
];

/// The low bytes of the `EXC_RETURN` values without the Security Extension [DDI0553 rB.z §D1.2.96 p.1628-1629].
const RETURNS: [&str; 6] = ["0xA0", "0xA8", "0xAC", "0xB0", "0xB8", "0xBC"];

/// The FP words without an instruction in the assembler: a double-precision VADD, UNDEFINED on this FPU, and VLDM of no
/// register at R0.
const WORDS: [&str; 2] = ["0xEE300B00", "0xEC900A00"];

/// The special registers that `SPECIAL` writes, and those that a program reads.
const WRITTEN: [&str; 4] = ["primask", "faultmask", "basepri", "control"];
const READ: [&str; 7] = [
    "primask",
    "faultmask",
    "basepri",
    "control",
    "msp",
    "psp",
    "ipsr",
];

/// The handlers' names but the interrupts'.
pub(super) const HANDLERS: [&str; 9] = [
    "h_nmi",
    "h_hardfault",
    "h_memmanage",
    "h_busfault",
    "h_usagefault",
    "h_svcall",
    "h_debugmonitor",
    "h_pendsv",
    "h_systick",
];

/// FPSCR's IDC, UFC, OFC, DZC, and IOC [DDI0553 rB.z §D1.2.103], which the board's SYSCFG lets through at a reset.
const INTERRUPTING: u32 = 1 << 7 | 0b1111;

/// CONTROL.FPCA: an FP context is active [DDI0553 rB.z §D1.2.29 p.1517].
const FPCA: u32 = 1 << 2;

/// The board's interrupts.
pub(super) const INTERRUPTS: u32 = 126;

/// A line of a program that holds a statement.
#[derive(Clone, Copy, Debug)]
struct Statement<'t> {
    /// Its number, from 1.
    line: usize,
    /// Its first word, behind a label.
    word: &'t str,
    /// The text of its operands.
    rest: &'t str,
}

impl<'t> Statement<'t> {
    /// The statement of `text`, the line `line`; none of a line that is empty, a comment, or a label alone.
    fn of(line: usize, text: &'t str) -> Option<Self> {
        let code = text.split('@').next().unwrap_or_default().trim();
        let label = |t: &&str| matches!(t.as_bytes(), [b'1'..=b'9', b':', ..]);
        let code = Some(code).filter(label).map_or(code, |t| t[2..].trim());
        let (word, rest) = code.split_once(char::is_whitespace).unwrap_or((code, ""));
        (!word.is_empty()).then_some(Self {
            line,
            word,
            rest: rest.trim(),
        })
    }

    /// Its operands.
    fn operands(self) -> impl Iterator<Item = &'t str> {
        let operands = self.rest.split(',').map(str::trim);
        operands.filter(move |_| !self.rest.is_empty())
    }

    /// The error of this line, `why`.
    fn refused(self, why: &str) -> String {
        format!("line {}: {} {}: {why}", self.line, self.word, self.rest)
    }

    /// Fails for a word that isn't on the list, or an operand that isn't its.
    fn listed(self) -> Result<(), String> {
        let mut lines = LINES.iter().chain(&FP_LINES);
        let line = lines.find(|(word, _)| *word == self.word);
        let (_, kinds) = line.ok_or_else(|| self.refused("not a line of a program"))?;
        if self.operands().count() != kinds.len() {
            return Err(self.refused(&format!("not {} operands", kinds.len())));
        }
        match self.operands().zip(*kinds).find(|(o, k)| !k.takes(o)) {
            Some((operand, kind)) => Err(self.refused(&format!("{operand:?} isn't {kind:?}"))),
            None => Ok(()),
        }
    }

    /// Whether it stores to `name`, and the word that it stores there: where an access of a part of the word stores
    /// nothing, ones below its bytes and zeros above them.
    fn stores(self, name: &str) -> Option<u32> {
        // #[gamma::skip(cond.always_false, reason = "a shortcut: the operand is compared with the name below")]
        if !self.rest.contains(name) {
            return None;
        }
        let operands: Vec<&str> = self.operands().collect();
        let (at, offset, stored) = match (self.word, &operands[..]) {
            ("STORE", [at, stored]) => (*at, "0", value(stored)),
            ("WRITE" | "WRITE_UNPRIVILEGED", [_, at, offset, stored]) => {
                (*at, *offset, digits(stored))
            }
            _ => return None,
        };
        let shifted = |(offset, stored): (u32, u32)| {
            let below = 8 * offset;
            stored << below | ((1 << below) - 1)
        };
        let access = digits(offset).zip(stored);
        access.filter(|_| at == name).map(shifted)
    }

    /// Whether an FP program alone holds it: one of [`FP_LINES`], and a write of CONTROL's FPCA.
    fn of_fp(self) -> bool {
        FP_LINES.iter().any(|(word, _)| *word == self.word)
            || self.control().is_some_and(|v| v & FPCA != 0)
    }

    /// What it writes to CONTROL.
    fn control(self) -> Option<u32> {
        let mut control = self.operands().skip_while(|o| *o != "control");
        // #[gamma::skip(logical.and_remove_left, reason = "no other line has an operand behind `control`")]
        control
            .nth(1)
            .filter(|_| self.word == "SPECIAL")
            .and_then(value)
    }

    /// Whether it starts the timer.
    fn starts_timer(self) -> bool {
        matches!(self.word, "WRAP" | "HOLD_COUNT") || self.stores("SYST_CSR").is_some()
    }
}

impl Operand {
    /// Whether the operand `text` is one.
    fn takes(self, text: &str) -> bool {
        match self {
            Register => matches!(
                text,
                "r0" | "r1" | "r2" | "r3" | "r4" | "r5" | "r6" | "r7" | "r8" | "r9" | "r12"
            ),
            RegisterOrLr => text == "lr" || Register.takes(text),
            Immediate => text.strip_prefix('#').and_then(number).is_some(),
            Value => value(text).is_some(),
            StackOffset => {
                value(text).is_some_and(|v| v % 4 == 0 && (0x400..=layout::STACK_SIZE).contains(&v))
            }
            Built => block(text).is_some(),
            Handler => is_handler(text),
            Label => matches!(text.as_bytes(), [b'1'..=b'9', b'b' | b'f']),
            Stored => digits(text).is_some(),
            Single => text.strip_prefix('s').is_some_and(|n| numbered(n, 32)),
            SingleNumber => numbered(text, 32),
            PageOffset => value(text).is_some_and(|v| {
                // #[gamma::skip(literal.int_decrement, reason = "an offset is a multiple of 4")]
                let within = v < 0xF00;
                v % 4 == 0 && within
            }),
            One(words) => words.contains(&text),
        }
    }
}

/// Whether `name` is a handler's of `link.ld`.
fn is_handler(name: &str) -> bool {
    let interrupt = name.strip_prefix("h_irq");
    HANDLERS.contains(&name) || interrupt.is_some_and(|n| numbered(n, INTERRUPTS))
}

/// The number `text`, decimal or hex after `0x`; none from `0xE000_0000` on, where an address of the private
/// peripheral bus would stand.
fn number(text: &str) -> Option<u32> {
    digits(text).filter(|n| *n < 0xE000_0000)
}

/// The number `text`, decimal or hex after `0x`.
fn digits(text: &str) -> Option<u32> {
    let n = match text.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => text.parse(),
    };
    n.ok()
}

/// The value `text`: numbers, each shifted left by another after `<<`, joined by `|`; none where a part or the whole
/// isn't a [`number`].
fn value(text: &str) -> Option<u32> {
    let part = |t: &str| match t.split_once("<<") {
        Some((n, by)) => {
            let (n, by) = (number(n.trim())?, number(by.trim())?);
            let shifted = u64::from(n).checked_shl(by)?;
            u32::try_from(shifted).ok()
        }
        None => number(t.trim()),
    };
    let parts: Option<Vec<u32>> = text.split('|').map(part).collect();
    let whole = parts?.into_iter().fold(0, |all, n| all | n);
    (whole < 0xE000_0000).then_some(whole)
}

/// Fails unless `text`, the assembly of a program, keeps every rule; what it says of the program.
pub(crate) fn check(text: &str) -> Result<Facts, String> {
    let lines = (1..).zip(text.lines());
    let all: Vec<Statement<'_>> = lines.filter_map(|(n, l)| Statement::of(n, l)).collect();
    all.iter().try_for_each(|s| s.listed())?;
    starts(&all)?;
    ends(&all)?;
    let mut facts = Facts::default();
    let fp = all[0].rest == FP_FILE;
    for s in &all {
        writes(*s, fp)?;
        facts.leaves_stack |= s.word == "PSP_AT";
        facts.needs.extend(s.operands().filter_map(block));
        facts.needs.extend(match s.word {
            "LINE" => &[Need::Line][..],
            "sev" | "wfe" | "wfi" | "CLEAR_EVENT" => &[Need::Sleep],
            "STOP_TIMER" => &[Need::Systick, Need::Scb],
            "WRAP" | "HOLD_COUNT" => &[Need::Systick],
            _ if s.of_fp() => &[Need::Fp],
            _ => &[],
        });
    }
    if facts.needs.contains(&Need::Fp) != fp {
        return Err("fp.inc without a line of an FP program, or one without fp.inc".into());
    }
    Ok(facts)
}

/// Fails unless a program starts with a shared file, then its entry, each once, and one with a WFE then clears the
/// event register, which no debugger's write reaches.
fn starts(all: &[Statement<'_>]) -> Result<(), String> {
    let words: Vec<&str> = all.iter().map(|s| s.word).collect();
    let count = |word: &str| words.iter().filter(|w| **w == word).count();
    if !words.starts_with(&[".include", "PROGRAM"]) || count(".include") + count("PROGRAM") != 2 {
        return Err("not the shared file, then PROGRAM, each once and first".into());
    }
    if words.contains(&"wfe") && words[2..].first() != Some(&"CLEAR_EVENT") {
        return Err("a WFE without CLEAR_EVENT at the start".into());
    }
    Ok(())
}

/// Fails unless a program has an end, and one that starts the timer stops it right before each.
fn ends(all: &[Statement<'_>]) -> Result<(), String> {
    let timer = all.iter().any(|s| s.starts_timer());
    let mut ends = all.windows(2).filter(|two| two[1].word == "END").peekable();
    if ends.peek().is_none() {
        return Err("no END".into());
    }
    match ends.find(|two| timer && two[0].word != "STOP_TIMER") {
        Some(two) => Err(two[1].refused("a timer that STOP_TIMER doesn't stop")),
        None => Ok(()),
    }
}

/// Fails for a store that sets an NMI bit of `ICSR`, which isn't built, or one that clears CLKSOURCE of `SYST_CSR`,
/// which reads 1 in sim; for a CONTROL with more than nPRIV and SPSEL, and FPCA of an FP program, `fp`; and for a
/// `CPACR` whose CP10 and CP11 differ, which is UNKNOWN, or have the reserved value 2 [DDI0553 rB.z §D1.2.14 p.1483];
/// and for an FPSCR with a cumulative flag but IXC, which pends the board's interrupt 95, the FPU's
/// [RM0456 r7 §15.3.3 p.655]: it isn't the core's.
fn writes(s: Statement<'_>, fp: bool) -> Result<(), String> {
    if s.stores("ICSR").is_some_and(|v| v >> 30 != 0) {
        return Err(s.refused("an NMI bit"));
    }
    if s.stores("SYST_CSR").is_some_and(|v| v & 1 << 2 == 0) {
        return Err(s.refused("CLKSOURCE 0"));
    }
    let most = if fp { 7 } else { 3 };
    if s.control().is_some_and(|v| v > most) {
        return Err(s.refused(&format!("a CONTROL above {most}")));
    }
    let allowed = |v: u32| matches!(v >> 20 & 0b1111, 0b0000 | 0b0101 | 0b1111);
    if s.stores("CPACR").is_some_and(|v| !allowed(v)) {
        return Err(s.refused("a CP11 other than CP10, or 2"));
    }
    let status = s
        .operands()
        .last()
        .filter(|_| matches!(s.word, "STATUS" | "FPFRAME"));
    let status = status.and_then(|v| value(v).or_else(|| digits(v)));
    if status.is_some_and(|v| v & INTERRUPTING != 0) {
        return Err(s.refused("a flag that pends the FPU's interrupt"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
