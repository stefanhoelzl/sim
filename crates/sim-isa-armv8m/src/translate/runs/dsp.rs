//! Class A, DSP and SIMD (rest-instructions.md, "Tests that decide done"): saturation at both bounds with Q, the GE
//! flags of each parallel form, SEL by GE, and SMMULR's rounding. Each program is the instruction and `B .`: its
//! class, B 20 and its refill 100.

use sim::CoreState;

use crate::Exception;

use super::{B_SELF, CODE, core, first_block, isa_with, sync};

/// r0, Q, and the cycles after `insn` from r1 and r2, Q at `q` before it.
fn run(insn: [u16; 2], (r1, r2): (u32, u32), q: u32) -> (u32, u32, u64) {
    let regs = [
        (access!(r[0]), 0xDEAD_BEEF),
        (access!(r[1]), r1),
        (access!(r[2]), r2),
        (access!(q), q),
    ];
    let mut core = core(&[insn[0], insn[1], B_SELF], &regs);
    assert_eq!(first_block(&mut core), CoreState::Running, "{insn:04x?}");
    (core.state().r[0], core.state().q, core.now().get())
}

/// An instruction, its operands r1 and r2, r0 after it, and Q after it from Q clear.
type Saturation = ([u16; 2], (u32, u32), u32, u32);

/// `SSAT r0, #8, r1` [DDI0553 rB.z §C2.4.209 p.887], `USAT r0, #8, r1` [DDI0553 rB.z §C2.4.284 p.999]:
/// `SignedSatQ` and `UnsignedSatQ` [DDI0553 rB.z §E2.1.383 p.2075, §E2.1.418 p.2085]; `QADD r0, r1, r2`, `QSUB r0,
/// r1, r2` (`R[m] - R[n]`, m r1 and n r2), `QDADD r0, r1, r2`, and `QDSUB r0, r1, r2`, which saturate the doubled
/// `R[n]` first [DDI0553 rB.z §C2.4.149 p.801, §C2.4.156 p.808, §C2.4.153 p.805, §C2.4.154 p.806]; `SSAT16 r0, #8,
/// r1` and `USAT16 r0, #8, r1`, each halfword [DDI0553 rB.z §C2.4.210 p.888, §C2.4.285 p.1000]. Q is set where a
/// result saturates, and kept where none does (sticky).
const SATURATIONS: [Saturation; 21] = [
    ([0xF301, 0x0007], (300, 0), 127, 1),
    ([0xF301, 0x0007], (0xFFFF_FED4, 0), 0xFFFF_FF80, 1),
    ([0xF301, 0x0007], (127, 0), 127, 0),
    ([0xF301, 0x0007], (0xFFFF_FF80, 0), 0xFFFF_FF80, 0),
    ([0xF381, 0x0008], (300, 0), 255, 1),
    ([0xF381, 0x0008], (0xFFFF_FFFF, 0), 0, 1),
    ([0xF381, 0x0008], (255, 0), 255, 0),
    ([0xF381, 0x0008], (0, 0), 0, 0),
    ([0xFA82, 0xF081], (0x7FFF_FFFF, 1), 0x7FFF_FFFF, 1),
    ([0xFA82, 0xF081], (0x8000_0000, 0xFFFF_FFFF), 0x8000_0000, 1),
    ([0xFA82, 0xF081], (5, 6), 11, 0),
    ([0xFA82, 0xF0A1], (0x8000_0000, 1), 0x8000_0000, 1),
    ([0xFA82, 0xF0A1], (0x7FFF_FFFF, 0xFFFF_FFFF), 0x7FFF_FFFF, 1),
    ([0xFA82, 0xF0A1], (7, 5), 2, 0),
    ([0xFA82, 0xF091], (0, 0x4000_0000), 0x7FFF_FFFF, 1),
    ([0xFA82, 0xF091], (1, 0x2000_0000), 0x4000_0001, 0),
    ([0xFA82, 0xF0B1], (0, 0xC000_0000), 0x7FFF_FFFF, 1),
    ([0xFA82, 0xF0B1], (0x8000_0000, 0xC000_0000), 0, 0),
    ([0xF321, 0x0007], (0x0100_FF00, 0), 0x007F_FF80, 1),
    ([0xF321, 0x0007], (0x0005_FFFB, 0), 0x0005_FFFB, 0),
    ([0xF3A1, 0x0008], (0x0100_FFFF, 0), 0x00FF_0000, 1),
];

#[test]
fn saturation_at_both_bounds_sets_q_and_q_is_sticky() {
    for (insn, operands, result, q) in SATURATIONS {
        let (r0, got_q, cycles) = run(insn, operands, 0);
        assert_eq!((r0, got_q), (result, q), "{insn:04x?} of {operands:#x?}");
        // ALU 1, B 20 and its refill 100.
        assert_eq!(cycles, 121, "{insn:04x?}");
        let (_, kept, _) = run(insn, operands, 1);
        assert_eq!(kept, 1, "{insn:04x?} of {operands:#x?} with Q set");
    }
}

/// r1 and r2 of the parallel forms: bytes 0x7F, 0x80, 0x01, 0x02 and 0x01, 0x80, 0xFF, 0x03, halfwords 0x7F80, 0x0102
/// and 0x0180, 0xFF03.
const LANES: (u32, u32) = (0x7F80_0102, 0x0180_FF03);

/// `<op> r0, r1, r2`, n r1 and m r2, from GE 0b0101: the result and GE. The modular forms set GE: S by a signed
/// lane result at least 0, U by an add's carry out of the lane or a subtraction without a borrow; the saturating
/// and halving forms leave it [DDI0553 rB.z §C2.4.172 p.833, §C2.4.171 p.832, §C2.4.214 p.892, §C2.4.213 p.891,
/// §C2.4.173 p.834, §C2.4.211 p.889, §C2.4.256 p.967, §C2.4.255 p.966, §C2.4.288 p.1003, §C2.4.287 p.1002,
/// §C2.4.257 p.968, §C2.4.286 p.1001, §C2.4.151 p.803, §C2.4.182 p.847, §C2.4.278 p.993, §C2.4.266 p.978].
const PARALLEL: [(&str, [u16; 2], u32, u32); 16] = [
    ("SADD8", [0xFA81, 0xF002], 0x8000_0005, 0b1011),
    ("SADD16", [0xFA91, 0xF002], 0x8100_0005, 0b1111),
    ("SSUB8", [0xFAC1, 0xF002], 0x7E00_02FF, 0b1110),
    ("SSUB16", [0xFAD1, 0xF002], 0x7E00_01FF, 0b1111),
    ("SASX", [0xFAA1, 0xF002], 0x7E83_FF82, 0b1100),
    ("SSAX", [0xFAE1, 0xF002], 0x807D_0282, 0b1111),
    ("UADD8", [0xFA81, 0xF042], 0x8000_0005, 0b0110),
    ("UADD16", [0xFA91, 0xF042], 0x8100_0005, 0b0011),
    ("USUB8", [0xFAC1, 0xF042], 0x7E00_02FF, 0b1100),
    ("USUB16", [0xFAD1, 0xF042], 0x7E00_01FF, 0b1100),
    ("UASX", [0xFAA1, 0xF042], 0x7E83_FF82, 0b1100),
    ("USAX", [0xFAE1, 0xF042], 0x807D_0282, 0b0000),
    ("QADD8", [0xFA81, 0xF012], 0x7F80_0005, 0b0101),
    ("SHADD8", [0xFA81, 0xF022], 0x4080_0002, 0b0101),
    ("UQSUB16", [0xFAD1, 0xF052], 0x7E00_0000, 0b0101),
    ("UHSUB8", [0xFAC1, 0xF062], 0x3F00_81FF, 0b0101),
];

#[test]
fn the_parallel_forms_set_ge_by_lane() {
    for (name, insn, result, ge) in PARALLEL {
        let regs = [
            (access!(r[1]), LANES.0),
            (access!(r[2]), LANES.1),
            (access!(ge), 0b0101),
        ];
        let mut core = core(&[insn[0], insn[1], B_SELF], &regs);
        assert_eq!(first_block(&mut core), CoreState::Running, "{name}");
        let got = (core.state().r[0], core.state().ge);
        assert_eq!(got, (result, ge), "{name}: {got:#x?}");
        assert_eq!(core.now().get(), 121, "{name}");
    }
}

/// `SEL r0, r1, r2` [DDI0553 rB.z §C2.4.178 p.842]: byte i from r1 where GE\[i\] is set, else from r2; GE kept.
#[test]
fn sel_takes_each_byte_by_its_ge_bit() {
    for (ge, result) in [
        (0b0101, 0xAA22_CC44),
        (0b1010, 0x11BB_33DD),
        (0b1111, 0x1122_3344),
        (0b0000, 0xAABB_CCDD),
    ] {
        let regs = [
            (access!(r[1]), 0x1122_3344),
            (access!(r[2]), 0xAABB_CCDD),
            (access!(ge), ge),
        ];
        let mut core = core(&[0xFAA1, 0xF082, B_SELF], &regs);
        first_block(&mut core);
        assert_eq!(core.state().r[0], result, "GE {ge:04b}");
        assert_eq!(core.state().ge, ge);
    }
}

/// `SMMUL r0, r1, r2` and `SMMULR r0, r1, r2` [DDI0553 rB.z §C2.4.197 p.872]: the top word of the signed product,
/// SMMULR's after adding `0x8000_0000`; each a multiply, 2.
#[test]
fn smmulr_rounds_the_top_word() {
    const SMMUL: [u16; 2] = [0xFB51, 0xF002];
    const SMMULR: [u16; 2] = [0xFB51, 0xF012];
    for (operands, truncated, rounded) in [
        // 0xC000_0000: the low word rounds up.
        ((0x4000_0000, 3), 0, 1),
        // 0x4000_0000: it doesn't.
        ((0x4000_0000, 1), 0, 0),
        // -1 * -2^31 = 0x8000_0000: exactly half rounds up.
        ((0xFFFF_FFFF, 0x8000_0000), 0, 1),
        // -1: 0xFFFF_FFFF truncated, 0 rounded.
        ((0xFFFF_FFFF, 1), 0xFFFF_FFFF, 0),
        // -2^31 * -2^31 = 2^62.
        ((0x8000_0000, 0x8000_0000), 0x4000_0000, 0x4000_0000),
    ] {
        for (insn, expected) in [(SMMUL, truncated), (SMMULR, rounded)] {
            let (r0, q, cycles) = run(insn, operands, 0);
            assert_eq!(r0, expected, "{insn:04x?} of {operands:#x?}");
            assert_eq!((q, cycles), (0, 122), "{insn:04x?}");
        }
    }
}

/// Without the DSP extension its instructions raise UNDEFINSTR after the condition test [DDI0553 rB.z §C1.3.3
/// p.463], the exception's 40: `QADD`, `SEL`, `SADD8`, `SSAT16`, `SMMULR`; SSAT and USAT, of the Main Extension
/// [DDI0553 rB.z §C2.4.209 p.887, §C2.4.284 p.999], run.
#[test]
fn without_the_dsp_extension_only_ssat_and_usat_run() {
    for (insn, raises) in [
        ([0xFA82, 0xF081], true),
        ([0xFAA1, 0xF082], true),
        ([0xFA81, 0xF002], true),
        ([0xF321, 0x0007], true),
        ([0xFB51, 0xF012], true),
        ([0xF301, 0x0007], false),
        ([0xF381, 0x0008], false),
    ] {
        let mut core = core(&[insn[0], insn[1], B_SELF], &[(access!(r[1]), 300)]);
        core.set_isa(isa_with(false, crate::unpredictable::undefined));
        let end = first_block(&mut core);
        if raises {
            assert_eq!(end, sync(&core), "{insn:04x?}");
            assert_eq!(core.state().exception, u32::from(Exception::UndefInstr));
            assert_eq!((core.state().pc, core.now().get()), (CODE, 40));
        } else {
            assert_eq!(end, CoreState::Running, "{insn:04x?}");
            assert_eq!(core.state().q, 1, "{insn:04x?}");
        }
    }
}
