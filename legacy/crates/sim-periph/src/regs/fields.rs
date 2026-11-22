//! Register words and their field cells: the cells of a storage word ([`WordCell`]), the value of a word that
//! records its reads ([`RegValue`]), and the requests a field's read and write methods take ([`FieldRead`],
//! [`FieldWrite`]).
//!
//! Each field of a register is one cell. The register block gives each storage word its fields, the lowest bit of
//! each ([`StorageShape::FIELDS`](super::storage::StorageShape::FIELDS)), and the block's `visit_cells` numbers
//! the fields of the block consecutively, in storage order ([`RegStorage`](super::RegStorage)): a register's field
//! cells are a run of consecutive bits of one word of the dirty buffer (a run that would cross a word starts at the
//! next one), so a block spans one dirty word per 64 fields. A field read records its field's cell, a read of the
//! whole word the run, and a store the cells of the fields whose bits it changed ([`WordFields::changed`]). So a
//! reader of one field stays green on a change of another field of its word.
//!
//! ```text
//!  CR1 bits    ...  9 8 │ 7 │ 6 5 │ 4 │ 3 │ 2 │ 1 │ 0     fields 0x300, 0x80, 0x60, 0x10, 0x8, 0x4, 0x2, 0x1
//!  FIELDS           1   │ 1 │ 0 1 │ 1 │ 1 │ 1 │ 1 │ 1     = 0x1BF: the lowest bit of each field
//!  field cells      7   │ 6 │  5  │ 4 │ 3 │ 2 │ 1 │ 0     the run 0xFF from the register's first cell
//! ```

use std::fmt;
use std::marker::PhantomData;

use sim_types::image::ImageWord;
use sim_types::track::{self, Place};

use super::methods::AccessRequest;
use crate::access::{MasterPort, NeutralAttrs};
use crate::model::cells::FieldValue;
use crate::{CellSpan, Size};

/// The index, among a register's field cells `fields` (the lowest bit of each field), of the field of bit `bit`:
/// the field whose lowest bit is the highest at or below `bit`; a bit below every field counts as the lowest
/// field's. With contiguous fields (the register block refuses others) a field's bits map to its own cell.
#[inline]
const fn cell_of(fields: u32, bit: u32) -> u32 {
    let below = fields & (u32::MAX >> (31 - (bit & 31)));
    let own = if below == 0 {
        fields.isolate_lowest_one()
    } else {
        1 << below.ilog2()
    };
    (fields & own.wrapping_sub(1)).count_ones()
}
/// The run of a register's field cells from its first cell: one bit per field of `fields`.
#[must_use]
pub(crate) const fn run_of(fields: u32) -> u32 {
    match u32::MAX.checked_shr(32 - fields.count_ones()) {
        Some(run) => run,
        None => 0,
    }
}

/// The cells of one storage word in its block: its first cell (from the block's first), its run ([`run_of`]), its
/// fields (the lowest bit of each), and the field cell of each of its 32 bits ([`cell_of`]). A block's table of
/// them is a constant of its storage ([`RegStorage`](super::RegStorage)), so a word's cell carries only a
/// reference to its entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WordFields {
    pub(crate) first: u32,
    pub(crate) run: u32,
    pub(crate) fields: u32,
    cells: [u8; 32],
}

impl WordFields {
    /// The entry of a word from cell `first` with the fields `fields`.
    #[must_use]
    pub(crate) const fn of(first: u32, fields: u32) -> Self {
        let mut cells = [0; 32];
        let mut bit = 0;
        while bit < 32 {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a field cell's index is below the register's 32 bits"
            )]
            let cell = cell_of(fields, bit) as u8;
            cells[bit as usize] = cell;
            bit += 1;
        }
        Self {
            first,
            run: run_of(fields),
            fields,
            cells,
        }
    }

    /// The field cells, as bits of the run, that a change of `bits` writes: the cell of each changed bit's field.
    ///
    /// ```text
    ///  fields 0b1_0100_0001, bits 0b0_1011_0000 ──► 0b011 (the fields from bit 0 and from bit 6)
    /// ```
    #[must_use]
    #[inline]
    pub(crate) fn changed(&self, bits: u32) -> u32 {
        if self.run == 1 {
            return u32::from(bits != 0);
        }
        let mut out = 0;
        let mut rest = bits;
        while rest != 0 {
            out |= 1 << self.cells[rest.trailing_zeros() as usize];
            rest &= rest - 1;
        }
        out
    }

    /// The cell, as a bit of the run, of the field `mask`.
    #[must_use]
    #[inline]
    const fn field(&self, mask: u32) -> u32 {
        1 << self.cells[(mask.trailing_zeros() & 31) as usize]
    }
}

/// The field cells of one storage word: the places of its block's cells, and the word's entry in the block's
/// table ([`WordFields`]).
///
/// A read of a field records the field's cell, a read of the word the run, and a store that changes the word the
/// cells of the fields it changed. [`RegStorage`](super::RegStorage) makes them for its words. It takes 16 bytes,
/// so a register handle ([`super::RegMut`]) that carries one stays small.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WordCell {
    /// The places of the block's cells: the place is computed only when a read or a write is recorded.
    span: CellSpan,
    word: &'static WordFields,
}

impl WordCell {
    /// The cells of the storage word `word` of a block whose cells are at `span`. A block not visited yet has the
    /// span [`CellSpan::NONE`]: its cells write the scratch word.
    #[must_use]
    pub(crate) const fn new(span: CellSpan, word: &'static WordFields) -> Self {
        Self { span, word }
    }

    /// The cells `bits` of the word's run.
    #[inline]
    const fn cells(self, bits: u32) -> Place {
        self.span.lane(self.word.first, bits)
    }

    /// Records one read of every field cell of the word.
    #[inline]
    pub(crate) fn read(self) {
        track::read_with(|| self.cells(self.word.run));
    }

    /// Records one read of the cell of the field `mask`.
    #[inline]
    pub(crate) fn read_field(self, mask: u32) {
        track::read_with(|| self.cells(self.word.field(mask)));
    }

    /// Records a write of the cells of the fields whose bits differ between `old` and `new` (they differ).
    #[inline]
    pub(crate) fn changed(self, old: u32, new: u32) {
        let changed = || self.cells(self.word.changed(old ^ new));
        track::write_lane(self.cells(self.word.run), changed);
    }

    /// Stores `new` into the word `image`, which held `old` (they differ), and records a write of the cells of the
    /// fields whose bits differ.
    #[inline]
    pub(crate) fn store(self, image: &mut ImageWord<'_>, old: u32, new: u32) {
        image.set(new);
        self.changed(old, new);
    }

    /// Records the replacement of every field cell of the word (its block dropped).
    pub(crate) fn replaced(self) {
        track::replaced(self.cells(self.word.run));
    }
}

/// The value of a register word with the cells it was read from ([`super::RegisterBlock::value`]).
///
/// A read of the whole word goes through [`RegValue::bits`], which records the cells of all its fields; a field
/// getter reads the word through [`RegisterBlock::field_bits`](super::RegisterBlock::field_bits) instead, which
/// records the field's cell only, so the reader stays green on a change of another field.
#[derive(Clone, Copy)]
pub struct RegValue {
    bits: u32,
    cell: WordCell,
}

impl RegValue {
    /// The stored bits `bits` of the word whose cells are `cell`.
    #[must_use]
    pub(crate) const fn new(bits: u32, cell: WordCell) -> Self {
        Self { bits, cell }
    }

    /// The stored bits; records one read of every field cell of the word.
    #[must_use]
    #[inline]
    pub fn bits(self) -> u32 {
        self.cell.read();
        self.bits
    }

    /// The stored bits, without a read: what a field cell opened for a write starts from, and the word an element's
    /// view takes its field cells from.
    #[must_use]
    #[inline]
    pub(crate) const fn stored(self) -> u32 {
        self.bits
    }
}

impl fmt::Debug for RegValue {
    /// The bits, as a `u32` (diagnostic output records nothing).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.bits.fmt(f)
    }
}

/// The register of a field request: the marker type `#[model]` generates per register (`<Desc><Reg>`, as the
/// register's requests are `<Desc><Reg>Request` and `<Desc><Reg>Write`), which names the register's written value.
/// Only generated code implements it.
#[doc(hidden)]
pub trait WrittenRegister {
    /// The register's written value, `<Desc><Reg>Written`, with its field getters.
    type Written: Copy;

    /// The written value of the bus value `bits`.
    fn of_bits(bits: u32) -> Self::Written;
}

/// A bus read of a field, as its read method takes it.
///
/// `#[read(REG.FIELD)] fn ..(&self, req: FieldRead<R>)`, with `R` the field's register, `<Desc><Reg>`, gives the
/// access's size, lanes, attributes, and master port. Reading one marks the method's result
/// unmemoizable: they differ between the reads one memo answers.
///
/// ```
/// # macro_rules! demo_regs {
/// #     (@model { $($args:tt)* } { $($module:tt)* }) => {
/// #         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
/// #             SR @ 0x0 reset 0x0 { WIDE @ 0 ro; }
/// #         } }
/// #     };
/// # }
/// #[sim_regs_macro::model(regs = demo_regs)]
/// mod demo {
///     use sim_periph::FieldRead;
///
///     pub struct Demo {}
///
///     struct Model {}
///
///     impl Model {
///         /// Whether the read reads more than one byte.
///         #[read(SR.WIDE)]
///         fn wide(&self, req: FieldRead<DemoSr>) -> bool {
///             req.lanes().count_ones() > 8
///         }
///     }
/// }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct FieldRead<R> {
    req: AccessRequest,
    register: PhantomData<R>,
}

impl<R> FieldRead<R> {
    /// The master port that issued the access: reading it marks the method's result unmemoizable.
    #[must_use]
    pub fn master(&self) -> MasterPort {
        self.req.master()
    }

    /// The bus attributes of the access: reading it marks the method's result unmemoizable.
    #[must_use]
    pub fn attrs(&self) -> &NeutralAttrs {
        self.req.attrs()
    }

    /// The size of the access: reading it marks the method's result unmemoizable.
    #[must_use]
    pub fn size(&self) -> Size {
        self.req.size()
    }

    /// The bits of the register the access addresses, its byte lanes in register position (a byte access to lane 1
    /// gives `0x0000_FF00`): reading it marks the method's result unmemoizable.
    #[must_use]
    pub fn lanes(&self) -> u32 {
        self.req.recorded_lanes()
    }
}

/// A bus write of a field, as its write method takes it.
///
/// `#[write(REG.FIELD)] fn ..(&mut self, req: FieldWrite<R, V>)`, with `R` the field's register, `<Desc><Reg>`, and
/// `V` the field's value type, gives the field's written value, the whole written register, and the access's size,
/// lanes, attributes, and master port; the size, the lanes, the attributes, and the master port are recorded reads.
///
/// ```
/// # macro_rules! demo_regs {
/// #     (@model { $($args:tt)* } { $($module:tt)* }) => {
/// #         ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
/// #             CR @ 0x0 reset 0x0 { EN @ 0 rw; DIV @ 8:8 rw; }
/// #         } }
/// #     };
/// # }
/// #[sim_regs_macro::model(regs = demo_regs)]
/// mod demo {
///     use sim_periph::FieldWrite;
///
///     pub struct Demo {}
///
///     struct Model {}
///
///     impl Model {
///         /// A divider takes effect only with the write that enables the demo.
///         #[write(CR.DIV)]
///         fn div(&mut self, req: FieldWrite<DemoCr, u8>) {
///             if req.register().en() {
///                 *self.cr.div = req.written();
///             }
///         }
///     }
/// }
/// ```
///
/// Its `Debug` output records nothing: it shows the access, the bus value, and the field's value.
#[derive(Clone, Copy, Debug)]
pub struct FieldWrite<R, V> {
    req: AccessRequest,
    /// The written register: the written lanes over the stored word.
    data: u32,
    value: V,
    register: PhantomData<R>,
}

impl<R, V: Copy> FieldWrite<R, V> {
    /// The field's written value: on a write of some of its lanes, the written lanes over its stored bits
    /// ([`FieldWrite::lanes`] tells which).
    #[must_use]
    pub const fn written(&self) -> V {
        self.value
    }

    /// The master port that issued the access: reading it marks the method's result unmemoizable.
    #[must_use]
    pub fn master(&self) -> MasterPort {
        self.req.master()
    }

    /// The bus attributes of the access: reading it marks the method's result unmemoizable.
    #[must_use]
    pub fn attrs(&self) -> &NeutralAttrs {
        self.req.attrs()
    }

    /// The size of the access: reading it marks the method's result unmemoizable.
    #[must_use]
    pub fn size(&self) -> Size {
        self.req.size()
    }

    /// The bits of the register the access addresses, its byte lanes in register position (a byte access to lane 1
    /// gives `0x0000_FF00`): reading it marks the method's result unmemoizable.
    #[must_use]
    pub fn lanes(&self) -> u32 {
        self.req.recorded_lanes()
    }
}

impl<R: WrittenRegister, V: Copy> FieldWrite<R, V> {
    /// The value the write gives the whole register, by field: the written lanes over the stored word.
    #[must_use]
    pub fn register(&self) -> R::Written {
        R::of_bits(self.data)
    }
}

/// The request of a read method of a field of register `R`, for the access `req`.
#[doc(hidden)]
#[must_use]
pub const fn field_read<R>(req: AccessRequest) -> FieldRead<R> {
    FieldRead {
        req,
        register: PhantomData,
    }
}

/// The request of a write method of the field `mask` (from bit `lsb`) of register `R`, for the access `req` of the
/// written register `data` (the written lanes over the stored word).
#[doc(hidden)]
#[must_use]
pub fn field_write<R, V: FieldValue>(
    req: AccessRequest,
    data: u32,
    (mask, lsb): (u32, u32),
) -> FieldWrite<R, V> {
    FieldWrite {
        req,
        data,
        value: super::methods::field_of(data, mask, lsb),
        register: PhantomData,
    }
}

#[cfg(test)]
#[path = "fields_tests.rs"]
mod tests;
