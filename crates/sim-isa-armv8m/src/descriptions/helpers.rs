//! The decode-side functions the instructions share, one per DDI0553 rB.z §E2.1 function with logic beyond one op:
//! `const fn`s on numbers.

use sim::desc::{Decode, Decoded, RegNotPc};

use super::{Carry, SRType, SetFlags};

/// `T32ExpandImm_C` without its `carry_in` [DDI0553 rB.z §E2.1.399 p.2078]: the constant and its carry; `None` for
/// the UNPREDICTABLE constants.
pub(crate) const fn t32_expand_imm_c(imm12: u32) -> Option<(u32, Carry)> {
    let byte = imm12 & 0xFF;
    if imm12 >> 10 == 0 {
        let imm32 = match (imm12 >> 8) & 0b11 {
            0b00 => return Some((byte, Carry::Unchanged)),
            0b01 => byte << 16 | byte,
            0b10 => byte << 24 | byte << 8,
            _ => byte << 24 | byte << 16 | byte << 8 | byte,
        };
        if byte == 0 {
            None
        } else {
            Some((imm32, Carry::Unchanged))
        }
    } else {
        let imm32 = (0x80 | (imm12 & 0x7F)).rotate_right(imm12 >> 7);
        let carry = if imm32 >> 31 == 1 {
            Carry::Set
        } else {
            Carry::Clear
        };
        Some((imm32, carry))
    }
}

/// `T32ExpandImm` [DDI0553 rB.z §E2.1.398 p.2078]; `None` for the UNPREDICTABLE constants.
pub(crate) const fn t32_expand_imm(imm12: u32) -> Option<u32> {
    match t32_expand_imm_c(imm12) {
        Some((imm32, _)) => Some(imm32),
        None => None,
    }
}

/// `DecodeImmShift` [DDI0553 rB.z §E2.1.97 p.1959].
pub(crate) const fn decode_imm_shift(sr_type: u32, imm5: u32) -> (SRType, u32) {
    let amount = if imm5 == 0 { 32 } else { imm5 };
    match sr_type & 0b11 {
        0b00 => (SRType::Lsl, imm5),
        0b01 => (SRType::Lsr, amount),
        0b10 => (SRType::Asr, amount),
        _ if imm5 == 0 => (SRType::Rrx, 1),
        _ => (SRType::Ror, imm5),
    }
}

/// Whether an encoding with an S bit sets the flags: always if S is 1, else never.
pub(crate) const fn setflags(s: u32) -> SetFlags {
    if s == 1 {
        SetFlags::Always
    } else {
        SetFlags::Never
    }
}

/// Whether register `r` is SP or the pc, UNPREDICTABLE in most 32-bit encodings [DDI0553 rB.z §C1.4.3 p.468].
pub(crate) const fn sp_or_pc(r: u32) -> bool {
    r == 13 || r == 15
}

/// `SignExtend(x, 32)` of a `bits`-bit `x`, 1 to 32 bits [DDI0553 rB.z §E2.1.382 p.2074].
pub(crate) const fn sign_extend(x: u32, bits: u32) -> u32 {
    let shift = 32 - bits;
    ((x << shift).cast_signed() >> shift).cast_unsigned()
}

/// A register that decoding excludes from being the pc: UNPREDICTABLE if it is.
pub(crate) fn not_pc(n: u32) -> Decoded<RegNotPc> {
    RegNotPc::new(n).ok_or(Decode::Unpredictable)
}

/// The registers `regs`, each UNPREDICTABLE if it is SP or the pc [DDI0553 rB.z §C1.4.3 p.468]: the check and the
/// conversion in one step.
pub(crate) fn not_sp_or_pc<const N: usize>(regs: [u32; N]) -> Decoded<[RegNotPc; N]> {
    let mut out = [RegNotPc::default(); N];
    for (o, r) in out.iter_mut().zip(regs) {
        *o = RegNotPc::new(r)
            .filter(|_| r != 13)
            .ok_or(Decode::Unpredictable)?;
    }
    Ok(out)
}

/// The register of a field of three bits, R0 to R7: never the pc.
pub(crate) fn low(n: u32) -> RegNotPc {
    RegNotPc::new(n & 0b111).unwrap_or_default()
}

/// The stack pointer, R13.
pub(crate) const SP: RegNotPc = match RegNotPc::new(13) {
    Some(sp) => sp,
    None => panic!("13 isn't the pc"),
};

/// The link register, R14.
pub(crate) const LR: RegNotPc = match RegNotPc::new(14) {
    Some(lr) => lr,
    None => panic!("14 isn't the pc"),
};

/// A destination register that may be the pc: the register, 0 for the pc, and whether it is the pc. An operation
/// writes the register only where it isn't the pc.
pub(crate) fn destination(n: u32) -> (RegNotPc, bool) {
    RegNotPc::new(n).map_or((RegNotPc::default(), true), |d| (d, false))
}
