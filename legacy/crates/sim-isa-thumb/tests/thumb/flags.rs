//! The IR of flag-setting sums and differences: what the JIT lowers (one arithmetic op for the result and V,
//! C as its own comparison, nothing for a zero operand) and the flags it leaves.

use sim_ir::{CmpOp, Op, optimize};

use crate::blocks::cpu;
use crate::cpu::{exec, translate_at};

const ADD_W_R0_R1_R2: [u16; 2] = [0xEB01, 0x0002];

/// The optimized block of `code` (one instruction).
fn optimized(code: &[u16]) -> Vec<Op> {
    let mut block = translate_at(&cpu(code), 1).block;
    optimize(&mut block);
    block.ops().to_vec()
}

fn carry_ops(ops: &[Op]) -> usize {
    ops.iter()
        .filter(|op| matches!(op, Op::AddCarry { .. } | Op::SubBorrow { .. }))
        .count()
}

fn compares(ops: &[Op]) -> Vec<CmpOp> {
    ops.iter()
        .filter_map(|op| match op {
            Op::Cmp(_, cmp, ..) => Some(*cmp),
            _ => None,
        })
        .collect()
}

#[test]
fn a_zero_immediate_needs_no_arithmetic_and_leaves_no_carry_out_and_no_overflow() {
    // (code, carry): cmp r0, #0; subs r0, #0; adds r0, #0; cmn.w r0, #0 (a subtraction has no borrow, C = 1).
    for (code, carry) in [
        (&[0x2800u16][..], true),
        (&[0x3800], true),
        (&[0x3000], false),
        (&[0xF110, 0x0F00], false),
    ] {
        let ops = optimized(code);
        assert_eq!(carry_ops(&ops), 0, "{code:04x?}: {ops:?}");
        for r0 in [0, 1, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF] {
            let mut c = cpu(code);
            c.regs[0] = r0;
            (c.c, c.v) = (!carry, true);
            exec(&mut c, 1);
            assert_eq!((c.c, c.v), (carry, false), "{code:04x?} r0 = {r0:#x}");
            assert_eq!(
                (c.n, c.z),
                (r0 >> 31 == 1, r0 == 0),
                "{code:04x?} r0 = {r0:#x}"
            );
            assert_eq!(c.regs[0], r0);
        }
    }
}

#[test]
fn rsbs_of_zero_still_negates() {
    // rsbs r0, r0, #0: the zero is the minuend, not the subtrahend.
    let mut c = cpu(&[0x4240]);
    c.regs[0] = 5;
    exec(&mut c, 1);
    assert_eq!(
        (c.regs[0], c.n, c.z, c.c, c.v),
        ((-5i32).cast_unsigned(), true, false, false, false)
    );
}

#[test]
fn a_comparison_computes_the_result_and_overflow_once_and_the_carry_by_comparison() {
    // cmp r0, r1 and subs r0, r0, r1: SubBorrow without its borrow output; C = r0 >= r1.
    for code in [&[0x4288u16][..], &[0x1A40]] {
        let ops = optimized(code);
        let [
            Op::SubBorrow {
                borrow, overflow, ..
            },
        ] = ops
            .iter()
            .filter(|op| matches!(op, Op::SubBorrow { .. }))
            .collect::<Vec<_>>()[..]
        else {
            panic!("{code:04x?}: one SubBorrow expected in {ops:?}");
        };
        assert_eq!(
            (borrow.is_some(), overflow.is_some()),
            (false, true),
            "{code:04x?}"
        );
        assert_eq!(compares(&ops), [CmpOp::GeUnsigned], "{code:04x?}");
    }
}

#[test]
fn a_flag_setting_sum_computes_the_carry_by_comparison_with_an_operand() {
    // adds r0, r1, r2
    let ops = optimized(&[0x1888]);
    let [
        Op::AddCarry {
            carry, overflow, ..
        },
    ] = ops
        .iter()
        .filter(|op| matches!(op, Op::AddCarry { .. }))
        .collect::<Vec<_>>()[..]
    else {
        panic!("one AddCarry expected in {ops:?}");
    };
    assert_eq!((carry.is_some(), overflow.is_some()), (false, true));
    assert_eq!(compares(&ops), [CmpOp::LtUnsigned]);
}

#[test]
fn a_sum_without_flags_emits_no_flag_computation() {
    let ops = optimized(&ADD_W_R0_R1_R2);
    assert_eq!(compares(&ops), []);
    assert!(
        ops.iter().all(|op| !matches!(
            op,
            Op::AddCarry { carry: Some(_), .. }
                | Op::AddCarry {
                    overflow: Some(_),
                    ..
                }
        )),
        "{ops:?}"
    );
}

/// `(result, C, V)` of `a + b` or `a - b` by the host's overflowing arithmetic (C of a subtraction is
/// NOT borrow).
fn reference(sum: bool, a: u32, b: u32) -> (u32, bool, bool) {
    let (x, y) = (a.cast_signed(), b.cast_signed());
    if sum {
        (
            a.wrapping_add(b),
            a.overflowing_add(b).1,
            x.overflowing_add(y).1,
        )
    } else {
        (
            a.wrapping_sub(b),
            !a.overflowing_sub(b).1,
            x.overflowing_sub(y).1,
        )
    }
}

#[test]
fn carries_and_overflows_of_sums_and_differences_at_the_edges() {
    // adds r0, r1, r2 and subs r0, r1, r2 over the values where carry and overflow change.
    let edges = [
        0,
        1,
        2,
        0x7FFF_FFFE,
        0x7FFF_FFFF,
        0x8000_0000,
        0x8000_0001,
        0xFFFF_FFFE,
        0xFFFF_FFFF,
    ];
    for (code, sum) in [(0x1888u16, true), (0x1A88, false)] {
        for a in edges {
            for b in edges {
                let mut c = cpu(&[code]);
                (c.regs[1], c.regs[2]) = (a, b);
                exec(&mut c, 1);
                let (res, carry, overflow) = reference(sum, a, b);
                let got = (c.regs[0], c.n, c.z, c.c, c.v);
                assert_eq!(
                    got,
                    (res, res >> 31 == 1, res == 0, carry, overflow),
                    "{code:#x} {a:#x} {b:#x}"
                );
            }
        }
    }
}
