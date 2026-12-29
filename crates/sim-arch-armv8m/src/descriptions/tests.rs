//! The decode-side functions the descriptions share, the field types' and the free ones, built at run time (coverage
//! doesn't count `const` evaluation), each against values worked out by hand from its DDI0553 rB.z pseudocode.

#![expect(
    clippy::cognitive_complexity,
    reason = "the tests list their cases as assertions"
)]

use sim::desc::Field;

use super::helpers::sign_extend;
use super::{Carry, SRType};
use crate::Armv8m;
use crate::fields::{ModImm, ShiftAmount, ShiftType};

/// The field of type `T` and `W` bits whose bits are `bits`.
fn field<T: Field<Armv8m, W>, const W: u32>(bits: u32) -> T {
    T::from_bits(bits)
}

/// `T32ExpandImm_C` of `imm12`.
fn expand_c(imm12: u32) -> Option<(u32, Carry)> {
    field::<ModImm, 12>(imm12).expand_c()
}

#[test]
fn a_modified_immediate_replicates_or_rotates_its_byte() {
    assert_eq!(expand_c(0x0AB), Some((0xAB, Carry::Unchanged)));
    assert_eq!(expand_c(0x1AB), Some((0x00AB_00AB, Carry::Unchanged)));
    assert_eq!(expand_c(0x2AB), Some((0xAB00_AB00, Carry::Unchanged)));
    assert_eq!(expand_c(0x3AB), Some((0xABAB_ABAB, Carry::Unchanged)));
    assert_eq!(expand_c(0x000), Some((0, Carry::Unchanged)));
    for unpredictable in [0x100, 0x200, 0x300] {
        assert_eq!(expand_c(unpredictable), None);
    }
    assert_eq!(expand_c(0x4FF), Some((0x7F80_0000, Carry::Clear)));
    assert_eq!(expand_c(0x400), Some((0x8000_0000, Carry::Set)));
    assert_eq!(field::<ModImm, 12>(0x3AB).expand(), Some(0xABAB_ABAB));
    assert_eq!(field::<ModImm, 12>(0x200).expand(), None);
}

/// `DecodeImmShift` of `sr_type` and `imm5`.
fn decode_imm_shift(sr_type: u32, imm5: u32) -> (SRType, u32) {
    field::<ShiftType, 2>(sr_type).decode(field::<ShiftAmount, 5>(imm5))
}

#[test]
fn a_shift_type_decodes_with_its_amount() {
    assert_eq!(decode_imm_shift(0, 0), (SRType::Lsl, 0));
    assert_eq!(decode_imm_shift(0, 5), (SRType::Lsl, 5));
    assert_eq!(decode_imm_shift(1, 0), (SRType::Lsr, 32));
    assert_eq!(decode_imm_shift(1, 3), (SRType::Lsr, 3));
    assert_eq!(decode_imm_shift(2, 0), (SRType::Asr, 32));
    assert_eq!(decode_imm_shift(2, 7), (SRType::Asr, 7));
    assert_eq!(decode_imm_shift(3, 0), (SRType::Rrx, 1));
    assert_eq!(decode_imm_shift(3, 4), (SRType::Ror, 4));
}

#[test]
fn sign_extend_copies_the_top_bit() {
    assert_eq!(sign_extend(0x80, 8), 0xFFFF_FF80);
    assert_eq!(sign_extend(0x7F, 8), 0x7F);
    assert_eq!(sign_extend(0x100, 9), 0xFFFF_FF00);
    assert_eq!(sign_extend(0x8000_0000, 32), 0x8000_0000);
}

/// A word whose `Rn` 1111 is a SEE of the literal form decodes as the literal form, by the tables: the unprivileged
/// loads (LDRT's [DDI0553 rB.z §C2.4.102 p.712], and its siblings'), the loads' register forms, the memory hints'
/// register and negative forms [§C2.4.140 p.788, §C2.4.141 p.790], and the reserved hints of their shapes
/// [§C2.3.7.8 p.520]; another `Rn` stays the encoding's own.
#[test]
fn an_rn_of_1111_is_the_literal_forms() {
    let found = |hw1, hw2| {
        let (i, e) = super::TABLES.lookup32(hw1, hw2).expect("the word decodes");
        (i.name(), e.name())
    };
    let literal = [
        ((0xF85F, 0x0E01), ("LDR (literal)", "T2")),
        ((0xF81F, 0x0E01), ("LDRB (literal)", "T1")),
        ((0xF83F, 0x0E01), ("LDRH (literal)", "T1")),
        ((0xF91F, 0x0E01), ("LDRSB (literal)", "T1")),
        ((0xF93F, 0x0E01), ("LDRSH (literal)", "T1")),
        ((0xF85F, 0x0012), ("LDR (literal)", "T2")),
        ((0xF81F, 0x0012), ("LDRB (literal)", "T1")),
        ((0xF83F, 0x0012), ("LDRH (literal)", "T1")),
        ((0xF91F, 0x0012), ("LDRSB (literal)", "T1")),
        ((0xF93F, 0x0012), ("LDRSH (literal)", "T1")),
        ((0xF81F, 0xFC01), ("PLD (literal)", "T1")),
        ((0xF81F, 0xF001), ("PLD (literal)", "T1")),
        ((0xF83F, 0xF001), ("PLD (literal)", "T1")),
        ((0xF91F, 0xFC01), ("PLI (immediate, literal)", "T3")),
        ((0xF91F, 0xF001), ("PLI (immediate, literal)", "T3")),
        ((0xF93F, 0xF001), ("Reserved hint", "LITERAL")),
        ((0xF93F, 0xFC01), ("Reserved hint", "LITERAL")),
    ];
    for ((hw1, hw2), want) in literal {
        assert_eq!(found(hw1, hw2), want, "{hw1:04x} {hw2:04x}");
    }
    assert_eq!(found(0xF852, 0x0E01), ("LDRT", "T1"));
    assert_eq!(found(0xF852, 0x0012), ("LDR (register)", "T2"));
    assert_eq!(found(0xF812, 0xFC01), ("PLD, PLDW (immediate)", "T2"));
}

/// A base its encoding SEEs at 1111 is a register other than the pc without a check: R0 to R14.
#[test]
fn a_seen_base_is_a_register_other_than_the_pc() {
    use crate::fields::BaseNotPc;
    for n in 0..15 {
        assert_eq!(field::<BaseNotPc, 4>(n).reg().number(), n);
    }
}

/// The entries that the decode tables are built from are the described instructions', in their order.
#[test]
fn the_entries_are_those_of_the_described_instructions() {
    let entries = super::entries(super::DESCRIBED);
    for (k, (entry, (described, _))) in entries.into_iter().zip(super::DESCRIBED).enumerate() {
        assert!(core::ptr::eq(entry, described), "{k}");
    }
}
