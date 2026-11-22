//! Unit tests of the parameters, cells, and field cells of `#[model]` (the generated code's use is in
//! `tests/model.rs`).

use super::*;
use crate::Size;
use crate::regs::testing::TestRegs;
use crate::regs::{Unmapped, locate};

#[test]
fn a_parameter_reads_its_value() {
    let p = Param::new(7_u8);
    assert_eq!(*p, 7);
    assert_eq!(format!("{p:?}"), "7");
}

#[test]
fn cells_take_and_reset_to_their_values() {
    let mut s: State<u8> = CellInit::init(3);
    CellInit::reset(&mut s, 5);
    assert_eq!(*s, 5);
    let mut stamp: Stamp = CellInit::init(());
    stamp.record();
    assert!(stamp.is_some());
    CellInit::reset(&mut stamp, ());
    assert_eq!(*stamp, None);
}

#[test]
fn field_values_convert_their_bits() {
    assert!(bool::from_bits(1));
    assert_eq!(true.bits(), 1);
    assert_eq!((u8::from_bits(0xAB), 0xAB_u8.bits()), (0xAB, 0xAB));
    assert_eq!(
        (u16::from_bits(0x1234), 0x1234_u16.bits()),
        (0x1234, 0x1234)
    );
    assert_eq!((u32::from_bits(7), 7_u32.bits()), (7, 7));
}

#[test]
fn a_level_is_1_for_high_and_0_for_low() {
    assert_eq!((Level::High.bits(), Level::Low.bits()), (1, 0));
    assert_eq!(
        (Level::from_bits(1), Level::from_bits(0)),
        (Level::High, Level::Low)
    );
    let mut r = TestRegs::default();
    r.store_word(0, 0b10);
    let f = field::<Level, _>(&r, 0, 1, 1);
    assert_eq!(*f, Level::High, "a 1-bit field holding 1");
}

#[test]
fn a_field_cell_reads_and_writes_its_bits_only() {
    let mut r = TestRegs::default();
    r.store_word(2, 0xA5);
    let f = field::<u8, _>(&r, 2, 4, 4);
    assert_eq!((*f, format!("{f:?}")), (0xA, "10".to_owned()));
    let mut m = field_mut::<u8, _>(&mut r, 2, 4, 4);
    assert_eq!(*m, 0xA, "a written cell reads its field");
    *m = 0x3;
    assert_eq!(format!("{m:?}"), "3");
    drop(m);
    assert_eq!(r.word(2), 0x35, "the other field kept");
    *field_mut::<u32, _>(&mut r, 2, 0, 32) = 0xFFFF;
    assert_eq!(r.word(2), 0xFF, "masked to the implemented bits");
}

/// A written field cell stores without the field modes, which rule only the bus: a write-1-to-clear field (`FLAGS`
/// bits 0-7) is set and cleared by assignment.
#[test]
fn a_written_field_cell_stores_without_the_field_modes() {
    let mut r = TestRegs::default();
    *field_mut::<u8, _>(&mut r, 1, 0, 8) = 0x0F;
    assert_eq!(r.word(1), 0x0F, "set");
    *field_mut::<u8, _>(&mut r, 1, 0, 8) = 0x05;
    assert_eq!(r.word(1), 0x05, "a 0 written clears, a 1 sets");
}

#[test]
fn an_element_index_is_its_position() {
    assert_eq!(element(3_usize), 3);
}

#[test]
fn a_reset_keeps_the_kept_bits_and_their_locks() {
    let mut r = TestRegs::default();
    let at = locate::<TestRegs>(0x8, Size::Word, Unmapped::RazWi)
        .unwrap()
        .unwrap();
    r.reg_mut(at.index())
        .write(at.place(0x00FF_0000), at.lanes());
    assert_eq!(r.locked(1), 0x000F_0000);
    reset_word(&mut r, 1, 0, 0x0003_0000, 0);
    assert_eq!((r.word(1), r.locked(1)), (0x0003_0000, 0x0003_0000));
    reset_word(&mut r, 0, 0x55, 0, 0);
    assert_eq!(r.word(0), 0x55, "the reset value");
    reset_word(&mut r, 0, 0x55, 0, 0x0F);
    assert_eq!(r.word(0), 0x50, "an absent field's bits cleared");
}

#[test]
fn the_word_view_reads_and_writes_every_present_field() {
    let mut r = TestRegs::default();
    r.store_word(2, 0xA5);
    assert_eq!(word(&r, 2), 0xA5, "every field");
    set_word(&mut r, 2, 0x3C, 0);
    assert_eq!(r.word(2), 0x3C, "every field written");
    set_word(&mut r, 2, 0xFFFF, 0x0F);
    assert_eq!(
        r.word(2),
        0xFC,
        "an absent field keeps its bits, the rest masked to the implemented ones"
    );
}

#[test]
fn a_reset_takes_the_value_its_parameters_decide_within_the_implemented_bits() {
    let mut r = TestRegs::default();
    reset_word(&mut r, 0, 0xABCD, 0, 0);
    assert_eq!(r.word(0), 0xABCD, "not the descriptor's reset value");
    reset_word(&mut r, 2, 0x1234, 0, 0);
    assert_eq!(r.word(2), 0x34, "only the implemented bits");
    reset_word(&mut r, 2, 0xFF, 0x0F, 0);
    assert_eq!(r.word(2), 0xF4, "the kept bits stay");
}

#[test]
fn an_absent_field_cell_stores_nothing() {
    let mut r = TestRegs::default();
    *field_mut::<u8, _>(&mut r, 2, 4, 4).present(false) = 0x3;
    assert_eq!(r.word(2), 0, "absent: nothing stored");
    *field_mut::<u8, _>(&mut r, 2, 4, 4).present(true) = 0x3;
    assert_eq!(r.word(2), 0x30, "present: stored");
}

#[test]
fn a_group_of_cells_takes_and_resets_to_its_value() {
    type Pin = crate::model::PortNumber<0, 2>;
    let mut g: Each<Pin, State<u8>> = CellInit::init(4);
    let pins: Vec<Pin> = (0..3).filter_map(Pin::from_index).collect();
    *g[pins[1]] = 9;
    assert_eq!(pins.iter().map(|&p| *g[p]).collect::<Vec<_>>(), [4, 9, 4]);
    CellInit::reset(&mut g, 1);
    assert_eq!(pins.iter().map(|&p| *g[p]).collect::<Vec<_>>(), [1, 1, 1]);
}

/// An element's view takes the element's word once and each field cell its bits from it.
#[test]
fn an_element_field_reads_its_bits_of_the_element_s_word() {
    let mut r = TestRegs::default();
    r.store_word(2, 0xA5);
    let word = element_word(&r, 2);
    let cell = element_field::<u8, _>(&r, (2, word), 4, 4);
    assert_eq!((*cell, format!("{cell:?}")), (0xA, "10".to_owned()));
}

/// The cells of a field array in an element's view, indexed by the array's index type, print as their array.
#[test]
fn a_view_s_field_array_is_indexed_by_its_index_type_and_prints_as_its_cells() {
    let cells = ElementFields::<usize, u8, 2>::new([7, 9]);
    assert_eq!((cells[0], cells[1]), (7, 9));
    assert_eq!(format!("{cells:?}"), "[7, 9]");
}
