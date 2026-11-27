//! The cycle budget of a run: the core's now and the deadline the run ends at.

use crate::time::{CycleAt, CycleCount};

/// A core's now and its deadline. An instruction starts only while `now()` is before the deadline, and always
/// finishes, so a run ends at the first instruction boundary at or after the deadline.
///
/// ```
/// use sim::CycleBudget;
/// use sim::time::{CycleAt, CycleCount};
///
/// let mut budget = CycleBudget::new(CycleAt::new(10));
/// budget.charge(CycleCount::new(12));
/// assert_eq!(budget.now(), CycleAt::new(12));
/// budget.set_deadline(CycleAt::new(20));
/// assert_eq!(budget.now(), CycleAt::new(12));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CycleBudget {
    now: CycleAt,
    deadline: CycleAt,
}

impl CycleBudget {
    /// The budget at the core's start, cycle 0, that ends at `deadline`.
    #[must_use]
    pub const fn new(deadline: CycleAt) -> Self {
        Self {
            now: CycleAt::ZERO,
            deadline,
        }
    }

    /// The core's now: the cycle of the last instruction boundary.
    #[must_use]
    pub const fn now(&self) -> CycleAt {
        self.now
    }

    /// The deadline of the run.
    #[must_use]
    pub const fn deadline(&self) -> CycleAt {
        self.deadline
    }

    /// Whether an instruction may start: `now()` is before the deadline.
    #[must_use]
    pub fn has_time(&self) -> bool {
        self.now < self.deadline
    }

    /// Moves now on by `cycles`.
    pub fn charge(&mut self, cycles: CycleCount) {
        self.now = self.now + cycles;
    }

    /// Sets the deadline of the next run; now stays.
    pub fn set_deadline(&mut self, deadline: CycleAt) {
        self.deadline = deadline;
    }
}
