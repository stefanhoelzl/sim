//! The decode-side functions the descriptions share, built at run time (coverage doesn't count `const` evaluation),
//! each against values worked out by hand from its DDI0553 rB.z pseudocode.

#![expect(
    clippy::cognitive_complexity,
    reason = "the tests list their cases as assertions"
)]

use super::helpers::{decode_imm_shift, sign_extend, t32_expand_imm, t32_expand_imm_c};
use super::{Carry, SRType};

#[test]
fn t32_expand_imm_c_replicates_or_rotates_the_byte() {
    assert_eq!(t32_expand_imm_c(0x0AB), Some((0xAB, Carry::Unchanged)));
    assert_eq!(
        t32_expand_imm_c(0x1AB),
        Some((0x00AB_00AB, Carry::Unchanged))
    );
    assert_eq!(
        t32_expand_imm_c(0x2AB),
        Some((0xAB00_AB00, Carry::Unchanged))
    );
    assert_eq!(
        t32_expand_imm_c(0x3AB),
        Some((0xABAB_ABAB, Carry::Unchanged))
    );
    assert_eq!(t32_expand_imm_c(0x000), Some((0, Carry::Unchanged)));
    for unpredictable in [0x100, 0x200, 0x300] {
        assert_eq!(t32_expand_imm_c(unpredictable), None);
    }
    assert_eq!(t32_expand_imm_c(0x4FF), Some((0x7F80_0000, Carry::Clear)));
    assert_eq!(t32_expand_imm_c(0x400), Some((0x8000_0000, Carry::Set)));
    assert_eq!(t32_expand_imm(0x3AB), Some(0xABAB_ABAB));
    assert_eq!(t32_expand_imm(0x200), None);
}

#[test]
fn decode_imm_shift_maps_the_type_and_the_amount() {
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
