//! Deferred writers (machine-description.md "Deferred writers"): a bus master whose accesses into plain memory have no
//! effect beyond that memory and its own state may make them later than their instants, as long as nothing can see
//! the difference. Its [`Deferral`] field names the address ranges its beats read ([`Covered::source`]) or write
//! ([`Covered::destination`]); after the handler that changed it, the owner (the machine) grants each range or
//! refuses it and puts a dynamic layer in front of the granted bytes. A model with the field has a `#[catch_up]`
//! method: the owner calls it with a [`CatchUpRequest`] before every handler of the model, when another master's
//! access passes the layer and at the end of a run, and it makes every beat due by then that it deferred (only
//! beats whose bytes lie in granted ranges and which change nothing else a handler would have to collect: no
//! output, no event, no timer). An instruction fetch of covered bytes or a tap attached on them asks it to go
//! exact: it uncovers its ranges and makes its beats as events again.
//!
//! The field is model state like a timer's deadline (plain serde data, part of the snapshot): the ranges and
//! their grants, one cell. A replaced or restored field counts as written, so its owner reconciles it after the
//! handler.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::instance::Operation;
use crate::time::Now;
use crate::{CellVisitor, State};

/// One address range a deferred writer asks to cover: bytes its beats read (a source) or write (a
/// destination), in the addresses it masters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Covered {
    range: Range<u32>,
    writes: bool,
}

impl Covered {
    /// Bytes the writer's beats read.
    #[must_use]
    pub const fn source(range: Range<u32>) -> Self {
        Self {
            range,
            writes: false,
        }
    }

    /// Bytes the writer's beats write (and may read).
    #[must_use]
    pub const fn destination(range: Range<u32>) -> Self {
        Self {
            range,
            writes: true,
        }
    }

    /// The addresses.
    #[must_use]
    pub const fn range(&self) -> &Range<u32> {
        &self.range
    }

    /// Whether the writer's beats write the bytes (a destination).
    #[must_use]
    pub const fn writes(&self) -> bool {
        self.writes
    }

    /// Whether the `len` bytes at `addr` lie in the range.
    fn holds(&self, addr: u32, len: u32) -> bool {
        let end = u64::from(addr) + u64::from(len);
        self.range.start <= addr && end <= u64::from(self.range.end)
    }
}

/// The ranges a deferred writer covers, a framework field (`deferral: Deferral`, at most one per model, paired
/// with its `#[catch_up]` method).
///
/// Handlers set them with [`Deferral::cover`], the owner grants or refuses each
/// one after the handler, and the model asks [`Deferral::granted`] before it defers a beat.
///
/// The ranges with their grants are one cell: [`Deferral::cover`] writes it, and after a handler that wrote it
/// the owner decides them. A new, replaced, or restored field counts as written.
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Deferral {
    ranges: State<Ranges>,
}

impl PartialEq for Deferral {
    fn eq(&self, other: &Self) -> bool {
        *self.ranges == *other.ranges
    }
}

impl Eq for Deferral {}

/// The ranges of a [`Deferral`] with their grants.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Ranges {
    covered: Vec<Covered>,
    /// Per range of `covered`: the owner granted it.
    granted: Vec<bool>,
}

impl Deferral {
    /// Nothing covered.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ranges: State::new(Ranges {
                covered: Vec::new(),
                granted: Vec::new(),
            }),
        }
    }

    /// Asks to cover `ranges` instead of the ranges covered so far; none is granted until the owner decided
    /// them after the handler.
    pub fn cover(&mut self, ranges: impl IntoIterator<Item = Covered>) {
        let r = &mut *self.ranges;
        r.covered.clear();
        r.covered.extend(ranges);
        r.granted.clear();
        r.granted.resize(r.covered.len(), false);
    }

    /// Covers nothing (the writer's beats are all exact).
    pub fn clear(&mut self) {
        self.cover(std::iter::empty());
    }

    /// The ranges asked for, in order.
    #[must_use]
    pub fn covered(&self) -> &[Covered] {
        &self.ranges.covered
    }

    /// Whether the `len` bytes at `addr` lie in one granted range (for a beat that writes them, a granted
    /// destination).
    #[must_use]
    pub fn granted(&self, addr: u32, len: u32, write: bool) -> bool {
        let r = &*self.ranges;
        let mut ranges = r.covered.iter().zip(&r.granted);
        ranges.any(|(c, &granted)| granted && (c.writes || !write) && c.holds(addr, len))
    }

    /// Whether the owner granted any range.
    #[must_use]
    pub fn any_granted(&self) -> bool {
        self.ranges.granted.contains(&true)
    }

    /// After a handler that wrote the field (or a restore), in an operation of the model's instance: lets `decide`
    /// grant or refuse every range (`decide(covered, granted)` sets `granted[i]` for `covered[i]`).
    pub(crate) fn reconcile(
        &mut self,
        decide: impl FnOnce(&[Covered], &mut [bool]),
        _: &mut Operation<'_>,
    ) {
        let r = &mut *self.ranges;
        decide(&r.covered, &mut r.granted);
    }

    /// A restore: takes the ranges and grants of `saved` in place (the field keeps its cell's place); the owner
    /// decides them again at the relink.
    pub(crate) fn restore(&mut self, saved: &Self) {
        let r = &mut *self.ranges;
        r.covered.clone_from(&saved.ranges.covered);
        r.granted.clone_from(&saved.ranges.granted);
    }

    /// Visits the cell of the covered ranges as the framework cell it is: the model's own visit reaches it
    /// ([`crate::model::ModelCellVisitor::deferral`]), as the framework acts on its writes.
    pub(crate) fn visit(&mut self, v: &mut CellVisitor<'_>) {
        v.deferral(self.ranges.place_mut());
    }
}

impl Default for Deferral {
    fn default() -> Self {
        Self::new()
    }
}

/// What a `#[catch_up]` method is handed.
///
/// Whether the writer goes exact: an instruction fetch read covered bytes, or a tap now watches them (it
/// uncovers its ranges and makes its beats as events again; then it is called as a handler, its effects
/// collected), and whether it may make a run of its beats in one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatchUpRequest {
    /// The writer goes exact (an instruction fetch read covered bytes, or a tap watches them).
    pub exact: bool,
    /// The writer may make a run of its deferred beats in one step, with the result of making them one by one
    /// (specs/architecture/dma-batch.md; set by the owner: the machine always, the harness's
    /// `with_batched_beats`). Not model state: switching it changes nothing but the writer's work.
    pub batch: bool,
}

impl CatchUpRequest {
    /// The handler's instant, as the handler may use it: a [`Now`], like the other requests' `now()`, through which
    /// the catch-up asks a timeline for its value at the instant the framework calls it.
    ///
    /// ```
    /// use sim_periph::CatchUpRequest;
    /// use sim_periph::time::Step;
    /// use sim_types::Instant;
    ///
    /// let req = CatchUpRequest { exact: false, batch: true };
    /// let step = Step::now(1u8).then_at(Instant::from_ps(10), 2);
    /// assert_eq!(req.now().value(&step), 1, "at Instant::ZERO, outside every entry");
    /// ```
    #[must_use]
    pub fn now(&self) -> Now {
        Now::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SlotId;
    use crate::instance::{Tracked, in_operation};
    use crate::track::Alone;
    use sim_types::Instant;

    /// A source at 0x100 and a destination at 0x200, 16 bytes each, granted.
    fn granted() -> Deferral {
        let mut d = Deferral::new();
        d.cover([
            Covered::source(0x100..0x110),
            Covered::destination(0x200..0x210),
        ]);
        assert_eq!(d.covered().len(), 2);
        assert!(
            !d.granted(0x100, 4, false),
            "nothing granted before the owner decides"
        );
        let decide = |covered: &[Covered], granted: &mut [bool]| {
            assert_eq!(covered[1], Covered::destination(0x200..0x210));
            granted.fill(true);
        };
        in_operation(|s| d.reconcile(decide, s));
        d
    }

    #[test]
    fn granted_ranges_hold_the_beats_of_their_kind() {
        let d = granted();
        assert!(d.any_granted());
        assert!(d.granted(0x10C, 4, false), "a read of a source");
        assert!(!d.granted(0x10C, 4, true), "no write into a source");
        assert!(d.granted(0x200, 4, true) && d.granted(0x20C, 4, false));
        assert!(!d.granted(0x10E, 4, false), "past the end");
        assert!(!d.granted(0xFC, 4, false), "before the start");
        let c = &d.covered()[0];
        assert_eq!((c.range(), c.writes()), (&(0x100..0x110), false));
    }

    #[test]
    fn a_restored_field_keeps_its_grants_and_a_cleared_one_has_none() {
        let mut d = granted();
        let json = serde_json::to_string(&d).unwrap_or_default();
        let restored: Deferral = serde_json::from_str(&json).unwrap_or_default();
        assert!(restored == d && restored.any_granted());
        d.clear();
        assert!(!d.any_granted() && d.covered().is_empty());
    }

    #[test]
    fn a_new_field_and_a_cover_write_its_cell_and_a_read_does_not() {
        let written = |t: &mut Tracked<Alone>| {
            let logged = t.take_logged();
            let written = logged.deferral();
            t.give_logged(logged);
            written
        };
        let mut t = Tracked::new(SlotId::new(0).row(), Alone(Deferral::new()), 0);
        assert!(written(&mut t), "a new field is decided once");
        t.with_operation(Instant::ZERO, |d, _| {
            _ = d.0.granted(0, 4, false) || d.0.any_granted();
        });
        assert!(!written(&mut t), "a read");
        t.with_operation(Instant::ZERO, |d, _| d.0.cover([Covered::source(0..4)]));
        assert!(written(&mut t), "a cover");
        t.with_operation(Instant::ZERO, |d, _| d.0.clear());
        assert!(written(&mut t), "a clear");
    }
}
