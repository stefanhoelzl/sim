//! The deterministic event queue of a [`super::TimerQueue`].

use sim_types::Instant;
use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;

/// Identifies a scheduled event for cancellation. Only an [`EventQueue`] creates handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EventHandle {
    slot: usize,
    generation: u64,
}

/// Events of type `E` ordered by `(time, order key)`.
///
/// Cancellation is O(1): the slot's generation is bumped; the stale heap entry is skipped when it surfaces.
#[derive(Debug)]
pub(crate) struct EventQueue<E> {
    heap: BinaryHeap<Reverse<Entry<E>>>,
    generations: Vec<u64>,
    free: Vec<usize>,
    live: usize,
}

#[derive(Debug)]
struct Entry<E> {
    at: Instant,
    seq: u64,
    handle: EventHandle,
    event: E,
}

impl<E> PartialEq for Entry<E> {
    fn eq(&self, other: &Self) -> bool {
        (self.at, self.seq) == (other.at, other.seq)
    }
}
impl<E> Eq for Entry<E> {}
impl<E> PartialOrd for Entry<E> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl<E> Ord for Entry<E> {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.at, self.seq).cmp(&(other.at, other.seq))
    }
}

impl<E> Default for EventQueue<E> {
    fn default() -> Self {
        Self {
            heap: BinaryHeap::new(),
            generations: Vec::new(),
            free: Vec::new(),
            live: 0,
        }
    }
}

impl<E> EventQueue<E> {
    /// Schedules `event` at `at` with the tie-break key `order` (a key the machine-wide order derives, so several
    /// queues merge deterministically) and returns its handle.
    pub(crate) fn schedule_ordered(&mut self, at: Instant, order: u64, event: E) -> EventHandle {
        let slot = self.free.pop().unwrap_or_else(|| {
            self.generations.push(0);
            self.generations.len() - 1
        });
        let handle = EventHandle {
            slot,
            generation: self.generations[slot],
        };
        self.heap.push(Reverse(Entry {
            at,
            seq: order,
            handle,
            event,
        }));
        self.live += 1;
        handle
    }

    /// Cancels a pending event. Returns `false` if it already fired or was canceled.
    pub(crate) fn cancel(&mut self, h: EventHandle) -> bool {
        if !self.is_pending(h) {
            return false;
        }
        self.retire(h.slot);
        true
    }

    /// The `(time, order)` key of the earliest pending event, for merging several queues.
    #[inline]
    pub(crate) fn next_key(&mut self) -> Option<(Instant, u64)> {
        self.drop_stale();
        self.heap.peek().map(|Reverse(e)| (e.at, e.seq))
    }

    /// Removes and returns the earliest event if it is due at or before `now`.
    pub(crate) fn pop_due(&mut self, now: Instant) -> Option<(Instant, E)> {
        self.drop_stale();
        if self.heap.peek().is_none_or(|Reverse(e)| e.at > now) {
            return None;
        }
        self.heap.pop().map(|Reverse(entry)| {
            self.retire(entry.handle.slot);
            (entry.at, entry.event)
        })
    }

    /// Number of pending (not canceled, not fired) events (the tests' inspection seam).
    #[cfg(test)]
    pub(crate) const fn len(&self) -> usize {
        self.live
    }

    fn is_pending(&self, h: EventHandle) -> bool {
        self.generations.get(h.slot) == Some(&h.generation)
    }

    fn retire(&mut self, slot: usize) {
        self.generations[slot] += 1;
        self.free.push(slot);
        self.live -= 1;
    }

    #[inline]
    fn drop_stale(&mut self) {
        while self
            .heap
            .peek()
            .is_some_and(|Reverse(e)| self.generations[e.handle.slot] != e.handle.generation)
        {
            self.heap.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(ps: u64) -> Instant {
        Instant::from_ps(ps)
    }

    /// The time of the earliest pending event.
    fn next_at<E>(q: &mut EventQueue<E>) -> Option<Instant> {
        q.next_key().map(|(at, _)| at)
    }

    #[test]
    fn events_pop_in_time_order() {
        let mut q = EventQueue::default();
        q.schedule_ordered(t(30), 0, 'c');
        q.schedule_ordered(t(10), 1, 'a');
        q.schedule_ordered(t(20), 2, 'b');
        assert_eq!(next_at(&mut q), Some(t(10)));
        assert_eq!(q.pop_due(t(100)), Some((t(10), 'a')));
        assert_eq!(q.pop_due(t(100)), Some((t(20), 'b')));
        assert_eq!(q.pop_due(t(100)), Some((t(30), 'c')));
        assert_eq!(q.pop_due(t(100)), None);
        assert_eq!(q.len(), 0);
    }

    #[test]
    fn events_in_the_future_are_not_due() {
        let mut q = EventQueue::default();
        q.schedule_ordered(t(10), 0, ());
        assert_eq!(q.pop_due(t(9)), None);
        assert_eq!(q.len(), 1);
        assert_eq!(q.pop_due(t(10)), Some((t(10), ())));
    }

    #[test]
    fn canceled_events_never_fire() {
        let mut q = EventQueue::default();
        let a = q.schedule_ordered(t(10), 0, 'a');
        q.schedule_ordered(t(20), 1, 'b');
        assert!(q.cancel(a));
        assert!(!q.cancel(a), "second cancel is a no-op");
        assert_eq!(q.len(), 1);
        assert_eq!(next_at(&mut q), Some(t(20)));
        assert_eq!(q.pop_due(t(100)), Some((t(20), 'b')));
        assert_eq!(next_at(&mut q), None);
    }

    #[test]
    fn stale_handles_do_not_cancel_reused_slots() {
        let mut q = EventQueue::default();
        let a = q.schedule_ordered(t(10), 0, 'a');
        assert_eq!(q.pop_due(t(10)), Some((t(10), 'a')));
        let b = q.schedule_ordered(t(20), 1, 'b'); // reuses a's slot
        assert!(!q.cancel(a), "fired handle must not cancel the new event");
        assert!(q.cancel(b));
        assert_eq!(q.len(), 0);
    }

    #[test]
    fn order_keys_break_ties() {
        let mut q = EventQueue::default();
        q.schedule_ordered(t(5), 9, "late");
        q.schedule_ordered(t(5), 3, "early");
        assert_eq!(q.next_key(), Some((t(5), 3)));
        assert_eq!(q.pop_due(t(5)), Some((t(5), "early")));
        assert_eq!(q.pop_due(t(5)), Some((t(5), "late")));
        assert_eq!(q.next_key(), None);
    }

    #[test]
    fn unknown_handles_are_ignored() {
        let mut q: EventQueue<()> = EventQueue::default();
        assert!(!q.cancel(EventHandle {
            slot: 7,
            generation: 0
        }));
    }

    #[test]
    fn entries_compare_by_time_then_sequence() {
        let h = EventHandle {
            slot: 0,
            generation: 0,
        };
        let a = Entry {
            at: t(1),
            seq: 0,
            handle: h,
            event: 'a',
        };
        let b = Entry {
            at: t(1),
            seq: 1,
            handle: h,
            event: 'a',
        };
        assert!(a < b);
        assert_ne!(a, b);
        assert_eq!(a.partial_cmp(&a), Some(Ordering::Equal));
    }

    #[test]
    fn many_events_are_deterministic() {
        let run = || {
            let mut q = EventQueue::default();
            let mut hs = Vec::new();
            for i in 0..1000u64 {
                hs.push(q.schedule_ordered(t((i * 7919) % 97), i, i));
            }
            for h in hs.iter().step_by(3) {
                q.cancel(*h);
            }
            std::iter::from_fn(|| q.pop_due(Instant::MAX)).collect::<Vec<_>>()
        };
        let a = run();
        assert_eq!(a, run());
        assert!(a.windows(2).all(|w| w[0].0 <= w[1].0));
        assert_eq!(a.len(), 666);
    }
}
