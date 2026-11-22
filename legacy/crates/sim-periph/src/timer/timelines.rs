//! The framework side of a model's `#[on(timeline)]` triggers (time.md "Triggers on timelines"): the entry of each
//! trigger in the instance's [`TimerQueue`], at the next change of its timeline.
//!
//! The commit of an instant `t` evaluates each trigger whose memo is red (a cell its guard or its timeline read
//! changed, or its scheduled instant came) and schedules what the evaluation gives
//! ([`TimerQueue::schedule_timeline`]): nothing while its guard is false, else the timeline's next change after `t`,
//! or `t` itself, decided to fire, for a change the handlers of `t` caused. The open of the instant `s` an entry is
//! due at decides it on the state before `s` ([`TimerQueue::open_triggers`]): a change of value keeps the entry,
//! decided to fire; a reported change that changes nothing moves it to the next change.
//!
//! ```text
//!  commit of t ──► red trigger ──► guard ──► next_change(t) ──► entry at c
//!  open of c   ──► value_at(c - 1 ps) != value_at(c) ? decided : entry at next_change(c)
//!  fire at c   ──► action, in order ──► ran = c ──► commit of c schedules the next change
//! ```

use super::queue::EventHandle;
use sim_types::{Instant, SimDuration};

use super::{Due, LineEntry, TimerQueue, element, key};
use crate::SlotId;
use crate::instance::Operation;
use crate::model::Finite;
use crate::time::{Change, Seek, Timeline};

/// A trigger's timeline evaluated at an instant `at`: whether its value changes at `at` (never at
/// [`Instant::ZERO`], which has no instant before it) and its next change after `at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watch {
    changes: bool,
    next: Option<Instant>,
}

impl Watch {
    /// `timeline` evaluated at `at`.
    #[must_use]
    pub fn of<T: Timeline>(timeline: &T, at: Instant) -> Self {
        Self {
            changes: changes_at(timeline, at),
            next: timeline.next_change(at),
        }
    }

    /// `timeline` evaluated at `at` for a reaction whose `when` guard filters each change (`passes`, a guard that
    /// reads `change`; ports.md "Watch guards and filters"): every change is scheduled, and one that doesn't pass is
    /// no change of the watch, so its entry runs no action and moves on to the next change.
    #[must_use]
    pub fn filtered<T: Timeline<Value: Copy>>(
        timeline: &T,
        at: Instant,
        passes: impl Fn(Change<T::Value>) -> bool,
    ) -> Self {
        Self {
            changes: change_at(timeline, at).is_some_and(passes),
            next: timeline.next_change(at),
        }
    }

    /// `timeline` evaluated at `at` for a reaction whose `when` guard filters each change (`passes`), on a [`Seek`]
    /// timeline of a value with a finite domain ([`Finite`]; a bounded search): only the changes that pass are
    /// scheduled. The filter is evaluated on each `(from, to)` pair of the domain, and each passing pair costs at most
    /// two seeks (the first instant at `from`, then the first at `to` after it); the earliest is the next change. A
    /// filter no change passes schedules nothing, whatever the timeline does.
    #[must_use]
    pub fn seek<T: Seek<Value: Finite>>(
        timeline: &T,
        at: Instant,
        passes: impl Fn(Change<T::Value>) -> bool,
    ) -> Self {
        Self {
            changes: change_at(timeline, at).is_some_and(&passes),
            next: next_passing(timeline, at, passes),
        }
    }

    /// The next change after the instant of the evaluation.
    #[must_use]
    pub const fn next(&self) -> Option<Instant> {
        self.next
    }

    /// Whether the value changes at the instant of the evaluation (for a filter: by a change that passes).
    pub(crate) const fn changes(&self) -> bool {
        self.changes
    }
}

/// The watch of a trigger whose `when` guard filters each change, chosen by the type of its timeline (generated code
/// only): `(&Filtered(&timeline)).watch(at, passes)`, with [`SeekFilter`] and [`ChangeFilter`] in scope, is
/// [`Watch::seek`] on a [`Seek`] timeline of a [`Finite`] value and [`Watch::filtered`] on any other (method
/// resolution takes the first, by reference, where it applies).
#[doc(hidden)]
#[derive(Debug)]
pub struct Filtered<'a, T>(pub &'a T);

/// The bounded search of [`Filtered`]: a [`Seek`] timeline of a [`Finite`] value (generated code only).
#[doc(hidden)]
pub trait SeekFilter<V> {
    /// [`Watch::seek`] of the timeline at `at` with the filter `passes`.
    fn watch(&self, at: Instant, passes: impl Fn(Change<V>) -> bool) -> Watch;
}

impl<T: Seek<Value: Finite>> SeekFilter<T::Value> for Filtered<'_, T> {
    fn watch(&self, at: Instant, passes: impl Fn(Change<T::Value>) -> bool) -> Watch {
        Watch::seek(self.0, at, passes)
    }
}

/// The filter of every change of [`Filtered`]: any other timeline (generated code only).
#[doc(hidden)]
pub trait ChangeFilter<V> {
    /// [`Watch::filtered`] of the timeline at `at` with the filter `passes`.
    fn watch(&self, at: Instant, passes: impl Fn(Change<V>) -> bool) -> Watch;
}

impl<T: Timeline<Value: Copy>> ChangeFilter<T::Value> for &Filtered<'_, T> {
    fn watch(&self, at: Instant, passes: impl Fn(Change<T::Value>) -> bool) -> Watch {
        Watch::filtered(self.0, at, passes)
    }
}

/// The change of the value of `timeline` at `at` from its value one picosecond before; `None` where it is the same,
/// and at [`Instant::ZERO`].
fn change_at<T: Timeline<Value: Copy>>(timeline: &T, at: Instant) -> Option<Change<T::Value>> {
    let before = at.checked_sub(SimDuration::from_ps(1))?;
    let (from, to) = (timeline.value_at(before), timeline.value_at(at));
    (from != to).then(|| Change::new(from, to))
}

/// The first change of `timeline` after `at` that `passes`: per passing `(from, to)` pair of the domain, the first
/// instant at `to` after the timeline is at `from` (`from` at `at` itself, or its first instant there after `at`).
fn next_passing<T: Seek<Value: Finite>>(
    timeline: &T,
    at: Instant,
    passes: impl Fn(Change<T::Value>) -> bool,
) -> Option<Instant> {
    let now = timeline.value_at(at);
    let all = <T::Value as Finite>::ALL;
    let pairs = all
        .iter()
        .flat_map(|&from| all.iter().map(move |&to| (from, to)));
    let passing = pairs.filter(|&(from, to)| from != to && passes(Change::new(from, to)));
    let seeks = passing.filter_map(|(from, to)| {
        let start = if from == now {
            Some(at)
        } else {
            timeline.seek_from(at, from)
        };
        start.and_then(|start| timeline.seek_from(start, to))
    });
    seeks.min()
}

/// Whether the value of `timeline` at `at` differs from its value one picosecond before; `false` at
/// [`Instant::ZERO`]: the values there are the start state.
fn changes_at<T: Timeline>(timeline: &T, at: Instant) -> bool {
    at.checked_sub(SimDuration::from_ps(1))
        .is_some_and(|before| timeline.value_at(before) != timeline.value_at(at))
}

/// The first change of value of a trigger, evaluated at an instant by `timeline`, from `due` up to `at` (its
/// reported changes followed from `due` on): `Ok` with its instant, else `Err` with the trigger's next change after
/// `at` (`None`: none, or its guard is false).
fn first_change(
    mut timeline: impl FnMut(Instant) -> Option<Watch>,
    due: Instant,
    at: Instant,
) -> Result<Instant, Option<Instant>> {
    let mut from = due;
    loop {
        match timeline(from) {
            Some(watch) if watch.changes => return Ok(from),
            Some(Watch {
                next: Some(next), ..
            }) if next <= at => from = next,
            watch => return Err(watch.and_then(|w| w.next)),
        }
    }
}

/// The entry of one trigger: where it is scheduled, whether the open of its instant decided it fires, and the
/// instant of the last change its action ran for.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Scheduled {
    /// The queue's handle, the instant, and the entry's [`key`].
    entry: Option<(EventHandle, Instant, u64)>,
    decided: bool,
    ran: Option<Instant>,
}

impl TimerQueue {
    /// Whether trigger `index` holds an entry due at or before `at` that is decided to fire and has not run: its
    /// change is still to run, and it is not evaluated again before.
    pub(crate) fn fires_pending(&self, index: usize, at: Instant) -> bool {
        self.timelines
            .get(index)
            .is_some_and(|s| s.decided && s.entry.is_some_and(|(_, due, _)| due <= at))
    }

    /// Whether `watch`, trigger `index` evaluated at `at` on the state after the handlers of `at`, has a change
    /// at `at` that the trigger's action has not run for: a change the handlers of `at` caused.
    pub(crate) fn zero_delay(&self, index: usize, at: Instant, watch: &Watch) -> bool {
        let ran = self.timelines.get(index).and_then(|s| s.ran);
        watch.changes && ran < Some(at)
    }

    /// The commit of `at` evaluated trigger `index` of instance `slot` to `watch` (`None`: its guard is false):
    /// its entry is replaced, at `at` decided to fire for a change the handlers of `at` caused
    /// ([`TimerQueue::zero_delay`]), else at the next change; none while the guard is false or the timeline
    /// doesn't change again. Whether the entry moved: an entry the evaluation gives again stays as it is (a trigger
    /// whose memo is evaluated at every commit doesn't move its entry each time).
    pub(crate) fn schedule_timeline(
        &mut self,
        (slot, index): (SlotId, usize),
        at: Instant,
        watch: Option<Watch>,
    ) -> bool {
        let zero = watch.is_some_and(|w| self.zero_delay(index, at, &w));
        let due = if zero {
            Some(at)
        } else {
            watch.and_then(|w| w.next)
        };
        let scheduled = self.timelines.get(index);
        let placed = scheduled.and_then(|s| s.entry.map(|(_, due, _)| (due, s.decided)));
        if placed == due.map(|due| (due, zero)) {
            return false;
        }
        let order = key(slot, LineEntry::timeline(self.triggers[index]), self.master);
        self.place_timeline(index, due.map(|due| (due, order)), zero);
        true
    }

    /// Trigger `index` ran for no change up to `at`: a restore at `at` places its next change strictly after `at`
    /// (the snapshot was taken after every action of `at`).
    pub(crate) fn ran_until(&mut self, index: usize, at: Instant) {
        element(&mut self.timelines, index).ran = Some(at);
    }

    /// The open of instant `at` for a model with `count` triggers, trigger `index` evaluated at `from` by
    /// `timeline(index, from)` (`None` while its guard is false); timelines.md "Triggers on timelines": a trigger
    /// compares values on the form that ran up to the instant. Each trigger whose entry is due at or before `at` and
    /// not decided is evaluated on the state before `at` (no write of `at` yet): its first change of value from its
    /// due instant up to `at` decides it to fire at that change, at its place in the order; any other entry moves to
    /// the next change after `at`, or goes. An entry is due before `at` when the instance's first operation after it
    /// comes later, as a core's run hook at the end of a run that went past the entry; the state then is the one that
    /// ran since the entry. In the operation that opens `at`.
    pub(crate) fn open_triggers(
        operation: &mut Operation<'_>,
        at: Instant,
        count: usize,
        mut timeline: impl FnMut(usize, Instant) -> Option<Watch>,
    ) {
        let timers = operation.timers();
        for index in 0..count.min(timers.timelines.len()) {
            let Some((_, due, order)) = timers.timelines[index].entry else {
                continue;
            };
            if due > at || timers.timelines[index].decided {
                continue;
            }
            match first_change(|from| timeline(index, from), due, at) {
                Ok(change) if change == due => timers.timelines[index].decided = true,
                Ok(change) => timers.place_timeline(index, Some((change, order)), true),
                Err(next) => timers.place_timeline(index, next.map(|n| (n, order)), false),
            }
        }
    }

    /// Trigger `index`'s entry, due at `at`, was taken: its action runs for the change at `at`.
    pub(super) fn taken(&mut self, index: usize, at: Instant) {
        let scheduled = element(&mut self.timelines, index);
        *scheduled = Scheduled {
            entry: None,
            decided: false,
            ran: Some(at),
        };
    }

    /// Replaces the entry of trigger `index` by one at `due` with its key (none: no entry), `decided` to fire.
    fn place_timeline(&mut self, index: usize, due: Option<(Instant, u64)>, decided: bool) {
        let scheduled = element(&mut self.timelines, index);
        let old = scheduled.entry.take();
        scheduled.decided = decided;
        if let Some((handle, ..)) = old {
            self.queue.cancel(handle);
        }
        if let Some((at, order)) = due {
            let handle = self.queue.schedule_ordered(at, order, Due::Timeline(index));
            self.timelines[index].entry = Some((handle, at, order));
        }
    }

    /// The scheduled instant of trigger `index` and whether it is decided to fire (the tests' inspection seam).
    #[cfg(test)]
    pub(crate) fn timeline_entry(&self, index: usize) -> Option<(Instant, bool)> {
        let s = self.timelines.get(index)?;
        s.entry.map(|(_, at, _)| (at, s.decided))
    }

    /// The number of entries in the queue (the tests' inspection seam).
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.queue.len()
    }
}

#[cfg(test)]
#[path = "timelines_tests.rs"]
mod tests;
