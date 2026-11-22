//! `Stamp`: an instant an action recorded, in a cell, with its place in the order of the instant; `Moment`.

use std::fmt;
use std::ops::Deref;

use serde::{Deserialize, Serialize};
use sim_types::track;
use sim_types::{Instant, SimDuration};

use super::clock::{Anchored, Clock};
use super::timeline::earlier;
use crate::model::noted::Note;
use crate::track::{CellVisitor, Cells, CellsSeal, State};

/// The first place of the hardware actions in the order of an instant: the bus accesses take the places before
/// it (model.md "The order of actions in one instant").
pub(crate) const ACTIONS: u32 = 1 << 31;

/// The place of the hardware's own changes in the order of an instant, after every bus access and every hardware
/// action: a timeline changes here, and an event a stamp records with `record_after` or `record_after_edges`
/// happens here. So a clear by an action of the instant never clears a set by the hardware there (an acknowledge
/// is not for the update event of its own instant, TIM-061-dma-ack-lower). The last place, [`u32::MAX`], lies
/// after it and before the next instant: [`Moment::first_hardware_instant`] maps it to the next instant.
pub(crate) const HARDWARE: u32 = u32::MAX - 1;

/// An instant and a place in the order of its events.
///
/// The bus accesses come first, in the order they ran, then the hardware actions, in the order they ran, then the
/// hardware's own changes (a timeline's change, an event a stamp recorded with `record_after`). Moments of one
/// instant are ordered by their places; a set and a clear at one moment (one action's two records, two changes of
/// the hardware) count as the set no later than the clear. A latch compares them ([`super::Latch`]), and a
/// [`LatchSource`](super::LatchSource) gives its sets as moments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Moment {
    instant: Instant,
    order: u32,
}

impl Moment {
    /// The place `order` of instant `instant`.
    pub(crate) const fn new(instant: Instant, order: u32) -> Self {
        Self { instant, order }
    }

    /// The open of `instant`: before every event of it.
    pub(crate) const fn open(instant: Instant) -> Self {
        Self::new(instant, 0)
    }

    /// The clear of an acknowledge of `instant`: its open, before every bus access and action of it, as the
    /// acknowledge answers a request seen before its instant (until the handshake rebuild replaces noted
    /// acknowledges). The one source of the rule: [`Stamp::record_note`] records it, and [`super::Latch::noted`]
    /// clears at it while the acknowledge waits in the noted store.
    pub(crate) const fn acknowledge(instant: Instant) -> Self {
        Self::open(instant)
    }

    /// The hardware's changes at `instant`.
    pub(crate) const fn hardware(instant: Instant) -> Self {
        Self::new(instant, HARDWARE)
    }

    /// The moment of the running entry: the recorder's instant and place.
    #[inline]
    pub(crate) fn now() -> Self {
        Self::new(track::instant(), track::order())
    }

    /// The instant.
    pub(crate) const fn instant(self) -> Instant {
        self.instant
    }

    /// The place right after this one.
    pub(crate) const fn next(self) -> Self {
        Self::new(self.instant, self.order.saturating_add(1))
    }

    /// The first instant at or after this moment at which the hardware changes: its own, unless it lies past the
    /// hardware's place of its instant.
    pub(crate) fn first_hardware_instant(self) -> Instant {
        if self.order <= HARDWARE {
            self.instant
        } else {
            self.instant + SimDuration::from_ps(1)
        }
    }
}

/// What a stamp holds: the recorded instant and its place in the order of that instant, and the event it held
/// before if that lay in the instant of the record (`kept`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Recorded {
    at: Option<Instant>,
    order: u32,
    kept: Option<Moment>,
}

/// An instant an action recorded: the instant of the running handler, a span after it, or an edge of a clock after
/// it. `None` until the first record.
///
/// A stamp is a cell like [`State`]: a write is tracked, so a memo that read the stamp goes red when an action
/// records it again. It reads as its `Option<Instant>`, and only its record methods write it (no `DerefMut`). The
/// instant comes from the recorder, as for [`super::Now`]: a stamp recorded outside every entry of the framework,
/// as in a model's constructor, records `Instant::ZERO`.
///
/// A stamp also keeps the event's place in the order of its instant: `record` the running action's place (a bus
/// access before every hardware action), and `record_after` and `record_after_edges` the place of the hardware's
/// own changes at the instant they record. A [`super::Latch`] compares the places of a set and a clear in one
/// instant.
///
/// A record replaces the event, and a latch over the stamp's events ([`super::Step::events`]) still sees an
/// event the stamp held at the instant of the record: a trigger at a stamp's event that records the next one
/// loses no set. The stamp's timeline is its recorded instant alone.
///
/// ```
/// use sim_periph::time::Stamp;
/// use sim_types::{Instant, SimDuration};
///
/// let mut sent = Stamp::default();
/// assert_eq!(*sent, None);
/// sent.record_after(SimDuration::from_ps(5));
/// assert_eq!(*sent, Some(Instant::from_ps(5)), "outside every entry the instant is Instant::ZERO");
/// ```
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct Stamp(State<Recorded>);

impl Stamp {
    /// Records the instant of the running handler, at its place in the order of the instant.
    #[inline]
    pub fn record(&mut self) {
        self.set(Moment::now());
    }

    /// Records the instant `d` after the running handler's instant (`Instant::MAX` past the end of time), at the
    /// place of the hardware's changes there.
    pub fn record_after(&mut self, d: SimDuration) {
        self.set(Moment::hardware(track::instant() + d));
    }

    /// Records the instant of the `n`-th edge of `clock` after the running handler's instant, as the clock runs
    /// then: a later change of the clock doesn't move it. On a stopped clock the edge never comes, and the stamp
    /// records `Instant::MAX`. The place is the hardware's changes at that instant.
    #[inline]
    pub fn record_after_edges(&mut self, clock: &Anchored<Clock>, n: u64) {
        let edge = clock.0.seek_edges_after(track::instant(), n);
        self.set(Moment::hardware(edge.unwrap_or(Instant::MAX)));
    }

    /// Records the open of the instant of `note`, before every bus access and action of that instant: an
    /// acknowledge's clear, which answers a request seen before its instant, so a set by the receiver's own action
    /// in that instant stays (until the handshake rebuild replaces noted acknowledges). A latch over the stamp
    /// clears there already while the acknowledge waits for the reaction ([`super::Latch::noted`]).
    #[doc(hidden)]
    pub fn record_note<T>(&mut self, note: &Note<T>) {
        self.set(Moment::acknowledge(note.at));
    }

    /// Records `moment`, and keeps the earliest event the stamp held at the running handler's instant. The
    /// stamp is read through its write, so the record reads no cell.
    #[inline]
    fn set(&mut self, moment: Moment) {
        let now = track::instant();
        let r = &mut *self.0;
        let kept = r.kept.filter(|m| m.instant == now);
        // The held event joins only when it lies in this instant, which few records find.
        let kept = if r.at == Some(now) {
            earlier(kept, Some(Moment::new(now, r.order)))
        } else {
            kept
        };
        *r = Recorded {
            at: Some(moment.instant),
            order: moment.order,
            kept,
        };
    }

    /// The recorded instant with its place.
    pub(crate) fn moment(&self) -> Option<Moment> {
        let Recorded { at, order, .. } = *self.0;
        at.map(|at| Moment::new(at, order))
    }

    /// Clears the stamp to its reset state, not recorded (`None`), through the tracked path: a model's reset.
    pub(crate) fn clear(&mut self) {
        *self.0 = Recorded::default();
    }

    /// Takes the record of `saved` (a restored stamp) through the tracked path, keeping its own place.
    pub(crate) fn restore(&mut self, saved: &Self) {
        *self.0 = *saved.0;
    }

    /// The event the stamp held before its last record, if it lay in the instant of that record.
    pub(crate) fn kept(&self) -> Option<Moment> {
        self.0.kept
    }
}

impl Default for Stamp {
    /// A stamp not recorded yet: `None`.
    fn default() -> Self {
        Self(State::new(Recorded::default()))
    }
}

impl Deref for Stamp {
    type Target = Option<Instant>;

    #[inline]
    fn deref(&self) -> &Option<Instant> {
        &self.0.at
    }
}

impl fmt::Debug for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Stamp")
            .field(&self.0.at)
            .field(&self.0.order)
            .finish()
    }
}

impl CellsSeal for Stamp {}

impl Cells for Stamp {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        self.0.visit_cells(v);
    }
}

#[cfg(test)]
#[path = "stamp_tests.rs"]
mod tests;
