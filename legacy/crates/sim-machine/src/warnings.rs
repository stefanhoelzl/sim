//! The machine's log of model warnings, bounded so a host that never drains it (a CLI, a benchmark, an
//! embedder) cannot make it grow without limit (a firmware polling a stubbed register warns on every access):
//! it keeps the first `limit` warnings and counts the rest as dropped, until the host takes both
//! ([`Machine::take_warnings`](crate::Machine::take_warnings)).
//!
//! The log order is deterministic, not always causal: a window's register-policy warning of a bus master's access is
//! logged at once, during the access; a handler's own warnings (`Effects::warn`) are stamped when the instant ends
//! (`System::end_instant`), after those of the accesses it made, since the running handler cannot be asked for them
//! (a test pins it: policies.rs `a_nested_access_policy_warning_precedes_the_masters_own_of_the_same_handler`).

use crate::system::Warned;

/// How many warnings the log keeps by default ([`BuildOptions::warning_limit`](crate::BuildOptions::warning_limit)).
pub(crate) const DEFAULT_LIMIT: usize = 10_000;

/// The warnings the host took: the first ones in order, and how many came after them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TakenWarnings {
    /// The kept warnings, in the order they were raised (in the machine's log order).
    pub kept: Vec<Warned>,
    /// The warnings raised after the log was full, which are not in `kept`.
    pub dropped: u64,
}

/// The log: at most `limit` warnings and the number of those dropped since the last take.
#[derive(Debug)]
pub(crate) struct WarningLog {
    kept: Vec<Warned>,
    limit: usize,
    dropped: u64,
}

impl WarningLog {
    /// An empty log that keeps up to `limit` warnings.
    pub(crate) const fn new(limit: usize) -> Self {
        Self {
            kept: Vec::new(),
            limit,
            dropped: 0,
        }
    }

    /// Logs `warned` at the end, or counts it as dropped when the log is full.
    pub(crate) fn push(&mut self, warned: Warned) {
        if self.kept.len() < self.limit {
            self.kept.push(warned);
        } else {
            self.dropped += 1;
        }
    }

    /// Logs `warned` at the end, in order.
    #[inline]
    pub(crate) fn extend(&mut self, warned: impl IntoIterator<Item = Warned>) {
        for w in warned {
            self.push(w);
        }
    }

    /// The kept warnings.
    #[cfg(test)]
    pub(crate) fn as_slice(&self) -> &[Warned] {
        &self.kept
    }

    /// Takes the kept warnings and the dropped count, and starts over empty (the limit stays).
    pub(crate) fn take(&mut self) -> TakenWarnings {
        TakenWarnings {
            kept: std::mem::take(&mut self.kept),
            dropped: std::mem::take(&mut self.dropped),
        }
    }
}

#[cfg(test)]
mod tests {
    use sim_periph::{Instant, SlotId, Warning};

    use super::*;

    fn warned(n: u32) -> Warned {
        Warned {
            time: Instant::ZERO,
            slot: SlotId::new(1),
            warning: Warning::Unmapped { offset: n },
        }
    }

    fn run(n: u32) -> Vec<Warned> {
        (0..n).map(warned).collect()
    }

    #[test]
    fn below_the_limit_everything_is_kept_in_order() {
        let mut log = WarningLog::new(4);
        log.push(warned(0));
        log.extend(run(3).into_iter().skip(1));
        assert_eq!(log.as_slice().len(), 3);
        assert_eq!(
            log.take(),
            TakenWarnings {
                kept: run(3),
                dropped: 0
            }
        );
    }

    #[test]
    fn at_the_limit_the_first_are_kept_and_the_rest_counted() {
        let mut log = WarningLog::new(3);
        log.extend(run(3));
        assert_eq!(log.as_slice().len(), 3, "full, nothing dropped");
        log.push(warned(3));
        log.extend(run(7).into_iter().skip(4));
        let taken = log.take();
        assert_eq!(taken.kept, run(3), "the first three, in order");
        assert_eq!(taken.dropped, 4, "N + k raised: k counted");
    }

    #[test]
    fn taking_empties_the_log_and_the_count_but_not_the_limit() {
        let mut log = WarningLog::new(2);
        log.extend(run(5));
        assert_eq!(log.take().dropped, 3);
        assert_eq!(log.take(), TakenWarnings::default(), "start over empty");
        log.extend(run(3));
        assert_eq!(
            log.take(),
            TakenWarnings {
                kept: run(2),
                dropped: 1
            },
            "same limit"
        );
    }

    #[test]
    fn a_limit_of_zero_keeps_none_and_counts_all() {
        let mut log = WarningLog::new(0);
        log.extend(run(3));
        log.extend(run(2));
        assert_eq!(log.as_slice(), []);
        assert_eq!(
            log.take(),
            TakenWarnings {
                kept: Vec::new(),
                dropped: 5
            }
        );
    }
}
