//! The anchors of a model's `#[continuous]` methods: one slot per method, in the model's anchor store.
//!
//! Each `#[continuous]` method has one slot of two cells: the carried part of its last committed result
//! ([`Continuous::Carried`]) and the load or restart an action queued in the current instant. The generated
//! accessor is pure: it evaluates the method's form inline in the caller's frame and continues it at the
//! recorder's instant from the stored carried part, then applies the queued load or restart, so a reader records
//! every cell it depends on, and an unchanged form gives the stored value itself. Only the framework stores: at the
//! commit of an instant (the quiet point), in one operation, each method whose memo is red evaluated once as its
//! memo, then the new carried parts stored; the stores keep those memos green.
//!
//! ```text
//!  action ──► cnt_mut().load(v) ──► pending cell     (queued, this instant)
//!  reader ──► cnt() = form.continue_from(stored, s) + pending       (pure, inline)
//!  commit ──► stored := carried(cnt()) if it differs; pending := None; memos recorded
//! ```

use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sim_types::Instant;
use sim_types::track::{self, Row, RowPlace, Words};

use super::clock::{Anchored, Clock, Continuous};
use super::counter::Counter;
use super::latch::{Latch, LatchSource};
use super::stamp::Moment;
use crate::request::MethodAnswer;
use crate::track::{CellVisitor, Cells, CellsSeal, MemoId, Memos, State};

mod sealed {
    pub trait Sealed {}
}

/// A form a `#[continuous]` method returns: what the framework needs beyond [`Continuous`] to anchor it and to
/// apply what an action queued. Implemented by [`Clock`], [`Counter`], and [`Latch`].
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no form of a `#[continuous]` method",
    label = "a `#[continuous]` method returns this",
    note = "a `#[continuous]` method returns a `Clock`, a `Counter`, or a `Latch<impl LatchSource>`"
)]
pub trait Anchorable: Continuous + sealed::Sealed {
    /// What an action queues on the method's handle: [`Load`] for a counter, [`Restart`] for a clock, [`Fixed`]
    /// for a latch.
    type Pending: fmt::Debug;
    /// The form anchored at `at` by the method of `id`: continued from `carried`, the carried part of the value
    /// before (`None`: nothing before, after the build or a reset, so anchored afresh), then with
    /// `pending`, the action queued in this instant, applied. A clock anchored afresh takes `id` as its identity
    /// (`None`, a slot the framework hasn't placed: none, as a clock no slot anchors).
    #[must_use]
    fn anchor(
        self,
        carried: Option<&Self::Carried>,
        pending: Option<&Self::Pending>,
        at: Instant,
        id: Option<AnchorId>,
    ) -> Self;
    /// The result whose carried part is `carried`, while the framework serves the method's memo ([`anchored`]:
    /// the form is unchanged and nothing is queued): a clock's or a counter's anchored value itself (canonical
    /// continuation), without `form`. A latch's result holds its source, which its carried part doesn't: `form`
    /// builds it, and its first set is `carried`, the set the latch continued from it gives at any later instant
    /// while none of the cells it read changed (a set kept, or the same forecast).
    fn stored(carried: &Self::Carried, form: impl FnOnce() -> Self) -> Anchored<Self>;
}

/// The identity of a `#[continuous]` method in a machine: the id of its slot's first cell, its model's row above
/// the cell's index in the row's table ([`track::cell_id`]), so two slots have two ids. A row is at most
/// [`Row::LAST`], so no id is `u32::MAX`, the id of a clock no placed slot anchors. A clock the method anchors
/// keeps it, so a form on an anchored clock tells a continuation of the same clock from a switch to another one
/// ([`anchored`]).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorId(u32);

impl AnchorId {
    /// The slot of `row` whose first cell is cell `index` of the row's table.
    ///
    /// # Panics
    /// If `index` doesn't fit the index bits of a cell id ([`track::CELL_BITS`]; `anchor-id-cells`).
    fn of(row: Row, index: u32) -> Self {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: anchor-id-cells a row's table has fewer than 2^20 cells; no type \
                      bounds the cells a visit counts"
        )]
        let index = (index < 1 << track::CELL_BITS)
            .then_some(index)
            .expect("a row's table has fewer than 2^20 cells");
        Self(track::cell_id(row, index))
    }
}

/// The load an action queued on a counter's handle ([`CounterMut::load`]).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Load(u32);

/// The restart an action queued on a clock's handle ([`ClockMut::restart`]).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restart;

/// What a latch's handle could queue: nothing, as it has no method; a latch changes only through its source and
/// its clear.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fixed;

impl sealed::Sealed for Clock {}

impl Anchorable for Clock {
    type Pending = Restart;

    /// A fresh anchoring takes `id` as the clock's identity; a continuation keeps the one of the value before.
    #[inline]
    fn anchor(
        self,
        carried: Option<&Anchored<Self>>,
        pending: Option<&Restart>,
        at: Instant,
        id: Option<AnchorId>,
    ) -> Self {
        let value = match (carried, id) {
            (Some(carried), _) => Anchored(self.continue_from(carried, at)),
            (None, Some(id)) => Anchored::<Self>::fresh(self, at).identified(id.0),
            (None, None) => Anchored::<Self>::fresh(self, at),
        };
        match pending {
            Some(Restart) => value.restart(at).0,
            None => value.0,
        }
    }

    #[inline]
    fn stored(carried: &Anchored<Self>, _: impl FnOnce() -> Self) -> Anchored<Self> {
        *carried
    }
}

impl sealed::Sealed for Counter {}

impl Anchorable for Counter {
    type Pending = Load;

    #[inline]
    fn anchor(
        self,
        carried: Option<&Anchored<Self>>,
        pending: Option<&Load>,
        at: Instant,
        _: Option<AnchorId>,
    ) -> Self {
        let value = match carried {
            Some(carried) => Anchored(self.continue_from(carried, at)),
            None => Anchored::<Self>::fresh(&self, at),
        };
        match pending {
            Some(&Load(v)) => value.load(at, v).0,
            None => value.0,
        }
    }

    #[inline]
    fn stored(carried: &Anchored<Self>, _: impl FnOnce() -> Self) -> Anchored<Self> {
        *carried
    }
}

impl<S: LatchSource> sealed::Sealed for Latch<S> {}

impl<S: LatchSource> Anchorable for Latch<S> {
    type Pending = Fixed;

    /// Nothing before is a latch that carries no set; a latch queues nothing.
    #[inline]
    fn anchor(
        self,
        carried: Option<&Option<Moment>>,
        _: Option<&Fixed>,
        at: Instant,
        _: Option<AnchorId>,
    ) -> Self {
        self.continue_from(carried.unwrap_or(&None), at)
    }

    /// The form with `carried` as its first set: its source is not asked.
    #[inline]
    fn stored(carried: &Option<Moment>, form: impl FnOnce() -> Self) -> Anchored<Self> {
        Anchored(form().with_first_set(*carried))
    }
}

/// The slot of one `#[continuous]` method in the [`Anchors`] field: the carried part `C` of its last committed
/// result (`None` until the framework anchored it) and the load or restart `P` queued in the current instant. Two
/// cells; a snapshot holds the carried part only, as an instant ends with nothing queued. Beside them, no cell: the
/// words of the cells the commit's evaluation of the method read and the row they are words of, for a reader served
/// the stored result while the method's memo stays green ([`anchored`]), and the method's [`AnchorId`], the place
/// the visit of its cells gives the slot (`None` before).
#[doc(hidden)]
pub struct AnchorSlot<C, P> {
    carried: State<Option<C>>,
    pending: State<Option<P>>,
    read: Words,
    row: RowPlace,
    id: Option<AnchorId>,
}

impl<C, P> AnchorSlot<C, P> {
    fn with(carried: Option<C>) -> Self {
        Self {
            carried: State::new(carried),
            pending: State::new(None),
            read: Words::new(),
            row: RowPlace::UNPLACED,
            id: None,
        }
    }
}

impl<C, P> Default for AnchorSlot<C, P> {
    /// Not anchored yet, nothing queued.
    fn default() -> Self {
        Self::with(None)
    }
}

impl<C: fmt::Debug, P: fmt::Debug> fmt::Debug for AnchorSlot<C, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnchorSlot")
            .field("carried", &*self.carried)
            .field("pending", &*self.pending)
            .finish_non_exhaustive()
    }
}

impl<C: Serialize, P> Serialize for AnchorSlot<C, P> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.carried.serialize(serializer)
    }
}

impl<'de, C: DeserializeOwned, P> Deserialize<'de> for AnchorSlot<C, P> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<C>::deserialize(deserializer).map(Self::with)
    }
}

impl<C, P> CellsSeal for AnchorSlot<C, P> {}

impl<C, P> Cells for AnchorSlot<C, P> {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        self.id = Some(AnchorId::of(v.row(), v.count()));
        self.carried.visit_cells(v);
        self.pending.visit_cells(v);
    }
}

/// The slots of a model's `#[continuous]` methods, one field per method (generated by `#[model]`; `()` for a
/// model without one).
#[doc(hidden)]
pub trait AnchorSlots: Default + fmt::Debug + Serialize + DeserializeOwned {
    /// Visits the cells of every slot, in method order.
    fn visit(&mut self, v: &mut CellVisitor<'_>);
}

impl AnchorSlots for () {
    fn visit(&mut self, _: &mut CellVisitor<'_>) {}
}

/// The accessor of `#[continuous]` method `method`: `form()`, the method's result evaluated now, continued at the
/// recorder's instant from the carried part `slot` stores (anchored afresh if the framework anchored nothing yet),
/// then with the load or restart queued in this instant applied. It stores nothing; a reader records the cells of
/// `slot` it read.
///
/// While the framework serves the method's memo ([`track::serve`]: green, and none of the cells the commit's
/// evaluation read written since) the result is the stored one ([`Anchorable::stored`]), which that evaluation
/// gives again, and the reader records the cells it read; a clock's or a counter's `form` isn't built, a latch's
/// is, but not continued.
#[doc(hidden)]
#[inline]
pub fn anchored<R: Anchorable>(
    slot: &AnchorSlot<R::Carried, R::Pending>,
    method: usize,
    form: impl FnOnce() -> R,
) -> Anchored<R> {
    if let Some(carried) = served(slot, method) {
        return R::stored(carried, form);
    }
    let (carried, pending) = (slot.carried.as_ref(), slot.pending.as_ref());
    Anchored(form().anchor(carried, pending, track::instant(), slot.id))
}

/// The stored carried part of method `method` while the framework serves its memo ([`anchored`]).
#[inline]
fn served<C, P>(slot: &AnchorSlot<C, P>, method: usize) -> Option<&C> {
    let carried = slot.carried.as_ref()?;
    track::serve(method, slot.row, &slot.read).then_some(carried)
}

/// The handle of a `#[continuous]` method for actions (`self.cnt_mut()`).
///
/// It queues a load on a counter ([`CounterMut`]) or a restart on a clock ([`ClockMut`]) at the action's instant.
/// The accessor applies it at once; the commit of the instant stores the result. Two loads in one instant apply in
/// the order of their actions: the later one wins.
pub struct AnchorMut<'a, P>(&'a mut State<Option<P>>);

/// The handle of a `#[continuous]` counter.
pub type CounterMut<'a> = AnchorMut<'a, Load>;

/// The handle of a `#[continuous]` clock.
pub type ClockMut<'a> = AnchorMut<'a, Restart>;

impl<P: fmt::Debug> fmt::Debug for AnchorMut<'_, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("AnchorMut").field(&*self.0).finish()
    }
}

impl AnchorMut<'_, Load> {
    /// Sets the counter's value to `value` (cut to its width) at the action's instant, as a write of the counter
    /// register does; the counter counts on from there. A load is no change of the counter's timelines at that
    /// instant.
    ///
    /// A counter of 10 ns edges that loads 1 when it reaches 5, at 50 ns, counts on from 1 and reaches 4 at 80 ns
    /// (`sim-machine`'s `tests/periph/continuous.rs` runs such models on a `Harness`):
    ///
    /// ```
    /// #[sim_regs_macro::model]
    /// pub mod reload {
    ///     use sim_periph::time::{Counter, TimelineExt};
    ///     use sim_periph::{Clock, Level, Polled, Timeline};
    ///
    ///     /// The description.
    ///     pub struct Reload {}
    ///
    ///     struct Model {
    ///         pub kernel_clock: Polled<Clock>,
    ///     }
    ///
    ///     impl Model {
    ///         #[continuous]
    ///         fn cnt(&self) -> Counter {
    ///             Counter::on(*self.kernel_clock).wrap(9)
    ///         }
    ///
    ///         #[on(self.cnt().reaches(5))]
    ///         fn reload(&mut self) {
    ///             self.cnt_mut().load(1);
    ///         }
    ///
    ///         /// High from count 4 on.
    ///         pub fn four(&self) -> impl Timeline<Value = Level> {
    ///             self.cnt().map(|n| Level::from(n >= 4))
    ///         }
    ///     }
    /// }
    /// # let _ = reload::Reload::default();
    /// ```
    pub fn load(self, value: u32) {
        **self.0 = Some(Load(value));
    }
}

impl AnchorMut<'_, Restart> {
    /// Restarts the clock's phase at the action's instant: the count is kept, and the next edge comes a full period
    /// later.
    ///
    /// A clock of 10 ns edges divided by 2 (edges at 20, 40, .. ns), restarted at 35 ns: its next edge is the
    /// source's second edge after the restart, 50 ns, so it has counted 2 edges at 50 ns instead of 40 ns. A trigger
    /// on a reach runs at its rise and at its fall, so the action restarts on the rise only (`sim-machine`'s
    /// `tests/periph/anchor_restart.rs` runs this model on a `Harness`):
    ///
    /// ```
    /// #[sim_regs_macro::model]
    /// pub mod rephase {
    ///     use sim_periph::time::{Change, Counter, TimelineExt};
    ///     use sim_periph::{Clock, Level, Polled, Timeline};
    ///
    ///     /// The description.
    ///     pub struct Rephase {}
    ///
    ///     struct Model {
    ///         pub kernel_clock: Polled<Clock>,
    ///     }
    ///
    ///     impl Model {
    ///         #[continuous]
    ///         fn ck(&self) -> Clock {
    ///             (*self.kernel_clock).divide(2)
    ///         }
    ///
    ///         /// Counts 5 ns steps: 7 at 35 ns.
    ///         #[continuous]
    ///         fn steps(&self) -> Counter {
    ///             Counter::on(Clock::root().divide(5_000))
    ///         }
    ///
    ///         #[on(self.steps().reaches(7))]
    ///         fn rephase(&mut self, change: &Change<bool>) {
    ///             if change.to() {
    ///                 self.ck_mut().restart();
    ///             }
    ///         }
    ///
    ///         /// High from the second edge of `ck` on.
    ///         pub fn second(&self) -> impl Timeline<Value = Level> {
    ///             self.ck().map(|n| Level::from(n >= 2))
    ///         }
    ///     }
    /// }
    /// # let _ = rephase::Rephase::default();
    /// ```
    pub fn restart(self) {
        **self.0 = Some(Restart);
    }
}

/// The handle of the method of `slot` (the generated `_mut()`).
#[doc(hidden)]
pub const fn anchor_mut<C, P>(slot: &mut AnchorSlot<C, P>) -> AnchorMut<'_, P> {
    AnchorMut(&mut slot.pending)
}

/// Restarts the method of `slot` (a reset of its model, `ModelDef::restart_anchors`): nothing anchored and
/// nothing queued, so its next read anchors it afresh at that read's instant. Written through the tracked path.
#[doc(hidden)]
pub fn restart_anchor<C, P>(slot: &mut AnchorSlot<C, P>) {
    *slot.carried = None;
    *slot.pending = None;
}

/// Which methods a commit of anchors continues, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Continued {
    /// Every red method, each evaluated as its memo: the commit at the instant's quiet point.
    All,
    /// Every red method, its carried part stored and its memo left red, so the commit at the quiet point evaluates
    /// it once more, from the stored part, as its memo: the commit of a delivery before its reactions, so a method
    /// that counts the input takes the step while the cells still select it, through a mux or a gate in its own
    /// form as through one in another method.
    Delivery,
}

/// The commit of an instant over a model's `#[continuous]` methods (`__private::Model::commit_anchors`): their
/// memos, the first one's id, the instant, and which methods it continues.
#[doc(hidden)]
#[derive(Debug)]
pub struct AnchorCommit<'a> {
    memos: Memos<'a, MethodAnswer>,
    first: usize,
    at: Instant,
    methods: Continued,
}

impl<'a> AnchorCommit<'a> {
    /// The commit at `at` of `methods` with `memos`, the memo of method `i` numbered `first + i`.
    pub(crate) const fn new(
        memos: Memos<'a, MethodAnswer>,
        first: usize,
        at: Instant,
        methods: Continued,
    ) -> Self {
        Self {
            memos,
            first,
            at,
            methods,
        }
    }

    const fn memo(&self, method: usize) -> MemoId {
        MemoId::new(self.first + method)
    }

    /// The carried part of the result of method `method` from `value`, if its memo is red (a cell it read changed,
    /// or an action queued on it), with the evaluation recorded as the memo; `None` while it is green. The stores
    /// that follow keep the memo green ([`crate::instance::Tracked::with_memos_kept`]): evaluated after them, the
    /// method reads the same cells and gives the same result, the carried part it gave. Of the commit of a
    /// delivery ([`Continued::Delivery`]): the carried part of a red method, evaluated outside its memo, which stays
    /// red.
    pub fn evaluate<R: Anchorable>(
        &mut self,
        method: usize,
        value: impl FnOnce() -> Anchored<R>,
    ) -> Option<R::Carried> {
        let id = self.memo(method);
        match self.methods {
            Continued::All => {
                (self.memos.is_red(id)).then(|| self.memos.recompute(id, value).carried(self.at))
            }
            Continued::Delivery => (self.memos.is_red(id)).then(|| value().carried(self.at)),
        }
    }

    /// Stores `carried`, the carried part of method `method`, in `slot` if it differs from the stored one, and
    /// empties the queue; in the commit at the quiet point the words its evaluation read go beside them, while its
    /// memo is green ([`anchored`]). Nothing for `None` (a green method).
    pub fn store<C: PartialEq, P>(
        &self,
        method: usize,
        slot: &mut AnchorSlot<C, P>,
        carried: Option<C>,
    ) {
        let Some(carried) = carried else {
            return;
        };
        if slot.carried.as_ref() != Some(&carried) {
            *slot.carried = Some(carried);
        }
        if slot.pending.is_some() {
            *slot.pending = None;
        }
        if self.methods == Continued::Delivery {
            return;
        }
        slot.row = self.memos.row();
        slot.read.clear();
        slot.read
            .extend_from_slice(self.memos.green_mask(self.memo(method)));
    }
}

/// The source of a latch whose type a `#[continuous]` method leaves unnamed (`Latch<impl LatchSource>`), in the
/// generated type of its slot: every latch carries the same part, whatever its source.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct Unnamed;

impl super::latch::sealed::Source for Unnamed {
    fn first_set_from(&self, _: Moment) -> Option<Moment> {
        None
    }
}

#[cfg(test)]
#[path = "anchors_tests.rs"]
mod tests;
