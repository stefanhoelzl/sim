//! What the code `#[model]` generates names for a model's parameters, cells, and register fields (model.md
//! "Parameters", "Cells", "Register fields"): hidden, for generated code only.
//!
//! A register field is a cell of its block's storage word: [`field`] reads it, recording the field's cell
//! only, and [`field_mut`] writes it when it drops (its register handle then records the cells of the fields it
//! changed), whatever the field's access type: the access type rules only the bus.

use std::fmt;
use std::ops::{Deref, DerefMut, Index};

use crate::model::{Each, PortIndex};
use crate::regs::RegisterBlock;
use crate::time::Stamp;
use crate::{Level, State};

/// A parameter of a model, read-only: `*self.synchronous`. It isn't a cell; the framework doesn't track it.
pub struct Param<T>(T);

impl<T> Param<T> {
    /// The parameter of value `value`.
    pub const fn new(value: T) -> Self {
        Self(value)
    }
}

impl<T> Deref for Param<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: fmt::Debug> fmt::Debug for Param<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A cell the generated constructor and reset write: its value at build, and its reset through the tracked path.
pub trait CellInit<V> {
    /// The cell at the reset value `value`.
    fn init(value: V) -> Self;
    /// Writes the reset value `value`.
    fn reset(&mut self, value: V);
}

impl<T> CellInit<T> for State<T> {
    fn init(value: T) -> Self {
        Self::new(value)
    }

    fn reset(&mut self, value: T) {
        **self = value;
    }
}

/// A group of cells, one per index: each at the reset value.
impl<I: PortIndex, T: Clone> CellInit<T> for Each<I, State<T>> {
    fn init(value: T) -> Self {
        Self::from_fn(|_| State::new(value.clone()))
    }

    fn reset(&mut self, value: T) {
        for i in (0..I::COUNT).filter_map(I::from_index) {
            *self[i] = value.clone();
        }
    }
}

impl CellInit<()> for Stamp {
    fn init((): ()) -> Self {
        Self::default()
    }

    fn reset(&mut self, (): ()) {
        self.clear();
    }
}

/// The value of a register field: its bits, right-aligned.
pub trait FieldValue: Copy {
    /// The value of the field bits `bits` (only the field's width set).
    fn from_bits(bits: u32) -> Self;
    /// The field bits of the value.
    fn bits(self) -> u32;
}

impl FieldValue for bool {
    fn from_bits(bits: u32) -> Self {
        bits != 0
    }

    fn bits(self) -> u32 {
        u32::from(self)
    }
}

/// A 1-bit field read as a line level: `High` is 1, `Low` is 0, so a field read method may return a `Level`.
impl FieldValue for Level {
    fn from_bits(bits: u32) -> Self {
        Self::from(bits != 0)
    }

    fn bits(self) -> u32 {
        u32::from(self.is_high())
    }
}

macro_rules! field_value {
    ($($t:ty),*) => {$(
        impl FieldValue for $t {
            #[expect(clippy::cast_possible_truncation, reason = "the field's width fits the type")]
            fn from_bits(bits: u32) -> Self {
                bits as $t
            }

            fn bits(self) -> u32 {
                u32::from(self)
            }
        }
    )*};
}

field_value!(u8, u16);

impl FieldValue for u32 {
    fn from_bits(bits: u32) -> Self {
        bits
    }

    fn bits(self) -> u32 {
        self
    }
}

/// The mask of a field of `width` bits from bit `lsb`.
const fn mask(lsb: u32, width: u32) -> u32 {
    (u32::MAX >> (32 - width)) << lsb
}

/// The value of a field cell, read: `*self.cr1.ue`.
pub struct FieldRef<T>(T);

impl<T> Deref for FieldRef<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: fmt::Debug> fmt::Debug for FieldRef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A field cell of one element of a register array, as the element's view holds it.
///
/// `*sr.tcf` of `let sr = &self.cxsr[c]`: it holds the block, the element's index, and the field's value, which a
/// read through it records as a read of the field's cell.
///
/// The view takes its element's word once, unrecorded, and each cell its bits from it, so a field the code doesn't
/// read costs nothing once inlined. A read through a cell records the field's cell through the block
/// ([`RegisterBlock::field_bits`]), which loads the word a second time: the value comes from the view's load.
pub struct ElementField<'a, T, B> {
    block: &'a B,
    index: usize,
    mask: u32,
    value: T,
}

impl<T, B: RegisterBlock> Deref for ElementField<'_, T, B> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        let _ = self.block.field_bits(self.index, self.mask);
        &self.value
    }
}

impl<T: fmt::Debug, B> fmt::Debug for ElementField<'_, T, B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.value.fmt(f)
    }
}

/// The cells of a field array in an element's view, indexed by the array's declared index type `I`, as the path
/// `*self.cxsr[c].f[n]` is: `*sr.f[n]`.
///
/// The view's type gives `N` as the port count of `I`, so a view with another element count doesn't compile.
pub struct ElementFields<I, T, const N: usize> {
    cells: [T; N],
    index: std::marker::PhantomData<fn() -> I>,
}

impl<I, T, const N: usize> ElementFields<I, T, N> {
    /// The field array of the cells `cells`, in element order.
    #[must_use]
    #[inline]
    pub const fn new(cells: [T; N]) -> Self {
        Self {
            cells,
            index: std::marker::PhantomData,
        }
    }
}

impl<I: ElementIndex, T, const N: usize> Index<I> for ElementFields<I, T, N> {
    type Output = T;

    /// The cell of element `index`, a position below `N`, the port count of `I`.
    #[inline]
    fn index(&self, index: I) -> &T {
        &self.cells[index.element()]
    }
}

impl<I, T: fmt::Debug, const N: usize> fmt::Debug for ElementFields<I, T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cells.fmt(f)
    }
}

/// The storage word `index` of `block`, unrecorded: what an element's view takes its field cells from.
#[inline]
pub fn element_word<B: RegisterBlock>(block: &B, index: usize) -> u32 {
    block.value(index).stored()
}

/// The cell of the field of `width` bits from bit `lsb` of element `index` of `block`, whose word is `word`.
#[inline]
pub fn element_field<T: FieldValue, B: RegisterBlock>(
    block: &B,
    (index, word): (usize, u32),
    lsb: u32,
    width: u32,
) -> ElementField<'_, T, B> {
    let mask = mask(lsb, width);
    ElementField {
        block,
        index,
        mask,
        value: T::from_bits((word & mask) >> lsb),
    }
}

/// Reads the field of `width` bits from bit `lsb` of storage word `index` of `block`: records the field's cell.
pub fn field<T: FieldValue, B: RegisterBlock>(
    block: &B,
    index: usize,
    lsb: u32,
    width: u32,
) -> FieldRef<T> {
    let bits = block.field_bits(index, mask(lsb, width));
    FieldRef(T::from_bits((bits & mask(lsb, width)) >> lsb))
}

/// A field cell open for a write: `*self.brr.brr = brr`.
///
/// A read through it records the field's cell; when it drops, it stores its value into the field's bits, and its
/// register records the cells that changed, or, on the register of a register write in progress, the store folds
/// into the write, which stores the word once at its end. It holds only the block and the field's place, so
/// opening one moves no register handle.
pub struct FieldMut<'a, T: FieldValue, B: RegisterBlock> {
    block: &'a mut B,
    index: usize,
    lsb: u32,
    /// The field's bits.
    mask: u32,
    /// The bits it stores when it drops: the field's, none for an absent field ([`FieldMut::present`]).
    stores: u32,
    value: T,
}

impl<T: FieldValue, B: RegisterBlock> FieldMut<'_, T, B> {
    /// The field cell, absent unless `present` (a parameter rules the field out, `requires` of model.md
    /// "Parameters"): it stores nothing, so the field keeps reading 0.
    #[must_use]
    pub const fn present(mut self, present: bool) -> Self {
        if !present {
            self.stores = 0;
        }
        self
    }
}

impl<T: FieldValue, B: RegisterBlock> Deref for FieldMut<'_, T, B> {
    type Target = T;

    fn deref(&self) -> &T {
        let _ = self.block.field_bits(self.index, self.mask);
        &self.value
    }
}

impl<T: FieldValue, B: RegisterBlock> DerefMut for FieldMut<'_, T, B> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T: FieldValue, B: RegisterBlock> Drop for FieldMut<'_, T, B> {
    #[inline]
    fn drop(&mut self) {
        self.block
            .put_field(self.index, self.stores, self.value.bits() << self.lsb);
    }
}

impl<T: FieldValue + fmt::Debug, B: RegisterBlock> fmt::Debug for FieldMut<'_, T, B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.value.fmt(f)
    }
}

/// Opens the field of `width` bits from bit `lsb` of storage word `index` of `block` for a write.
#[inline]
pub fn field_mut<T: FieldValue, B: RegisterBlock>(
    block: &mut B,
    index: usize,
    lsb: u32,
    width: u32,
) -> FieldMut<'_, T, B> {
    let mask = mask(lsb, width);
    // Opened for a write: the read of the field is its deref's.
    let value = T::from_bits((block.value(index).stored() & mask) >> lsb);
    FieldMut {
        block,
        index,
        lsb,
        mask,
        stores: mask,
        value,
    }
}

/// The index of an array element (a register array's or a field array's) in a model's code.
pub trait ElementIndex: Copy {
    /// The element's position, from 0.
    fn element(self) -> usize;
    /// The index of the element at position `n`, which the generated code takes only from the array's own
    /// positions.
    fn from_element(n: usize) -> Self;
}

impl ElementIndex for usize {
    fn element(self) -> usize {
        self
    }

    fn from_element(n: usize) -> Self {
        n
    }
}

/// The position of element `index`.
pub fn element<I: ElementIndex>(index: I) -> usize {
    index.element()
}

/// Resets storage word `index` of `block` to `reset`, except the bits of `keep`, and clears the bits `absent`.
///
/// `reset` is the register list's reset value, which the parameters may choose; `absent` holds the fields the
/// parameters rule out. A model's reset calls it, and so does the build for the words its parameters decide.
pub fn reset_word<B: RegisterBlock>(
    block: &mut B,
    index: usize,
    reset: u32,
    keep: u32,
    absent: u32,
) {
    let mut reg = block.reg_mut(index);
    reg.reset(reset, keep);
    reg.put(absent, 0);
}

/// Storage word `index` of `block` as one word, the hidden word view GPDMA's kept engine reads until its rewrite:
/// records a read of every field's cell of the word.
pub fn word<B: RegisterBlock>(block: &B, index: usize) -> u32 {
    block.value(index).bits()
}

/// The hidden word write GPDMA's kept engine makes until its rewrite: `bits` into storage word `index` of `block`,
/// model-side.
///
/// Every field but those of `absent` (the fields its parameters rule out) takes its bits, without the field modes;
/// the register records the cells of the fields it changed when the write ends.
pub fn set_word<B: RegisterBlock>(block: &mut B, index: usize, bits: u32, absent: u32) {
    block.reg_mut(index).put(!absent, bits);
}

#[cfg(test)]
#[path = "cells_tests.rs"]
mod tests;
