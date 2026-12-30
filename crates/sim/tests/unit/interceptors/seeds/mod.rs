//! Random chips with no core: seeded, the same on every run, each played with its lazy masters lazy and eager, on a grid
//! of half a unit. The driver wakes the bus only where a core's loop does, where a run ends: one that woke it at each
//! step would hide an act that finds a slot due.
//!
//! - `copiers`: two lazy copiers, another master in every place, a model, and reactions; also with reads of their
//!   counts;
//! - `channels`: a lazy master of two channels and writes into the flash that one of them reads; also with a channel
//!   that stops the other through their own registers.

use sim::memory::{Bus, Chip, WakeUntil};
use sim::time::Instant;

use super::toy::{Numbers, ps};

mod channels;
mod copiers;

/// The time of a driven chip: its instant, and the end of its core's run.
struct Time {
    t: u64,
    end: Instant,
}

impl Time {
    const START: Self = Self {
        t: 100,
        end: Instant::from_ps(0),
    };

    /// Goes on by up to `halves` halves of a unit: the core runs on to there, or a run ends there, where host code
    /// looks. Only then, or with the run's end or a slot reached, the bus wakes, and the next run gets its end. The
    /// instant, and whether host code looks.
    fn advance<C: Chip>(
        &mut self,
        bus: &mut Bus<C>,
        numbers: &mut Numbers,
        halves: u32,
    ) -> (Instant, bool) {
        self.t += 50 * u64::from(1 + numbers.below(halves));
        let now = ps(self.t);
        let looks = numbers.one_in(3);
        if looks || self.end <= now || bus.head().is_some_and(|head| head <= now) {
            if looks {
                bus.wake(now);
            } else {
                bus.wake_each(now, WakeUntil::Due, |_| ());
            }
            self.end = bus.head().unwrap_or(ps(self.t + 10_000));
            bus.end_run_at(self.end);
        }
        (now, looks)
    }
}

/// The first entry of two logs that differs, by its place.
fn first_difference<T: PartialEq + Copy>(
    eager: &[T],
    lazy: &[T],
) -> Option<(usize, [Option<T>; 2])> {
    (0..eager.len().max(lazy.len()))
        .map(|k| (k, [eager.get(k).copied(), lazy.get(k).copied()]))
        .find(|(_, [eager, lazy])| eager != lazy)
}
