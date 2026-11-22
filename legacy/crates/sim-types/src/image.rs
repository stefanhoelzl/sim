//! The register image of a register block: the words of its registers in pages of 1 024 words, shared by the
//! block (model code), the instance (its image registry), and, once mapped, the engine.
//!
//! A block of extent `E` bytes and `N` registers has `P` pages: slot `offset / 4` holds the stored word of the
//! register at `offset`, slot `E / 4 + index` the view slot of register `index`, which only a register with a read
//! method uses. The static [`ImageLayout`] says, per word of the extent, which register lives there, and per
//! register its store mask and which kinds its descriptor allows ([`SizedLayout`] ties a layout to its page
//! count).
//!
//! ```text
//!  slot 0 ... E/4-1            E/4 ... E/4+N-1
//!  ┌──────────────────────────┬──────────────────┬────────┐
//!  │ stored words, by offset  │ view slots       │ unused │  P pages of 1 024 words
//!  └──────────────────────────┴──────────────────┴────────┘
//! ```
//!
//! The words are relaxed atomics: the model writes them only through its register handles and storage, the
//! engine only through its mapping, and one thread runs a machine.

use std::borrow::Cow;
use std::fmt;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// The words of one image page.
pub const PAGE_WORDS: usize = 1024;

/// A word load of the register may be served from the image (no read method, no read action, no write-only bit, no
/// access check).
pub const ALLOW_LOAD: u8 = 1;
/// A word store to the register may be served into the image (plain, no register method, no write-once bits, no
/// access check).
pub const ALLOW_STORE: u8 = 2;
/// A green memo of the register's `&self` read method may be served from its view slot (no read action).
pub const ALLOW_VIEW: u8 = 4;
/// The register's `&self` read method returns an anchored counter, which may be served as a formula (no read
/// action).
pub const ALLOW_FORMULA: u8 = 8;
/// The register has a read method: the bus sees its view slot, not its stored word.
pub const ALLOW_APART: u8 = 16;

/// Kind bit of a slot in a mapping of the image: a word load of the slot is served from the image (a load kind
/// or a view), not by the model.
pub const KIND_LOAD: u8 = 1;
/// Kind bit of a slot in a mapping of the image: a word store to the slot is served into the image under the
/// register's store mask, not by the model.
pub const KIND_STORE: u8 = 2;
/// Kind bit of a slot in a mapping of the image: a word load of the slot is computed from the register's counter
/// formula record ([`formula_value`]) at the access's instant ([`run_time`]), not by the model.
pub const KIND_FORMULA: u8 = 4;
/// Kind bit of a slot in a mapping of the image, beside [`KIND_FORMULA`] only: the slot's formula record has a place.
///
/// A load then puts the count in its field ([`FormulaRecord::has_place`]). The engine sets it with the record; a load
/// of a whole register's formula, without it, never reads the place.
pub const KIND_PLACED: u8 = 8;

/// The words of a counter formula record: `[first, period, kbase, s0, len, v0, base2, neg, lsb, mask, other]`.
///
/// The first eight are the counter's `Anchored<Counter>::formula` in `sim-periph`, the last three its place: the
/// field `mask` from bit `lsb` of a register whose other bits are `other`. A `mask` whose low 32 bits are all ones is
/// the whole register: the value is the count, and `lsb` and `other` are unread.
pub const FORMULA_WORDS: usize = 11;

/// The words of the run times: `[ok, n0, whole, rem, num, excess, base, 0]`.
///
/// `ok` is 0 for a run without them (a step, or a run without a run clock), `n0` the run's first cycle plus its
/// budget, the rest the cycle times of the processor clock ([`run_time`], [`RunTimes`]).
pub const RUN_TIMES: usize = 8;

/// A counter formula record whose period and cycle length are nonzero.
///
/// Its words are `[first, period, kbase, s0, len, v0, base2, neg, lsb, mask, other]` ([`FORMULA_WORDS`]), so its
/// value ([`formula_value`]) divides by zero neither in Rust nor in generated code, which reads the words. The last
/// three place the count in its register: in the field's bits `mask` from bit `lsb`, beside the register's other
/// bits `other`; a record of the whole register has no place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormulaRecord {
    first: u64,
    period: NonZeroU64,
    kbase: u64,
    s0: u64,
    len: NonZeroU64,
    v0: u64,
    base2: u64,
    neg: u64,
    place: Option<Place>,
}

/// The place of a count in its register: the field's bits `mask`, not all of them, from bit `lsb` (modulo 32), and
/// the register's other bits `other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    lsb: u32,
    mask: u32,
    other: u32,
}

impl Place {
    /// The place of the words `[lsb, mask, other]`, their low 32 bits; `None` (the whole register) for a `mask` of
    /// all ones.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the register's low 32 bits"
    )]
    const fn of([lsb, mask, other]: [u64; 3]) -> Option<Self> {
        let (lsb, mask, other) = (lsb as u32, mask as u32, other as u32);
        if mask == u32::MAX {
            None
        } else {
            Some(Self { lsb, mask, other })
        }
    }

    /// The words `[lsb, mask, other]` of `place`: `[0, all ones, 0]` for the whole register.
    const fn words(place: Option<Self>) -> [u64; 3] {
        match place {
            Some(p) => [p.lsb as u64, p.mask as u64, p.other as u64],
            None => [0, 0xFFFF_FFFF, 0],
        }
    }

    /// The register's value with the count `v` in its place: `((v << lsb) & mask) | other`.
    const fn put(self, v: u32) -> u32 {
        (v.wrapping_shl(self.lsb) & self.mask) | self.other
    }
}

impl FormulaRecord {
    /// The record of `words` (`[first, period, kbase, s0, len, v0, base2, neg, lsb, mask, other]`); `None` for a
    /// zero period or a zero cycle length.
    #[must_use]
    pub const fn new(words: [u64; FORMULA_WORDS]) -> Option<Self> {
        let [first, period, kbase, s0, len, v0, base2, neg, place @ ..] = words;
        let (Some(period), Some(len)) = (NonZeroU64::new(period), NonZeroU64::new(len)) else {
            return None;
        };
        Some(Self {
            first,
            period,
            kbase,
            s0,
            len,
            v0,
            base2,
            neg,
            place: Place::of(place),
        })
    }

    /// The record of the nonzero `period` and cycle length `len` and the other words `[first, kbase, s0, v0,
    /// base2, neg]`: the counter's own record, whose period and cycle length are nonzero by their types, as the
    /// whole register (no place: the value is the count).
    #[must_use]
    pub const fn of_terms(
        period: NonZeroU64,
        len: NonZeroU64,
        [first, kbase, s0, v0, base2, neg]: [u64; 6],
    ) -> Self {
        Self {
            first,
            period,
            kbase,
            s0,
            len,
            v0,
            base2,
            neg,
            place: None,
        }
    }

    /// The record with its count in the field `mask` from bit `lsb` of a register whose word is `word` otherwise:
    /// a read gives `word`'s bits outside `mask`, and inside it the count shifted to `lsb`. A `mask` of all ones is
    /// the whole register.
    #[must_use]
    pub const fn in_field(self, (mask, lsb): (u32, u32), word: u32) -> Self {
        let place = Place::of([lsb as u64, mask as u64, (word & !mask) as u64]);
        Self { place, ..self }
    }

    /// Whether the record has a place: its count goes in a field narrower than the register ([`KIND_PLACED`]).
    #[must_use]
    pub const fn has_place(&self) -> bool {
        self.place.is_some()
    }

    /// The record's words, in the order of [`FormulaRecord::new`] (the order generated code reads them in).
    #[must_use]
    pub const fn words(&self) -> [u64; FORMULA_WORDS] {
        let [lsb, mask, other] = Place::words(self.place);
        [
            self.first,
            self.period.get(),
            self.kbase,
            self.s0,
            self.len.get(),
            self.v0,
            self.base2,
            self.neg,
            lsb,
            mask,
            other,
        ]
    }
}

/// The value of the counter formula `record` at instant `at` ps: what generated code and the slow path compute
/// for a word load of a slot with [`KIND_FORMULA`].
///
/// ```text
/// k     = t >= first ? (t - first) / period + 1 + kbase : kbase        (wrapping)
/// (x,b) = k < s0 ? (k, v0) : ((k - s0) % len, base2)
/// v     = b + (x ^ neg) - neg                                          (low 32 bits)
/// value = mask == all ones ? v : ((v << lsb) & mask) | other           (low 32 bits, lsb modulo 32)
/// ```
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the register's low 32 bits"
)]
pub fn formula_value(record: &FormulaRecord, at: u64) -> u32 {
    let r = record;
    let count = if at >= r.first {
        ((at - r.first) / r.period)
            .wrapping_add(1)
            .wrapping_add(r.kbase)
    } else {
        r.kbase
    };
    let (steps, from) = if count < r.s0 {
        (count, r.v0)
    } else {
        ((count - r.s0) % r.len, r.base2)
    };
    let v = from.wrapping_add(steps ^ r.neg).wrapping_sub(r.neg) as u32;
    match r.place {
        None => v,
        Some(p) => p.put(v),
    }
}

/// The run times of a run with them: `n0` and the processor clock's cycle times, whose denominator `num` is
/// nonzero.
///
/// Its words are `[1, n0, whole, rem, num, excess, base, 0]` ([`RUN_TIMES`], `ok` 1), so the start of a cycle
/// ([`run_time`]) divides by zero neither in Rust nor in generated code, which reads the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunTimes {
    n0: u64,
    whole: u64,
    rem: u64,
    num: NonZeroU64,
    excess: u64,
    base: u64,
}

impl RunTimes {
    /// The run times of `words` (`[ok, n0, whole, rem, num, excess, base, 0]`); `None` for an `ok` of 0 (a run
    /// without them) or a zero `num`.
    #[must_use]
    pub const fn new(words: [u64; RUN_TIMES]) -> Option<Self> {
        let [ok, n0, whole, rem, num, excess, base, _] = words;
        let (true, Some(num)) = (ok != 0, NonZeroU64::new(num)) else {
            return None;
        };
        Some(Self {
            n0,
            whole,
            rem,
            num,
            excess,
            base,
        })
    }

    /// The run times of `n0`, the nonzero denominator `num`, and the other cycle times `[whole, rem, excess,
    /// base]`: the processor clock's, whose denominator is nonzero by its type.
    #[must_use]
    pub const fn of_cycles(n0: u64, num: NonZeroU64, [whole, rem, excess, base]: [u64; 4]) -> Self {
        Self {
            n0,
            whole,
            rem,
            num,
            excess,
            base,
        }
    }

    /// The run's first cycle plus its budget: the access `left` cycles before the budget ends is cycle `n0 -
    /// left`.
    #[must_use]
    pub const fn n0(&self) -> u64 {
        self.n0
    }

    /// The words, in the order of [`RunTimes::new`] (the order generated code reads them in), `ok` 1.
    #[must_use]
    pub const fn words(&self) -> [u64; RUN_TIMES] {
        [
            1,
            self.n0,
            self.whole,
            self.rem,
            self.num.get(),
            self.excess,
            self.base,
            0,
        ]
    }
}

/// The start of cycle `n` of the run times `w` in picoseconds: `n * whole + ceil((n * rem - excess) / num)+ +
/// base`, the processor clock's cycle time. The cycle of an access is `n0 - budget - rest`.
#[must_use]
pub const fn run_time(w: &RunTimes, n: u64) -> u64 {
    let frac = n.wrapping_mul(w.rem);
    let up = if frac <= w.excess {
        0
    } else {
        (frac - w.excess - 1) / w.num.get() + 1
    };
    n.wrapping_mul(w.whole)
        .wrapping_add(up)
        .wrapping_add(w.base)
}

/// One page of an image: 1 024 words.
#[repr(C)]
#[derive(bytemuck::Zeroable)]
pub struct ImagePage([AtomicU32; PAGE_WORDS]);

impl ImagePage {
    /// Word `word` of the page (reduced into the page): a read, for the engine and inspection.
    #[must_use]
    #[inline]
    pub fn word(&self, word: usize) -> u32 {
        self.0[word % PAGE_WORDS].load(Ordering::Relaxed)
    }

    /// Sets word `word` of the page (reduced into the page): a store the engine's mapping serves without the
    /// model.
    #[inline]
    pub fn set_word(&self, word: usize, value: u32) {
        self.0[word % PAGE_WORDS].store(value, Ordering::Relaxed);
    }
}

impl fmt::Debug for ImagePage {
    /// The page's place only: its words are the register block's to show.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImagePage").finish_non_exhaustive()
    }
}

/// The image of a register block of `P` pages.
///
/// It is shared for real, so it is an `Arc`: its owners are the register block (model code), the instance's
/// image registry (the transplant of a restore and of a block assigned whole), and the engine's
/// mapping, whose clone keeps the memory alive for the host addresses generated code bakes. Each holds the one
/// allocation; nothing clones it per access. A slot `s` is word `s % 1024` of page `(s / 1024) % P`: both reduced
/// by constants, so no access panics.
pub struct RegisterImage<const P: usize>(Arc<[ImagePage; P]>);

impl<const P: usize> RegisterImage<P> {
    /// An image of zero words, zeroed in its allocation (never built on the stack first).
    #[must_use]
    pub fn new() -> Self {
        Self(bytemuck::zeroed_arc())
    }

    /// The word at `slot`.
    #[must_use]
    #[inline]
    pub fn get(&self, slot: usize) -> u32 {
        self.cell(slot).load(Ordering::Relaxed)
    }

    /// Sets the word at `slot`.
    #[inline]
    pub fn set(&mut self, slot: usize, value: u32) {
        self.cell(slot).store(value, Ordering::Relaxed);
    }

    /// The word at `slot`, borrowed for a register handle.
    #[inline]
    pub fn word_mut(&mut self, slot: usize) -> ImageWord<'_> {
        ImageWord(self.cell(slot))
    }

    #[inline]
    fn cell(&self, slot: usize) -> &AtomicU32 {
        &self.0[(slot / PAGE_WORDS) % P].0[slot % PAGE_WORDS]
    }

    /// The pages, unsized: the registry's and the engine's form of the same allocation.
    #[must_use]
    pub fn pages(&self) -> Arc<[ImagePage]> {
        Arc::<[ImagePage; P]>::clone(&self.0)
    }

    /// Whether `pages` is this image's allocation.
    #[must_use]
    pub fn is(&self, pages: &Arc<[ImagePage]>) -> bool {
        std::ptr::addr_eq(Arc::as_ptr(&self.0), Arc::as_ptr(pages))
    }
}

impl<const P: usize> Default for RegisterImage<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const P: usize> fmt::Debug for RegisterImage<P> {
    /// The page count: the words are the register block's to show.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegisterImage")
            .field("pages", &P)
            .finish_non_exhaustive()
    }
}

/// One word of an image, borrowed from its [`RegisterImage`] for a register handle.
#[derive(Debug)]
pub struct ImageWord<'a>(&'a AtomicU32);

impl ImageWord<'_> {
    /// The word.
    #[must_use]
    #[inline]
    pub fn get(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }

    /// Sets the word.
    #[inline]
    pub fn set(&mut self, value: u32) {
        self.0.store(value, Ordering::Relaxed);
    }
}

/// The static layout of a register block's image under one descriptor table.
///
/// Per word of the block's extent it names the register there by its view slot, and per register its store mask
/// and the kinds its descriptor allows: the descriptors' part of the allowance. The hooks' part comes with the
/// model's register table, and a register's allowance is what both parts allow.
///
/// Every slot is a `u16`, as an image mapping numbers it: the register block macro writes the extent and each view
/// slot as a `u16` literal, and every slot the layout hands out is one of them or a word of the extent. The extent
/// is the one source of the block's size: the layout reads the table of view slots only below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageLayout {
    /// The words of the extent, and so the first view slot.
    extent: u16,
    /// Per word of the extent: the view slot of the register there (the extent plus its index), 0 for no register;
    /// an entry at or past the extent names nothing.
    views: &'static [u16],
    /// Per register: the bits a store into the image writes (its descriptor's `writable()`).
    masks: &'static [u32],
    /// Per register: the kinds its descriptor allows (`ALLOW_*`).
    allows: &'static [u8],
}

impl ImageLayout {
    /// The layout of an extent of `extent` words with `views` (per word of the extent the view slot of the register
    /// there, `extent` plus its index, 0 for none), `masks`, and `allows` (per register). The layout keeps `views`
    /// only below the extent, the one source of the block's size.
    #[must_use]
    pub const fn new(
        extent: u16,
        views: &'static [u16],
        masks: &'static [u32],
        allows: &'static [u8],
    ) -> Self {
        let views = match views.split_at_checked(extent as usize) {
            Some((inside, _)) => inside,
            None => views,
        };
        Self {
            extent,
            views,
            masks,
            allows,
        }
    }

    /// The words of the extent, which is also the first view slot.
    #[must_use]
    pub const fn extent_words(&self) -> u16 {
        self.extent
    }

    /// The number of registers.
    #[must_use]
    pub const fn registers(&self) -> usize {
        self.masks.len()
    }

    /// The register at word `word` of the extent, if any.
    #[must_use]
    #[inline]
    pub fn register(&self, word: usize) -> Option<usize> {
        self.view_register(self.view_slot(word)?)
    }

    /// The view slot of the register at word `word` of the extent, if any: none at or past the extent, whatever
    /// the table given to [`ImageLayout::new`] holds there.
    #[must_use]
    #[inline]
    pub fn view_slot(&self, word: usize) -> Option<u16> {
        let view = *self.views.get(word)?;
        (view >= self.extent).then_some(view)
    }

    /// The register whose view slot is `slot`, if any: a slot from the extent on, below the extent plus the
    /// registers.
    #[must_use]
    #[inline]
    pub fn view_register(&self, slot: u16) -> Option<usize> {
        let index = usize::from(slot).checked_sub(usize::from(self.extent))?;
        (index < self.registers()).then_some(index)
    }

    /// The store mask of register `index`; 0 for no register.
    #[must_use]
    pub fn mask(&self, index: usize) -> u32 {
        self.masks.get(index).copied().unwrap_or(0)
    }

    /// The allowance of register `index`: the kinds its descriptor allows and the hooks' part `hooks` (per
    /// register) allows; 0 for no register.
    #[must_use]
    #[inline]
    pub fn allowance(&self, index: usize, hooks: &[u8]) -> u8 {
        let allows = self.allows.get(index).copied().unwrap_or(0);
        allows & hooks.get(index).copied().unwrap_or(0)
    }
}

/// A layout of an image of `P` pages: what a register block hands over with its [`RegisterImage<P>`], so a layout
/// never meets an image of another length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizedLayout<const P: usize>(ImageLayout);

impl<const P: usize> SizedLayout<P> {
    /// `layout` for an image of `P` pages.
    #[must_use]
    pub const fn new(layout: ImageLayout) -> Self {
        Self(layout)
    }

    /// The layout.
    #[must_use]
    pub const fn layout(&self) -> &ImageLayout {
        &self.0
    }
}

/// The layout of a register block as a window maps it.
///
/// It is the block part ([`ImageLayout`], static) and the hooks' part of the allowance (per register, `ALLOW_*`):
/// the model's static table, or the instance's own where its parameters rule out a field, built when the instance
/// hands its image over. The engine's mapping reads from it which register each word is, which slot a load sees
/// there, and the store mask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappedLayout {
    block: &'static ImageLayout,
    hooks: Cow<'static, [u8]>,
}

impl MappedLayout {
    /// The layout `block` with the hooks' part `hooks` of its instance's register table.
    #[must_use]
    pub const fn new(block: &'static ImageLayout, hooks: Cow<'static, [u8]>) -> Self {
        Self { block, hooks }
    }

    /// The block part.
    #[must_use]
    pub const fn block(&self) -> &'static ImageLayout {
        self.block
    }

    /// The allowance of register `index` ([`ImageLayout::allowance`] with the hooks' part).
    #[must_use]
    #[inline]
    pub fn allowance(&self, index: usize) -> u8 {
        self.block.allowance(index, &self.hooks)
    }

    /// The slot a word load of word `word` of the extent reads: the view slot of the register there if it has a
    /// read method ([`ALLOW_APART`]), else `word`, its stored word's slot; `None` for a word without a register.
    #[must_use]
    #[inline]
    pub fn load_slot(&self, word: u16) -> Option<u16> {
        let view = self.block.view_slot(usize::from(word))?;
        let index = self.block.view_register(view)?;
        Some(if self.allowance(index) & ALLOW_APART == 0 {
            word
        } else {
            view
        })
    }
}

#[cfg(test)]
#[path = "image_tests.rs"]
mod tests;
