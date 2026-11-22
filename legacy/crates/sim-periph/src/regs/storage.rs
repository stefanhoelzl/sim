//! The storage of a register block ([`RegStorage`]): its words in the block's register image, their write-once
//! locks, the places of the field cells, and the register write in progress, behind accessors that record each read
//! and write.

use std::fmt;
use std::marker::PhantomData;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sim_types::image::{RegisterImage, SizedLayout};

use super::image::ImageVisitor;
use super::{Pending, RegDesc, RegMut, RegValue, RegisterBlock, WordCell, WordFields};
use crate::{CellSpan, CellVisitor};

/// The shape of a register block of `N` storage words: the register, the slot, and the field cells of each word, in
/// storage order.
///
/// A register served by read methods has no word (model.md "Register fields"), so the storage words are the other
/// registers' elements, and after the first served register a word's index in the storage (its storage index)
/// differs from its register's index in the descriptor table ([`RegisterBlock::word_of`]). The register block of a
/// `#[model]` model implements it for its word count, and each accessor of its [`RegStorage`] takes the block by it,
/// so the storage and the tables have one length: a block of another length doesn't compile.
pub trait StorageShape<const N: usize> {
    /// The register of each storage word: its index in the block's descriptor table.
    const REGISTERS: [usize; N];
    /// The image slot of each storage word: the stored word of the register at offset `o` is slot `o / 4`
    /// ([`sim_types::image`]), so a model's access to a register is the image pointer plus a constant.
    const SLOTS: [u32; N];
    /// The field cells of each storage word: the lowest bit of each of its fields, 1 for a register without a field
    /// list ([`RegValue`]).
    const FIELDS: [u32; N];
}

/// Whether some word of a block whose words have the fields `fields` has more than one field: then the block's
/// cells start at a word of the dirty buffer, so that no word's run of field cells crosses one.
const fn has_runs(fields: &[u32]) -> bool {
    let mut i = 0;
    while i < fields.len() {
        if fields[i].count_ones() > 1 {
            return true;
        }
        i += 1;
    }
    false
}

/// The cells of a block of `N` words whose words have the fields `fields`: per word, its first cell (from the
/// block's first) and its run ([`WordFields`]), the fields numbered consecutively in storage order, a run that would
/// cross a word of the dirty buffer moved to the next one; and the cell count.
const fn layout<const N: usize>(fields: &[u32; N]) -> ([WordFields; N], u32) {
    let mut cells = [WordFields::of(0, 1); N];
    let (mut next, mut i) = (0, 0);
    while i < N {
        let n = fields[i].count_ones();
        if next % 64 + n > 64 {
            next = next.next_multiple_of(64);
        }
        cells[i] = WordFields::of(next, fields[i]);
        next += n;
        i += 1;
    }
    (cells, next)
}

/// Per storage word, the reset value of its register in `descs` (`registers`, [`StorageShape::REGISTERS`]): the
/// words of a block's storage after its generated reset ([`RegStorage::new`]).
#[must_use]
pub const fn reset_values<const N: usize, const C: usize>(
    descs: &[RegDesc; C],
    registers: &[usize; N],
) -> [u32; N] {
    let mut words = [0; N];
    let mut i = 0;
    while i < N {
        words[i] = descs[registers[i]].reset;
        i += 1;
    }
    words
}

/// The cells of the `N` words of block `B`, from its fields ([`StorageShape::FIELDS`]).
struct ShapeCells<B, const N: usize>(PhantomData<fn() -> B>);

impl<B: StorageShape<N>, const N: usize> ShapeCells<B, N> {
    /// The alignment of the block's first cell: a word of the dirty buffer if a word has more than one field
    /// ([`has_runs`]), else none.
    const ALIGN: u32 = if has_runs(&B::FIELDS) { 64 } else { 1 };
    /// The first cell and the run of each word, and the cell count ([`layout`]).
    const LAYOUT: ([WordFields; N], u32) = layout(&B::FIELDS);
    /// The table of the words' cells, which each word's cell references.
    const WORDS: &'static [WordFields; N] = &Self::LAYOUT.0;
}

impl<B: StorageShape<N> + RegisterBlock, const N: usize> ShapeCells<B, N> {
    /// The entry of the storage word of register `index` in the block's table, `None` for a register served by
    /// read methods ([`super::image::WordCells`]).
    fn word_cells(index: usize) -> Option<&'static WordFields> {
        B::word_of(index).map(|word| &Self::WORDS[word])
    }
}

/// The storage of a register block of `N` words in an image of `P` pages.
///
/// It holds one word per register not served by read methods (array elements one each) at its slot, its write-once
/// locks, the places of its field cells, and the register write in progress. The register block of a `#[model]` model
/// holds one, and passes itself as `B` to each accessor that needs its slots or its fields ([`StorageShape`]). Its
/// fields are private to this module, so the code of the block's own module reaches the words only through these
/// accessors: a read records its field cells, a store writes them when it changes a bit. The block's copy
/// ([`RegStorage::copy`]) has no place and an image of its own, as a block not visited yet: its cells are no cells of
/// the block it was copied from. The block's equality ([`RegStorage::same`]) compares the words and locks (the places
/// and the image are no state). A placed storage records the replacement of its field cells when its block drops
/// ([`RegStorage::drop_cells`]), as a [`State`](crate::State)'s drop records its own. Its saved form is the words and
/// locks in storage order.
pub struct RegStorage<const N: usize, const P: usize> {
    image: RegisterImage<P>,
    locked: [u32; N],
    /// The places of the field cells (`CellSpan::NONE` until the framework visits the block).
    cells: CellSpan,
    /// The register write in progress: its word's stores fold into it, and one store writes it at its end.
    pending: Pending,
}

/// The saved form of a [`RegStorage`]: its words and locks in storage order.
#[derive(Serialize, Deserialize)]
struct Saved<const N: usize> {
    #[serde(with = "crate::serde_array")]
    words: [u32; N],
    #[serde(with = "crate::serde_array")]
    locked: [u32; N],
}

impl<const N: usize, const P: usize> RegStorage<N, P> {
    /// A storage of block `B` with `words` and `locked` (storage order) in an image of its own, no place.
    fn of<B: StorageShape<N>>(words: &[u32; N], locked: [u32; N]) -> Self {
        let mut image = RegisterImage::new();
        for (&slot, &word) in B::SLOTS.iter().zip(words) {
            image.set(slot as usize, word);
        }
        Self {
            image,
            locked,
            cells: CellSpan::NONE,
            pending: Pending::NONE,
        }
    }

    /// The storage of block `B` (not visited yet) with the words `words` (storage order) and no write-once lock:
    /// the generated reset passes the reset values of the block's registers.
    #[must_use]
    pub fn new<B: StorageShape<N>>(words: &[u32; N]) -> Self {
        Self::of::<B>(words, [0; N])
    }

    /// The words of block `B`, in storage order (no read recorded).
    fn words<B: StorageShape<N>>(&self) -> [u32; N] {
        std::array::from_fn(|i| self.image.get(B::SLOTS[i] as usize))
    }

    /// The places the framework gave the field cells, for the tests of the visit.
    #[cfg(test)]
    pub(crate) const fn span(&self) -> CellSpan {
        self.cells
    }

    /// The write-once locks of word `index`, for the tests of the register-policy layer.
    #[cfg(test)]
    pub(crate) const fn locked(&self, index: usize) -> u32 {
        self.locked[index]
    }

    /// The cell of storage word `index` of block `B`.
    #[inline]
    const fn cell<B: StorageShape<N>>(&self, index: usize) -> WordCell {
        WordCell::new(self.cells, &ShapeCells::<B, N>::WORDS[index])
    }

    /// The value of word `index` of block `B`, with its cell: each read of it records the word's field cells
    /// ([`RegValue`]).
    ///
    /// # Panics
    /// If `index` is not a storage index of the block.
    #[must_use]
    #[inline]
    pub fn value<B: StorageShape<N>>(&self, index: usize) -> RegValue {
        RegValue::new(
            self.image.get(B::SLOTS[index] as usize),
            self.cell::<B>(index),
        )
    }

    /// The handle of word `index` of block `B`, described by the descriptor of its register in `descs` (the block's
    /// descriptor table); its stores fold into the register write of the word in progress, if one is.
    ///
    /// # Panics
    /// If `index` is not a storage index of the block, or its register not one of `descs`.
    #[must_use]
    #[inline]
    pub fn reg_mut<B: StorageShape<N>>(
        &mut self,
        index: usize,
        descs: &'static [RegDesc],
    ) -> RegMut<'_> {
        let cell = self.cell::<B>(index);
        RegMut::new(
            self.image.word_mut(B::SLOTS[index] as usize),
            &mut self.locked[index],
            &descs[B::REGISTERS[index]],
            cell,
        )
        .folding(self.pending.of(index))
    }

    /// Begins the register write of word `index`: until [`RegStorage::end_write`], the word's stores fold into the
    /// pending word and the word keeps its value.
    #[inline]
    pub const fn begin_write(&mut self, index: usize) {
        self.pending = Pending::of_word(index);
    }

    /// Ends the register write [`RegStorage::begin_write`] began: the bits its stores wrote and their mask.
    #[inline]
    pub const fn end_write(&mut self) -> (u32, u32) {
        std::mem::replace(&mut self.pending, Pending::NONE).folded()
    }

    /// The stored word `index` of block `B`, for a getter of the field `mask`: records one read of the field's cell.
    ///
    /// # Panics
    /// If `index` is not a storage index of the block.
    #[must_use]
    #[inline]
    pub fn field_bits<B: StorageShape<N>>(&self, index: usize, mask: u32) -> u32 {
        self.cell::<B>(index).read_field(mask);
        self.image.get(B::SLOTS[index] as usize)
    }

    /// The store of `bits` into the field `mask` of word `index` of block `B` (`descs`: its descriptor table), masked
    /// to its register's implemented bits: folded into the register write of the word in progress, else stored with
    /// a record of the changed field cells if a bit changed.
    ///
    /// # Panics
    /// If `index` is not a storage index of the block, or its register not one of `descs`.
    #[inline]
    pub fn put_field<B: StorageShape<N>>(
        &mut self,
        index: usize,
        mask: u32,
        bits: u32,
        descs: &'static [RegDesc],
    ) {
        let old = self.image.get(B::SLOTS[index] as usize);
        let new = ((old & !mask) | (bits & mask)) & descs[B::REGISTERS[index]].implemented;
        if let Some(pending) = self.pending.of(index) {
            pending.fold(new, mask);
        } else if new != old {
            self.store::<B>(index, old, new);
        }
    }

    /// Stores `new` into word `index`, which held `old` (they differ), with a record of the changed field cells:
    /// out of line, so that a field store that changes nothing stays a few instructions in its caller.
    #[inline(never)]
    fn store<B: StorageShape<N>>(&mut self, index: usize, old: u32, new: u32) {
        let cell = self.cell::<B>(index);
        cell.store(&mut self.image.word_mut(B::SLOTS[index] as usize), old, new);
    }

    /// Hands the image with `layout` (the block's, of its descriptor table) to `visitor`: the typed pair, so a
    /// layout never meets an image of another length (the generated block's `visit_image`).
    pub fn visit_image<V: ImageVisitor>(&self, layout: &'static SizedLayout<P>, visitor: &mut V) {
        visitor.image(&self.image, layout);
    }

    /// Takes the words and write-once locks of `saved`, a storage of block `B`, into the storage's own image, which
    /// stays the one the instance registered: a restore in place, past the cells (the caller counts every cell as
    /// written).
    pub fn restore<B: StorageShape<N>>(&mut self, saved: &Self) {
        for (&slot, word) in B::SLOTS.iter().zip(saved.words::<B>()) {
            self.image.set(slot as usize, word);
        }
        self.locked = saved.locked;
    }

    /// A copy of the storage of block `B`, not visited yet: its cells are no cells of this storage's, and its
    /// image is its own (the block's `Clone`).
    #[must_use]
    pub fn copy<B: StorageShape<N>>(&self) -> Self {
        Self::of::<B>(&self.words::<B>(), self.locked)
    }

    /// Whether the words and locks of block `B` equal `other`'s (the places of the cells and the image are no
    /// state; the block's `PartialEq`).
    #[must_use]
    pub fn same<B: StorageShape<N>>(&self, other: &Self) -> bool {
        self.words::<B>() == other.words::<B>() && self.locked == other.locked
    }

    /// The words and locks of block `B`, as the block `name` (the block's `Debug`; diagnostic output records
    /// nothing).
    ///
    /// # Errors
    /// The error of the formatter.
    pub fn debug<B: StorageShape<N>>(&self, name: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct(name)
            .field("words", &self.words::<B>())
            .field("locked", &self.locked)
            .finish_non_exhaustive()
    }

    /// The saved form of the storage of block `B`: its words and locks in storage order (the block's `Serialize`).
    ///
    /// # Errors
    /// The error of the serializer.
    pub fn save<B: StorageShape<N>, Z: Serializer>(
        &self,
        serializer: Z,
    ) -> Result<Z::Ok, Z::Error> {
        Saved {
            words: self.words::<B>(),
            locked: self.locked,
        }
        .serialize(serializer)
    }

    /// The storage of block `B` that the saved form in `deserializer` holds, in an image of its own (the block's
    /// `Deserialize`).
    ///
    /// # Errors
    /// The error of the deserializer.
    pub fn load<'de, B: StorageShape<N>, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        let saved = Saved::<N>::deserialize(deserializer)?;
        Ok(Self::of::<B>(&saved.words, saved.locked))
    }

    /// Visits the cells of block `B` (the block's `Cells`): the image takes its place in the instance's registry
    /// with the first of the field cells, then the field cells of each word follow, in storage order, each word's a
    /// run that crosses no word of the dirty buffer.
    pub fn visit_cells<B: StorageShape<N> + RegisterBlock>(&mut self, v: &mut CellVisitor<'_>) {
        v.align(ShapeCells::<B, N>::ALIGN);
        v.image(&self.image, ShapeCells::<B, N>::word_cells);
        v.fields(
            &mut self.cells,
            ShapeCells::<B, N>::WORDS,
            ShapeCells::<B, N>::LAYOUT.1,
        );
    }

    /// Records the replacement of the field cells of block `B` when the block drops in an operation of its owner
    /// (`self.regs = Regs::new()`); a storage without a place (a copy, or one not visited yet) records nothing (the
    /// block's `Drop`).
    pub fn drop_cells<B: StorageShape<N>>(&mut self) {
        if self.cells != CellSpan::NONE {
            for index in 0..N {
                self.cell::<B>(index).replaced();
            }
        }
    }
}

impl<const N: usize, const P: usize> fmt::Debug for RegStorage<N, P> {
    /// The locks: the words are shown by their block, which knows their slots ([`RegStorage::debug`]).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegStorage")
            .field("locked", &self.locked)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;
