//! The rows of the registers' table: their masks, and the interrupts that the board has.

use super::*;

/// A field's mask is its bits, from the last to the first.
#[test]
fn a_fields_mask_is_its_bits() {
    for (last, first, mask) in [(31, 0, u32::MAX), (16, 16, 1 << 16), (20, 12, 0x1F_F000)] {
        assert_eq!(field("X", last, first, Kind::Held).mask(), mask);
    }
}

/// A word implements the bits of the interrupts that the board has, 0 to 125, and of a priority the upper 4; a word
/// past the last interrupt none.
#[test]
fn a_word_implements_the_boards_interrupts() {
    let one = bits(Bank::new("X", 0, 4), &[]);
    let implemented = [0, 2, 3, 4].map(|n| one.implemented(n));
    assert_eq!(implemented, [u32::MAX, u32::MAX, 0x3FFF_FFFF, 0]);
    let system = priorities(Bank::new("X", 0, 1), Need::Scb, &[]);
    assert_eq!(system.implemented(0), 0xF0F0_F0F0);
    let ipr = REGISTERS.iter().find(|r| r.bank.name == "NVIC_IPR");
    let ipr = ipr.expect("the table has it");
    let implemented = [0, 30, 31, 32].map(|n| ipr.implemented(n));
    assert_eq!(implemented, [0xF0F0_F0F0, 0xF0F0_F0F0, 0xF0F0, 0]);
}

/// A name is a register's as the manual writes it: an array's with a number of its own, and no other's with one.
#[test]
fn a_name_is_a_registers_in_one_spelling() {
    for (name, needs) in [
        ("ICSR", Some(Need::Scb)),
        ("ICSR0", None),
        ("NVIC_ISER3", Some(Need::Nvic)),
        ("NVIC_ISER4", None),
        ("NVIC_ISER03", None),
        ("NVIC_ISER+3", None),
        ("NVIC_ISER", None),
        ("SYST_CSRX", None),
    ] {
        assert_eq!(block(name), needs, "{name}");
    }
}

/// A constant starts with its value, and no store changes a bit of it: MVFR0's, the FPU's sizes and operations
/// [100230 r1p0-08 §3.2 p.36].
#[test]
fn a_constant_starts_with_its_value() {
    const FIELDS: &[Field] = &[field("X", 7, 4, Kind::ReadOnly)];
    let one = constant("X", 0x10, 0x40, FIELDS);
    assert_eq!(
        (one.bank.start, one.bank.addr, one.block),
        (0x40, 0x10, Need::Fp)
    );
    assert_eq!(
        (one.of_kind(Kind::ReadOnly, 0), one.of_kind(Kind::Held, 0)),
        (0xF0, 0)
    );
    let mvfr0 = REGISTERS.iter().find(|r| r.bank.name == "MVFR0");
    assert_eq!(mvfr0.map(|r| r.bank.start), Some(0x1011_0021));
}
