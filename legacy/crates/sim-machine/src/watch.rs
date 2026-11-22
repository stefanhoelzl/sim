//! The machine's `Watch` (memory-access.md "Concepts"): the taps of the machine API ([`crate::Machine::add_tap`])
//! as a framework-built Observe step of every memory target, as the Reconcile step of guest memory is, and as an
//! observer behind every place and every call of the interconnects' chains, which no place
//! remembers (`system::tap_chained`): an access a place serves is seen as one that walks. A tap names an address range
//! of the system bus; the Watch keeps it as the bytes of the targets that range reaches ([`Span`]), also through the
//! outputs of the core's ports, so an access through any alias meets it.
//!
//! - Answering state and recorded state are apart: the registered taps answer the Observe question of every
//!   learned entry ([`Watch::answer`]: interested or not, `Until::Change` on the Watch's machine cell, `within`
//!   the tap or the gap between taps), and recording a hit ([`Taps::observe`]) sees them as `&self`, so a hit never
//!   changes an answer and never flips.
//! - The Watch's taps are a machine cell (`MachineCell::Watch`): only
//!   `add_tap` and `remove_tap` change it, which flips the entries that read it.
//! - The taps are the caller's (the debugger), not model state: outside reset and snapshot.

use std::ops::Range;

use sim_periph::{Learn, MasterId, Request, Response};

use crate::cells::MachineCell;
use crate::target::{Span, TargetId};

/// Which accesses a tap observes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interest {
    /// Stores only.
    Stores,
    /// Loads, stores and instruction fetches.
    Accesses,
}

/// A tap: observes the accesses of `interest` to the bytes the addresses `range` of the system bus reach.
///
/// The accesses are seen also
/// through aliases, as the master issued them with their final response, of every master or only of `master`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tap {
    /// The addresses, in the coordinates of the system bus.
    pub range: Range<u32>,
    /// Which accesses.
    pub interest: Interest,
    /// Only the accesses of this master (`None`: of every master).
    pub master: Option<MasterId>,
}

/// A registered tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TapId(usize);

/// An access a tap observed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TapHit {
    /// The tap.
    pub tap: TapId,
    /// The access as the master issued it (why it happened: `request.attrs.kind`).
    pub request: Request,
    /// The final response.
    pub response: Response,
}

/// A registered tap and the bytes it observes.
struct Registered {
    tap: Tap,
    spans: Vec<Span>,
}

impl Registered {
    /// Whether the tap wants the accesses of `master` (a store if `store`), on any port of the tap's master.
    fn wants(&self, master: MasterId, store: bool) -> bool {
        let interested = match self.tap.interest {
            Interest::Stores => store,
            Interest::Accesses => true,
        };
        interested && self.tap.master.is_none_or(|m| m.index() == master.index())
    }
}

/// The Watch's answering state: the registered taps.
#[derive(Default)]
pub(crate) struct Taps {
    taps: Vec<Option<Registered>>,
    /// Registered taps (0: the Watch sees nothing, every access passes it at the cost of one test).
    count: usize,
}

/// An access at the Watch: the bytes it reaches, the request as the master issued it and the final response.
pub(crate) struct Seen<'a> {
    pub(crate) target: TargetId,
    pub(crate) offset: u32,
    pub(crate) request: &'a Request,
    pub(crate) response: Response,
}

impl Taps {
    /// Records the access `seen` in `hits` for every tap that observes it.
    fn observe(&self, seen: &Seen, hits: &mut Vec<TapHit>) {
        let Seen {
            target,
            offset,
            request,
            response,
        } = seen;
        let (target, offset, response) = (*target, *offset, *response);
        let (store, len) = (request.data.is_some(), request.size().bytes());
        let observed = self.taps.iter().enumerate().filter_map(|(i, t)| {
            let t = t.as_ref()?;
            let hit = t.wants(request.attrs().master, store)
                && t.spans.iter().any(|s| s.hits(target, offset, len));
            hit.then_some(TapHit {
                tap: TapId(i),
                request: **request,
                response,
            })
        });
        hits.extend(observed);
    }
}

/// The Watch: its taps (answering state) and its hits (recorded state).
#[derive(Default)]
pub(crate) struct Watch {
    taps: Taps,
    hits: Vec<TapHit>,
}

impl Watch {
    /// Whether a tap is registered (an access on the generic path is recorded then).
    #[inline]
    pub(crate) const fn armed(&self) -> bool {
        self.taps.count > 0
    }

    /// Registers `tap` observing `spans`.
    pub(crate) fn add(&mut self, tap: Tap, spans: Vec<Span>) -> TapId {
        self.taps.count += 1;
        self.taps.taps.push(Some(Registered { tap, spans }));
        TapId(self.taps.taps.len() - 1)
    }

    /// Removes tap `id`; the bytes it observed (`None`: no such tap).
    pub(crate) fn remove(&mut self, id: TapId) -> Option<Vec<Span>> {
        let removed = self.taps.taps.get_mut(id.0).and_then(Option::take)?;
        self.taps.count -= 1;
        Some(removed.spans)
    }

    /// The bytes every registered tap observes (after a restore the deferred writers on them go exact again).
    pub(crate) fn spans(&self) -> Vec<Span> {
        let taps = self.taps.taps.iter().flatten();
        taps.flat_map(|t| t.spans.iter().cloned()).collect()
    }

    /// The Watch's Observe answer for an access of `master` (a store if `store`) to the bytes `at`, as a walk
    /// learns it: it reads the Watch's machine cell, and holds `within` the tap it meets or the gap between
    /// the taps around it (in `at`'s offsets). Whether a tap wants the access (then nothing passes: the access
    /// must reach the Watch on the generic path).
    pub(crate) fn answer(
        &self,
        master: MasterId,
        store: bool,
        at: &Span,
        learn: &mut Learn,
    ) -> bool {
        MachineCell::Watch.read();
        let wanted = self.taps.taps.iter().flatten();
        let spans = wanted
            .filter(|t| t.wants(master, store))
            .flat_map(|t| t.spans.iter());
        let (hit, within) = meet(spans, at);
        learn.hold(offsets(&within));
        if hit {
            learn.refuse();
        }
        hit
    }

    /// Records the access `seen` for every tap that observes it (the Observe handler: the taps as `&self`).
    pub(crate) fn observe(&mut self, seen: &Seen) {
        self.taps.observe(seen, &mut self.hits);
    }

    /// Takes the hits recorded so far.
    pub(crate) fn take_hits(&mut self) -> Vec<TapHit> {
        std::mem::take(&mut self.hits)
    }
}

/// Whether one of `spans` holds a byte of `at`, and the offsets of `at`'s target that answer the same: the first
/// span that holds one, or the gap between the spans in front of `at` and behind it.
#[inline]
pub(crate) fn meet<'s>(spans: impl Iterator<Item = &'s Span>, at: &Span) -> (bool, Range<u64>) {
    let (mut lo, mut hi) = (0, u64::MAX);
    for s in spans.filter(|s| s.target == at.target) {
        if s.overlaps(at) {
            return (true, s.offsets.clone());
        }
        if s.offsets.end <= at.offsets.start {
            lo = lo.max(s.offsets.end);
        } else {
            hi = hi.min(s.offsets.start);
        }
    }
    (false, lo..hi)
}

/// Offsets of a target as the 32-bit addresses a learn holds. An end past them (2^32, the end of a target's last
/// byte, or the open end of a gap, `u64::MAX`) holds up to `u32::MAX`: it only shortens what the answer holds for.
pub(crate) fn offsets(r: &Range<u64>) -> Range<u32> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the value is at most `u32::MAX` after the `min`"
    )]
    let saturated = |v: u64| v.min(u64::from(u32::MAX)) as u32;
    saturated(r.start)..saturated(r.end)
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
