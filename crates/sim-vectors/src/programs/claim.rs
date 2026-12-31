//! What the plan says that a program shows, by the manual's rules, and its check against the board's outcome.

use crate::format::layout;
use crate::format::programs::{BFAR, CFSR, End, Outcome, START};

/// What a word of the log must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Word {
    /// This value: a mark, or what the manual gives a register.
    Is(u32),
    /// `ICSR` read in a handler: this value, but ISRPREEMPT, UNKNOWN outside Debug state.
    InHandler(u32),
    /// `ICSR` read in Thread mode: this value, but ISRPREEMPT and RETTOBASE, UNKNOWN there [DDI0553 rB.z §D1.2.126
    /// p.1678-1679].
    InThread(u32),
    /// The address of an instruction: a halfword's in the code window.
    Code,
    /// Any value: the manual leaves it open, and the board's is the case's.
    Open,
}

impl Word {
    /// Whether `word` is one.
    pub(crate) fn holds(self, word: u32) -> bool {
        match self {
            Self::Is(v) => word == v,
            Self::InHandler(v) => word & !(1 << 23) == v,
            Self::InThread(v) => word & !(1 << 23 | 1 << 11) == v,
            Self::Code => word & 1 == 0 && word.wrapping_sub(layout::CODE) < layout::CODE_SIZE,
            Self::Open => true,
        }
    }
}

/// Fails where `outcome` has a fault, of a program that ends with `end` and claims none; another end is named first
/// ([`shown`]).
pub(crate) fn no_fault(end: End, outcome: &Outcome) -> Result<(), String> {
    let cfsr = outcome.system()[&CFSR];
    if cfsr != 0 && outcome.end() == end {
        return Err(format!("a fault, CFSR {cfsr:x}"));
    }
    Ok(())
}

/// Fails where the end or the log of `outcome` isn't `end` or `log`, at the first word that differs.
pub(crate) fn shown(end: End, claimed: &[Word], outcome: &Outcome) -> Result<(), String> {
    let left = outcome.end();
    if left != end {
        return Err(format!("the end {left}, not {end}"));
    }
    let log = outcome.log();
    for (n, (word, claimed)) in log.iter().zip(claimed).enumerate() {
        if !claimed.holds(*word) {
            return Err(format!("word {n} of the log {word:x}, not {claimed:x?}"));
        }
    }
    if log.len() != claimed.len() {
        let n = claimed.len();
        return Err(format!("a log of {} words, not {n}", log.len()));
    }
    Ok(())
}

/// What `outcome` holds of the FPU and of its context at the end: S0 to S31, FPSCR, CONTROL with FPCA, HFSR, and CPACR,
/// FPCCR, FPCAR, and FPDSCR, each that differs from the start, in the words and the order of the outcome's text.
pub(crate) fn fp_state(outcome: &Outcome) -> String {
    let text = outcome.to_fields(&START);
    let of_fpu = |change: &&str| {
        let name = change.split('=').next().unwrap_or_default();
        // #[gamma::skip(collection.reverse_array, reason = "a set")]
        let named = [
            "fpscr", "control", "HFSR", "CPACR", "FPCCR", "FPCAR", "FPDSCR",
        ];
        let single = name
            .strip_prefix('s')
            .is_some_and(|n| n.parse::<u8>().is_ok());
        single || named.contains(&name)
    };
    // #[gamma::skip(collection.reverse_array, reason = "a set")]
    let kept: Vec<&str> = text.split(['|', ' ']).filter(of_fpu).collect();
    kept.join(" ")
}

/// The faults of a program, all of one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Faults {
    /// `CFSR` at the end.
    pub(crate) cfsr: u32,
    /// `BFAR` at the end, of a program with one fault.
    pub(crate) bfar: Option<u32>,
}

impl Faults {
    /// Fails where `outcome` has others, of a program whose log has the words of each.
    pub(crate) fn check(self, outcome: &Outcome) -> Result<(), String> {
        let (cfsr, bfar) = (outcome.system()[&CFSR], outcome.system()[&BFAR]);
        if cfsr != self.cfsr {
            return Err(format!("CFSR {cfsr:x}, not {:x}", self.cfsr));
        }
        match self.bfar.filter(|b| *b != bfar) {
            Some(claimed) => Err(format!("BFAR {bfar:x}, not {claimed:x}")),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
