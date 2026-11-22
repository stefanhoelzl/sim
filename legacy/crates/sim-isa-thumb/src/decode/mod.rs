//! Instruction decoder: T16 and T32 Armv8-M Mainline + DSP encodings (DDI0553 rB.z §C2) into [`Instr`].
//!
//! UNPREDICTABLE register uses decode as [`Instr::Undefined`]: the Cortex-M33 raises UNDEFINSTR for them
//! (100230 r1p0-08 §C.2, §C.3, §C.11; crates/sim-cortex-m/spec/ref/instruction-set.md §3), except where the TRM specifies a
//! behavior (LDM/STM register lists, writeback into a transferred register), which the translator follows.
//! Should-be bits are ignored (reading A of the open point in instruction-set.md §4).

mod t16;
mod t32_ctrl;
mod t32_dp;
mod t32_fp;
mod t32_mem;
mod t32_mul;

use crate::ids::{Gpr, Width};
use crate::instr::{Decoded, Instr, Shift};

/// Whether `hw1` starts a 32-bit instruction (DDI0553 rB.z §C2.1 p.478).
pub(crate) const fn is_wide(hw1: u16) -> bool {
    hw1 >> 11 >= 0b11101
}

/// Decodes the instruction starting with `hw1` (`hw2` is the second halfword of a 32-bit instruction and
/// ignored otherwise); `in_it` = `InITBlock()` for the 16-bit flag-setting rule.
pub(crate) fn decode(hw1: u16, hw2: u16, in_it: bool) -> Decoded {
    if is_wide(hw1) {
        Decoded {
            instr: t32(u32::from(hw1) << 16 | u32::from(hw2)),
            width: Width::Wide,
        }
    } else {
        Decoded {
            instr: t16::decode(u32::from(hw1), in_it),
            width: Width::Narrow,
        }
    }
}

/// T32 top level (DDI0553 rB.z §C2.3 p.489); `w` = hw1:hw2.
fn t32(w: u32) -> Instr {
    let op1 = field(w, 28, 27);
    let op2 = field(w, 26, 20);
    match (op1, op2 >> 6, bit(w, 15)) {
        (0b01 | 0b11, 1, _) => coprocessor(w),
        (0b01, _, _) if op2 & 0b110_0100 == 0 => t32_mem::multiple(w),
        (0b01, _, _) if op2 & 0b110_0100 == 0b000_0100 => t32_mem::dual_exclusive(w),
        (0b01, _, _) => t32_dp::shifted_reg(w),
        (0b10, _, true) => t32_ctrl::branch_misc(w),
        (0b10, _, false) if op2 & 0b010_0000 == 0 => t32_dp::modified_imm(w),
        (0b10, _, false) => t32_dp::plain_imm(w),
        _ => t32_op1_11(w, op2),
    }
}

/// T32 with op1 = 11, op2\[6\] = 0: load/store single, data processing (register), multiplies.
fn t32_op1_11(w: u32, op2: u32) -> Instr {
    match op2 >> 4 {
        0b000 | 0b001 if op2 & 0b111_0001 == 0 => t32_mem::store_single(w),
        0b000 | 0b001 if op2 & 0b110_0001 == 1 => t32_mem::load_single(w),
        0b010 => t32_dp::register(w),
        0b011 if op2 & 0b000_1000 == 0 => t32_mul::multiply(w),
        0b011 => t32_mul::long_multiply(w),
        _ => Instr::Undefined,
    }
}

/// Coprocessor, floating-point and vector space (DDI0553 rB.z §C2.3.1 p.489): CP10/CP11 are FP; the other
/// coprocessors (CP0-CP7 and CDE included) are not present and raise NOCP (crates/sim-isa-thumb/README.md "Floating point", fp-and-stack-limit.md "Decisions").
/// op1 = 11xxxx (hw1 = 0xEF.. / 0xFF..) is not coprocessor space on Armv8.0-M without MVE: UNDEFINED. With
/// T = 1, the CP10/CP11 encodings are the Armv8 FP extensions (`VSEL`, `VMAXNM`, `VRINT*`, `VCVT*` directed);
/// the other encodings raise NOCP, else UNDEFINED.
fn coprocessor(w: u32) -> Instr {
    if field(w, 25, 24) == 0b11 {
        Instr::Undefined
    } else if field(w, 11, 9) != 0b101 {
        Instr::NoCp
    } else if bit(w, 28) {
        Instr::Fp(t32_fp::unconditional(w))
    } else {
        Instr::Fp(t32_fp::decode(w))
    }
}

/// Bits `hi..=lo` of `w`.
const fn field(w: u32, hi: u32, lo: u32) -> u32 {
    (w >> lo) & ((1 << (hi - lo + 1)) - 1)
}

/// The low 8 bits of `x` (decoder fields of at most 8 bits).
const fn low8(x: u32) -> u8 {
    (x & 0xFF) as u8
}

/// The low 16 bits of `x` (register lists, 16-bit immediates).
const fn low16(x: u32) -> u16 {
    (x & 0xFFFF) as u16
}

/// Bit `n` of `w`.
const fn bit(w: u32, n: u32) -> bool {
    (w >> n) & 1 == 1
}

/// The register in bits `lo + 3..=lo` of `w`.
const fn reg(w: u32, lo: u32) -> Gpr {
    Gpr::new(w >> lo)
}

/// SP or PC (`BadReg`).
const fn bad(r: Gpr) -> bool {
    matches!(r.index(), 13 | 15)
}

/// PC.
const fn is_pc(r: Gpr) -> bool {
    r.index() == 15
}

/// `instr`, or `Undefined` if `unpredictable`.
const fn unless(unpredictable: bool, instr: Instr) -> Instr {
    if unpredictable {
        Instr::Undefined
    } else {
        instr
    }
}

/// `DecodeImmShift(type, imm5)` (DDI0553 rB.z §E2.1.97 p.1959).
const fn imm_shift(kind: u32, imm5: u32) -> Shift {
    let n = low8(imm5);
    match (kind & 3, n) {
        (0, _) => Shift::Lsl(n),
        (1, 0) => Shift::Lsr(32),
        (1, _) => Shift::Lsr(n),
        (2, 0) => Shift::Asr(32),
        (2, _) => Shift::Asr(n),
        (_, 0) => Shift::Rrx,
        _ => Shift::Ror(n),
    }
}

/// Sign-extends the low `bits` bits of `x`.
const fn sext(x: u32, bits: u32) -> i32 {
    (x << (32 - bits)).cast_signed() >> (32 - bits)
}
