//! The deferred writers' grants (machine-description.md "Deferred writers"). A
//! deferred writer covers the memory bytes the machine granted it ([`crate::host::MachineRegisterHost`]): the
//! Reconcile step of every memory stack (memory-access.md "The walk", [`crate::host::MachineHost::reconcile`])
//! makes it catch up before an access of another master to them. The pages it covers are slow through the engine
//! cache (their walks read every deferred writer's grants, a machine cell; a grant change flips them). The taps are
//! the Watch's (`watch.rs`).

use sim_periph::{Learn, MasterId, SlotId};

use crate::cells::MachineCell;
use crate::target::{Span, TargetId};
use crate::watch::{meet, offsets};

/// The grants of a deferred writer: the bytes of its granted ranges (none: it covers nothing) and the bytes of its
/// granted destinations among them; `before` the bytes of its grants before the last change (a buffer swapped
/// with `spans`, so a change compares without a copy).
#[derive(Default)]
struct Writer {
    spans: Vec<Span>,
    destinations: Vec<Span>,
    before: Vec<Span>,
}

/// The deferred writers' grants of a machine.
#[derive(Default)]
pub(crate) struct Grants {
    /// The deferred writers' grants by slot index.
    writers: Vec<Writer>,
    /// The slots of the models that are deferred writers (a `Deferral` field), fixed at build: every memory
    /// entry depends on them (their grants decide whether its Reconcile step is pending).
    deferring: Vec<SlotId>,
    /// Deferred writers that cover bytes (0: no handler and no memory access needs a catch-up first).
    writing: usize,
}

impl Grants {
    /// The deferred writers: the slots of the models with a `Deferral` field (`slots`, fixed at build).
    pub(crate) fn with_writers(mut self, slots: Vec<SlotId>) -> Self {
        self.deferring = slots;
        self
    }

    /// The Reconcile step's answer for an access of `master` to the bytes `at`, as a walk learns it: it depends on
    /// every deferred writer's grants (their machine cells: a grant change flips the entry) and holds `within` the
    /// grant it meets or the gap between the grants around it (in `at`'s offsets). Whether a deferred writer
    /// other than `master` covers a byte of `at` (then nothing passes: the access makes it catch up first).
    pub(crate) fn pending(&self, master: MasterId, at: &Span, learn: &mut Learn) -> bool {
        for &writer in &self.deferring {
            MachineCell::Grant(writer.index() as usize).read();
        }
        let others = self.writers.iter().enumerate();
        let others = others.filter(|&(s, _)| u32::try_from(s).ok() != Some(master.index()));
        let (hit, within) = meet(others.flat_map(|(_, w)| w.spans.iter()), at);
        learn.hold(offsets(&within));
        if hit {
            learn.refuse();
        }
        hit
    }

    /// Grants the deferred writer in slot `owner` the bytes of its granted ranges `granted` (each with whether it is
    /// a granted destination; none: it covers nothing); whether the bytes it covers changed. The writer's buffers
    /// are refilled in place (no allocation once they have their capacity).
    #[inline]
    pub(crate) fn cover(
        &mut self,
        owner: SlotId,
        granted: impl IntoIterator<Item = (Span, bool)>,
    ) -> bool {
        let s = owner.index() as usize;
        if self.writers.len() <= s {
            self.writers.resize_with(s + 1, Writer::default);
        }
        let w = &mut self.writers[s];
        std::mem::swap(&mut w.spans, &mut w.before);
        w.spans.clear();
        w.destinations.clear();
        for (span, destination) in granted {
            if destination {
                w.destinations.push(span.clone());
            }
            w.spans.push(span);
        }
        let (before, after) = (!w.before.is_empty(), !w.spans.is_empty());
        self.writing = self.writing + usize::from(after) - usize::from(before);
        w.spans != w.before
    }

    /// Whether a deferred writer covers bytes (a memory access may have to make it catch up first).
    #[inline]
    pub(crate) const fn writing(&self) -> bool {
        self.writing > 0
    }

    /// Whether the deferred writer in slot `s` covers bytes.
    #[inline]
    pub(crate) fn defers(&self, s: usize) -> bool {
        self.writing > 0 && self.writers.get(s).is_some_and(|w| !w.spans.is_empty())
    }

    /// The first slot from `from` on whose deferred writer covers bytes.
    pub(crate) fn next_writer(&self, from: usize) -> Option<usize> {
        (from..self.writers.len()).find(|&s| self.defers(s))
    }

    /// The slots of the deferred writers that cover a byte of `spans`.
    pub(crate) fn writers_on(&self, spans: &[Span]) -> Vec<usize> {
        let on = |w: &Writer| w.spans.iter().any(|a| spans.iter().any(|b| a.overlaps(b)));
        let writers = self.writers.iter().enumerate();
        writers.filter(|(_, w)| on(w)).map(|(s, _)| s).collect()
    }

    /// The deferred writer that covers a byte of the `len` bytes at `offset` of `target` (at most one: no
    /// two writers cover the same byte): its slot and whether one of its granted destinations holds one of them.
    #[inline]
    pub(crate) fn writer_at(
        &self,
        target: TargetId,
        offset: u32,
        len: u32,
    ) -> Option<(SlotId, bool)> {
        let hits = |spans: &[Span]| spans.iter().any(|s| s.hits(target, offset, len));
        let (s, w) = self
            .writers
            .iter()
            .enumerate()
            .find(|(_, w)| hits(&w.spans))?;
        let owner = crate::slot_id(s);
        Some((owner, hits(&w.destinations)))
    }
}
