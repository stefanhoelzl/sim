//! What the plan says that a program shows, by the manual's rules, and its check against the board's outcome.

use crate::format::layout;
use crate::format::programs::{BFAR, CFSR, End, Outcome};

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

/// What a program shows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Claim<'a> {
    /// Its end.
    pub(crate) end: End,
    /// Every word of its log: the marks in their order, and what it read between them.
    pub(crate) log: &'a [Word],
}

impl Claim<'_> {
    /// Fails where `outcome` doesn't show the claim: its end, a fault, which no such claim has, or its log, at the
    /// first word that differs.
    pub(crate) fn check(&self, outcome: &Outcome) -> Result<(), String> {
        let cfsr = outcome.system()[&CFSR];
        if cfsr != 0 && outcome.end() == self.end {
            return Err(format!("a fault, CFSR {cfsr:x}"));
        }
        self.shown(outcome)
    }

    /// As [`Claim::check`], of a program with faults of one kind, `faults`; each has its words in the log.
    pub(crate) fn check_faults(&self, outcome: &Outcome, faults: Faults) -> Result<(), String> {
        let (cfsr, bfar) = (outcome.system()[&CFSR], outcome.system()[&BFAR]);
        if cfsr != faults.cfsr {
            return Err(format!("CFSR {cfsr:x}, not {:x}", faults.cfsr));
        }
        match faults.bfar.filter(|b| *b != bfar) {
            Some(claimed) => Err(format!("BFAR {bfar:x}, not {claimed:x}")),
            None => self.shown(outcome),
        }
    }

    /// Fails where the end or the log of `outcome` isn't the claim's.
    fn shown(&self, outcome: &Outcome) -> Result<(), String> {
        let end = outcome.end();
        if end != self.end {
            return Err(format!("the end {end}, not {}", self.end));
        }
        let log = outcome.log();
        for (n, (word, claimed)) in log.iter().zip(self.log).enumerate() {
            if !claimed.holds(*word) {
                return Err(format!("word {n} of the log {word:x}, not {claimed:x?}"));
            }
        }
        if log.len() != self.log.len() {
            let n = self.log.len();
            return Err(format!("a log of {} words, not {n}", log.len()));
        }
        Ok(())
    }
}

/// The faults of a program, all of one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Faults {
    /// `CFSR` at the end.
    pub(crate) cfsr: u32,
    /// `BFAR` at the end, of a program with one fault.
    pub(crate) bfar: Option<u32>,
}

#[cfg(test)]
mod tests;
