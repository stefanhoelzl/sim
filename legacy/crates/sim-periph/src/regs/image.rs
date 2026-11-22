//! The register image of a block on the framework's side: the static tables a model's register block
//! builds for its layout ([`sim_types::image::ImageLayout`]), the visit that hands a block's
//! typed image and layout over ([`ImageVisitor`]), and the instance's image registry, which keeps every block's
//! image for the model's life.

use std::sync::Arc;

use sim_types::image::{
    ALLOW_APART, ALLOW_FORMULA, ALLOW_LOAD, ALLOW_STORE, ALLOW_VIEW, ImagePage, RegisterImage,
    SizedLayout,
};

use super::{RegDesc, WordFields};

/// The visit of a register block's image with its layout ([`super::RegisterBlock::visit_image`]): generic over
/// the page count, so the image and its layout stay one pair.
pub trait ImageVisitor {
    /// Visits the image `image` of `P` pages with its layout `layout`.
    fn image<const P: usize>(&mut self, image: &RegisterImage<P>, layout: &'static SizedLayout<P>);
}

/// Per word of an extent of `E` words, the view slot of the register at that word, 0 for none: the words part of a
/// block's layout ([`sim_types::image::ImageLayout`]).
///
/// It comes from the slots `slots` of the block's registers, a register served by read methods too: per register
/// the slot of its stored word (`offset / 4`) and its view slot, both `u16` literals of the register block macro.
///
/// # Panics
/// At compile time (the tables are constants), if a register lies beyond `E` words.
#[must_use]
pub const fn image_words<const E: usize, const N: usize>(slots: &[(u16, u16); N]) -> [u16; E] {
    let mut words = [0; E];
    let mut i = 0;
    while i < N {
        let (word, view) = slots[i];
        words[word as usize] = view;
        i += 1;
    }
    words
}

/// Per register of `descs`, the store mask of an image store: its `writable()` bits.
#[must_use]
pub const fn image_masks<const N: usize>(descs: &[RegDesc; N]) -> [u32; N] {
    let mut masks = [0; N];
    let mut i = 0;
    while i < N {
        masks[i] = descs[i].writable();
        i += 1;
    }
    masks
}

/// Per register of `descs`, the kinds its descriptor allows: the descriptors' part of the allowance.
///
/// A view and a formula need a register without read actions (rc/rs bits), a load also without write-only bits (a
/// read gives the stored word with them cleared, so the stored word is no load's answer), a store a plain
/// register without write-once bits; the view slot apart is always allowed.
#[must_use]
pub const fn image_allows<const N: usize>(descs: &[RegDesc; N]) -> [u8; N] {
    let mut allows = [0; N];
    let mut i = 0;
    while i < N {
        let desc = &descs[i];
        let reads = match (desc.storage_read_class().mutates, desc.modes.wo) {
            (true, _) => 0,
            (false, 0) => ALLOW_LOAD | ALLOW_VIEW | ALLOW_FORMULA,
            (false, _) => ALLOW_VIEW | ALLOW_FORMULA,
        };
        let stores = if desc.plain && desc.modes.wonce == 0 {
            ALLOW_STORE
        } else {
            0
        };
        allows[i] = reads | stores | ALLOW_APART;
        i += 1;
    }
    allows
}

/// The images of an instance's register blocks, in visit order, in the form the engine maps them
/// (`Arc<[ImagePage]>`): the registered images.
///
/// The first placing visit of a block registers its image; the block keeps it for the model's life, as a
/// `#[model]` reset writes the block's words in place and a restore takes the saved words into the block's own image
/// (`RegisterBlock::restore`).
#[derive(Debug, Default)]
pub(crate) struct ImageRegistry {
    entries: Vec<Arc<[ImagePage]>>,
    /// Per entry: the local id of the block's first cell (of its storage index 0), and the cells of each word
    /// from it ([`WordCells`]).
    firsts: Vec<(u32, WordCells)>,
}

impl ImageRegistry {
    /// The registered images, in visit order.
    pub(crate) fn entries(&self) -> &[Arc<[ImagePage]>] {
        &self.entries
    }

    /// The local id of the first cell of the word of register `index` of the block whose registered image is
    /// `image`, and the word's entry in its block's table; `None` for an image of no block of the model and for a
    /// register served by read methods, which has no word.
    pub(crate) fn word_cells(
        &self,
        image: &Arc<[ImagePage]>,
        index: usize,
    ) -> Option<(u32, &'static WordFields)> {
        let mut registered = self.entries.iter().zip(&self.firsts);
        let (_, &(first, cells)) = registered.find(|(e, _)| Arc::ptr_eq(e, image))?;
        let word = cells(index)?;
        Some((first + word.first, word))
    }
}

/// The entry of the storage word of register `index` in its block's table, `None` for a register served by read
/// methods ([`super::RegStorage`]).
pub(crate) type WordCells = fn(usize) -> Option<&'static WordFields>;

/// The images of one visit of a model: none (a visit that takes the cells out of the row) or a placing visit.
#[derive(Debug)]
pub(crate) struct Images<'a> {
    registry: Option<&'a mut ImageRegistry>,
    /// The index of the next block in visit order.
    next: usize,
}

impl<'a> Images<'a> {
    /// A visit that does not reach the images.
    pub(crate) const fn off() -> Self {
        Self {
            registry: None,
            next: 0,
        }
    }

    /// A placing visit: registers each new block's image.
    pub(crate) const fn placing(registry: &'a mut ImageRegistry) -> Self {
        Self {
            registry: Some(registry),
            next: 0,
        }
    }

    /// Visits the image of the next block, whose first cell has the local id `first` and whose words have the cells
    /// `cells` from there (both fixed by the model type, so the registration keeps them); a block registered before
    /// keeps its entry.
    pub(crate) fn image<const P: usize>(
        &mut self,
        image: &RegisterImage<P>,
        (first, cells): (u32, WordCells),
    ) {
        let Some(registry) = self.registry.as_deref_mut() else {
            return;
        };
        let k = self.next;
        self.next += 1;
        if registry.entries.get(k).is_none() {
            registry.entries.push(image.pages());
            registry.firsts.push((first, cells));
        }
    }
}

#[cfg(test)]
#[path = "image_tests.rs"]
mod tests;
