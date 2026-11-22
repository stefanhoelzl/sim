//! FP instructions through decoder -> IR -> evaluator (crates/sim-isa-thumb/README.md "Floating point", fp-and-stack-limit.md "First FP instruction of a block"): moves, VMRS/VMSR, loads
//! and stores, the soft-float helpers, the FP check, NOCP and the UNDEFINED encodings of the CP10/CP11 space.
//! Encodings follow DDI0553 rB.z §C2.3.1.

use sim_ir::{Op, Terminator};
use sim_isa_thumb::{CostClass, FpCheckKind, Helper, Thumb, Trap, UsageFault};

use crate::blocks::cpu;
use crate::cpu::{
    Cpu, DISTINCT, Outcome, UNALIGNED, distinct_cycles, exec, translate_at, translate_at_with,
};

const NOCP: Trap = Trap::Usage(UsageFault::NoCp);
const ONE: u32 = 0x3F80_0000;
const TWO: u32 = 0x4000_0000;
const THREE: u32 = 0x4040_0000;

/// The halfwords of a 32-bit encoding `w` = hw1:hw2.
fn halves(w: u32) -> [u16; 2] {
    [(w >> 16) as u16, w as u16]
}

/// A CPU with the instructions `ws` at the PC, CP10/CP11 full access, an active FP context and `fp_ready` = 0.
fn fpu(ws: &[u32]) -> Cpu {
    let code: Vec<u16> = ws.iter().flat_map(|&w| halves(w)).collect();
    let mut c = cpu(&code);
    c.cpacr = 0xF << 20;
    c.fpca = true;
    c
}

/// Runs the single instruction `w` on `c` (after `setup`) and returns the CPU and the outcome.
fn run(w: u32, setup: impl FnOnce(&mut Cpu)) -> (Cpu, Outcome) {
    let mut c = fpu(&[w]);
    setup(&mut c);
    let outcome = exec(&mut c, 1).0;
    (c, outcome)
}

fn completed(w: u32, setup: impl FnOnce(&mut Cpu)) -> Cpu {
    let (c, outcome) = run(w, setup);
    assert_eq!(outcome, Outcome::Completed, "{w:#010x}");
    c
}

/// Each encoding traps UNDEFINED with CP10 enabled and NOCP with it disabled (NOCP first).
fn assert_cp_undefined(encodings: &[u32]) {
    for &w in encodings {
        assert_eq!(
            run(w, |_| {}).1,
            Outcome::Exception(Trap::Undefined),
            "{w:#010x}"
        );
        assert_eq!(
            run(w, |c| c.cpacr = 0).1,
            Outcome::Exception(NOCP),
            "{w:#010x} disabled"
        );
    }
}

/// The helper calls of the block at the PC of `c` (translation, not execution).
fn helper_calls(c: &Cpu, max: u32) -> Vec<Helper> {
    translate_at(c, max)
        .block
        .ops()
        .iter()
        .filter_map(|op| match op {
            Op::Helper { id, .. } => Helper::from_id(*id),
            _ => None,
        })
        .collect()
}

#[test]
fn moves_between_core_and_fp_registers() {
    // VMOV s1, r2; VMOV r3, s1.
    assert_eq!(completed(0xEE00_2A90, |c| c.regs[2] = 7).s[1], 7);
    assert_eq!(completed(0xEE10_3A90, |c| c.s[1] = 9).regs[3], 9);
    // VMOV r0, r1, s3, s4 and back; VMOV r0, r1, d2.
    let c = completed(0xEC51_0A31, |c| c.s[3..5].copy_from_slice(&[3, 4]));
    assert_eq!(c.regs[..2], [3, 4]);
    let c = completed(0xEC41_0A31, |c| c.regs[..2].copy_from_slice(&[5, 6]));
    assert_eq!(c.s[3..5], [5, 6]);
    let c = completed(0xEC51_0B12, |c| c.s[4..6].copy_from_slice(&[8, 9]));
    assert_eq!(c.regs[..2], [8, 9]);
    // VMOV d1[1], r2; VMOV r4, d1[0].
    assert_eq!(completed(0xEE21_2B10, |c| c.regs[2] = 0x11).s[3], 0x11);
    assert_eq!(completed(0xEE11_4B10, |c| c.s[2] = 0x22).regs[4], 0x22);
}

#[test]
fn immediates_expand_and_sign_operations_touch_only_bit_31() {
    assert_eq!(
        completed(0xEEB7_0A00, |_| {}).s[0],
        ONE,
        "VMOV.F32 s0, #1.0"
    );
    assert_eq!(
        completed(0xEEF0_0A00, |_| {}).s[1],
        TWO,
        "VMOV.F32 s1, #2.0"
    );
    assert_eq!(completed(0xEEF8_0A00, |_| {}).s[1], 0xC000_0000, "#-2.0");
    let nan = 0xFF80_0001;
    let with = |c: &mut Cpu| c.s[3] = nan;
    assert_eq!(completed(0xEEB0_1A61, with).s[2], nan, "VMOV.F32 s2, s3");
    assert_eq!(completed(0xEEB0_1AE1, with).s[2], 0x7F80_0001, "VABS");
    assert_eq!(completed(0xEEB1_1A61, with).s[2], 0x7F80_0001, "VNEG");
    assert_eq!(completed(0xEEB1_1A61, with).fpscr, 0, "no flags");
}

#[test]
fn vmrs_and_vmsr_move_fpscr_and_its_flags() {
    assert_eq!(completed(0xEEF1_5A10, |c| c.fpscr = 0x1234).regs[5], 0x1234);
    let c = completed(0xEEF1_FA10, |c| c.fpscr = 0x6000_0000);
    assert_eq!((c.n, c.z, c.c, c.v), (false, true, true, false));
    let c = completed(0xEEF1_FA10, |c| c.fpscr = 0x9000_0000);
    assert_eq!((c.n, c.z, c.c, c.v), (true, false, false, true));
    let c = completed(0xEEE1_6A10, |c| c.regs[6] = u32::MAX);
    assert_eq!(c.fpscr, 0xF7C0_009F, "only the implemented bits");
}

#[test]
fn single_and_double_transfers() {
    // VLDR s4, [r1, #8]; VLDR d1, [r1, #-4]; VSTR s5, [sp, #4]; VLDR s0, [pc, #4].
    let base = |c: &mut Cpu| {
        c.regs[1] = 0x2000_0100;
        c.write_bytes(
            0x2000_00FC,
            &[1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0],
        );
    };
    assert_eq!(completed(0xED91_2A02, base).s[4], 3);
    assert_eq!(completed(0xED11_1B01, base).s[2..4], [1, 2]);
    let c = completed(0xEDCD_2A01, |c| c.s[5] = 0xA1B2_C3D4);
    assert_eq!(c.byte(0x2000_1004), 0xD4);
    let c = completed(0xED9F_0A01, |c| {
        c.write_bytes(0x0800_0008, &[0x78, 0x56, 0x34, 0x12]);
    });
    assert_eq!(c.s[0], 0x1234_5678, "Align(PC, 4) + 4");
    let (_, outcome) = run(0xED91_2A02, |c| c.regs[1] = 0x2000_0102);
    assert_eq!(outcome, Outcome::Exception(UNALIGNED), "always checked");
}

#[test]
fn multiple_transfers_and_the_stack_forms() {
    // VPUSH {s8, s9}; VPOP {s8, s9}.
    let c = completed(0xED2D_4A02, |c| c.s[8..10].copy_from_slice(&[0x11, 0x22]));
    assert_eq!(
        (c.regs[13], c.byte(0x2000_0FF8), c.byte(0x2000_0FFC)),
        (0x2000_0FF8, 0x11, 0x22)
    );
    let c = completed(0xECBD_4A02, |c| {
        c.write_bytes(0x2000_1000, &[5, 0, 0, 0, 6]);
    });
    assert_eq!((c.regs[13], c.s[8], c.s[9]), (0x2000_1008, 5, 6));
    // VLDM r0, {d0, d1}; VSTMIA r0!, {s30, s31}.
    let c = completed(0xEC90_0B04, |c| {
        c.regs[0] = 0x2000_0200;
        c.write_bytes(0x2000_020C, &[9]);
    });
    assert_eq!((c.regs[0], c.s[3]), (0x2000_0200, 9));
    let c = completed(0xECA0_FA02, |c| {
        c.regs[0] = 0x2000_0200;
        c.s[31] = 0x77;
    });
    assert_eq!((c.regs[0], c.byte(0x2000_0204)), (0x2000_0208, 0x77));
    let (_, outcome) = run(0xEC90_0A01, |c| c.regs[0] = 0x2000_0201);
    assert_eq!(outcome, Outcome::Exception(UNALIGNED));
}

#[test]
fn arithmetic_runs_in_the_soft_float_helpers() {
    let ops = |c: &mut Cpu| c.s[1..3].copy_from_slice(&[0x40C0_0000, TWO]);
    assert_eq!(completed(0xEE30_0A81, ops).s[0], 0x4100_0000, "VADD 6 + 2");
    assert_eq!(completed(0xEE30_0AC1, ops).s[0], 0x4080_0000, "VSUB");
    assert_eq!(completed(0xEE20_0A81, ops).s[0], 0x4140_0000, "VMUL");
    assert_eq!(completed(0xEE80_0A81, ops).s[0], 0x4040_0000, "VDIV");
    let c = completed(0xEE80_0A81, |c| c.s[1] = ONE);
    assert_eq!((c.s[0], c.fpscr), (0x7F80_0000, 1 << 1), "1 / 0: DZC");
}

#[test]
fn square_root_and_negated_multiply() {
    let ops = |c: &mut Cpu| c.s[1..3].copy_from_slice(&[0x4080_0000, THREE]);
    assert_eq!(completed(0xEEB1_0AE0, ops).s[0], TWO, "VSQRT s0, s1");
    assert_eq!(
        completed(0xEE20_0AC1, ops).s[0],
        0xC140_0000,
        "VNMUL: -(4 * 3)"
    );
    let c = completed(0xEEB1_0AE0, |c| c.s[1] = 0xBF80_0000);
    assert_eq!((c.s[0], c.fpscr), (0x7FC0_0000, 1), "sqrt(-1): IOC");
}

#[test]
fn multiply_accumulate_families() {
    // s0 = 1.0 (the accumulator), s1 = 2.0, s2 = 3.0.
    let ops = |c: &mut Cpu| c.s[..3].copy_from_slice(&[ONE, TWO, THREE]);
    let cases = [
        (0xEE00_0A81, 0x40E0_0000, "VMLA: 1 + 6"),
        (0xEE00_0AC1, 0xC0A0_0000, "VMLS: 1 - 6"),
        (0xEE10_0A81, 0x40A0_0000, "VNMLS: -1 + 6"),
        (0xEE10_0AC1, 0xC0E0_0000, "VNMLA: -1 - 6"),
        (0xEEA0_0A81, 0x40E0_0000, "VFMA"),
        (0xEEA0_0AC1, 0xC0A0_0000, "VFMS"),
        (0xEE90_0A81, 0x40A0_0000, "VFNMS"),
        (0xEE90_0AC1, 0xC0E0_0000, "VFNMA"),
    ];
    for (w, expected, name) in cases {
        let c = completed(w, ops);
        assert_eq!((c.s[0], c.fpscr), (expected, 0), "{name}");
        assert_eq!(
            helper_calls(&fpu(&[w]), 1).len(),
            2,
            "{name}: the check and one call"
        );
    }
}

#[test]
fn rounding_to_integral_values_and_directed_conversions() {
    let x = |c: &mut Cpu| c.s[1] = 0x4020_0000; // 2.5
    let cases = [
        (0xEEB6_0A60, 0x4000_0000, "VRINTR: nearest even"),
        (0xEEB6_0AE0, 0x4000_0000, "VRINTZ"),
        (0xEEB7_0A60, 0x4000_0000, "VRINTX"),
        (0xFEB8_0A60, 0x4040_0000, "VRINTA"),
        (0xFEB9_0A60, 0x4000_0000, "VRINTN"),
        (0xFEBA_0A60, 0x4040_0000, "VRINTP"),
        (0xFEBB_0A60, 0x4000_0000, "VRINTM"),
        (0xFEBC_0AE0, 3, "VCVTA.S32"),
        (0xFEBC_0A60, 3, "VCVTA.U32"),
        (0xFEBD_0AE0, 2, "VCVTN.S32"),
        (0xFEBE_0AE0, 3, "VCVTP.S32"),
        (0xFEBF_0AE0, 2, "VCVTM.S32"),
    ];
    for (w, expected, name) in cases {
        let c = completed(w, x);
        assert_eq!(c.s[0], expected, "{name}");
        let inexact = if name == "VRINTX" || name.starts_with("VCVT") {
            0x10
        } else {
            0
        };
        assert_eq!(
            c.fpscr, inexact,
            "{name}: IXC only where the architecture raises it"
        );
    }
}

#[test]
fn vmaxnm_vminnm_and_vsel_choose_between_registers() {
    let ops = |c: &mut Cpu| c.s[1..3].copy_from_slice(&[ONE, TWO]);
    assert_eq!(completed(0xFE80_0A81, ops).s[0], TWO, "VMAXNM");
    assert_eq!(completed(0xFE80_0AC1, ops).s[0], ONE, "VMINNM");
    let quiet = |c: &mut Cpu| c.s[1..3].copy_from_slice(&[0x7FC0_0000, TWO]);
    assert_eq!(completed(0xFE80_0A81, quiet).s[0], TWO, "a quiet NaN loses");
    // VSEL<cc> s0, s1, s2 (EQ, VS, GE, GT) with the flags N, Z, C, V.
    let flags = |n, z, v| {
        move |c: &mut Cpu| {
            c.s[1..3].copy_from_slice(&[ONE, TWO]);
            (c.n, c.z, c.v) = (n, z, v);
        }
    };
    let cases = [
        (0xFE00_0A81, flags(false, true, false), ONE, "EQ holds"),
        (0xFE00_0A81, flags(false, false, false), TWO, "EQ fails"),
        (0xFE10_0A81, flags(false, false, true), ONE, "VS holds"),
        (0xFE10_0A81, flags(false, false, false), TWO, "VS fails"),
        (0xFE20_0A81, flags(true, false, true), ONE, "GE holds"),
        (0xFE20_0A81, flags(true, false, false), TWO, "GE fails"),
        (0xFE30_0A81, flags(false, false, false), ONE, "GT holds"),
        (
            0xFE30_0A81,
            flags(false, true, false),
            TWO,
            "GT fails with Z",
        ),
    ];
    for (w, setup, expected, name) in cases {
        let c = completed(w, setup);
        assert_eq!((c.s[0], c.fpscr), (expected, 0), "{name}");
    }
}

#[test]
fn compares_write_the_fpscr_flags() {
    let ops = |c: &mut Cpu| c.s[..2].copy_from_slice(&[ONE, TWO]);
    assert_eq!(
        completed(0xEEB4_0A60, ops).fpscr,
        0x8000_0000,
        "VCMP s0, s1: less"
    );
    let qnan = |c: &mut Cpu| c.s[..2].copy_from_slice(&[0x7FC0_0000, ONE]);
    assert_eq!(completed(0xEEB4_0A60, qnan).fpscr, 0x3000_0000);
    assert_eq!(
        completed(0xEEB4_0AE0, qnan).fpscr,
        0x3000_0001,
        "VCMPE: IOC"
    );
    assert_eq!(
        completed(0xEEB5_0A40, |_| {}).fpscr,
        0x6000_0000,
        "VCMP s0, #0.0"
    );
}

#[test]
fn conversions_between_f32_and_integers() {
    let minus_two = |c: &mut Cpu| c.s[1] = 0xFFFF_FFFE;
    assert_eq!(
        completed(0xEEB8_0AE0, minus_two).s[0],
        0xC000_0000,
        "VCVT.F32.S32"
    );
    assert_eq!(
        completed(0xEEB8_0A60, minus_two).s[0],
        0x4F80_0000,
        "VCVT.F32.U32"
    );
    let x = |c: &mut Cpu| c.s[1] = 0x3FC0_0000;
    assert_eq!(
        completed(0xEEBD_0AE0, x).s[0],
        1,
        "VCVT.S32.F32 1.5 toward zero"
    );
    assert_eq!(
        completed(0xEEBC_0A60, x).s[0],
        2,
        "VCVTR.U32.F32 1.5 to nearest"
    );
}

#[test]
fn conversions_between_f32_and_fixed_point() {
    // fbits = size - imm4:i; Sd is source and destination.
    let cases = [
        // VCVT.F32.S32 s0, s0, #1 / VCVT.S32.F32 s0, s0, #4 / VCVT.F32.S16 s0, s0, #15
        (0xEEBA_0AEF, 3, 0x3FC0_0000, 0, "S32 to F32, 3 / 2"),
        (0xEEBE_0ACE, 0x3FC0_0000, 24, 0, "F32 to S32, 1.5 * 16"),
        (
            0xEEBA_0A60,
            0xABCD_8000,
            0xBF80_0000,
            0,
            "S16 to F32 reads the low halfword",
        ),
        (0xEEBB_0A60, 0xABCD_8000, ONE, 0, "U16 to F32"),
        // VCVT.U16.F32 s0, s0, #16 saturates: 1.0 * 2^16
        (0xEEBF_0A40, ONE, 0xFFFF, 1, "F32 to U16 saturates, IOC"),
        (
            0xEEBE_0A40,
            0xBF00_0000,
            0xFFFF_8000,
            0,
            "F32 to S16 -0.5 * 2^16, sign-extended",
        ),
        // VCVT.F32.U32 s0, s0, #32: 2^-32
        (0xEEBB_0AC0, 1, 0x2F80_0000, 0, "U32 to F32 with fbits 32"),
    ];
    for (w, s0, expected, fpscr, name) in cases {
        let c = completed(w, |c| c.s[0] = s0);
        assert_eq!((c.s[0], c.fpscr), (expected, fpscr), "{name}");
        assert_eq!(
            helper_calls(&fpu(&[w]), 1).len(),
            2,
            "{name}: the check and one call"
        );
    }
}

#[test]
fn conversion_to_fixed_point_ignores_the_rounding_mode_and_from_fixed_point_uses_nearest() {
    // RMode = RZ (3): 0xFFFFFFFF unsigned / 2 is 2^31 - 0.5, which rounds to 2^31 in nearest mode
    let rz = |c: &mut Cpu| {
        c.fpscr = 3 << 22;
        c.s[0] = u32::MAX;
    };
    let c = completed(0xEEBB_0AEF, rz);
    assert_eq!((c.s[0], c.fpscr), (0x4F00_0000, 3 << 22 | 0x10));
    // RMode = RP (1): 2.75 * 2 = 5.5 still truncates
    let rp = |c: &mut Cpu| {
        c.fpscr = 1 << 22;
        c.s[0] = 0x4030_0000;
    };
    let c = completed(0xEEBE_0AEF, rp);
    assert_eq!((c.s[0], c.fpscr), (5, 1 << 22 | 0x10));
}

#[test]
fn vcvtb_and_vcvtt_move_a_halfword_and_keep_the_other_one() {
    let from = |c: &mut Cpu| c.s[1] = 0xC000_3C00;
    // VCVTB.F32.F16 s0, s1 / VCVTT.F32.F16 s0, s1
    assert_eq!(completed(0xEEB2_0A60, from).s[0], ONE);
    assert_eq!(completed(0xEEB2_0AE0, from).s[0], 0xC000_0000);
    // VCVTB.F16.F32 s0, s1 / VCVTT.F16.F32 s0, s1 convert 1.0 into one halfword of s0
    let to = |c: &mut Cpu| {
        c.s[0] = 0xAAAA_BBBB;
        c.s[1] = ONE;
    };
    assert_eq!(completed(0xEEB3_0A60, to).s[0], 0xAAAA_3C00);
    assert_eq!(completed(0xEEB3_0AE0, to).s[0], 0x3C00_BBBB);
    // VCVTT.F16.F32 s0, s0 reads the source before it writes
    let c = completed(0xEEB3_0AC0, |c| c.s[0] = ONE);
    assert_eq!(c.s[0], 0x3C00_0000);
}

#[test]
fn half_precision_conversions_read_ahp_dn_and_set_the_flags() {
    // AHP: an infinity narrows to 0x7FFF with IOC; 0x7C00 widens to 2^16 without any flag
    let ahp = 1 << 26;
    let inf = |c: &mut Cpu| {
        c.fpscr = ahp;
        c.s[1] = 0x7F80_0000;
    };
    let c = completed(0xEEB3_0A60, inf);
    assert_eq!((c.s[0] & 0xFFFF, c.fpscr), (0x7FFF, ahp | 1));
    let wide = |c: &mut Cpu| {
        c.fpscr = ahp;
        c.s[1] = 0x7C00;
    };
    let c = completed(0xEEB2_0A60, wide);
    assert_eq!((c.s[0], c.fpscr), (0x4780_0000, ahp));
    // DN: a signaling half-precision NaN widens to the default NaN with IOC
    let dn = |c: &mut Cpu| {
        c.fpscr = 1 << 25;
        c.s[1] = 0x7C01;
    };
    let c = completed(0xEEB2_0A60, dn);
    assert_eq!((c.s[0], c.fpscr), (0x7FC0_0000, 1 << 25 | 1));
}

#[test]
fn encodings_the_core_does_not_execute_are_nocp_then_undefined() {
    assert_cp_undefined(&[
        0xEE30_0B81, // VADD.F64
        0xEE80_0AC1, // opc1 1x00 with opc3 x1
        0xEEBA_0A49, // VCVT fixed point, 16 bits with imm4:i = 18 (UNPREDICTABLE: negative fbits)
        0xEEBF_0A6F, // the same, imm4:i = 31
        0xEEB2_0B40, // VCVTB.F64.F16 (sz = 1)
        0xEEBA_0B60, // VCVT fixed point with sf = 11 (double)
        0xEEB9_0A60, // opc2 = 1001: unallocated
        0xEEF0_5A10, // VMRS FPSID: only FPSCR on Armv8.0-M
        0xEEE1_DA10, // VMSR FPSCR, sp
        0xEE10_DA90, // VMOV sp, s1
        0xEE41_0B10, // VMOV.16 scalar (MVE)
        0xEE91_0B10, // VMOV.U32 scalar form with U set
        0xEE10_0B90, // VMOV r0, d17[0]
        0xEE30_0A10, // 32-bit transfer with opc 001
        0xFEB8_0AC0, // VRINTA with bit 7 set
        0xFEBC_0A00, // VCVTA with bit 6 clear
        0xFEB0_0A40, // opc2 = 00rr of the unconditional space
        0xFE00_0B00, // VSEL.F64
        0xFE00_0A10, // VSEL with bit 4 set
        0xFE00_0A40, // VSEL with bit 6 set
        0xFE90_0A00, // opc1 1x01 of the unconditional space
        0xFC00_0A00, // T = 1 load/store space
    ]);
}

#[test]
fn unpredictable_transfers_are_nocp_then_undefined() {
    assert_cp_undefined(&[
        0xED8F_0A01, // VSTR s0, [pc]
        0xEDD1_0B00, // VLDR d16
        0xECE0_FA02, // VSTM past s31
        0xEC90_0A00, // VLDM of no registers
        0xEC90_0B03, // FLDMX (odd count)
        0xEC9F_0A01, // VLDM pc
        0xEDB0_0A01, // P = U = W = 1
        0xEC10_0A01, // P = U = W = 0, single
        0xEC51_DA31, // VMOV sp, r1, s3, s4
        0xEC51_1A31, // VMOV r1, r1, s3, s4
        0xEC51_0A3F, // VMOV r0, r1, s31, (s32)
        0xEC51_0B32, // VMOV r0, r1, d18
        0xEC51_0A71, // 64-bit transfer with opc bits 7:6 != 0
    ]);
}

#[test]
fn other_coprocessors_raise_nocp_and_op1_11_is_undefined() {
    for (w, outcome) in [
        (0xEE00_0010, NOCP),            // MCR p0
        (0xFE00_0000, NOCP),            // CDP2 p0 (CDE)
        (0xEC50_0910, NOCP),            // MRRC p9
        (0xEF00_0A00, Trap::Undefined), // op1 = 11xxxx
    ] {
        let mut c = fpu(&[w]);
        c.cpacr = 0;
        assert_eq!(exec(&mut c, 1).0, Outcome::Exception(outcome), "{w:#010x}");
    }
}

#[test]
fn a_disabled_cp10_raises_nocp_without_executing() {
    let (c, outcome) = run(0xEE30_0A81, |c| c.cpacr = 0);
    assert_eq!(outcome, Outcome::Exception(NOCP));
    assert_eq!(c.s[0], 0);
}

#[test]
fn the_first_fp_instruction_without_a_context_creates_one() {
    let c = completed(0xEE10_0A10, |c| {
        c.fpca = false;
        c.fpscr = 0x0300_0000;
        c.fpdscr = 0x0040_0000;
    });
    assert!(c.fpca && c.fp_ready);
    assert_eq!(c.fpscr, 0x0040_0000);
}

#[test]
fn one_fp_check_covers_the_block_but_not_after_a_conditional_region() {
    // VMOV r0, s0; VMOV r1, s1: one check.
    let c = fpu(&[0xEE10_0A10, 0xEE10_1A90]);
    assert_eq!(helper_calls(&c, 4), [Helper::FpCheck]);
    // IT EQ; VMOVEQ r0, s0; VMOV r1, s1: the check inside the IT region does not count after it.
    let mut c = cpu(&[0xBF08, 0xEE10, 0x0A10, 0xEE10, 0x1A90]);
    c.cpacr = 0xF << 20;
    assert_eq!(helper_calls(&c, 4), [Helper::FpCheck, Helper::FpCheck]);
    // An UNDEFINED FP encoding checks the CP only, so a later instruction still needs the full check.
    let c = fpu(&[0xEE10_0A10, 0xEE30_0B81]);
    assert_eq!(helper_calls(&c, 4), [Helper::FpCheck]);
    let mut c = fpu(&[0xEE30_0B81]);
    assert_eq!(exec(&mut c, 1).0, Outcome::Exception(Trap::Undefined));
    assert!(!c.fp_ready, "a CP-only check does not set fp_ready");
    let args: Vec<u64> = c.helpers.iter().map(|(_, a)| a[0]).collect();
    assert_eq!(args, [FpCheckKind::CpOnly.arg()]);
}

#[test]
fn a_ready_fpu_skips_the_check_at_run_time() {
    let mut c = fpu(&[0xEE10_0A10]);
    c.fp_ready = true;
    c.cpacr = 0;
    assert_eq!(exec(&mut c, 1).0, Outcome::Completed, "fp_ready trusted");
    assert_eq!(c.helpers, []);
}

#[test]
fn a_conditional_fp_instruction_that_fails_does_nothing() {
    // IT NE; VADDNE s0, s1, s2 with Z set: no check, no NOCP.
    let mut c = cpu(&[0xBF18, 0xEE30, 0x0A81]);
    c.z = true;
    assert_eq!(exec(&mut c, 2).0, Outcome::Completed);
    assert_eq!(c.helpers, []);
    // IT NE; an UNDEFINED FP encoding and a foreign coprocessor in a failing condition are NOPs.
    for w in [0xEE30_0B81_u32, 0xEE00_0010] {
        let [hw1, hw2] = halves(w);
        let mut c = cpu(&[0xBF18, hw1, hw2]);
        c.z = true;
        assert_eq!(exec(&mut c, 2).0, Outcome::Completed, "{w:#010x}");
        assert_eq!(c.it, 0);
    }
}

#[test]
fn fp_instructions_have_their_cost_classes() {
    let classes = [
        (0xEE30_0A81, CostClass::FpData),
        (0xEE80_0A81, CostClass::FpDivide),
        (0xEEB1_0AE0, CostClass::FpDivide),
        (0xEE20_0AC1, CostClass::FpData),
        (0xEE00_0A81, CostClass::FpMac),
        (0xEEA0_0A81, CostClass::FpMac),
        (0xEEBA_0AEF, CostClass::FpData), // VCVT fixed point
        (0xEEB2_0A60, CostClass::FpData), // VCVTB
        (0xEEB3_0AE0, CostClass::FpData), // VCVTT
        (0xFE00_0A81, CostClass::FpData),
        (0xFE80_0A81, CostClass::FpData),
        (0xED91_2A02, CostClass::Load),
        (0xED11_1B01, CostClass::LoadDual),
        (0xEDCD_2A01, CostClass::Store),
        (0xED8D_0B00, CostClass::StoreDual),
        (0xED2D_4A02, CostClass::StoreMultiple(2)),
        (0xECBD_4A02, CostClass::LoadMultiple(2)),
        (0xEE30_0B81, CostClass::Exception),
        (0xEE00_0010, CostClass::Exception),
    ];
    for (w, class) in classes {
        let t = translate_at_with(Thumb::new(&DISTINCT), &fpu(&[w]), 1);
        let first = t.block.ops().iter().find_map(|op| match op {
            Op::InstrStart { cycles, .. } => Some(*cycles),
            _ => None,
        });
        assert_eq!(first, Some(distinct_cycles(class)), "{w:#010x}");
    }
}

#[test]
fn fp_traps_end_the_block() {
    let t = translate_at(&fpu(&[0xEE30_0B81, 0xEE10_0A10]), 4);
    assert_eq!(t.block.exit(), Terminator::Trap(Trap::Undefined.id()));
    let t = translate_at(&fpu(&[0xEE00_0010]), 4);
    assert_eq!(t.block.exit(), Terminator::Trap(NOCP.id()));
}
