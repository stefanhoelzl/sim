//! The tables of a block's image layout and the image registry's registration.

use super::*;
use crate::regs::{FieldModes, RegisterBlock};

/// One register in the last word before the page edge: 1 023 stored words and one view slot fill one page.
macro_rules! edge_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            EDGE @ 0xFF8 reset 0x0 { EDGE @ 0:8 rw; }
        } }
    };
}

/// A model of the register at the page edge.
#[sim_regs_macro::model(regs = edge_regs)]
mod edge {
    /// The description of the model.
    pub struct Edge {}

    struct Model {}
}

/// One register a word further: 1 024 stored words and one view slot need a second page.
macro_rules! past_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            PAST @ 0xFFC reset 0x0 { PAST @ 0:8 rw; }
        } }
    };
}

/// A model of the register past the page edge.
#[sim_regs_macro::model(regs = past_regs)]
mod past {
    /// The description of the model.
    pub struct Past {}

    struct Model {}
}

/// The register blocks of the two models.
type EdgeRegs = edge::__EdgeBlock;
type PastRegs = past::__PastBlock;

/// The pages of block `B` by the rule of the register image, from the page size of `sim-types`: its stored words
/// (`EXTENT / 4`) and one view slot per register, at least one page.
fn pages_by_rule<B: RegisterBlock>() -> usize {
    (B::EXTENT as usize / 4 + B::COUNT)
        .div_ceil(sim_types::image::PAGE_WORDS)
        .max(1)
}

/// The register block of a `#[model]` model counts its pages with the page size of the image itself: at the page
/// edge, one word more takes a second page.
#[test]
fn a_block_has_the_pages_of_its_stored_words_and_view_slots_at_the_page_edge() {
    assert_eq!((EdgeRegs::EXTENT, PastRegs::EXTENT), (0xFFC, 0x1000));
    assert_eq!((EdgeRegs::IMAGE_PAGES, pages_by_rule::<EdgeRegs>()), (1, 1));
    assert_eq!((PastRegs::IMAGE_PAGES, pages_by_rule::<PastRegs>()), (2, 2));
}

/// A plain register, a register with a read-clear bit, a write-once register, and a plain register with read-only
/// bits; each plain exactly when it has no write-only, write-modifying, or write-once bits.
const DESCS: [RegDesc; 4] = [
    RegDesc {
        implemented: 0xFF,
        ..RegDesc::TEMPLATE
    },
    RegDesc {
        offset: 0x4,
        modes: FieldModes {
            rc: 0x1,
            ..FieldModes::NONE
        },
        plain: false,
        ..RegDesc::TEMPLATE
    },
    RegDesc {
        offset: 0x8,
        modes: FieldModes {
            wonce: 0x1,
            ..FieldModes::NONE
        },
        plain: false,
        ..RegDesc::TEMPLATE
    },
    RegDesc {
        offset: 0xC,
        implemented: 0xF,
        modes: FieldModes {
            ro: 0x3,
            ..FieldModes::NONE
        },
        ..RegDesc::TEMPLATE
    },
];

#[test]
fn the_words_of_an_extent_name_the_register_stored_there() {
    assert_eq!(
        image_words::<5, 3>(&[(0, 5), (2, 6), (4, 7)]),
        [5, 0, 6, 0, 7]
    );
    assert_eq!(image_words::<2, 0>(&[]), [0, 0]);
}

#[test]
fn the_store_mask_of_a_register_is_its_writable_bits() {
    let masks = image_masks(&DESCS);
    assert_eq!(masks, DESCS.map(|d| d.writable()));
    assert_eq!((masks[0], masks[3]), (0xFF, 0xC));
}

#[test]
fn the_descriptors_allow_reads_without_read_actions_and_stores_into_plain_registers_without_write_once_bits()
 {
    let reads = ALLOW_LOAD | ALLOW_VIEW | ALLOW_FORMULA;
    assert_eq!(
        image_allows(&DESCS),
        [
            reads | ALLOW_STORE | ALLOW_APART,
            ALLOW_APART,
            reads | ALLOW_APART,
            reads | ALLOW_STORE | ALLOW_APART,
        ]
    );
}

/// A register with a write-only bit (so no plain one, by the descriptor rule) reads its stored word with that bit
/// cleared, so a load from the image would answer differently: no load, while a view or a formula (the read
/// method's value) stays allowed; beside a plain register and one with a read action (one table, so one copy of
/// the rule runs every case).
#[test]
fn a_register_with_a_write_only_bit_allows_no_load() {
    let write_only = RegDesc {
        modes: FieldModes {
            wo: 0x2,
            ..FieldModes::NONE
        },
        plain: false,
        ..RegDesc::TEMPLATE
    };
    let reads = ALLOW_LOAD | ALLOW_VIEW | ALLOW_FORMULA;
    assert_eq!(
        image_allows(&[write_only, DESCS[0], DESCS[1]]),
        [
            ALLOW_VIEW | ALLOW_FORMULA | ALLOW_APART,
            reads | ALLOW_STORE | ALLOW_APART,
            ALLOW_APART
        ]
    );
}

/// The table of the words of the blocks of these tests: fields at bits 0 and 4, two cells each.
static TABLE: [WordFields; 3] = [
    WordFields::of(0, 0x11),
    WordFields::of(2, 0x11),
    WordFields::of(64, 0x11),
];
/// Registers 0 to 2 have their words in `TABLE`; register 3 is served by read methods and has none.
const WORDS: WordCells = |index| TABLE.get(index);

#[test]
fn the_first_placing_visit_registers_each_block_and_a_visit_without_images_reaches_none() {
    let (a, b) = (RegisterImage::<2>::new(), RegisterImage::<1>::new());
    let mut registry = ImageRegistry::default();
    Images::off().image(&a, (3, WORDS));
    let mut images = Images::placing(&mut registry);
    images.image(&a, (3, WORDS));
    images.image(&b, (7, WORDS));
    let entries = registry.entries();
    assert_eq!(entries.len(), 2);
    assert!(a.is(&entries[0]) && b.is(&entries[1]));
    let firsts = [a.pages(), b.pages()].map(|pages| registry.word_cells(&pages, 2));
    assert_eq!(
        firsts,
        [Some((67, &TABLE[2])), Some((71, &TABLE[2]))],
        "word 2 of each block, from its first cell"
    );
    assert_eq!(
        registry.word_cells(&a.pages(), 3),
        None,
        "a served register has no word"
    );
    assert_eq!(
        registry.word_cells(&RegisterImage::<1>::new().pages(), 0),
        None
    );
    let mut again = Images::placing(&mut registry);
    again.image(&a, (3, WORDS));
    again.image(&b, (7, WORDS));
    assert_eq!(
        registry.entries().len(),
        2,
        "a placed block stays registered"
    );
}
