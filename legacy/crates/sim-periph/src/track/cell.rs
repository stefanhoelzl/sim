//! Cells: [`State<T>`], the ids and places the framework gives them ([`CellId`], [`CellRef`], [`Place`]), and the
//! visit that gives them ([`Cells`], [`CellVisitor`]).

use std::fmt;
use std::ops::{Deref, DerefMut};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sim_types::Instant;
use sim_types::image::RegisterImage;
use sim_types::track::{self, Place, Row, RowPlace, Span, Words};

use crate::SlotId;
use crate::instance::Operation;
use crate::regs::WordFields;
use crate::regs::image::{Images, WordCells};

/// The id of a cell in the cell table of its slot: the cell's index there ([`CellId::local`]).
///
/// A cell stores no id: the visit of its model ([`Cells`]) numbers the cells in declaration order, and the id names
/// the cell by that number. The ids the visit notes for the framework's own cells also carry the slot's row in the
/// bits above the index; the cell of a route walk's read set ([`CellRef::cell`]) carries the index only, as its
/// slot is beside it. A read the framework can't map to a cell of the table (a cell without a place, or a cell of
/// another row) is [`CellId::NONE`].
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct CellId(u32);

impl Default for CellId {
    fn default() -> Self {
        Self::NONE
    }
}

impl CellId {
    /// No cell of the table: a read of a cell without a place, or of another row. A memo that read it is
    /// unmemoizable, and a cache entry lists no reader for it.
    pub const NONE: Self = Self(u32::MAX);

    /// The id of cell `index`, without a row, for the tests.
    #[cfg(test)]
    pub(crate) const fn new(index: u32) -> Self {
        Self(index)
    }

    /// The id of cell `index` of the table of `row`, with the row in the bits above the index.
    pub(crate) const fn of(row: Row, index: u32) -> Self {
        Self(track::cell_id(row, index))
    }

    /// The cell's index in its slot's table, without the row's bits.
    #[must_use]
    pub const fn local(self) -> u32 {
        track::index_of(self.0)
    }

    /// The raw id: the index, with the row's bits where it has them (the framework's cells); [`CellId::NONE`] is
    /// `u32::MAX`.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// A cell of any slot: the slot whose table holds it, and the cell's index there (a route walk's read set).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CellRef {
    /// The slot of the cell's table ([`SlotId::MACHINE`] for the machine's own cells).
    pub slot: SlotId,
    /// The cell's index in that table, without the row's bits ([`CellId::NONE`]: no cell of the table).
    pub cell: CellId,
}

impl CellRef {
    /// The machine's own cell `index`: a walk's read of it ([`track::read_in`] of [`track::Table::Machine`]) names
    /// it by that index.
    #[must_use]
    pub const fn machine(index: u32) -> Self {
        Self {
            slot: SlotId::MACHINE,
            cell: CellId(index),
        }
    }

    /// The model's cell that a walk's read names by its place `place` in the table of slot `slot`, with `row` the
    /// slot's row as the machine laid it out: its index in the slot's table, or [`CellId::NONE`] for a cell outside
    /// the row (a cell without a place, or of another slot).
    #[must_use]
    pub const fn placed(slot: Row, place: u32, row: RowPlace) -> Self {
        let cell = match row.local(place) {
            Some(index) => CellId(index),
            None => CellId::NONE,
        };
        Self {
            slot: SlotId::new(slot.index()),
            cell,
        }
    }
}

/// A cell of a model: a value whose reads and writes the framework records.
///
/// `Deref` records a read and `DerefMut` a write ([`sim_types::track`]), at the cell's place. Dropping a cell in an
/// operation of its owner records a replacement, so an assignment of a whole cell (`self.x = State::new(v)`) is
/// tracked as well; outside every operation (a model's drop) a drop records nothing. A cell has no `Clone`,
/// `Copy`, or `Default`, so no copy of it escapes the tracking. It serializes as its value.
///
/// ```
/// use sim_periph::State;
///
/// let mut count = State::new(1_u32);
/// *count += 1;
/// assert_eq!(*count, 2);
/// ```
pub struct State<T> {
    value: T,
    place: Place,
}

impl<T> State<T> {
    /// A cell holding `value`, with no place until the framework visits it.
    pub const fn new(value: T) -> Self {
        Self {
            value,
            place: Place::NONE,
        }
    }

    /// The place the framework gave the cell, for the tests of the visit.
    #[cfg(test)]
    pub(crate) const fn place(&self) -> Place {
        self.place
    }

    /// The cell's place, for a framework field to visit its cell with its role.
    pub(crate) const fn place_mut(&mut self) -> &mut Place {
        &mut self.place
    }
}

impl<T> Deref for State<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        track::read_with(|| self.place);
        &self.value
    }
}

impl<T> DerefMut for State<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        track::write(self.place);
        &mut self.value
    }
}

impl<T> Drop for State<T> {
    fn drop(&mut self) {
        track::replaced(self.place);
    }
}

impl<T: fmt::Debug> fmt::Debug for State<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.value.fmt(f)
    }
}

impl<T: Serialize> Serialize for State<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for State<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::new)
    }
}

/// A value that holds cells: the framework visits them in declaration order to give each its place.
///
/// The cell types of `sim-periph` (a `State<T>`, a `Stamp`, an anchor slot), the register storage, and the placed
/// model implement it. A cell inside the value of a cell (in a `State<Vec<State<T>>>`, or in a variant of a
/// `State<Enum>`) has no place. Model code can name the method but can't call it: only `sim-periph` makes a
/// [`CellVisitor`].
///
/// The trait is sealed: only the code `#[model]` generates and `sim-periph` implement it, so no hand-written visit
/// leaves model state unseen. A deferred writer's `Deferral` is no `Cells` type, though it holds a cell: only the
/// model's own visit reaches it ([`crate::model::ModelCellVisitor::deferral`]), as the framework acts on the writes
/// of that cell.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `Cells` type",
    label = "a field of plain data, or a framework field outside the model",
    note = "model state is a `State<T>` cell, a `Stamp`, or the register block; a framework field (`Deferral`) is \
            a field of the model itself"
)]
pub trait Cells: CellsSeal {
    /// Visits every cell of `self` in declaration order.
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>);

    /// The open of an instant for the instance of a model, if the model has one: the framework calls it in the
    /// first operation of the instance at instant `at`, before the operation's own work, with the operation, which
    /// lends the instance's timer queue. It reads the model as it was before the instant and decides the entries of
    /// its triggers on timelines due at it; it writes no cell. `None` by default: a constant, so an operation of a
    /// model without an open costs no test of the instant.
    #[doc(hidden)]
    const __OPEN_INSTANT: Option<fn(&mut Self, Instant, &mut Operation<'_>)> = None;
}

/// The seal of [`Cells`]: the code `#[model]` generates and `sim-periph` implement it beside each `impl Cells`;
/// other code doesn't.
#[diagnostic::on_unimplemented(
    message = "`{Self}` implements `Cells` by hand",
    label = "a hand-written `impl Cells`",
    note = "model state of another type is a `State<T>` cell"
)]
pub trait CellsSeal {}

/// A model of one deferral, for the tests of its cell.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Alone(pub(crate) crate::Deferral);

#[cfg(test)]
impl CellsSeal for Alone {}

#[cfg(test)]
impl Cells for Alone {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        self.0.visit(v);
    }
}

impl<T> CellsSeal for State<T> {}

impl<T> Cells for State<T> {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        v.cell(&mut self.place);
    }
}

/// The visit of [`Cells::visit_cells`]: gives the visited cells consecutive indices and their places in a row of
/// the dirty buffer, and lists the cells whose place changed, as (word, bits) of their local ids.
///
/// It has no public constructor, so only the framework visits.
#[derive(Debug)]
pub struct CellVisitor<'a> {
    next: u32,
    row: Row,
    place: RowPlace,
    changed: &'a mut Words,
    framework: &'a mut FrameworkCells,
    images: Images<'a>,
}

impl<'a> CellVisitor<'a> {
    /// A visit from index 0 that places the cells in `place`, lists the cells whose place changed in `changed`,
    /// notes the framework's cells in `framework` (emptied first), as cells of the table of `row`, and visits the
    /// register blocks' images with `images`.
    pub(crate) fn new(
        (row, place): (Row, RowPlace),
        changed: &'a mut Words,
        framework: &'a mut FrameworkCells,
        images: Images<'a>,
    ) -> Self {
        framework.clear();
        Self {
            next: 0,
            row,
            place,
            changed,
            framework,
            images,
        }
    }

    /// The row whose table the visited cells are cells of.
    pub(crate) const fn row(&self) -> Row {
        self.row
    }

    /// Visits the image of the next register block in visit order (the instance's image registry), whose
    /// cells are the next ones the visit places, each word's as `cells` gives them.
    pub(crate) fn image<const P: usize>(&mut self, image: &RegisterImage<P>, cells: WordCells) {
        self.images.image(image, (self.next, cells));
    }

    /// The number of cells visited.
    pub(crate) const fn count(&self) -> u32 {
        self.next
    }

    /// The id of the next cell.
    pub(crate) const fn next_id(&self) -> CellId {
        CellId::of(self.row, self.next)
    }

    pub(crate) fn cell(&mut self, place: &mut Place) {
        let assigned = self.place.place(self.next);
        if *place != assigned {
            *place = assigned;
            self.mark(self.next / 64, 1 << (self.next % 64));
        }
        self.next += 1;
    }

    /// The cell of a deferred writer's covered ranges: a framework cell, whose write the owner decides after a
    /// handler.
    pub(crate) fn deferral(&mut self, place: &mut Place) {
        self.framework.deferral = self.next_id();
        self.cell(place);
    }

    /// Names the cell at `place` as the cell of the next stream port of the model's port table: the `n`-th call
    /// names port `n`. It is a framework cell, whose write is a push of that port
    /// ([`crate::track::Logged::take_pushed`]). A place outside the visit's row (any place in an unplacing visit, a
    /// cell beyond the row) names no cell, and the port's pushes reach no row.
    pub(crate) fn stream_port(&mut self, place: Place) {
        let cell = self.place.index_of(place).map(|i| CellId::of(self.row, i));
        self.framework.streams.push(cell);
    }

    /// Notes the cells `bits` of word `w` of the row (in local ids, `id / 64`) as changed.
    fn mark(&mut self, w: u32, bits: u64) {
        match self.changed.last_mut() {
            Some((last, b)) if *last == w => *b |= bits,
            _ => self.changed.push((w, bits)),
        }
    }

    /// The next cell's index becomes the next multiple of `to`; the cells skipped are no one's.
    pub(crate) const fn align(&mut self, to: u32) {
        self.next = self.next.next_multiple_of(to);
    }

    /// Gives the `count` cells of a register block their places, the span `span`: each word's run of field cells
    /// from its first cell, `words` ([`crate::regs::RegValue`]). If the span changes, the field cells count as
    /// changed, one mark per word of the dirty buffer.
    pub(crate) fn fields(&mut self, span: &mut Span, words: &[WordFields], count: u32) {
        let assigned = self.place.span(self.next, count);
        if *span != assigned {
            *span = assigned;
            for &WordFields { first, run, .. } in words {
                let first = self.next + first;
                self.mark(first / 64, u64::from(run) << (first % 64));
            }
        }
        self.next += count;
    }
}

/// The ids of the framework's cells of a model as the last visit gave them: the cell of a deferred writer's covered
/// ranges ([`CellId::NONE`] for a model without a deferral), whose write the framework acts on after a handler (the
/// owner decides the ranges), and the cell of each stream port of the port table, where it has a place in the row
/// (the list keeps its capacity).
#[derive(Debug, Default)]
pub(crate) struct FrameworkCells {
    deferral: CellId,
    streams: Vec<Option<CellId>>,
}

impl FrameworkCells {
    fn clear(&mut self) {
        self.deferral = CellId::NONE;
        self.streams.clear();
    }

    /// The ids of the framework's cells: the deferral's if the model has one, then those of its stream ports.
    pub(crate) fn ids(&self) -> impl Iterator<Item = CellId> + '_ {
        (Some(self.deferral)
            .filter(|&id| id != CellId::NONE)
            .into_iter())
        .chain(self.streams.iter().copied().flatten())
    }

    /// The cell of the deferral's covered ranges ([`CellId::NONE`] for a model without a deferral).
    pub(crate) const fn deferral(&self) -> CellId {
        self.deferral
    }

    /// The cell of each stream port, in the port table's order (`None`: no place in the row).
    pub(crate) fn streams(&self) -> &[Option<CellId>] {
        &self.streams
    }
}
