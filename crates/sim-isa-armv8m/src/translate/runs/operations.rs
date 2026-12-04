//! The divides' guards, the flag-clobbering scope, and the DSP option.

use sim::RunEnd;

use crate::Exception;

use super::{B_SELF, CODE, core, first_block, flags, isa_with, with_flags};

/// `UDIV r0, r1, r2` [DDI0553 rB.z §C2.4.260 p.972] and `SDIV r0, r1, r2` [DDI0553 rB.z §C2.4.177 p.841].
const UDIV: [u16; 2] = [0xFBB1, 0xF0F2];
const SDIV: [u16; 2] = [0xFB91, 0xF0F2];

/// r0 after `division` of r1 by r2; the flags unchanged.
fn divided(division: [u16; 2], dividend: u32, divisor: u32) -> u32 {
    let mut regs = vec![
        (access!(r[0]), 0x1234),
        (access!(r[1]), dividend),
        (access!(r[2]), divisor),
    ];
    regs.extend(with_flags([1, 0, 1, 0]));
    let mut core = core(&[division[0], division[1], B_SELF], &regs);
    first_block(&mut core);
    // The divide 5, B 20 and its refill 100.
    assert_eq!(core.budget.now().get(), 125);
    assert_eq!(flags(&core.state), [1, 0, 1, 0]);
    core.state.r[0]
}

/// A divisor of 0 gives 0, `IntegerZeroDivideTrappingEnabled()` false (`CCR.DIV_0_TRP` 0, out of scope); the
/// quotient rounds towards zero; `0x8000_0000 / -1` is 2^31, whose low 32 bits are `0x8000_0000`, where x86's
/// `div` and `idiv` trap.
#[test]
fn a_division_by_0_gives_0_and_the_quotient_rounds_towards_zero() {
    for (division, dividend, divisor, quotient) in [
        (UDIV, 7, 2, 3),
        (UDIV, 0xFFFF_FFFF, 1, 0xFFFF_FFFF),
        (UDIV, 0xFFFF_FFFF, 0x10, 0x0FFF_FFFF),
        (UDIV, 5, 0, 0),
        (SDIV, (-7_i32).cast_unsigned(), 2, (-3_i32).cast_unsigned()),
        (SDIV, 7, (-2_i32).cast_unsigned(), (-3_i32).cast_unsigned()),
        (SDIV, 5, 0, 0),
        (SDIV, 0x8000_0000, 0xFFFF_FFFF, 0x8000_0000),
        (SDIV, 0x8000_0000, 1, 0x8000_0000),
    ] {
        let got = divided(division, dividend, divisor);
        assert_eq!(
            got, quotient,
            "{division:04x?}: {dividend:#x} / {divisor:#x}"
        );
    }
}

/// `ADDS r0, r0, r0` [DDI0553 rB.z §C2.4.7 p.542] of `0xC000_0000`: `0x8000_0000`, N and C set, Z and V clear.
const ADDS: u16 = 0x1800;
const ADDS_FLAGS: [u32; 4] = [1, 0, 1, 0];

/// An instruction whose x86 code changes the host flags but no Arm flag, after an ADDS whose flags the block's end
/// reads: they are stored before it. `CLZ r1, r2` (`lzcnt` of `0x8000_0000` sets ZF and clears CF)
/// [DDI0553 rB.z §C2.4.37 p.595], `UDIV r3, r1, r2` and `SDIV r3, r1, r2` (`div`, `idiv`), and `ROR.W r1, r2, r3`
/// (`ror` by `cl`) [DDI0553 rB.z §C2.4.121 p.747].
#[test]
fn the_flags_of_an_earlier_instruction_survive_one_that_clobbers_the_host_flags() {
    for (code, cycles) in [
        ([0xFAB2, 0xF182], 1),
        ([0xFBB1, 0xF3F2], 5),
        ([0xFB91, 0xF3F2], 5),
        ([0xFA62, 0xF103], 1),
    ] {
        let regs = [
            (access!(r[0]), 0xC000_0000),
            (access!(r[1]), 7),
            (access!(r[2]), 0x8000_0000),
            (access!(r[3]), 1),
        ];
        let mut core = core(&[ADDS, code[0], code[1], B_SELF], &regs);
        first_block(&mut core);
        assert_eq!(core.state.r[0], 0x8000_0000, "{code:04x?}");
        assert_eq!(flags(&core.state), ADDS_FLAGS, "{code:04x?}");
        // ADDS 1, the instruction, B 20 and its refill 100.
        assert_eq!(core.budget.now().get(), 121 + cycles, "{code:04x?}");
    }
}

/// ADC and SBC, with S or without, take C from wherever the block's code has it: in CF after ADDS
/// [DDI0553 rB.z §C2.4.7 p.542], in CF inverted (x86's borrow) after SUBS [DDI0553 rB.z §C2.4.241 p.945], or a
/// constant after ANDS of a rotated immediate [DDI0553 rB.z §C2.4.9 p.547]. r1 `0xFFFF_FFFF` and r2 1 make each of
/// the three C 1: `ADC{S}.W r3, r1, r2` [DDI0553 rB.z §C2.4.2 p.530] gives 1, `SBC{S}.W r3, r1, r2`
/// [DDI0553 rB.z §C2.4.175 p.837] `0xFFFF_FFFE`, each with C 1 again.
#[test]
fn adc_and_sbc_take_the_carry_of_the_instruction_before() {
    let setters: [&[u16]; 3] = [&[0x1888], &[0x1A88], &[0xF011, 0x4000]];
    let ops = [
        ([0xEB41, 0x0302], 1),
        ([0xEB51, 0x0302], 1),
        ([0xEB61, 0x0302], 0xFFFF_FFFE),
        ([0xEB71, 0x0302], 0xFFFF_FFFE),
    ];
    for setter in setters {
        for (op, r3) in ops {
            let mut program = setter.to_vec();
            program.extend(op);
            program.push(B_SELF);
            let regs = [(access!(r[1]), 0xFFFF_FFFF), (access!(r[2]), 1)];
            let mut core = core(&program, &regs);
            first_block(&mut core);
            assert_eq!(core.state.r[3], r3, "{program:04x?}");
            assert_eq!(core.state.c, 1, "{program:04x?}");
            // The flag setter 1, ADC or SBC 1, B 20 and its refill 100.
            assert_eq!(core.budget.now().get(), 122, "{program:04x?}");
        }
    }
}

/// CBZ's test of its register (`test`, `jz`) keeps the flags of an ADDS before it, taken or not
/// [DDI0553 rB.z §C2.4.31 p.588]: `CBZ r4, +0` (to the instruction after the next) ends the block.
#[test]
fn cbz_keeps_the_flags_of_an_earlier_instruction() {
    for (r4, pc, cycles) in [(1, CODE + 4, 21), (0, CODE + 6, 121)] {
        let regs = [(access!(r[0]), 0xC000_0000), (access!(r[4]), r4)];
        let mut core = core(&[ADDS, 0xB104, B_SELF, B_SELF], &regs);
        first_block(&mut core);
        assert_eq!(flags(&core.state), ADDS_FLAGS, "r4 {r4}");
        // ADDS 1, CBZ 20, and the refill 100 where it branches.
        assert_eq!((core.state.pc, core.budget.now().get()), (pc, cycles));
    }
}

/// The DSP instructions of the benchmarks [DDI0553 rB.z §C2.4.199 p.875, §C2.4.187 p.852, §C2.4.289 p.1004,
/// §C2.4.291 p.1007, §C2.4.243 p.948, §C2.4.245 p.951]: `SMULBB r0, r1, r2`, `SMLABB r0, r1, r2, r3`,
/// `UXTAB r0, r1, r2`, `UXTAH r0, r1, r2`, `SXTAB r0, r1, r2`, `SXTAH r0, r1, r2`.
const DSP: [[u16; 2]; 6] = [
    [0xFB11, 0xF002],
    [0xFB11, 0x3002],
    [0xFA51, 0xF082],
    [0xFA11, 0xF082],
    [0xFA41, 0xF082],
    [0xFA01, 0xF082],
];

/// Without the DSP extension its encodings are UNDEFINED [DDI0553 rB.z §C2.4.138 p.785 to §C2.4.293 p.1010]:
/// UNDEFINSTR at the instruction, after its condition test, its cycles the exception's, the registers untouched.
#[test]
fn a_dsp_instruction_without_the_extension_raises_undefined() {
    for code in DSP {
        let mut core = core(&[code[0], code[1], B_SELF], &[(access!(r[0]), 0x1234)]);
        core.isa = isa_with(false, crate::unpredictable::undefined);
        assert_eq!(first_block(&mut core), RunEnd::Sync, "{code:04x?}");
        let raised = u32::from(Exception::UndefInstr);
        assert_eq!(core.state.exception, raised, "{code:04x?}");
        assert_eq!((core.state.pc, core.state.r[0]), (CODE, 0x1234));
        assert_eq!(core.budget.now().get(), 40, "{code:04x?}");
    }
}

/// Without the extension, a DSP instruction whose condition fails in an IT block is a NOP of the exception's
/// cycles that ends its block: `IT EQ` [DDI0553 rB.z §C2.4.66 p.644] with Z clear, IT 30 and the instruction 40,
/// ITSTATE advanced past the block's last instruction.
#[test]
fn a_dsp_instruction_without_the_extension_whose_condition_fails_is_a_nop() {
    for code in DSP {
        let mut core = core(
            &[0xBF08, code[0], code[1], B_SELF],
            &[(access!(r[0]), 0x1234)],
        );
        core.isa = isa_with(false, crate::unpredictable::undefined);
        assert_eq!(first_block(&mut core), RunEnd::BudgetSpent, "{code:04x?}");
        assert_eq!(core.state.exception, u32::from(Exception::None));
        assert_eq!((core.state.pc, core.state.itstate), (CODE + 6, 0));
        assert_eq!((core.state.r[0], core.budget.now().get()), (0x1234, 70));
    }
}

/// With the extension, SMULBB multiplies the signed bottom halves [DDI0553 rB.z §C2.4.199 p.875]: -2 * 5; and
/// SMLABB sets Q where the accumulation overflows [DDI0553 rB.z §C2.4.187 p.852]: -32768 * -32768 + `0x4000_0000`.
#[test]
fn a_dsp_instruction_with_the_extension_runs() {
    let regs = [(access!(r[1]), 0x0003_FFFE), (access!(r[2]), 5)];
    let mut core = core(&[DSP[0][0], DSP[0][1], B_SELF], &regs);
    first_block(&mut core);
    assert_eq!(core.state.r[0], (-10_i32).cast_unsigned());
    assert_eq!(core.budget.now().get(), 122);
    let regs = [
        (access!(r[1]), 0x8000),
        (access!(r[2]), 0x8000),
        (access!(r[3]), 0x4000_0000),
    ];
    let mut core = self::core(&[DSP[1][0], DSP[1][1], B_SELF], &regs);
    first_block(&mut core);
    assert_eq!((core.state.r[0], core.state.q), (0x8000_0000, 1));
    assert_eq!(core.budget.now().get(), 123);
}

/// NOP T1 and T2 do nothing but take their cycles [DDI0553 rB.z §C2.4.130 p.770]: the hint 31, then B 20 and its
/// refill 100; the flags of before kept.
#[test]
fn a_nop_takes_its_cycles_and_nothing_else() {
    for code in [&[0xBF00, B_SELF][..], &[0xF3AF, 0x8000, B_SELF]] {
        let mut regs = vec![(access!(r[0]), 7)];
        regs.extend(with_flags([1, 0, 1, 1]));
        let mut core = core(code, &regs);
        assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
        assert_eq!((core.state.r[0], flags(&core.state)), (7, [1, 0, 1, 1]));
        assert_eq!(core.budget.now().get(), 151, "{code:04x?}");
    }
}

/// UDF T1 and T2 raise UNDEFINSTR at the instruction, its cycles the exception's [DDI0553 rB.z §C2.4.259 p.971];
/// in an IT block whose condition fails (`IT EQ`, Z clear) they are NOPs, IT 30 and the UDF 40.
#[test]
fn udf_raises_undefined_where_its_condition_passes() {
    for udf in [&[0xDE00][..], &[0xF7F0, 0xA000]] {
        let mut program = udf.to_vec();
        program.push(B_SELF);
        let mut core = core(&program, &[]);
        assert_eq!(first_block(&mut core), RunEnd::Sync, "{udf:04x?}");
        let raised = u32::from(Exception::UndefInstr);
        assert_eq!((core.state.exception, core.state.pc), (raised, CODE));
        assert_eq!(core.budget.now().get(), 40);
        let mut program = vec![0xBF08];
        program.extend(udf);
        program.extend([B_SELF, B_SELF]);
        let mut core = self::core(&program, &[(access!(z), 0)]);
        assert_eq!(first_block(&mut core), RunEnd::BudgetSpent, "{udf:04x?}");
        assert_eq!(core.state.exception, u32::from(Exception::None));
        assert_eq!(core.budget.now().get(), 70);
    }
}
