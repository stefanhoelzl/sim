//! The decoder: T16 and T32 encodings of Armv8-M Mainline with the DSP extension [DDI0553 rB.z §C2 p.478-525] into
//! [`Instr`], adapted from legacy/crates/sim-isa-thumb/src/decode.
//!
//! UNPREDICTABLE encodings decode as [`Instr::Undefined`]: the M33 raises UNDEFINSTR for R15 and R13 where they are
//! UNPREDICTABLE [100230 r1p0-08 §C.2 p.121] [100230 r1p0-08 §C.3 p.121], and so does this decoder for the other
//! UNPREDICTABLE encodings, except where the TRM states a behavior, which the lowering follows: register lists
//! [100230 r1p0-08 §C.4 p.122] and writeback into a transferred register [100230 r1p0-08 §C.11 p.126-127].
//! Should-be bits are ignored (instruction-set.md §4, reading A).

mod t16;
mod t32_ctrl;
mod t32_dp;
mod t32_mem;
mod t32_mul;

use crate::instr::{DataProc, DpOp, Instr, Multiple, Reg, Shift};
use crate::it::ItState;

/// Whether `hw1` starts a 32-bit instruction [DDI0553 rB.z §C2.1 p.478].
pub(crate) const fn is_wide(hw1: u16) -> bool {
    hw1 >> 11 >= 0b11101
}

/// The instruction `hw1` (16-bit) or `hw1:hw2` (32-bit, `hw2` is `Some`), decoded under `itstate`.
pub(crate) fn decode(hw1: u16, hw2: Option<u16>, itstate: ItState) -> Instr {
    let instr = match hw2 {
        Some(hw2) => t32(u32::from(hw1) << 16 | u32::from(hw2)),
        None => t16::decode(u32::from(hw1), itstate.in_block()),
    };
    if itstate.in_block() {
        in_it_block(instr, itstate.last())
    } else {
        instr
    }
}

/// The M33's rules for an instruction inside an IT block: B<cond>, CBZ, CBNZ, IT, and CPS raise UNDEFINSTR whatever
/// the condition; so do the other branches and writes of the pc, but as the last instruction of the block
/// [100230 r1p0-08 §C.7 p.123-124] [100230 r1p0-08 §C.4 p.122].
fn in_it_block(instr: Instr, last: bool) -> Instr {
    let always = match instr {
        Instr::B { cond, .. } => cond.test().is_some(),
        Instr::Cbz { .. } | Instr::It { .. } | Instr::Cps { .. } => true,
        _ => false,
    };
    if always || (!last && writes_pc(instr)) {
        Instr::UndefinedInIt
    } else {
        instr
    }
}

/// Whether the instruction writes the pc. TST, TEQ, CMP, and CMN discard their result: the 1111 in the Rd field of
/// their 32-bit encodings names no register [DDI0553 rB.z §C2.4.41 p.602] [DDI0553 rB.z §C2.4.251 p.959].
fn writes_pc(instr: Instr) -> bool {
    match instr {
        Instr::B { .. }
        | Instr::Bl { .. }
        | Instr::Bx { .. }
        | Instr::Blx { .. }
        | Instr::TableBranch { .. } => true,
        Instr::Dp(DataProc {
            op: DpOp::Tst | DpOp::Teq | DpOp::Cmp | DpOp::Cmn,
            ..
        }) => false,
        Instr::Dp(DataProc { rd, .. }) | Instr::Load { rt: rd, .. } => rd == Reg::PC,
        Instr::LoadMultiple(Multiple { regs, .. }) => regs & Reg::PC.bit() != 0,
        _ => false,
    }
}

/// T32 top level [DDI0553 rB.z §C2.3 p.489]; `w` is hw1:hw2.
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

/// T32 with op1 = 11 and op2\[6\] = 0: load and store single, data processing (register), multiplies.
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

/// The coprocessor, floating-point, and vector space [DDI0553 rB.z §C2.3.1 p.489]. No coprocessor is present: its
/// instructions raise NOCP (instruction-set.md §4, reading A), CP10 and CP11 too until the FPU's feature. op1 =
/// 11xxxx (hw1\[9:8\] = 11) is no coprocessor space without MVE: UNDEFINED.
fn coprocessor(w: u32) -> Instr {
    if field(w, 25, 24) == 0b11 {
        Instr::Undefined
    } else {
        Instr::NoCp
    }
}

/// Bits `hi..=lo` of `w`.
const fn field(w: u32, hi: u32, lo: u32) -> u32 {
    (w >> lo) & ((1 << (hi - lo + 1)) - 1)
}

/// The low 8 bits of `x`: decoder fields of at most 8 bits.
const fn low8(x: u32) -> u8 {
    (x & 0xFF) as u8
}

/// The low 16 bits of `x`: register lists, 16-bit immediates.
const fn low16(x: u32) -> u16 {
    (x & 0xFFFF) as u16
}

/// Bit `n` of `w`.
const fn bit(w: u32, n: u32) -> bool {
    (w >> n) & 1 == 1
}

/// The register in bits `lo + 3..=lo` of `w`.
const fn reg(w: u32, lo: u32) -> Reg {
    Reg::new(w >> lo)
}

/// SP or PC (`BadReg`).
const fn bad(r: Reg) -> bool {
    matches!(r.index(), 13 | 15)
}

const fn is_pc(r: Reg) -> bool {
    r.index() == 15
}

/// `instr`, or undefined if `unpredictable`.
const fn unless(unpredictable: bool, instr: Instr) -> Instr {
    if unpredictable {
        Instr::Undefined
    } else {
        instr
    }
}

/// `DecodeImmShift(type, imm5)` [DDI0553 rB.z §E2.1.97 p.1959].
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
