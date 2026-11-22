//! The flags the receiver sets by the passing of time (IDLE, RTOF) as the kernel-clock count they are set from: no
//! action runs for them. `ISR` reads and the interrupt line read them as timelines over the kernel clock.
//!
//! [`Behind`] is the kernel clock's count a fixed duration earlier: the receiver asks it for the start edge of a
//! character that arrives at its start-bit middle.

use serde::{Deserialize, Serialize};
use sim_periph::time::{Anchored, Clock, Step, Timeline, TimelineExt};
use sim_periph::{Instant, SimDuration};

/// A flag that is set from a kernel-clock count on, and stays set until software clears it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SetFrom {
    /// The count the flag is set from (it may lie ahead).
    rise: Option<u64>,
    /// A rise placed while the flag was set already: it takes the flag over once software clears it.
    next: Option<u64>,
}

impl SetFrom {
    /// Whether the flag is set at kernel-clock count `now`.
    pub(super) fn is_set(self, now: u64) -> bool {
        self.rise.is_some_and(|from| from <= now)
    }

    /// The flag over time: false until `clock` reaches the count of the rise, true from it on; false forever
    /// without a rise.
    pub(super) fn timeline(self, clock: Anchored<Clock>) -> impl Timeline<Value = bool> {
        match self.rise {
            Some(from) => Step::now(false).then_at_count(clock, from, true).left(),
            None => Step::now(false).right(),
        }
    }

    /// The flag is set from count `from` on, at count `now`; a flag that is set already stays so, and the rise
    /// is kept for after a clear.
    pub(super) fn schedule(&mut self, now: u64, from: u64) {
        if self.is_set(now) {
            self.next = Some(from);
        } else {
            self.rise = Some(from);
        }
    }

    /// The flag is cleared at count `now` (`IDLECF`, `RTOCF`): low from now on, a rise still ahead remains.
    pub(super) fn clear(&mut self, now: u64) {
        if self.is_set(now) {
            self.rise = self.next.take().filter(|&next| next > now);
        }
    }

    /// The rise still ahead at count `now` is dropped; a flag set already stays.
    pub(super) fn cancel_ahead(&mut self, now: u64) {
        self.next = None;
        if !self.is_set(now) {
            self.rise = None;
        }
    }

    /// Whether a rise is scheduled (the flag is set or a rise is ahead).
    pub(super) fn is_scheduled(self) -> bool {
        self.rise.is_some()
    }

    /// The flag is low and no rise is ahead.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The count of `clock` a duration `by` before each instant (the count at `Instant::ZERO` for the first `by`):
/// the clock's timeline moved later by `by`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Behind {
    /// The clock.
    pub(super) clock: Anchored<Clock>,
    /// How far behind.
    pub(super) by: SimDuration,
}

impl Behind {
    /// The instant `by` before `t`, `Instant::ZERO` for the first `by`.
    fn earlier(&self, t: Instant) -> Instant {
        t.checked_sub(self.by).unwrap_or(Instant::ZERO)
    }
}

// invariant-not-enforced: timeline-value-and-next-change-agree; checked by check_timeline in tests/props
impl Timeline for Behind {
    type Value = u64;

    fn value_at(&self, t: Instant) -> u64 {
        self.clock.value_at(self.earlier(t))
    }

    /// The clock's next edge after the earlier instant, `by` later: after `t`, because that edge is after
    /// `t - by` (or after `Instant::ZERO`, and so after `by`, for the first `by`). An edge past the end of time
    /// never comes.
    fn next_change(&self, t: Instant) -> Option<Instant> {
        self.clock
            .next_change(self.earlier(t))
            .and_then(|edge| edge.checked_add(self.by))
    }
}
