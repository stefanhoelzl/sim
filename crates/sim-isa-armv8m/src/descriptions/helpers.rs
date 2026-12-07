//! The decode-side values the instructions share that no field holds: `SignExtend` of an offset some encodings
//! assemble from several fields, and the registers SP and LR.

use sim::desc::RegNotPc;

/// `SignExtend(x, 32)` of a `bits`-bit `x`, 1 to 32 bits [DDI0553 rB.z §E2.1.382 p.2074].
pub(crate) const fn sign_extend(x: u32, bits: u32) -> u32 {
    let shift = 32 - bits;
    ((x << shift).cast_signed() >> shift).cast_unsigned()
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
