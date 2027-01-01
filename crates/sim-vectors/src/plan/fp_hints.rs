//! The hints of the FPU's encodings: the values of the S registers of a conversion, whose numbers and integers have
//! borders of their own; the corners of a multiply-accumulate; the counts of a list; and the words of the spike on the
//! board that no row of the plan shows (specs/planned/floating-point/spikes/fp-vectors.md at c819a1fab, "The words").

use super::fp::{FIXED_POINT, Fixed, HALVES, INTEGERS, TO_INTEGERS};
use super::hints::{Corner, Hint, h};
use super::values::STATUS;

const FROM_CORE: &str =
    "VMOV (between two general-purpose registers and two single-precision registers)";

/// Infinity times 0, either first, whose NaN a fused operation gives in place of a quiet addend and a chained one
/// doesn't, and with a signaling addend.
const INVALID_PRODUCTS: &[Corner] = &[
    [("Vd", 0x7FC1_2345), ("Vn", 0x7F80_0000), ("Vm", 0)],
    [("Vd", 0x7FC1_2345), ("Vn", 0), ("Vm", 0x7F80_0000)],
    [("Vd", 0xFF81_2345), ("Vn", 0x7F80_0000), ("Vm", 0)],
];

/// The counts of a list of S registers: few, the 16 that an exception's frame holds and one more, and all.
const SINGLE_COUNTS: &[u32] = &[2, 3, 8, 16, 17, 31, 32];
/// Of a list of D registers, two each, an odd one FLDMX's or FSTMX's.
const DOUBLE_COUNTS: &[u32] = &[2, 3, 4, 16, 17, 32];

/// VCVT of S0 from or to 16 bits of fixed point, by the first halfword `hw1`, with `taken` as `imm4:i`.
pub(super) const fn halfword_conversion(hw1: u32, taken: u32) -> u32 {
    hw1 << 16 | 0x0A40 | (taken & 1) << 5 | taken >> 1
}

/// The rows of each negative count of fraction bits, 16 less `$taken`, in the four forms.
macro_rules! negative_counts {
    ($($taken:literal),*) => {
        &[$(
            Fixed::new(concat!("from-s16-", $taken), halfword_conversion(0xEEBA, $taken))
                .singles(&[(0, 0x4011_A233)]),
            Fixed::new(concat!("from-u16-", $taken), halfword_conversion(0xEEBB, $taken))
                .singles(&[(0, 0x4011_A233)]),
            Fixed::new(concat!("to-s16-", $taken), halfword_conversion(0xEEBE, $taken))
                .singles(&[(0, 0x3CC0_0000)]),
            Fixed::new(concat!("to-u16-", $taken), halfword_conversion(0xEEBF, $taken))
                .singles(&[(0, 0x3CC0_0000)]),
        )*]
    };
}

/// Every hint of the FPU's encodings, in the tables' order.
#[rustfmt::skip]
pub(super) static FP_HINTS: [Hint; 36] = [
    h("VLDM", "T1").more("imm8", DOUBLE_COUNTS).fixed(&[
        Fixed::new("empty-context", 0xEC90_0B00).new_context(),
        Fixed::new("empty-off", 0xEC90_0B00).off(),
    ]),
    h("VLDM", "T2").more("imm8", SINGLE_COUNTS).fixed(&[
        Fixed::new("empty-context", 0xEC90_0A00).new_context(),
        Fixed::new("empty-writeback-context", 0xECB0_0A00).new_context(),
        Fixed::new("empty-before-context", 0xED30_0A00).new_context(),
        Fixed::new("empty-off", 0xEC90_0A00).off(),
        Fixed::new("empty-context-it-run", 0xEC90_0A00).new_context().in_it(true),
        Fixed::new("empty-context-it-skip", 0xEC90_0A00).new_context().in_it(false),
        Fixed::new("past-s31-context", 0xEC90_FA04).new_context(),
        Fixed::new("past-s31-off", 0xEC90_FA04).off(),
    ]),
    h("VSTM", "T1").more("imm8", DOUBLE_COUNTS).fixed(&[
        Fixed::new("empty-context", 0xEC80_0B00).new_context(),
        Fixed::new("empty-off", 0xEC80_0B00).off(),
    ]),
    h("VSTM", "T2").more("imm8", SINGLE_COUNTS).fixed(&[
        Fixed::new("empty-context", 0xEC80_0A00).new_context(),
        Fixed::new("empty-off", 0xEC80_0A00).off(),
        Fixed::new("past-s31-off", 0xEC80_FA04).off(),
    ]),
    h(FROM_CORE, "T2").fixed(&[
        Fixed::new("both-r2", 0xEC52_2A10),
        Fixed::new("both-r2-context", 0xEC52_2A10).new_context(),
        Fixed::new("both-r2-off", 0xEC52_2A10).off(),
        Fixed::new("s31", 0xEC51_2A3F),
        Fixed::new("s31-off", 0xEC51_2A3F).off(),
    ]),
    h("VMOV (register)", "T2").fixed(&[
        Fixed::new("it-skip-off", 0xEEB0_1A40).off().in_it(false),
    ]),
    h("VMRS", "T1").fixed(&[
        Fixed::new("mvfr0", 0xEEF7_0A10),
        Fixed::new("mvfr0-context", 0xEEF7_0A10).new_context(),
        Fixed::new("mvfr0-off", 0xEEF7_0A10).off(),
        Fixed::new("fpsid-off", 0xEEF0_0A10).off(),
    ]),
    h("VMSR", "T1").values(STATUS),
    h("VMUL", "T2").fixed(&[
        Fixed::new("tiny-before-rounding", 0xEE20_1A20).singles(&[(0, 0x00FF_FFFF), (1, 0x3F00_0000)]),
        Fixed::new("tiny-before-rounding-fz", 0xEE20_1A20).singles(&[(0, 0x00FF_FFFF), (1, 0x3F00_0000)]).flushing(),
        Fixed::new("subnormal-inexact", 0xEE20_1A20).singles(&[(0, 0x0080_0001), (1, 0x3F00_0001)]),
        Fixed::new("subnormal-inexact-fz", 0xEE20_1A20).singles(&[(0, 0x0080_0001), (1, 0x3F00_0001)]).flushing(),
    ]),
    h("VMLA", "T2").corners(INVALID_PRODUCTS),
    h("VMLS", "T2").corners(INVALID_PRODUCTS),
    h("VNMLA", "T1").corners(INVALID_PRODUCTS),
    h("VNMLS", "T1").corners(INVALID_PRODUCTS),
    h("VFMA", "T2").corners(INVALID_PRODUCTS),
    h("VFMS", "T2").corners(INVALID_PRODUCTS),
    h("VFNMA", "T1").corners(INVALID_PRODUCTS),
    h("VFNMS", "T1").corners(INVALID_PRODUCTS),
    h("VRINTR", "T1").singles(TO_INTEGERS),
    h("VRINTX", "T1").singles(TO_INTEGERS),
    h("VRINTZ", "T1").singles(TO_INTEGERS),
    h("VRINTA", "T1").singles(TO_INTEGERS),
    h("VRINTN", "T1").singles(TO_INTEGERS),
    h("VRINTP", "T1").singles(TO_INTEGERS),
    h("VRINTM", "T1").singles(TO_INTEGERS),
    h("VCVTA", "T1").singles(TO_INTEGERS),
    h("VCVTN", "T1").singles(TO_INTEGERS),
    h("VCVTP", "T1").singles(TO_INTEGERS),
    h("VCVTM", "T1").singles(TO_INTEGERS),
    h("VCVT (floating-point to integer)", "T1").singles(TO_INTEGERS),
    h("VCVTR", "T1").singles(TO_INTEGERS),
    h("VCVT (integer to floating-point)", "T1").singles(INTEGERS),
    h("VCVT (between floating-point and fixed-point)", "T1").singles(FIXED_POINT)
        .fixed(negative_counts!(17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31)),
    h("VCVTB", "T1").singles(HALVES),
    h("VCVTT", "T1").singles(HALVES),
    h("VCMP", "T1").fixed(&[
        Fixed::new("subnormal-quiet-fz", 0xEEB4_1A40).singles(&[(0, 0x7FC0_0001), (2, 1)]).flushing(),
    ]),
    h("VCMPE", "T1").fixed(&[
        Fixed::new("subnormal-quiet-fz", 0xEEB4_1AC0).singles(&[(0, 0x7FC0_0001), (2, 1)]).flushing(),
    ]),
];
