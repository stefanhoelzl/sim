//! The files of the board's programs (tests/vectors/README.md, "The programs").
//!
//! And what the oracle and a replay share of them: the one state every program starts from, and what an outcome holds
//! and leaves out.
//!
//! ```text
//!  R|<group>|stm32u575|<DBGMCU_IDCODE>   <name>|<hash>|<image>|<end>|<changes>|<system registers>|<left out>
//!  E|<group>|stm32u575                   <name>|<needs>|<hash>|<image>|<end>|<changes>|<system registers>
//! ```
//!
//! A line has one spelling: a reader writes what it read again and rejects a line that differs, so an unknown, a
//! repeated, and an out-of-order key, and a value at its start, are errors.

use alloc::borrow::ToOwned;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use crate::format::text::{block, changes, header, header_fields, number, parse_changes, plain};
use crate::format::{
    Block, Final, FormatError, ORACLE, State, XPSR_T, changed_runs, from_hex, to_hex,
};
use crate::{Fp, FpEnd, input_hash, layout};

/// The System Control Space's base, which R11 holds at a program's start.
pub const SCS: u32 = 0xE000_E000;

/// The line of interrupt 49, bit 0: TIM6's `DIER`, whose `UIE` drives the line while the update flag, which the oracle
/// sets for every program, is 1 [RM0456 r7 §57.4.2 p.2469].
pub const LINE: u32 = 0x4000_100C;

/// A block a program waits for: a replay runs a program once every block it needs is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Need {
    /// ICSR and SHPR1 to SHPR3.
    Scb,
    /// The NVIC's registers.
    Nvic,
    /// The registers of `SysTick`.
    Systick,
    /// The line of interrupt 49 ([`LINE`]).
    Line,
    /// `WFI` and `WFE`.
    Sleep,
    /// The FPU: its registers, its instructions, and CONTROL.FPCA.
    Fp,
}

impl Need {
    /// Every block, in the order of a line.
    pub const ALL: [Self; 6] = [
        Self::Scb,
        Self::Nvic,
        Self::Systick,
        Self::Line,
        Self::Sleep,
        Self::Fp,
    ];

    /// Its name in the files.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Scb => "scb",
            Self::Nvic => "nvic",
            Self::Systick => "systick",
            Self::Line => "line",
            Self::Sleep => "sleep",
            Self::Fp => "fp",
        }
    }
}

/// The names of `needs` in their order, a comma between: the field of an expected line.
#[must_use]
pub fn needs_text(needs: &BTreeSet<Need>) -> String {
    let names: Vec<&str> = needs.iter().map(|n| n.name()).collect();
    names.join(",")
}

/// Registers of the System Control Space, one word after another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bank {
    /// The manual's name, without the number of an array's register.
    pub name: &'static str,
    /// The address of the first.
    pub addr: u32,
    /// How many: an array's registers have their number after the name.
    pub count: u32,
    /// What each holds at a program's start.
    pub start: u32,
}

impl Bank {
    /// The bank `name` of `count` registers from `addr`, which start at 0.
    #[must_use]
    pub const fn new(name: &'static str, addr: u32, count: u32) -> Self {
        Self {
            name,
            addr,
            count,
            start: 0,
        }
    }

    /// Its registers: each name and address.
    pub fn registers(self) -> impl Iterator<Item = (String, u32)> {
        (0..self.count).map(move |n| (self.register(n), self.addr + 4 * n))
    }

    /// The name of its register `n`.
    #[must_use]
    pub fn register(self, n: u32) -> String {
        if self.count == 1 {
            self.name.to_owned()
        } else {
            format!("{}{n}", self.name)
        }
    }
}

/// The xPSR's exception number, 0 in Thread mode.
pub const IPSR: u32 = 0x1FF;

/// The address of `SYST_CSR`.
pub const SYST_CSR: u32 = 0xE000_E010;
/// The address of `ICSR`.
pub const ICSR: u32 = 0xE000_ED04;
/// The address of `CFSR`.
pub const CFSR: u32 = 0xE000_ED28;
/// The address of `MMFAR`.
pub const MMFAR: u32 = 0xE000_ED34;
/// The address of `BFAR`.
pub const BFAR: u32 = 0xE000_ED38;
/// The address of `CPACR`.
pub const CPACR: u32 = 0xE000_ED88;
/// The address of `FPCCR`.
pub const FPCCR: u32 = 0xE000_EF34;

/// The system registers of an outcome, by address, with their values at a program's start: their reset values, but
/// `SYST_CSR` with `CLKSOURCE` 1.
///
/// The NVIC's are those of the board's 126 interrupts. `CPACR` and `FPCAR`, UNKNOWN at a reset, are 0, and `FPCCR` has
/// ASPEN and LSPEN 1.
pub const SYSTEM: [Bank; 19] = [
    Bank {
        start: 1 << 2,
        ..Bank::new("SYST_CSR", SYST_CSR, 1)
    },
    Bank::new("SYST_RVR", 0xE000_E014, 1),
    Bank::new("NVIC_ISER", 0xE000_E100, 4),
    Bank::new("NVIC_ISPR", 0xE000_E200, 4),
    Bank::new("NVIC_IABR", 0xE000_E300, 4),
    Bank::new("NVIC_IPR", 0xE000_E400, 32),
    Bank::new("ICSR", ICSR, 1),
    Bank::new("SHPR1", 0xE000_ED18, 1),
    Bank::new("SHPR2", 0xE000_ED1C, 1),
    Bank::new("SHPR3", 0xE000_ED20, 1),
    Bank::new("SHCSR", 0xE000_ED24, 1),
    Bank::new("CFSR", CFSR, 1),
    Bank::new("HFSR", 0xE000_ED2C, 1),
    Bank::new("MMFAR", MMFAR, 1),
    Bank::new("BFAR", BFAR, 1),
    Bank::new("CPACR", CPACR, 1),
    Bank {
        start: 0b11 << 30,
        ..Bank::new("FPCCR", FPCCR, 1)
    },
    Bank::new("FPCAR", FPCCR + 4, 1),
    Bank::new("FPDSCR", FPCCR + 8, 1),
];

/// Each register of [`SYSTEM`]: its name, its address, and its value at a program's start.
fn system_words() -> impl Iterator<Item = (String, u32, u32)> {
    let banks = SYSTEM.into_iter();
    banks.flat_map(|b| b.registers().map(move |(name, addr)| (name, addr, b.start)))
}

/// The address of each register of [`SYSTEM`], and its value at a program's start.
fn system_starts() -> impl Iterator<Item = (u32, u32)> {
    let banks = SYSTEM.into_iter();
    banks.flat_map(|b| (0..b.count).map(move |n| (b.addr + 4 * n, b.start)))
}

/// The registers every program starts with, but the main stack pointer and the pc, which its image's table gives
/// ([`start`]).
///
/// R10 is the log's pointer at the data window's start, R11 the System Control Space's base, LR all ones, the process
/// stack pointer the stack window's middle, T 1, and the rest 0, S0 to S31 and FPSCR among them. The memory outside the image is 0, VTOR is the code
/// window's start, [`SYSTEM`] has the system registers, and the line ([`LINE`]) is low.
pub const START: State = State {
    regs: [
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        layout::DATA,
        SCS,
        0,
        0,
        u32::MAX,
        0,
    ],
    xpsr: XPSR_T,
    msp: 0,
    psp: layout::STACK + layout::STACK_SIZE / 2,
    primask: 0,
    faultmask: 0,
    basepri: 0,
    control: 0,
    msplim: 0,
    psplim: 0,
    mem: Vec::new(),
    exclusive: None,
    // FPDSCR and CP10 are words of [`SYSTEM`], and FPCA is CONTROL's bit 2.
    fp: Some(Fp {
        s: [0; 32],
        fpscr: 0,
        fpdscr: 0,
        cp10: 0,
        fpca: 0,
    }),
};

/// The state the program of `image` starts from: [`START`], with the main stack pointer and the entry of the table's
/// first two words, as a reset reads them [DDI0553 rB.z §B3.30 p.141].
///
/// # Errors
/// An image that isn't whole words, has no table, or doesn't fit the code window.
pub fn start(image: &[u8]) -> Result<State, String> {
    let fits = image.len().is_multiple_of(4) && image.len() <= layout::CODE_SIZE as usize;
    let table = image.first_chunk::<8>().filter(|_| fits);
    let [m0, m1, m2, m3, e0, e1, e2, e3] =
        *table.ok_or_else(|| format!("an image of {} bytes", image.len()))?;
    let mut state = START.clone();
    state.msp = u32::from_le_bytes([m0, m1, m2, m3]);
    state.regs[13] = state.msp;
    state.regs[15] = u32::from_le_bytes([e0, e1, e2, e3]) & !1;
    Ok(state)
}

/// The shared files that a program may include in place of `common.inc`, each before those that it includes itself.
const SHARED: [&str; 2] = ["fp.inc", "accesses.inc"];

/// The text of a program for its [`hash`], with that of each shared file behind it that it includes, but `common.inc`:
/// that of `fp.inc`, then of `accesses.inc`, which `fp.inc` includes.
///
/// `read` reads the file of a name. So a change of one records the programs again that use it, and no other.
///
/// # Errors
/// Those of `read`.
pub fn with_shared<E>(
    program: Vec<u8>,
    read: impl Fn(&str) -> Result<Vec<u8>, E>,
) -> Result<Vec<u8>, E> {
    SHARED.iter().try_fold(program, |text, name| {
        // Its name in quotes, whatever stands between it and the directive.
        let include = format!("\"{name}\"");
        if text.windows(include.len()).any(|w| w == include.as_bytes()) {
            // No source file holds a 0, as for the hash.
            read(name).map(|shared| [text, shared].join(&0))
        } else {
            Ok(text)
        }
    })
}

/// The hash of an input: of the program's file and of the two shared files, so that a change of any records it again.
#[must_use]
pub fn hash(program: &[u8], common: &[u8], link: &[u8]) -> u64 {
    // No source file holds a 0, so the bounds between the files count too.
    input_hash(&[program, common, link].join(&0))
}

/// How a program ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// At a BKPT of this number.
    Bkpt(u8),
    /// Locked up.
    Lockup,
    /// Asleep at the oracle's limit, 300 ms, with no instruction between its last two looks, under a millisecond apart.
    Sleep,
}

impl core::fmt::Display for End {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Bkpt(n) => write!(f, "bkpt {n:x}"),
            Self::Lockup => f.write_str("lockup"),
            Self::Sleep => f.write_str("sleep"),
        }
    }
}

impl End {
    /// The end of its text.
    fn parse(text: &str) -> Result<Self, String> {
        let bad = || format!("no end {text:?}");
        match text {
            "lockup" => Ok(Self::Lockup),
            "sleep" => Ok(Self::Sleep),
            _ => {
                let n = number(text.strip_prefix("bkpt ").ok_or_else(bad)?)?;
                u8::try_from(n).ok().map(Self::Bkpt).ok_or_else(bad)
            }
        }
    }
}

/// What a program left, the same for the oracle and a replay.
///
/// It leaves out the stack window, where an asynchronous entry's frame holds a return address that the M33 and sim
/// stack differently, both legally; `SYST_CVR`; ISRPREEMPT of `ICSR`, which holds a value in Debug state alone, and its
/// RETTOBASE at an end in Thread mode, UNKNOWN there [DDI0553 rB.z §D1.2.126 p.1678-1679]; and `BFAR` and `MMFAR`, 0
/// here, where their valid bit is 0. S0 to S31 and FPSCR are in the state's FP registers, whose FPCA is 0 here:
/// CONTROL's bit 2 is it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    end: End,
    state: Final,
    system: BTreeMap<u32, u32>,
}

impl Outcome {
    /// The outcome of a program that ended with `end` in the registers of `state`; its writes come from `data`, the
    /// bytes of the data window, and `system` gives the word at an address of [`SYSTEM`].
    #[must_use]
    pub fn new(end: End, state: &Final, data: &[u8], system: &dyn Fn(u32) -> u32) -> Self {
        let writes = changed(layout::DATA, data);
        let thread = state.xpsr & IPSR == 0;
        let cfsr = system(CFSR);
        let keep = |addr: u32| match addr {
            ICSR if thread => !(1 << 23 | 1 << 11),
            ICSR => !(1 << 23),
            MMFAR if cfsr & 1 << 7 == 0 => 0,
            BFAR if cfsr & 1 << 15 == 0 => 0,
            _ => u32::MAX,
        };
        let fp = state.fp.map(|fp| FpEnd { fpca: 0, ..fp });
        Self {
            end,
            state: Final {
                writes,
                fp,
                ..*state
            },
            system: system_starts()
                .map(|(a, _)| (a, system(a) & keep(a)))
                .collect(),
        }
    }

    /// How the program ended.
    #[must_use]
    pub const fn end(&self) -> End {
        self.end
    }

    /// The registers, and the changed bytes of the data window.
    #[must_use]
    pub const fn state(&self) -> &Final {
        &self.state
    }

    /// The word at each address of [`SYSTEM`].
    #[must_use]
    pub const fn system(&self) -> &BTreeMap<u32, u32> {
        &self.system
    }

    /// The words of the log: from the data window's start to R10.
    #[must_use]
    pub fn log(&self) -> Vec<u32> {
        let words = self.state.regs[10].saturating_sub(layout::DATA) / 4;
        let data = filled(&self.state, DATA_WINDOW).unwrap_or_default();
        data.chunks(4)
            .take(words as usize)
            .map(|w| w.iter().rev().fold(0, |x, b| x << 8 | u32::from(*b)))
            .collect()
    }

    /// Its three fields, against the state `start`.
    #[must_use]
    pub fn to_fields(&self, start: &State) -> String {
        let regs = changes(&self.state, start, start.regs[15]).join(" ");
        let banks = SYSTEM.into_iter();
        let changed = banks.flat_map(|b| {
            let words = (0..b.count).map(move |n| (n, self.system[&(b.addr + 4 * n)]));
            let changed = words.filter(move |(_, now)| *now != b.start);
            changed.map(move |(n, now)| format!("{}={now:x}", b.register(n)))
        });
        let system: Vec<String> = changed.collect();
        format!("{}|{regs}|{}", self.end, system.join(" "))
    }

    /// The outcome of the text of its three fields, of a program that started from `start`.
    ///
    /// # Errors
    /// A text that isn't what [`Outcome::to_fields`] writes.
    pub fn parse(text: &str, start: &State) -> Result<Self, String> {
        let [end, regs, system] = text.split('|').collect::<Vec<_>>()[..] else {
            return Err("an outcome of not 3 fields".into());
        };
        let state = parse_changes(regs, start, start.regs[15])?;
        let data = filled(&state, DATA_WINDOW).ok_or("a write outside the data window")?;
        let mut words: BTreeMap<u32, u32> = system_starts().collect();
        for change in system.split(' ').filter(|c| !c.is_empty()) {
            let (name, value) = change.split_once('=').unwrap_or((change, ""));
            let (_, addr, _) = system_words()
                .find(|(n, _, _)| n == name)
                .ok_or_else(|| format!("{change:?}: no such register"))?;
            words.insert(addr, number(value)?);
        }
        let outcome = Self::new(End::parse(end)?, &state, &data, &|a| words[&a]);
        let written = outcome.to_fields(start);
        if written == text {
            Ok(outcome)
        } else {
            Err(format!("not as written, {written:?}"))
        }
    }
}

/// The data and the stack window, each its start and its size.
const DATA_WINDOW: (u32, u32) = (layout::DATA, layout::DATA_SIZE);
const STACK_WINDOW: (u32, u32) = (layout::STACK, layout::STACK_SIZE);

/// The runs of `bytes`, a window's from `addr`, that aren't 0, as every program finds them.
fn changed(addr: u32, bytes: &[u8]) -> Vec<Block> {
    let window = |data| Block { addr, data };
    // A window starts as zeros, and most programs write its first bytes alone.
    // #[gamma::skip(expr.decrement, reason = "a shortcut: a block of zeros counted as written adds zeros to both sides")]
    let written = |chunk: &[u8]| *chunk != [0; 64][..chunk.len()];
    let used = bytes.chunks(64).rposition(written).map_or(0, |n| n + 1);
    // #[gamma::skip(literal.int_increment, reason = "bytes past the last block that was written are zeros")]
    let now = bytes.chunks(64).take(used).flatten().copied().collect();
    let was = vec![0; bytes.len().min(64 * used)];
    changed_runs(&[window(was)], &[window(now)])
}

/// The bytes of the window `addr`, `size` that the writes of `state` leave, else 0; none for a write outside it.
fn filled(state: &Final, (addr, size): (u32, u32)) -> Option<Vec<u8>> {
    let mut bytes = vec![0; size as usize];
    for b in &state.writes {
        let at = b.addr.wrapping_sub(addr) as usize;
        let range = at..at + b.data.len();
        bytes.get_mut(range)?.copy_from_slice(&b.data);
    }
    Some(bytes)
}

/// What the oracle collects and an [`Outcome`] leaves out, kept in the results so that a change of what an outcome holds
/// needs no board. No verdict reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// The changed bytes of the stack window.
    stack: Vec<Block>,
    /// `SYST_CVR` as read at the end.
    cvr: u32,
}

impl LeftOut {
    /// The part of the stack window's bytes `stack` and of `SYST_CVR` `cvr`.
    #[must_use]
    pub fn new(stack: &[u8], cvr: u32) -> Self {
        Self {
            stack: changed(layout::STACK, stack),
            cvr,
        }
    }

    /// Its field: `SYST_CVR` where it isn't 0, then the runs of changed bytes.
    #[must_use]
    pub fn to_field(&self) -> String {
        let cvr = Some(self.cvr).filter(|v| *v != 0);
        let runs = self.stack.iter().map(|b| format!("w={}", block(b)));
        let parts: Vec<String> = cvr
            .map(|v| format!("SYST_CVR={v:x}"))
            .into_iter()
            .chain(runs)
            .collect();
        parts.join(" ")
    }

    /// The part of its field.
    fn parse(text: &str) -> Result<Self, String> {
        let (cvr, runs) = match text.strip_prefix("SYST_CVR=") {
            Some(rest) => {
                let (value, runs) = rest.split_once(' ').unwrap_or((rest, ""));
                (number(value)?, runs)
            }
            None => (0, text),
        };
        // #[gamma::skip(literal.int_increment, reason = "the pc of the parsed state, which isn't read")]
        let state = parse_changes(runs, &START, 0)?;
        let stack = filled(&state, STACK_WINDOW).ok_or("a write outside the stack window")?;
        let part = Self::new(&stack, cvr);
        let written = part.to_field();
        if written == text {
            Ok(part)
        } else {
            Err(format!("not as written, {written:?}"))
        }
    }
}

/// What the board ran and what it gave: the part that a result and an expected line share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The program's name, its file's.
    pub name: String,
    /// The input's [`hash`] when it was recorded.
    pub hash: u64,
    /// The bytes from the code window's start: the vector table, the handlers, and the program.
    pub image: Vec<u8>,
    /// The outcome.
    pub outcome: Outcome,
}

impl Run {
    /// Its line, `needs` with its separator after the name.
    fn to_line(&self, needs: &str) -> Result<String, FormatError> {
        let bad = |e| FormatError::Text(format!("{}: {e}", self.name));
        let outcome = self.outcome.to_fields(&start(&self.image).map_err(bad)?);
        Ok(format!(
            "{}{needs}|{:016x}|{}|{outcome}",
            plain(&self.name)?,
            self.hash,
            to_hex(&self.image)
        ))
    }

    /// The run of `name` and the fields after it.
    fn parse(name: &str, fields: &str) -> Result<Self, String> {
        let [hash, image, outcome] = fields.splitn(3, '|').collect::<Vec<_>>()[..] else {
            return Err("too few fields".into());
        };
        let image = from_hex(image).map_err(|e| e.to_string())?;
        let run = Self {
            name: name.to_owned(),
            hash: u64::from_str_radix(hash, 16).map_err(|e| format!("hash {hash:?}: {e}"))?,
            outcome: Outcome::parse(outcome, &start(&image)?)?,
            image,
        };
        // One spelling of the hash and the image, as of the outcome.
        if fields.starts_with(&format!("{:016x}|{}|", run.hash, to_hex(&run.image))) {
            Ok(run)
        } else {
            Err("a hash or an image not as written".into())
        }
    }
}

/// The board's result of a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded {
    /// The program and its outcome.
    pub run: Run,
    /// What the outcome leaves out.
    pub left_out: LeftOut,
}

/// The board's results of a group's programs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultFile {
    /// The group, the directory of its inputs.
    pub group: String,
    /// The `DBGMCU_IDCODE` of the board that gave every result.
    pub idcode: u32,
    /// The results.
    pub results: Vec<Recorded>,
}

/// The program a replay runs: what the board ran and gave, and the blocks it needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    /// The blocks it needs.
    pub needs: BTreeSet<Need>,
    /// The program and its outcome.
    pub run: Run,
}

/// The expected outcomes of a group's programs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedFile {
    /// The group.
    pub group: String,
    /// The programs.
    pub lines: Vec<Expected>,
}

/// Each line of `lines`, the second of a file on, by `parse`, which takes its name and the fields after it.
fn parse_lines<T>(
    lines: core::str::Lines<'_>,
    parse: &dyn Fn(&str, &str) -> Result<T, String>,
) -> Result<Vec<T>, FormatError> {
    let mut names = BTreeSet::new();
    (2..)
        .zip(lines)
        .map(|(n, line)| {
            let err = |e: String| FormatError::Line(n, e);
            let (name, fields) = line
                .split_once('|')
                .ok_or_else(|| err("one field".into()))?;
            if !names.insert(name) {
                return Err(err(format!("{name} twice")));
            }
            parse(name, fields).map_err(err)
        })
        .collect()
}

impl ResultFile {
    /// The file's text.
    ///
    /// # Errors
    /// [`FormatError::Text`] for a group or a name with a separator or a line break, or an image without a table.
    pub fn to_text(&self) -> Result<String, FormatError> {
        let idcode = format!("{:x}", self.idcode);
        let mut out = header('R', &[&self.group, ORACLE, &idcode])?;
        for r in &self.results {
            out.push_str(&r.run.to_line("")?);
            out.push('|');
            out.push_str(&r.left_out.to_field());
            out.push('\n');
        }
        Ok(out)
    }

    /// The file of `text`.
    ///
    /// # Errors
    /// [`FormatError::Header`] for another first line, [`FormatError::Line`] for a line that isn't a result as
    /// written, or a name twice.
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        let mut lines = text.lines();
        let first = lines.next().unwrap_or_default();
        let fields = header_fields("results", 'R', first, 3)?;
        let recorded = |name: &str, fields: &str| {
            let (run, left_out) = fields.rsplit_once('|').ok_or("too few fields")?;
            Ok(Recorded {
                run: Run::parse(name, run)?,
                left_out: LeftOut::parse(left_out)?,
            })
        };
        let idcode = number(fields[2]).ok().filter(|_| fields[1] == ORACLE);
        Ok(Self {
            group: fields[0].into(),
            idcode: idcode.ok_or_else(|| FormatError::Header("results", first.into()))?,
            results: parse_lines(lines, &recorded)?,
        })
    }
}

impl ExpectedFile {
    /// The file's text.
    ///
    /// # Errors
    /// As [`ResultFile::to_text`].
    pub fn to_text(&self) -> Result<String, FormatError> {
        let mut out = header('E', &[&self.group, ORACLE])?;
        for e in &self.lines {
            out.push_str(&e.run.to_line(&format!("|{}", needs_text(&e.needs)))?);
            out.push('\n');
        }
        Ok(out)
    }

    /// The file of `text`.
    ///
    /// # Errors
    /// As [`ResultFile::parse`].
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        let mut lines = text.lines();
        let first = lines.next().unwrap_or_default();
        let fields = header_fields("expected", 'E', first, 2)?;
        if fields[1] != ORACLE {
            return Err(FormatError::Header("expected", first.into()));
        }
        let expected = |name: &str, fields: &str| {
            let (names, run) = fields.split_once('|').ok_or("too few fields")?;
            let needs = Need::ALL
                .into_iter()
                .filter(|n| names.split(',').any(|x| x == n.name()))
                .collect();
            if needs_text(&needs) != names {
                return Err(format!("{names:?}: not the names of blocks in their order"));
            }
            Ok(Expected {
                needs,
                run: Run::parse(name, run)?,
            })
        };
        Ok(Self {
            group: fields[0].into(),
            lines: parse_lines(lines, &expected)?,
        })
    }
}

#[cfg(test)]
mod shared_tests;
#[cfg(test)]
mod tests;
