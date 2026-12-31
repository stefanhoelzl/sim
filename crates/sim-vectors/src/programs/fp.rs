//! The FPU's programs by hand (specs/planned/floating-point/fp-programs.md, "The programs"), each with its claim: its
//! end, every word of its log, its faults, and what the FPU holds at the end. Each value is worked out from the manual at
//! the citations of the statements that the program shows, never taken from a run on the board or on sim, but for three
//! claims, which follow the board where the manual permits its outcome: `bfrdy-alone`, `ufrdy-alone`, and `refused-below`
//! (specs/planned/floating-point/fp-programs-report.md, "The claims that changed after the recording").
//!
//! ```text
//!  access    who may run FP instructions, and what makes a context
//!  entry     the frame of an exception's entry, and what the entry records
//!  lazy      the save by the handler's first FP instruction, and its faults
//!  returns   what a return loads, and its faults
//!  chain     tail chains and nested handlers with FP frames
//!  switch    two threads that PendSV switches
//!  choices   what the manual leaves open: a claim of the end alone
//! ```

use super::case::{Case, Claimed, Source};
use super::claim::{
    Faults,
    Word::{self, Is},
};
use crate::format::programs::{End, Need};

mod access;
mod chain;
mod choices;
mod entry;
mod lazy;
mod returns;
mod switch;

/// The groups, in the order of the files.
pub(super) const GROUPS: [&str; 7] = [
    "fp-access",
    "fp-entry",
    "fp-lazy",
    "fp-return",
    "fp-chain",
    "fp-switch",
    "fp-choices",
];

/// The programs of `group`; none of a group that isn't one of [`GROUPS`].
pub(super) fn cases(group: &str) -> Vec<Case> {
    let programs = match group {
        "fp-access" => access::programs(),
        "fp-entry" => entry::programs(),
        "fp-lazy" => lazy::programs(),
        "fp-return" => returns::programs(),
        "fp-chain" => chain::programs(),
        "fp-switch" => switch::programs(),
        "fp-choices" => choices::programs(),
        _ => Vec::new(),
    };
    programs.into_iter().map(Case::from).collect()
}

/// `FPCCR`'s fields [DDI0553 rB.z §D1.2.100 p.1633-1638].
const ASPEN: u32 = 1 << 31;
const LSPEN: u32 = 1 << 30;
const CLRONRET: u32 = 1 << 28;
const SPLIMVIOL: u32 = 1 << 9;
const BFRDY: u32 = 1 << 6;
const HFRDY: u32 = 1 << 4;
const THREAD: u32 = 1 << 3;
const USER: u32 = 1 << 1;
const LSPACT: u32 = 1;
/// Its value at a program's start, and what an entry from a privileged thread with a context makes of it: no fault but
/// `HardFault` could be taken, since `SHCSR` enables none [§B3.19 RVBHY p.109-110].
const LAZY: u32 = ASPEN | LSPEN;
const RESERVED: u32 = LAZY | HFRDY | THREAD | LSPACT;
/// The same once the save is over.
const SAVED: u32 = RESERVED & !LSPACT;

/// CONTROL's nPRIV, SPSEL, and FPCA [§D1.2.29 p.1517].
const NPRIV: u32 = 1;
const SPSEL: u32 = 1 << 1;
const FPCA: u32 = 1 << 2;

/// `EXC_RETURN` of an FP frame, `FType` 0: from Thread mode on the main and on the process stack, and from Handler mode;
/// and of a basic frame [§D1.2.96 p.1628-1629].
const FP_MAIN: Word = Is(0xFFFF_FFA8);
const FP_PROCESS: Word = Is(0xFFFF_FFAC);
const FP_HANDLER: Word = Is(0xFFFF_FFA0);
const BASIC_MAIN: Word = Is(0xFFFF_FFB8);
const BASIC_HANDLER: Word = Is(0xFFFF_FFB0);

/// The main stack's top and the process stack pointer at a program's start; the bytes of a basic and of an FP frame, and
/// the place of S0's word in the second [§B3.19 RMFPR p.106-107].
const MSP: u32 = 0x2001_D000;
const PSP: u32 = 0x2001_C000;
const BASIC_FRAME: u32 = 0x20;
const FP_FRAME: u32 = 0x68;
const FP_WORDS: u32 = 0x20;
/// FPCAR of an entry from the main stack's top.
const MAIN_WORDS: u32 = MSP - FP_FRAME + FP_WORDS;

/// CFSR's UNDEFINSTR, INVPC, NOCP, and STKOF, of UFSR [§D1.2.270 p.1897-1899], and LSPERR, STKERR, and UNSTKERR, of BFSR
/// [§D1.2.7 p.1467-1469].
const UNDEFINSTR: u32 = 1 << 16;
const INVPC: u32 = 1 << 18;
const NOCP: u32 = 1 << 19;
const STKOF: u32 = 1 << 20;
const LSPERR: u32 = 1 << 13;
const STKERR: u32 = 1 << 12;
const UNSTKERR: u32 = 1 << 11;

/// The start of an outcome's words behind the registers where a fault escalated: HFSR.FORCED.
const FORCED: &str = "HFSR=40000000 ";

/// CPACR with CP10 and CP11 on, as an outcome has it.
const ON: &str = "CPACR=f00000 ";

/// An FP context that a program loads: S0 to S31 count up from a base, and FPSCR.
#[derive(Clone, Copy, Debug)]
struct Context {
    /// S0.
    base: u32,
    /// FPSCR.
    status: u32,
}

/// The thread's context, a handler's, and that of a handler which preempts it: each with other values in every register,
/// another rounding mode, and another condition flag; of the cumulative flags IXC alone, as the rules ask.
const OF_THREAD: Context = Context {
    base: 0x4000_0000,
    status: 0x8140_0010,
};
const OF_HANDLER: Context = Context {
    base: 0x4100_0000,
    status: 0x1080_0010,
};
const OF_SECOND: Context = Context {
    base: 0x4200_0000,
    status: 0x20C0_0010,
};
/// The context of a frame whose FP words nothing wrote.
const NOTHING: Context = Context { base: 0, status: 0 };

impl Context {
    /// The value of S`n`; every one is 0 of [`NOTHING`].
    fn single(self, n: u32) -> u32 {
        if self.base == 0 { 0 } else { self.base + n }
    }

    /// S`first` to S`last`, logged.
    fn singles(self, first: u32, last: u32) -> Vec<Word> {
        (first..=last).map(|n| Is(self.single(n))).collect()
    }

    /// The words that an entry or a save stores, S0 to S15 and FPSCR, logged.
    fn frame(self) -> Vec<Word> {
        [self.singles(0, 15), vec![Is(self.status)]].concat()
    }

    /// S0 to S31 and FPSCR, logged.
    fn all(self) -> Vec<Word> {
        [self.singles(0, 31), vec![Is(self.status)]].concat()
    }
}

/// What the FPU holds at a program's end, as an outcome has it ([`super::claim::fp_state`]): CONTROL, S0 to S15 of
/// `low`, S16 to S31 of `high`, FPSCR, and `system`, the system registers' words.
fn held(control: u32, (low, high): (Context, Context), status: u32, system: &str) -> String {
    let named = |name: &str, value: u32| (value != 0).then(|| format!("{name}={value:x}"));
    let singles = (0..32).filter_map(|n| {
        let of = if n < 16 { low } else { high };
        named(&format!("s{n}"), of.single(n))
    });
    let words = named("control", control).into_iter().chain(singles);
    let words = words.chain(named("fpscr", status));
    let words = words.chain(
        [system.trim_end().to_owned()]
            .into_iter()
            .filter(|s| !s.is_empty()),
    );
    words.collect::<Vec<_>>().join(" ")
}

/// As [`held`], of the one context `of`.
fn kept(control: u32, of: Context, system: &str) -> String {
    held(control, (of, of), of.status, system)
}

/// The words of FPCCR, `control`, and FPCAR, `address`, as an outcome has them: neither where it is the start's.
fn record(control: u32, address: u32) -> String {
    let words = [("FPCCR", control, LAZY), ("FPCAR", address, 0)];
    let words = words.into_iter().filter(|(_, now, start)| now != start);
    words.fold(String::new(), |all, (name, now, _)| {
        format!("{all}{name}={now:x} ")
    })
}

/// A program by hand: what it needs beside the FPU, what it claims, and the statements that it shows.
#[derive(Clone, Debug)]
struct Shown {
    name: &'static str,
    needs: &'static [Need],
    leaves_stack: bool,
    /// Its end.
    end: End,
    /// CFSR's faults.
    faults: Option<Faults>,
    /// Its log and what the FPU holds at the end; none of a program that claims its end alone.
    left: Option<(Vec<Word>, String)>,
    shows: &'static [&'static str],
}

impl Shown {
    /// The program `name` that ends at BKPT 0 with `log`, no fault, and `held` in the FPU.
    fn new(name: &'static str, log: Vec<Word>, held: String) -> Self {
        Self {
            left: Some((log, held)),
            ..Self::open(name, End::Bkpt(0))
        }
    }

    /// The program `name` that claims its end alone.
    const fn open(name: &'static str, end: End) -> Self {
        Self {
            name,
            needs: &[],
            leaves_stack: false,
            end,
            faults: None,
            left: None,
            shows: &[],
        }
    }

    /// With the end `end` and the faults `cfsr`.
    fn ends(self, end: End, cfsr: u32) -> Self {
        let faults = Some(Faults { cfsr, bfar: None });
        Self {
            end,
            faults,
            ..self
        }
    }

    /// With the faults `cfsr`, which its handlers go on from.
    fn faults(self, cfsr: u32) -> Self {
        self.ends(End::Bkpt(0), cfsr)
    }

    /// With the blocks `needs`.
    fn needs(self, needs: &'static [Need]) -> Self {
        Self { needs, ..self }
    }

    /// With a stack outside the stack window.
    fn leaves_stack(self) -> Self {
        Self {
            leaves_stack: true,
            ..self
        }
    }

    /// Showing `shows`.
    fn shows(self, shows: &'static [&'static str]) -> Self {
        Self { shows, ..self }
    }
}

impl From<Shown> for Case {
    fn from(p: Shown) -> Self {
        let claim = match p.left {
            Some((log, held)) => {
                Claimed::Fp(Box::new(Claimed::Log(p.end, log.into(), p.faults)), held)
            }
            None => Claimed::End(p.end),
        };
        Self {
            name: p.name.into(),
            claim,
            shows: p.shows.to_vec(),
            source: Source::Hand {
                needs: p.needs.iter().copied().chain([Need::Fp]).collect(),
                leaves_stack: p.leaves_stack,
            },
        }
    }
}

#[cfg(test)]
mod tests;
