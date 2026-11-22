//! [`Tracked`]: a model with the tracking of its cells, the only holder of `&mut` to the model of an instance.
//!
//! Every change of the model runs in an operation of the instance ([`Tracked::with_operation`]), which is an
//! operation of the recorder ([`sim_types::track::enter`]) at the instant of its entry and closes when its closure
//! returns. The entry first sets the recorder's instant, the one source of the current instant for model code, and
//! the operation's place in the order of the instant ([`sim_types::track::at`], [`Tracked::place`]: the bus
//! accesses before the hardware actions, both before the hardware's changes; the framework's bookkeeping at the
//! place of the last of them, [`bookkeeping`]), and restores the ones before when the operation closes. Before the
//! model code runs, the instance installs its owner's watch of its row in the thread's mirror; one load when the
//! mirror holds it already. The first operation of the instance at an instant opens the instant
//! ([`Cells::__OPEN_INSTANT`]), after the operation's mark, so its writes are the operation's. A write of a
//! watched cell lists its word, and a write of an unwatched one lists nothing. At the operation's close the
//! instance takes the words listed after the operation's mark that belong to its row ([`Dirty`]); with nothing
//! listed, the take costs one load. The drain marks red the green memos that read a taken word, hands the route
//! entries that read one over to be flipped, and notes which of the framework's own cells were written
//! ([`Logged`]): the stream outputs that pushed and the covered ranges to decide.
//!
//! ```text
//!  with_operation(at) ──► place ──► set instant, place ──► install ──► enter ──► open (first at `at`)
//!      ──► f(&mut model, &mut Operation) ──► take ──► drain ──► leave ──► restore instant, place
//! ```
//!
//! The model never leaves its `Tracked`, so a placed cell is written or dropped only in an operation of its owner,
//! or with its owner dropped whole, outside every operation, where a drop lists nothing ([`track::replaced`]); and
//! two owners on one thread never see each other's words.
//!
//! The framework's own writes to a model's fields (an input's delivered value; a deferred writer's decided ranges)
//! run in an operation of the instance: `Deferral::reconcile` takes the open [`Operation`] as a parameter, and only
//! an operation hands one out. The operation also lends the instance's timer queue ([`Operation::timers`]), which
//! the tracking holds so that the open of an instant reaches it.

use std::num::NonZeroU32;
use std::ops::Range;

use serde::{Deserialize, Serialize};
use sim_types::track::{self, Mark, Row, RowPlace};
use sim_types::{BitSet, Instant};

use crate::request::{Formulas, MethodAnswer};
use crate::slot::PlaceMode;
use crate::time::{ACTIONS, HARDWARE};
use crate::timer::TimerQueue;
use crate::track::{
    CellId, CellTable, Cells, Dirty, EntryIndex, EntryReaders, EntrySink, Logged, MemoId,
    MemoTable, Memos,
};
use crate::{GreenFormula, GreenView, ReadMemos, SlotId};

/// A model and the tracking of its cells in slot `slot`.
#[derive(Debug)]
pub(crate) struct Tracked<M> {
    slot: SlotId,
    model: M,
    cells: CellTable,
    /// The memos of the instance: its outputs, its `#[continuous]` methods, its `#[on(timeline)]` triggers, and its
    /// read methods (instance.rs `MemoIds`). Only a read method's result is kept in the table; an output keeps its
    /// value in its buffer, a `#[continuous]` method its carried part in its anchor.
    memos: MemoTable<MethodAnswer>,
    /// Where the tests' own memos start (after the instance's).
    #[cfg(test)]
    test_memos: usize,
    /// The buffer of the last take (kept for its capacity).
    dirty: Dirty,
    /// The cache entries of the cells the drains counted as written since the instance last handed them over
    /// ([`Tracked::hand_flips`]): each operation of the instance hands them to its host or sink before it returns.
    flips: EntryReaders,
    /// The second buffer of [`Tracked::take_logged`] (sized at the first visit, kept for its capacity).
    spare: Logged,
    /// The instance's timer queue (empty until its owner sets it, [`Tracked::timers_mut`]), lent to the
    /// operations.
    timers: TimerQueue,
    /// The instant the instance last opened ([`Cells::__OPEN_INSTANT`]); `None` until its first operation, and
    /// again after its model was replaced.
    opened: Option<Instant>,
    /// The instance's place in the order of the instant it numbers ([`Tracked::place`]): snapshot state.
    places: Places,
    /// Whether the operations are the framework's bookkeeping ([`bookkeeping`], `PlaceMode::Kept`): they take the
    /// place of the last numbered operation and number nothing.
    keeping: PlaceMode,
    /// The formula slots of the read methods that return a counter (timelines.md "Read methods that return
    /// timelines"), sized at build and lent to the reads; derived state, emptied wherever every memo goes red.
    formulas: Box<Formulas>,
}

/// The proof of an open operation of an instance, which the framework's setters of framework fields take, and the
/// lender of the instance's timer queue.
///
/// Only a `Tracked` makes one, and only for the duration of the operation.
#[derive(Debug)]
pub struct Operation<'a> {
    timers: &'a mut TimerQueue,
}

impl Operation<'_> {
    /// The timer queue of the operation's instance.
    pub(crate) const fn timers(&mut self) -> &mut TimerQueue {
        self.timers
    }
}

/// Where an operation sits in the order of its instant (model.md "The order of actions in one instant"): a bus
/// access comes before every hardware action, and both before the hardware's changes of the instant (a timeline's
/// change there).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// A bus access that reaches the model: a register access, or a middleware step of another master's access.
    Access,
    /// Any other operation: a reaction, a trigger, a delivery, a core call, the framework's own work.
    Action,
}

impl<M: Cells> Tracked<M> {
    /// `model` in the slot of `row` with `memos` memos, all red, its cells placed in a row of the dirty buffer
    /// from word 1, sized by them ([`Tracked::move_to`] moves it): every cell counts as written.
    pub(crate) fn new(row: Row, mut model: M, memos: usize) -> Self {
        let mut cells = CellTable::new(row, &mut model);
        let mut table = MemoTable::new(memos);
        let mut flips = EntryReaders::default();
        table.own(track::fresh_tag());
        table.assign(&mut cells, &mut model, &mut flips);
        let spare = Logged::default();
        Self {
            slot: SlotId::from(row),
            model,
            cells,
            memos: table,
            #[cfg(test)]
            test_memos: memos,
            dirty: Dirty::new(),
            flips,
            spare,
            timers: TimerQueue::default(),
            opened: None,
            places: Places::default(),
            keeping: PlaceMode::Numbered,
            formulas: Box::default(),
        }
    }

    /// The instance with `count` formula slots, all empty: the only allocation of them.
    pub(crate) fn with_formulas(mut self, count: usize) -> Self {
        self.formulas = vec![None; count].into_boxed_slice();
        self
    }

    /// The instance whose memos `continuous` are those of the model's `#[continuous]` methods, in method order
    /// ([`MemoTable::serving`]).
    pub(crate) fn with_continuous(mut self, continuous: Range<usize>) -> Self {
        self.memos.set_continuous(continuous);
        self
    }

    /// The instance whose memos `read_methods` are those of the model's read methods
    /// ([`MemoTable::set_read_methods`]).
    pub(crate) fn with_read_methods(mut self, read_methods: Range<usize>) -> Self {
        self.memos.set_read_methods(read_methods);
        self
    }

    /// Moves the instance's row to word `offset` of the dirty buffer of owner `owner` (its layout, at build): every
    /// cell gets its place there and counts as written, and every memo goes red. The row.
    pub(crate) fn move_to(&mut self, offset: NonZeroU32, owner: u64) -> RowPlace {
        self.memos.own(owner);
        let place = self.cells.move_to(offset);
        self.formulas.fill(None);
        (self.memos).written_all(&mut self.cells, &mut self.flips);
        (self.memos).assign(&mut self.cells, &mut self.model, &mut self.flips);
        place
    }

    /// Runs `f` on the model and the instance's memos in an operation of the instance at `at`, then takes and
    /// drains its row: `f` evaluates memos in frames of the operation.
    #[inline]
    pub(crate) fn with_memos<R>(
        &mut self,
        at: Instant,
        f: impl FnOnce(&mut M, &mut Operation<'_>, &mut Memos<'_, MethodAnswer>) -> R,
    ) -> R {
        self.entered(at, Phase::Action, |s| {
            let mut memos = s.memos.with(&s.cells, at);
            let mut operation = Operation {
                timers: &mut s.timers,
            };
            f(&mut s.model, &mut operation, &mut memos)
        })
    }

    /// [`Tracked::with_memos`] for an `f` that records memos of `kept` and then writes only cells whose new values
    /// those memos give again when evaluated after the writes (the anchors' commit: a method's carried part, from
    /// its own evaluation): the memos of `kept` that `f` turned green stay green through its writes. The writes
    /// turn every other reader red as usual.
    pub(crate) fn with_memos_kept<R>(
        &mut self,
        at: Instant,
        kept: Range<usize>,
        f: impl FnOnce(&mut M, &mut Memos<'_, MethodAnswer>) -> R,
    ) -> R {
        let result = self.entered(at, Phase::Action, |s| {
            s.memos.hold(kept.clone(), at);
            f(&mut s.model, &mut s.memos.with(&s.cells, at))
        });
        self.memos.keep_recorded(kept);
        result
    }

    /// The result of memo `id` from `compute` if the memo is red at `at`, computed in an operation of the instance
    /// at `at` (the caller keeps it); `None` while it is green. The tests' evaluation of a memo.
    #[cfg(test)]
    pub(crate) fn recompute<T>(
        &mut self,
        at: Instant,
        id: MemoId,
        compute: impl FnOnce(&M) -> T,
    ) -> Option<T> {
        if !self.memos.is_red(id, at) {
            return None;
        }
        Some(self.entered(at, Phase::Action, |s| {
            let model = &s.model;
            s.memos.recompute(id, &s.cells, || compute(model))
        }))
    }

    /// Applies the writes handed over since the last collect to the memos (the collect's one hand-over).
    pub(crate) fn settle(&mut self) {
        self.memos.settle();
    }

    /// [`MemoTable::tick`]: an evaluation round that needs no operation (a collect after a handler).
    pub(crate) const fn tick(&mut self) {
        self.memos.tick();
    }

    /// Whether the instance's memo `id` is red at `now`.
    #[cfg(test)]
    pub(crate) fn memo_red(&self, id: MemoId, now: Instant) -> bool {
        self.memos.is_red(id, now)
    }

    /// The operations the instance numbered in its last instant ([`Tracked::place`]), for the tests.
    #[cfg(test)]
    pub(crate) const fn operations(&self) -> u32 {
        self.places.ran
    }

    /// Whether one of the instance's memos `ids` is red at `now` ([`MemoTable::any_red_in`]).
    #[inline]
    pub(crate) fn any_red_in(&self, ids: Range<usize>, now: Instant) -> bool {
        self.memos.any_red_in(ids, now)
    }

    /// Whether one of the instance's memos in `of` (none in a word before `from`) is red at `now`
    /// ([`MemoTable::any_red_of`]).
    #[inline]
    pub(crate) fn any_red_of(&self, of: &BitSet, from: usize, now: Instant) -> bool {
        self.memos.any_red_of(of, from, now)
    }

    /// Whether every memo of the instance in `of` is green without an expiry ([`MemoTable::all_green`]).
    #[inline]
    pub(crate) fn all_green(&self, of: &BitSet) -> bool {
        self.memos.all_green(of)
    }

    /// A read of the model at `at` with its read methods' memos (the read method of storage index `i` is memo
    /// `base + i`), without an operation: a `&self` read method writes nothing ([`ReadMemos`]). It only sets the
    /// recorder's instant.
    #[inline]
    pub(crate) fn read_pure<R>(
        &mut self,
        at: Instant,
        base: usize,
        f: impl FnOnce(&M, &mut ReadMemos<'_>) -> R,
    ) -> R {
        track::at(at, track::order(), || {
            let memos = self.memos.with(&self.cells, at);
            f(
                &self.model,
                &mut ReadMemos::of(memos, base, &mut self.formulas),
            )
        })
    }

    /// A read of the model with its read methods' memos in an operation of the instance at `at` (as
    /// [`Tracked::read_pure`]), then takes and drains its row.
    #[inline]
    pub(crate) fn read<R>(
        &mut self,
        at: Instant,
        base: usize,
        f: impl FnOnce(&mut M, &mut ReadMemos<'_>) -> R,
    ) -> R {
        self.entered(at, Phase::Access, |s| {
            let memos = s.memos.with(&s.cells, at);
            f(
                &mut s.model,
                &mut ReadMemos::of(memos, base, &mut s.formulas),
            )
        })
    }

    /// The row of the instance's cells.
    pub(crate) const fn row(&self) -> Row {
        self.cells.row()
    }

    /// The index in the instance's row of the cell at `place`, if the row holds it.
    pub(crate) const fn cell_index(&self, place: sim_types::track::Place) -> Option<u32> {
        self.cells.place().index_of(place)
    }

    /// Memo `id`, if any, records every evaluation ([`MemoTable::record_always`]): the words of the cells its last
    /// recorded evaluation read.
    pub(crate) fn watched_mask(&mut self, id: Option<MemoId>) -> Option<&[(u32, u64)]> {
        watched_mask(&mut self.memos, id)
    }

    /// The words of the cells memo `id`'s last recorded evaluation read.
    pub(crate) fn memo_mask(&self, id: MemoId) -> &[(u32, u64)] {
        self.memos.mask(id)
    }

    /// The slot of the instance, the slot of its operations.
    pub(crate) const fn slot(&self) -> SlotId {
        self.slot
    }

    /// The model.
    pub(crate) const fn model(&self) -> &M {
        &self.model
    }

    /// The instance's timer queue, read outside an operation.
    pub(crate) const fn timers(&self) -> &TimerQueue {
        &self.timers
    }

    /// The instance's timer queue, for the framework's work on it outside an operation.
    pub(crate) const fn timers_mut(&mut self) -> &mut TimerQueue {
        &mut self.timers
    }

    /// Runs `f` on the model in an operation of the instance at `at`, then takes and drains its row.
    #[inline]
    pub(crate) fn with_operation<R>(
        &mut self,
        at: Instant,
        f: impl FnOnce(&mut M, &mut Operation<'_>) -> R,
    ) -> R {
        self.with_operation_in(Phase::Action, at, f)
    }

    /// [`Tracked::with_operation`] in `phase` (a middleware step: [`Phase::Access`]).
    #[inline]
    pub(crate) fn with_operation_in<R>(
        &mut self,
        phase: Phase,
        at: Instant,
        f: impl FnOnce(&mut M, &mut Operation<'_>) -> R,
    ) -> R {
        self.entered(at, phase, |s| {
            let mut operation = Operation {
                timers: &mut s.timers,
            };
            f(&mut s.model, &mut operation)
        })
    }

    /// Runs `f` on the model in a register access of the bus at `at` (an operation of the instance before every
    /// hardware action of the instant, [`Phase::Access`]), then takes and drains its row.
    #[inline]
    pub(crate) fn with_access<R>(&mut self, at: Instant, f: impl FnOnce(&mut M) -> R) -> R {
        self.entered(at, Phase::Access, |s| f(&mut s.model))
    }

    /// Runs `f` on the model in an operation of the instance at `at` that doesn't open the instant (the light
    /// catch-up, invariant `light-catch-up`: it writes no framework cell and changes no queue), then takes and
    /// drains its row.
    pub(crate) fn with_quiet_operation<R>(
        &mut self,
        at: Instant,
        f: impl FnOnce(&mut M) -> R,
    ) -> R {
        self.entered_quiet(at, Phase::Action, |s| f(&mut s.model))
    }

    /// The model's cells were restored in place (a register block replaced by its restored copy): every cell takes
    /// its place again and counts as written, and every memo goes red; its first operation opens its instant.
    pub(crate) fn replaced_in_place(&mut self) {
        self.formulas.fill(None);
        (self.memos).written_all(&mut self.cells, &mut self.flips);
        (self.memos).assign(&mut self.cells, &mut self.model, &mut self.flips);
        self.opened = None;
    }

    /// The local id of the first cell of storage word `index` of the register block whose registered image is
    /// `image`, and the word's entry in its block's table.
    pub(crate) fn word_cells(
        &self,
        image: &std::sync::Arc<[sim_types::image::ImagePage]>,
        index: usize,
    ) -> Option<(u32, &'static crate::regs::WordFields)> {
        self.cells.images().word_cells(image, index)
    }

    /// The registered images of the model's register blocks, in visit order.
    pub(crate) fn images(&self) -> &[std::sync::Arc<[sim_types::image::ImagePage]>] {
        self.cells.images().entries()
    }

    /// The number of the register image's entries that read a cell of the instance.
    pub(crate) fn image_entries(&self) -> usize {
        self.cells.image_entries()
    }

    /// The framework's cells written since the last [`Tracked::give_logged`] (or the build), taken: until they
    /// are given back, a write counts afresh.
    pub(crate) fn take_logged(&mut self) -> Logged {
        let spare = std::mem::take(&mut self.spare);
        std::mem::replace(self.cells.logged_mut(), spare)
    }

    /// Gives back the framework's cells `logged` taken, and forgets the writes since the take: the framework's
    /// own writes while it acted on them.
    pub(crate) fn give_logged(&mut self, mut logged: Logged) {
        logged.clear();
        self.cells.logged_mut().clear();
        self.spare = logged;
    }

    /// Forgets the framework's cells written so far: the framework acted on all of them (a restore's relink).
    pub(crate) fn forget_logged(&mut self) {
        self.cells.logged_mut().clear();
    }

    /// The stream outputs that pushed since the last call, taken into `out` (the model's stream ports); whether one did
    /// ([`Logged::take_pushed`]).
    pub(crate) fn take_pushed(&mut self, out: &mut BitSet) -> bool {
        self.cells.logged_mut().take_pushed(out)
    }

    /// Hands the cache entries of the cells written since the last call to `sink`, which flips them; none: nothing.
    pub(crate) fn hand_flips(&mut self, sink: &mut (impl EntrySink + ?Sized)) {
        if self.memos.any_lost() {
            self.memos.hand_lost(&mut self.flips);
        }
        if !self.flips.is_empty() {
            sink.flip(&self.flips);
            self.flips.clear();
        }
    }

    /// Whether a store kind of the register image ended since the last [`Tracked::hand_flips`] (a memo turned green
    /// on its word, or direct): the flips wait for a hand-over.
    #[inline]
    pub(crate) fn lost_stores(&self) -> bool {
        self.memos.any_lost()
    }

    /// Forgets cache entry `entry` as a reader of the instance's cells.
    pub(crate) fn forget_entry(&mut self, entry: EntryIndex) {
        self.cells.forget_entry(entry);
    }

    /// The number of cache entries that read a cell of the instance.
    pub(crate) fn listed_entries(&self) -> usize {
        self.cells.listed_entries()
    }

    /// Lists cache entry `entry` as a reader of the instance's cell `cell` (a walk read it); listing it twice
    /// changes nothing. A store kind of the register image on the cell's word ends ([`Tracked::store_ok`]).
    pub(crate) fn register_entry(&mut self, cell: CellId, entry: EntryIndex) {
        let memos = &self.memos;
        let grew = (self.cells).register_entry(cell, entry, |w| memos.read_word(w));
        if let Some((w, bits)) = grew.filter(|&(_, bits)| bits != 0) {
            self.memos.watch_more(&self.cells, w, bits);
        }
        let local = cell.local();
        self.memos.inline_read(local / 64, 1 << (local % 64));
    }

    /// Whether the register image may serve the stores of a word inline, for image entry `entry`, which sets the
    /// store kind: `(cell, fields)` are the local id of the word's first cell and the cells of the fields the
    /// store's writable bits cover, in the word's run from it ([`crate::regs::RegValue`]). No one reads these
    /// field cells (no framework cell, cache entry, or green memo, exactly; a reader of another field of the word
    /// does not count) and no memo of the instance is direct (it reads every cell). Then the entry is listed on each
    /// of the field cells, and a reader that comes to one later, or a memo that turns direct, hands it over to be
    /// flipped ([`Tracked::hand_flips`]). An inline store lists nothing, as the call does to such cells.
    pub(crate) fn store_ok(&mut self, (cell, fields): (u32, u32), entry: u32) -> bool {
        let (w, bits) = (cell / 64, u64::from(fields) << (cell % 64));
        let read = self.cells.read_by_entry(w, bits) || self.memos.green_reads(w, bits);
        if read || self.memos.any_direct() {
            return false;
        }
        let mut rest = bits;
        while rest != 0 {
            self.memos
                .inline_store(w * 64 + rest.trailing_zeros(), entry);
            rest &= rest - 1;
        }
        true
    }

    /// The view of read method memo `id` at `now` for cache entry `entry` (the register image serves the memo's
    /// green result): while the memo is green and settled, `entry` is listed as a reader of every cell it read, so
    /// a change of one flips the entry.
    ///
    /// The memos `lazy`, the drives of the model's lazy pins (ports.md "Guarantees"), which a register read resolves,
    /// are read for the view as well: it waits while one is red or direct, `entry` is listed as a reader of their
    /// cells too, and the view expires with the earliest of them, so the read that comes after a drive's change
    /// resolves the pin.
    pub(crate) fn view_green(
        &mut self,
        view: (MemoId, &[MemoId]),
        entry: EntryIndex,
        now: Instant,
    ) -> GreenView {
        green_view((&self.memos, &mut self.cells), view, entry, now)
    }

    /// The formula of read method memo `id`, whose formula its slot `slot` keeps, at `now` for cache entry `entry`
    /// (the register image computes the register from its record, placed in its field for a placed formula): while
    /// the memo is green and settled and the counter has a record from `now` on
    /// ([`Anchored::formula`](crate::time::Anchored)), `entry` is listed as a reader of every cell the memo read, as
    /// for a view.
    pub(crate) fn formula_green(
        &mut self,
        (id, slot): (MemoId, usize),
        entry: EntryIndex,
        now: Instant,
    ) -> GreenFormula {
        if self.memos.is_read_method(id) && self.memos.is_direct(id) {
            return GreenFormula::Direct;
        }
        let formula = self.formulas.get(slot).copied().flatten();
        let ready = formula.filter(|_| self.memos.settled(id, now));
        let Some(record) = ready.and_then(|formula| formula.formula(now)) else {
            return GreenFormula::NotYet;
        };
        list_reader(&mut self.cells, self.memos.mask(id), entry);
        GreenFormula::Formula(record)
    }

    /// The framework's cells written since they were last taken or given back.
    pub(crate) const fn logged(&self) -> &Logged {
        self.cells.logged()
    }

    /// Runs `body` in an operation of the instance at `at` ([`Tracked::entered_quiet`]), after, the first time at
    /// `at`, the open of the instant, for a model that has one (for any other, the test of the constant
    /// [`Cells::__OPEN_INSTANT`] compiles to nothing).
    #[inline]
    fn entered<R>(&mut self, at: Instant, phase: Phase, body: impl FnOnce(&mut Self) -> R) -> R {
        self.entered_quiet(at, phase, |s| {
            if let Some(open) = M::__OPEN_INSTANT
                && s.opened != Some(at)
            {
                s.open(open, at);
            }
            body(s)
        })
    }

    /// The open of instant `at` ([`Cells::__OPEN_INSTANT`]), serving the green `#[continuous]` methods: out of
    /// line, as it runs once per instant and the entry runs per operation.
    #[inline(never)]
    fn open(&mut self, open: fn(&mut M, Instant, &mut Operation<'_>), at: Instant) {
        self.opened = Some(at);
        self.memos.settle_served();
        let mut operation = Operation {
            timers: &mut self.timers,
        };
        let model = &mut self.model;
        self.memos.serving(|| open(model, at, &mut operation));
    }

    /// Runs `body` in an operation of the instance at `at` without the open of the instant: the recorder's instant
    /// and the operation's place in its order ([`Tracked::place`], [`track::at`]), the watch, and the recorder's
    /// operation ([`track::enter`]); then closes it ([`Tracked::close`]).
    #[inline]
    fn entered_quiet<R>(
        &mut self,
        at: Instant,
        phase: Phase,
        body: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let order = self.place(at, phase);
        track::at(at, order, || {
            self.memos.install(&self.cells);
            let mark = track::enter();
            let result = body(self);
            self.close(mark);
            result
        })
    }

    /// The place of a new operation of `phase` at `at` in the order of the instant: the instance numbers its
    /// operations in each instant in the order they run, the bus accesses before the hardware actions
    /// ([`ACTIONS`]), and both before the hardware's changes ([`HARDWARE`]). The framework's bookkeeping numbers
    /// nothing and changes no place: it runs at the place of the last numbered operation of its instant (0 before
    /// the first), so however often a split of the run adds it, the places and their snapshot stay as they are.
    fn place(&mut self, at: Instant, phase: Phase) -> u32 {
        let current = self.places.at == Some(at);
        if self.keeping == PlaceMode::Kept {
            return if current { self.places.last } else { 0 };
        }
        let before = if current { self.places.ran } else { 0 };
        let ran = before.saturating_add(1);
        let last = match phase {
            Phase::Access => ran.min(ACTIONS - 1),
            Phase::Action => ACTIONS.saturating_add(ran).min(HARDWARE - 1),
        };
        self.places = Places {
            at: Some(at),
            ran,
            last,
        };
        last
    }

    /// Starts the framework's bookkeeping of the instance (`PlaceMode::Kept`: its operations then number nothing,
    /// [`Tracked::place`]) or ends it (`PlaceMode::Numbered`). The mode before.
    pub(crate) const fn keep_places(&mut self, mode: PlaceMode) -> PlaceMode {
        let outer = self.keeping;
        self.keeping = mode;
        outer
    }

    /// The instance's place in the order of its instant, for its snapshot.
    pub(crate) const fn places(&self) -> Places {
        self.places
    }

    /// A restore: the instance takes the place of its snapshot, so its operations after the restore continue the
    /// order of the instant where the run that took the snapshot left it, whatever the instance ran before.
    pub(crate) const fn resume_places(&mut self, places: Places) {
        self.places = places;
    }

    /// Closes the operation of `mark`: takes the slot's row from its mark and drains it (no word listed after the
    /// mark costs one load), and closes the recorder's operation.
    #[inline]
    fn close(&mut self, mark: Mark) {
        if track::listed_since(&mark) {
            self.drain_row(&mark);
        }
        track::leave(mark);
    }

    fn drain_row(&mut self, mark: &Mark) {
        self.memos.take(&self.cells, mark, &mut self.dirty);
        (self.memos).drain(
            &mut self.cells,
            &self.dirty,
            &mut self.model,
            &mut self.flips,
        );
    }
}

/// An instance's place in the order of an instant ([`Tracked::place`]): the instant it numbers, how many operations
/// it numbered in it so far, and the place of the last of them (0 before the first), the place of the bookkeeping.
/// It's snapshot state, so a restored run continues the order of the instant of its snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Places {
    at: Option<Instant>,
    ran: u32,
    last: u32,
}

/// [`Tracked::view_green`] on the instance's memos and cells, one function for every model type.
fn green_view(
    (memos, cells): (&MemoTable<MethodAnswer>, &mut CellTable),
    (id, lazy): (MemoId, &[MemoId]),
    entry: EntryIndex,
    now: Instant,
) -> GreenView {
    if memos.is_read_method(id) && memos.is_direct(id) {
        return GreenView::Direct;
    }
    let Some((&Some(Ok(value)), mut expiry)) = memos.green_result(id, now) else {
        return GreenView::NotYet;
    };
    for &drive in lazy {
        if memos.is_red(drive, now) {
            return GreenView::NotYet;
        }
        expiry = expiry.into_iter().chain(memos.expiry(drive)).min();
    }
    list_reader(cells, memos.mask(id), entry);
    for &drive in lazy {
        list_reader(cells, memos.mask(drive), entry);
    }
    GreenView::View { value, expiry }
}

/// [`Tracked::watched_mask`] on the instance's memos, one function for every model type.
fn watched_mask(memos: &mut MemoTable<MethodAnswer>, id: Option<MemoId>) -> Option<&[(u32, u64)]> {
    let id = id?;
    memos.record_always(id);
    Some(memos.mask(id))
}

/// Lists cache entry `entry` as a reader of every cell of the memo mask `mask`, as (word, bits) pairs, and watches
/// them.
fn list_reader(cells: &mut CellTable, mask: &[(u32, u64)], entry: EntryIndex) {
    for &(w, bits) in mask {
        cells.register_watched(w, bits, entry);
    }
}

/// Runs `f` on `owner` as the framework's bookkeeping of its instance, the one `tracked` gives: the run hook of a
/// core, a core call, the commit of clocks, the end of an instant, and a restore. Their operations take the place
/// of the last numbered operation of their instant and number nothing (timelines.md "Concepts", `Stamp`: the bus
/// accesses first, then the hardware actions), because how often they run at an instant depends on how the run is
/// split; nested bookkeeping ends with the outermost.
pub(crate) fn bookkeeping<O, M: Cells, R>(
    owner: &mut O,
    tracked: fn(&mut O) -> &mut Tracked<M>,
    f: impl FnOnce(&mut O) -> R,
) -> R {
    let outer = tracked(owner).keep_places(PlaceMode::Kept);
    let result = f(owner);
    tracked(owner).keep_places(outer);
    result
}

/// Runs `f` with the proof of an operation but no operation of the recorder: the unit tests of a framework field's
/// setter on a field outside any instance, whose cells have no place, so their writes reach no row.
#[cfg(test)]
pub(crate) fn in_operation<R>(f: impl FnOnce(&mut Operation<'_>) -> R) -> R {
    f(&mut Operation {
        timers: &mut TimerQueue::default(),
    })
}

#[cfg(test)]
impl<M: Cells> Tracked<M> {
    /// `count` more memos after the instance's, all red, for the tests' own memos (numbered from 0).
    pub(crate) fn test_memos(&mut self, count: usize) {
        self.test_memos = self.memos.len();
        self.memos.grow(count);
    }

    /// The tests' memo `id`.
    pub(crate) const fn test_memo(&self, id: usize) -> MemoId {
        MemoId::new(self.test_memos + id)
    }

    /// The result of the tests' memo `id` at `at`, computed by `compute` in an operation of the instance when it
    /// is red.
    pub(crate) fn evaluate(
        &mut self,
        at: Instant,
        id: usize,
        compute: impl FnOnce(&M) -> u32,
    ) -> u32 {
        let id = self.test_memo(id);
        let value = self.entered(at, Phase::Action, |s| {
            let model = &s.model;
            *(s.memos)
                .evaluate(id, (&s.cells, at), || Some(Ok(compute(model))))
                .1
        });
        value.map_or(0, |v| v.unwrap_or(0))
    }

    /// Whether the tests' memo `id` is red at `at`.
    pub(crate) fn is_red(&self, at: Instant, id: usize) -> bool {
        self.memos.is_red(self.test_memo(id), at)
    }

    /// The instant the instance last opened (the tests of the open).
    pub(crate) const fn opened(&self) -> Option<Instant> {
        self.opened
    }

    /// The tables of the instance, for the tests of the cost: the cells, the memos, and the last take.
    pub(crate) const fn tables(&self) -> (&CellTable, &MemoTable<MethodAnswer>, &Dirty) {
        (&self.cells, &self.memos, &self.dirty)
    }

    /// Marks every memo red ([`MemoTable::all_red`]), for the tests of a watch that drops.
    pub(crate) fn memos_all_red(&mut self) {
        self.memos.all_red();
    }

    /// The model, for the tests that write it outside every operation.
    pub(crate) const fn model_mut(&mut self) -> &mut M {
        &mut self.model
    }
}

#[cfg(test)]
#[path = "tracked_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "entry_tests.rs"]
mod entry_tests;

#[cfg(test)]
#[path = "store_tests.rs"]
mod store_tests;
