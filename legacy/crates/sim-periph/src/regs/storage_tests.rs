//! The storage of a register block: reset and zero values, the accessors of words, the words'
//! slots in the register image, the register write in progress, equality, the saved form, and the diagnostic
//! output. Its cells (places, copies, drops) are tested in `track/fields_tests.rs`.

use sim_types::image::ImageLayout;

use super::*;
use crate::regs::testing::{DESCS, TestRegs};

/// The storage of the test block: `DATA` at 0x0 (reset 0x55), `FLAGS` at 0x8 and `DEBUG` at 0xC (implementing
/// bits 0-7); the extent is 4 words, so the view slots start at 4.
type Storage = RegStorage<3, 1>;

fn reset() -> Storage {
    Storage::new::<TestRegs>(&reset_values(&DESCS, &[0, 1, 2]))
}

fn words(s: &Storage) -> [u32; 3] {
    std::array::from_fn(|i| s.value::<TestRegs>(i).bits())
}

#[test]
fn a_reset_storage_holds_the_reset_values_and_a_zero_one_zeros() {
    assert_eq!(reset_values(&DESCS, &[0, 1, 2]), [0x55, 0, 0]);
    assert_eq!(
        reset_values(&DESCS, &[2, 0]),
        [0, 0x55],
        "each word takes its register's reset value"
    );
    assert_eq!(words(&reset()), [0x55, 0, 0]);
    assert_eq!(words(&Storage::new::<TestRegs>(&[0; 3])), [0; 3]);
}

#[test]
fn a_handle_writes_its_word_masked_to_the_implemented_bits() {
    let mut s = reset();
    s.reg_mut::<TestRegs>(2, &DESCS).set_bits(0x1234);
    assert_eq!(words(&s), [0x55, 0, 0x34]);
}

/// A field store writes its bits, masked to the implemented ones, and a field read gives the stored word.
#[test]
fn a_field_store_writes_its_bits_and_a_field_read_gives_the_word() {
    let mut s = reset();
    s.put_field::<TestRegs>(2, 0xF0, 0x1FF0, &DESCS);
    assert_eq!(s.field_bits::<TestRegs>(2, 0xF0), 0xF0);
    s.put_field::<TestRegs>(2, 0xF0, 0xF0, &DESCS);
    assert_eq!(
        words(&s),
        [0x55, 0, 0xF0],
        "a store of the same bits changes nothing"
    );
}

/// The stores of the word of a register write in progress fold into it: the word keeps its value, the last store
/// of a field wins (also one back to the value before), and a handle's stores fold over the bits it wrote.
#[test]
fn the_stores_of_a_register_write_in_progress_fold_into_it() {
    let mut s = reset();
    s.begin_write(0);
    s.put_field::<TestRegs>(0, 0xF0, 0xA0, &DESCS);
    s.put_field::<TestRegs>(0, 0xF0, 0x50, &DESCS);
    s.reg_mut::<TestRegs>(0, &DESCS).set_bits(0x1234_5678);
    s.put_field::<TestRegs>(0, 0xFF, 0x55, &DESCS);
    s.put_field::<TestRegs>(2, 0xF, 0x3, &DESCS);
    assert_eq!(
        words(&s),
        [0x55, 0, 0x3],
        "the word in progress keeps its value, another is stored"
    );
    assert_eq!(s.end_write(), (0x1234_5655, u32::MAX));
}

/// The end of a register write leaves none in progress: a store after it stores at once.
#[test]
fn after_the_end_of_a_register_write_a_store_stores_at_once() {
    let mut s = reset();
    s.begin_write(0);
    s.put_field::<TestRegs>(0, 0x3, 0x3, &DESCS);
    assert_eq!(s.end_write(), (0x3, 0x3));
    s.put_field::<TestRegs>(0, 0x1, 0x0, &DESCS);
    assert_eq!(words(&s)[0], 0x54, "`DATA` 0x55 with bit 0 cleared");
    assert_eq!(s.end_write(), (0, 0), "nothing folded");
}

/// A reset through a handle on the word of a register write in progress folds the bits it resets.
#[test]
fn a_reset_in_a_register_write_folds_the_bits_it_resets() {
    let mut s = reset();
    s.reg_mut::<TestRegs>(0, &DESCS).set_bits(0xFFFF);
    s.begin_write(0);
    s.reg_mut::<TestRegs>(0, &DESCS).reset(0x55, 0xFF00);
    assert_eq!(words(&s)[0], 0xFFFF, "the word keeps its value");
    assert_eq!(s.end_write(), (0x55, !0xFF00));
}

/// The bus write of byte 2 of `FLAGS` (write-once bits 16-19, read-write bits 20-23): 0xA5.
fn bus_write_of_flags_byte_2(s: &mut Storage) -> RegMut<'_> {
    let mut flags = s.reg_mut::<TestRegs>(1, &DESCS);
    let _ = flags.write(0x00A5_0000, 0x00FF_0000);
    flags
}

/// A bus write through a handle on the word of a register write in progress folds the lanes it wrote when the
/// handle drops; a discarded handle folds nothing. Each case starts from reset, with no write-once lock.
#[test]
fn a_bus_write_on_the_word_of_a_register_write_folds_its_lanes() {
    let mut s = reset();
    s.begin_write(1);
    drop(bus_write_of_flags_byte_2(&mut s));
    assert_eq!(words(&s)[1], 0, "the word keeps its value");
    assert_eq!(s.end_write(), (0x00A5_0000, 0x00FF_0000), "dropped");
    let mut s = reset();
    s.begin_write(1);
    bus_write_of_flags_byte_2(&mut s).discard();
    assert_eq!(s.end_write(), (0, 0), "discarded");
    assert_eq!(words(&s)[1], 0);
}

/// The visitor of the tests: the words of the handed image at `slots`, and its layout.
struct Seen<'a> {
    slots: &'a [usize],
    words: Vec<u32>,
    layout: Option<&'static ImageLayout>,
}

impl ImageVisitor for Seen<'_> {
    fn image<const P: usize>(
        &mut self,
        image: &sim_types::image::RegisterImage<P>,
        layout: &'static SizedLayout<P>,
    ) {
        self.words = self.slots.iter().map(|&s| image.get(s)).collect();
        self.layout = Some(layout.layout());
    }
}

fn image_words(s: &Storage, slots: &[usize]) -> Vec<u32> {
    let layout = &crate::regs::testing::LAYOUT;
    let mut seen = Seen {
        slots,
        words: Vec::new(),
        layout: None,
    };
    s.visit_image(layout, &mut seen);
    assert_eq!(
        seen.layout,
        Some(layout.layout()),
        "the image comes with its layout"
    );
    seen.words
}

/// The register at offset `o` is stored at slot `o / 4`, and the view slots after the extent are no
/// register's stored word.
#[test]
fn every_word_is_stored_at_its_offset_over_four() {
    let mut s = reset();
    s.reg_mut::<TestRegs>(2, &DESCS).set_bits(0x9);
    assert_eq!(
        image_words(&s, &[0, 1, 2, 3, 4, 5, 6]),
        [0x55, 0, 0, 0x9, 0, 0, 0]
    );
}

#[test]
fn storages_are_equal_by_their_words_and_locks() {
    let mut s = reset();
    assert!(s.same::<TestRegs>(&reset()));
    assert!(
        s.copy::<TestRegs>().same::<TestRegs>(&s),
        "a copy has the same words"
    );
    s.reg_mut::<TestRegs>(1, &DESCS).set_bits(0x9);
    assert!(!s.same::<TestRegs>(&reset()));
    let mut locked = reset();
    let _ = locked.reg_mut::<TestRegs>(1, &DESCS).write(0, 0xFFFF_FFFF);
    assert!(
        !locked.same::<TestRegs>(&reset()),
        "the write-once locks differ"
    );
}

#[test]
fn a_copy_has_an_image_of_its_own() {
    let s = reset();
    let mut copy = s.copy::<TestRegs>();
    copy.reg_mut::<TestRegs>(0, &DESCS).set_bits(0x7);
    assert_eq!((words(&s)[0], words(&copy)[0]), (0x55, 0x7));
}

/// The test block's saved form, as a generated block's.
struct Saving<'a>(&'a Storage);

impl Serialize for Saving<'_> {
    fn serialize<Z: serde::Serializer>(&self, serializer: Z) -> Result<Z::Ok, Z::Error> {
        self.0.save::<TestRegs, Z>(serializer)
    }
}

/// The test block read back, as a generated block's.
struct Loaded(Storage);

impl<'de> Deserialize<'de> for Loaded {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Storage::load::<TestRegs, D>(deserializer).map(Self)
    }
}

/// The serialized form before the register image: the words and locks as arrays.
#[derive(Serialize)]
struct Before {
    #[serde(with = "crate::serde_array")]
    words: [u32; 3],
    #[serde(with = "crate::serde_array")]
    locked: [u32; 3],
}

/// The snapshot format is unchanged: the words and locks in storage order, byte for byte as before the image,
/// and they read back into an image of their own.
#[test]
fn the_saved_form_is_the_words_and_locks_in_storage_order() {
    let mut s = reset();
    s.reg_mut::<TestRegs>(1, &DESCS).set_bits(0x3);
    let bytes = crate::state::encode(&Saving(&s));
    let before = Before {
        words: [0x55, 0x3, 0],
        locked: [0; 3],
    };
    assert_eq!(bytes, crate::state::encode(&before));
    let Loaded(back) = crate::state::decode(&bytes).expect("reads back");
    assert!(back.same::<TestRegs>(&s));
    assert_eq!(image_words(&back, &[0, 2, 3]), [0x55, 0x3, 0]);
    let short = crate::state::decode::<Loaded>(&bytes[..bytes.len() - 1]);
    assert!(short.is_err(), "a cut saved form reads back nothing");
}

/// The test block's diagnostic output, as a generated block's.
struct Shown<'a>(&'a Storage);

impl fmt::Debug for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.debug::<TestRegs>("TestRegs", f)
    }
}

#[test]
fn the_debug_output_shows_the_words_and_locks() {
    assert_eq!(
        format!("{:?}", Shown(&reset())),
        "TestRegs { words: [85, 0, 0], locked: [0, 0, 0], .. }"
    );
    assert_eq!(
        format!("{:?}", reset()),
        "RegStorage { locked: [0, 0, 0], .. }",
        "the storage alone knows no slots"
    );
}

#[test]
fn a_block_s_fields_are_numbered_consecutively_and_no_run_crosses_a_dirty_word() {
    assert!(!super::has_runs(&[1, 1, 0x10]), "one field per word");
    assert!(!super::has_runs(&[]));
    assert!(super::has_runs(&[1, 0x81]), "a word of two fields");
    let (cells, count) = super::layout::<5>(&[0x81, 1, u32::MAX, 1, u32::MAX]);
    assert_eq!(
        cells.map(|w| (w.first, w.run)),
        [(0, 0b11), (2, 1), (3, u32::MAX), (35, 1), (64, u32::MAX)],
        "the last run would cross bit 64: it starts at the next word"
    );
    assert_eq!(count, 96);
}

/// A word's cell is as small as a word cell was: the places of its block's cells and a reference to its entry in
/// the block's table, so a register handle copies no more.
#[test]
fn a_word_s_cell_takes_16_bytes() {
    assert_eq!(size_of::<crate::regs::WordCell>(), 16);
    assert_eq!(size_of::<crate::CellSpan>(), 8);
}
