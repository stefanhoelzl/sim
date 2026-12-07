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
