//! What the plan says that a program shows, by the manual's rules, and its check against the board's outcome.

use crate::format::programs::{CFSR, End, Outcome};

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
}

impl Word {
    /// Whether `word` is one.
    const fn holds(self, word: u32) -> bool {
        match self {
            Self::Is(v) => word == v,
            Self::InHandler(v) => word & !(1 << 23) == v,
            Self::InThread(v) => word & !(1 << 23 | 1 << 11) == v,
        }
    }
}

/// What a program shows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Claim {
    /// Its end.
    pub(crate) end: End,
    /// Every word of its log: the marks in their order, and what it read between them.
    pub(crate) log: &'static [Word],
}

impl Claim {
    /// Fails where `outcome` doesn't show the claim: its end, a fault, which no claim has, or its log, at the first word
    /// that differs.
    pub(crate) fn check(&self, outcome: &Outcome) -> Result<(), String> {
        let (end, cfsr) = (outcome.end(), outcome.system()[&CFSR]);
        if end != self.end {
            return Err(format!("the end {end}, not {}", self.end));
        }
        if cfsr != 0 {
            return Err(format!("a fault, CFSR {cfsr:x}"));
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

#[cfg(test)]
mod tests;
