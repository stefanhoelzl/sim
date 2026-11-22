//! Unit tests of the lowering and of the interpreter, one rule each, with exact expected values (Arm ARM
//! operation semantics, `crates/sim-ir/README.md`). Each block takes its operands from registers, so nothing
//! folds before lowering, runs under the JIT and under the interpreter, and stores its results at `RAM`
//! (8 bytes each). The directed sweep against the evaluator is `ops.rs`.

use sim_engine::Exit;
use sim_ir::testgen::forged_val;
use sim_ir::{
    AccessKind, BinOp, Block, Builder, CmpOp, DivByZero, DivOverflow, DivSemantics, Op, RegId,
    Terminator, Ty, UnOp, Val,
};
use sim_types::Size;

use crate::diff::{CONFIGS, INTERPRETED, Outcome, actual};
use crate::support::{ENTRY, FAULT_BASE, FAULTING_HELPER, MMIO, RAM};

/// The JIT and the interpreter.
const ENGINES: [crate::diff::Config; 2] = [CONFIGS[0], INTERPRETED];

/// The operands: `a` and `b` are `ty` values taken from the I32 registers 1 and 2 (`a`) and 3 and 4 (`b`; the
/// high words only for `I64`), or from the I1 registers 8 and 9; the carry input is the I1 register 10.
#[derive(Clone, Copy)]
struct Operands {
    ty: Ty,
    a: u64,
    b: u64,
    carry: bool,
}

const fn ops(ty: Ty, a: u64, b: u64) -> Operands {
    Operands {
        ty,
        a,
        b,
        carry: false,
    }
}

/// The registers of `x`: low word, high word, the I1 register.
fn registers(x: Operands) -> Vec<u64> {
    let mut regs = vec![0; 16];
    regs[1] = x.a & 0xFFFF_FFFF;
    regs[2] = x.a >> 32;
    regs[3] = x.b & 0xFFFF_FFFF;
    regs[4] = x.b >> 32;
    regs[8] = x.a & 1;
    regs[9] = x.b & 1;
    regs[10] = u64::from(x.carry);
    regs
}

/// The operand `which` (0: a, 1: b) of type `ty`.
fn operand(b: &mut Builder, ty: Ty, which: u16) -> Val {
    if ty == Ty::I1 {
        return b.get_reg(Ty::I1, RegId(8 + which));
    }
    let lo = b.get_reg(Ty::I32, RegId(1 + 2 * which));
    match ty {
        Ty::I32 => lo,
        Ty::I64 => {
            let hi = b.get_reg(Ty::I32, RegId(2 + 2 * which));
            let lo = b.convert(UnOp::ZeroExtend, Ty::I64, lo);
            let hi = b.convert(UnOp::ZeroExtend, Ty::I64, hi);
            let shift = b.constant(Ty::I64, 32);
            let hi = b.bin(BinOp::Shl, hi, shift);
            b.bin(BinOp::Or, lo, hi)
        }
        _ => b.convert(UnOp::Truncate, ty, lo),
    }
}

/// Stores `v` as a 64-bit little-endian value in result slot `slot`.
fn put(b: &mut Builder, slot: u32, v: Val) {
    let (lo, hi) = match v.ty() {
        Ty::I64 => {
            let shift = b.constant(Ty::I64, 32);
            let hi = b.bin(BinOp::LShr, v, shift);
            (
                b.convert(UnOp::Truncate, Ty::I32, v),
                b.convert(UnOp::Truncate, Ty::I32, hi),
            )
        }
        Ty::I32 => (v, b.constant(Ty::I32, 0)),
        _ => (
            b.convert(UnOp::ZeroExtend, Ty::I32, v),
            b.constant(Ty::I32, 0),
        ),
    };
    for (word, value) in [(0, lo), (1, hi)] {
        let addr = b.constant(Ty::I32, u64::from(RAM + 8 * slot + 4 * word));
        b.store(addr, value, Size::Word, (AccessKind::Data, false));
    }
}

/// A block that runs `body` on the operands (a, b, carry input) and stores its results.
fn block(x: Operands, body: impl FnOnce(&mut Builder, Val, Val, Val) -> Vec<Val>) -> Block {
    let mut b = Builder::new(ENTRY);
    b.instr(ENTRY, 2);
    let (a, bb) = (operand(&mut b, x.ty, 0), operand(&mut b, x.ty, 1));
    let carry = b.get_reg(Ty::I1, RegId(10));
    let results = body(&mut b, a, bb, carry);
    for (slot, v) in (0..).zip(results) {
        put(&mut b, slot, v);
    }
    b.finish(Terminator::Jump(ENTRY + 4)).unwrap()
}

/// The results `body` computes on `x`, under `config`.
fn results_of(
    config: crate::diff::Config,
    x: Operands,
    n: usize,
    body: impl FnOnce(&mut Builder, Val, Val, Val) -> Vec<Val>,
) -> Vec<u64> {
    let out = actual(&block(x, body), &registers(x), config);
    assert_eq!(out.exit, Exit::Stepped, "{config:?}");
    (0..n)
        .map(|i| {
            let at = 8 * i;
            u64::from_le_bytes(out.ram[at..at + 8].try_into().unwrap())
        })
        .collect()
}

/// `body` computes `want` on `x`, under the JIT and under the interpreter.
fn check(x: Operands, want: &[u64], body: impl Fn(&mut Builder, Val, Val, Val) -> Vec<Val>) {
    for config in ENGINES {
        assert_eq!(results_of(config, x, want.len(), &body), want, "{config:?}");
    }
}

/// `ops` on the operands, each as `a op b`.
fn bins(x: Operands, list: &[BinOp], want: &[u64]) {
    check(x, want, |b, a, bb, _| {
        list.iter().map(|&op| b.bin(op, a, bb)).collect()
    });
}

const WRAP: DivSemantics = DivSemantics {
    by_zero: DivByZero::Zero,
    overflow: DivOverflow::Wrap,
};
const SATURATE_ONES: DivSemantics = DivSemantics {
    by_zero: DivByZero::AllOnes,
    overflow: DivOverflow::Saturate,
};
const SATURATE_DIVIDEND: DivSemantics = DivSemantics {
    by_zero: DivByZero::Dividend,
    overflow: DivOverflow::Saturate,
};

#[test]
fn shifts_and_rotates_by_less_than_the_width() {
    use BinOp::{AShr, LShr, RotL, RotR, Shl};
    // 0x1234_5678 by 4.
    bins(
        ops(Ty::I32, 0x1234_5678, 4),
        &[Shl, LShr, AShr, RotR, RotL],
        &[
            0x2345_6780,
            0x0123_4567,
            0x0123_4567,
            0x8123_4567,
            0x2345_6781,
        ],
    );
    // An 8-bit rotate by one wraps within the 8 bits.
    bins(ops(Ty::I8, 0x81, 1), &[RotL, RotR], &[0x03, 0xC0]);
}

#[test]
fn shifts_by_the_width_or_more_clear_and_rotates_take_the_amount_modulo_the_width() {
    use BinOp::{AShr, LShr, RotL, RotR, Shl};
    bins(
        ops(Ty::I32, 0x8000_0001, 36),
        &[Shl, LShr, AShr, RotR, RotL],
        &[0, 0, 0xFFFF_FFFF, 0x1800_0000, 0x0000_0018],
    );
}

#[test]
fn shifts_and_rotates_by_a_constant_amount() {
    use BinOp::{AShr, LShr, RotL, RotR, Shl};
    let list = [Shl, LShr, AShr, RotR, RotL];
    // By 4 (< width) and by 40 (>= width), the amount known when the block is lowered.
    for (amount, want) in [
        (
            4,
            [
                0x2345_6780,
                0x0123_4567,
                0x0123_4567,
                0x8123_4567,
                0x2345_6781,
            ],
        ),
        (40, [0, 0, 0, 0x7812_3456, 0x3456_7812]),
    ] {
        check(ops(Ty::I32, 0x1234_5678, 0), &want, |b, a, _, _| {
            let k = b.constant(Ty::I32, amount);
            list.iter().map(|&op| b.bin(op, a, k)).collect()
        });
    }
}

#[test]
fn multiply_high_is_the_upper_half_of_the_double_width_product() {
    use BinOp::{MulHiSigned as S, MulHiSignedUnsigned as SU, MulHiUnsigned as U};
    // MIN x MIN, then -1 x -1 (all ones), at each width: signed x signed, unsigned x unsigned, signed x unsigned.
    bins(ops(Ty::I8, 0x80, 0x80), &[S, U, SU], &[0x40, 0x40, 0xC0]);
    bins(ops(Ty::I8, 0xFF, 0xFF), &[S, U, SU], &[0, 0xFE, 0xFF]);
    bins(
        ops(Ty::I16, 0x8000, 0x8000),
        &[S, U, SU],
        &[0x4000, 0x4000, 0xC000],
    );
    bins(
        ops(Ty::I32, 0x8000_0000, 0x8000_0000),
        &[S, U, SU],
        &[0x4000_0000, 0x4000_0000, 0xC000_0000],
    );
    bins(
        ops(Ty::I32, 0xFFFF_FFFF, 0xFFFF_FFFF),
        &[S, U, SU],
        &[0, 0xFFFF_FFFE, 0xFFFF_FFFF],
    );
    let min = 1_u64 << 63;
    bins(
        ops(Ty::I64, min, min),
        &[S, U, SU],
        &[1 << 62, 1 << 62, 3 << 62],
    );
    bins(
        ops(Ty::I64, u64::MAX, u64::MAX),
        &[S, U, SU],
        &[0, u64::MAX - 1, u64::MAX],
    );
    // A positive signed operand: 1 x (2^64 - 1) has upper half 0.
    bins(ops(Ty::I64, 1, u64::MAX), &[SU], &[0]);
}

#[test]
fn unsigned_division_and_remainder() {
    use BinOp::{DivUnsigned as D, RemUnsigned as R};
    let z = DivByZero::Zero;
    bins(ops(Ty::I32, 100, 7), &[D(z), R(z)], &[14, 2]);
    bins(
        ops(Ty::I32, 0xFFFF_FFF9, 2),
        &[D(z), R(z)],
        &[0x7FFF_FFFC, 1],
    );
    bins(ops(Ty::I8, 0xFF, 0x10), &[D(z), R(z)], &[0x0F, 0x0F]);
    bins(ops(Ty::I16, 1000, 7), &[D(z), R(z)], &[142, 6]);
    bins(
        ops(Ty::I64, u64::MAX, 10),
        &[D(z), R(z)],
        &[1_844_674_407_370_955_161, 5],
    );
}

#[test]
fn division_by_zero_gives_the_selected_value() {
    use BinOp::{DivUnsigned as D, RemUnsigned as R};
    let list = [
        D(DivByZero::Zero),
        D(DivByZero::AllOnes),
        D(DivByZero::Dividend),
        R(DivByZero::Zero),
        R(DivByZero::AllOnes),
        R(DivByZero::Dividend),
    ];
    bins(
        ops(Ty::I32, 0x1234, 0),
        &list,
        &[0, 0xFFFF_FFFF, 0x1234, 0, 0xFFFF_FFFF, 0x1234],
    );
    bins(ops(Ty::I8, 0x12, 0), &list, &[0, 0xFF, 0x12, 0, 0xFF, 0x12]);
}

#[test]
fn signed_division_and_remainder() {
    use BinOp::{DivSigned as D, RemSigned as R};
    // -7 / 2 = -3 remainder -1 (truncating); 100 / 7.
    bins(
        ops(Ty::I32, 0xFFFF_FFF9, 2),
        &[D(WRAP), R(WRAP)],
        &[0xFFFF_FFFD, 0xFFFF_FFFF],
    );
    bins(ops(Ty::I32, 100, 7), &[D(WRAP), R(WRAP)], &[14, 2]);
    bins(ops(Ty::I8, 0xF9, 2), &[D(WRAP), R(WRAP)], &[0xFD, 0xFF]);
    bins(
        ops(Ty::I16, 0xFFF9, 0xFFFE),
        &[D(WRAP), R(WRAP)],
        &[3, 0xFFFF],
    );
}

#[test]
fn signed_division_by_zero_and_overflow_follow_the_parameters() {
    use BinOp::{DivSigned as D, RemSigned as R};
    let list = [
        D(WRAP),
        R(WRAP),
        D(SATURATE_ONES),
        R(SATURATE_ONES),
        D(SATURATE_DIVIDEND),
        R(SATURATE_DIVIDEND),
    ];
    // By zero: 0 / the all-ones value / the dividend.
    bins(
        ops(Ty::I32, 7, 0),
        &list,
        &[0, 0, 0xFFFF_FFFF, 0xFFFF_FFFF, 7, 7],
    );
    // MIN / -1: the wrapped quotient MIN and remainder 0, or the saturated quotient MAX and remainder all ones.
    let overflow = |ty: Ty, min: u64| {
        let m1 = ty.mask();
        bins(ops(ty, min, m1), &list[..4], &[min, 0, min - 1, m1]);
    };
    overflow(Ty::I8, 0x80);
    overflow(Ty::I16, 0x8000);
    overflow(Ty::I32, 0x8000_0000);
    overflow(Ty::I64, 1 << 63);
}

#[test]
fn saturating_unsigned_add_and_subtract() {
    use BinOp::{SatAddUnsigned as Add, SatSubUnsigned as Sub};
    bins(ops(Ty::I8, 0xF0, 0x20), &[Add, Sub], &[0xFF, 0xD0]);
    bins(ops(Ty::I8, 1, 2), &[Add, Sub], &[3, 0]);
    bins(
        ops(Ty::I32, 0xFFFF_FFF0, 0x20),
        &[Add, Sub],
        &[0xFFFF_FFFF, 0xFFFF_FFD0],
    );
    bins(ops(Ty::I32, 5, 3), &[Add, Sub], &[8, 2]);
}

#[test]
fn comparisons_differ_in_signed_and_unsigned_order() {
    use CmpOp::{
        Eq, GeSigned, GeUnsigned, GtSigned, GtUnsigned, LeSigned, LeUnsigned, LtSigned, LtUnsigned,
        Ne,
    };
    let list = [
        Eq, Ne, LtSigned, LeSigned, GtSigned, GeSigned, LtUnsigned, LeUnsigned, GtUnsigned,
        GeUnsigned,
    ];
    let row = |ty, a, b, want: [u64; 10]| {
        check(ops(ty, a, b), &want, |bld, x, y, _| {
            list.iter().map(|&op| bld.cmp(op, x, y)).collect()
        });
    };
    // The all-ones value is -1 or the maximum against 0; equal operands.
    for ty in [Ty::I8, Ty::I32, Ty::I64] {
        row(ty, ty.mask(), 0, [0, 1, 1, 1, 0, 0, 0, 0, 1, 1]);
        row(ty, 5, 5, [1, 0, 0, 1, 0, 1, 0, 1, 0, 1]);
    }
    // An I1 value is 0 or -1 in the signed order: 1 < 0.
    row(Ty::I1, 1, 0, [0, 1, 1, 1, 0, 0, 0, 0, 1, 1]);
}

#[test]
fn negation_count_leading_zeros_and_extension() {
    check(ops(Ty::I32, 5, 0), &[0xFFFF_FFFB], |b, a, _, _| {
        vec![b.un(UnOp::Neg, a)]
    });
    for (ty, a, want) in [
        (Ty::I8, 0x10, 3),
        (Ty::I16, 1, 15),
        (Ty::I32, 0, 32),
        (Ty::I8, 0, 8),
    ] {
        check(ops(ty, a, 0), &[want], |b, x, _, _| {
            vec![b.un(UnOp::Clz, x)]
        });
    }
    // An I1 value sign-extends to all ones.
    check(ops(Ty::I1, 1, 0), &[0xFFFF_FFFF], |b, a, _, _| {
        vec![b.convert(UnOp::SignExtend, Ty::I32, a)]
    });
    check(ops(Ty::I1, 1, 0), &[0xFF], |b, a, _, _| {
        vec![b.convert(UnOp::SignExtend, Ty::I8, a)]
    });
}

#[test]
fn add_and_subtract_with_a_carry_input() {
    // 0xFFFF_FFFF + 0 + 1 carries out; 0x7FFF_FFFF + 0 + 1 overflows; 0 - 0 - 1 borrows (carry out = borrow).
    let carrying = |a, b| Operands {
        carry: true,
        ..ops(Ty::I32, a, b)
    };
    let add = |bld: &mut Builder, x: Val, y: Val, c: Val| {
        let (res, carry, overflow) = bld.add_carry(x, y, c);
        vec![res, carry, overflow]
    };
    let subtract = |bld: &mut Builder, x: Val, y: Val, c: Val| {
        let (res, carry, overflow) = bld.sub_borrow(x, y, c);
        vec![res, carry, overflow]
    };
    check(carrying(0xFFFF_FFFF, 0), &[0, 1, 0], add);
    check(carrying(0x7FFF_FFFF, 0), &[0x8000_0000, 0, 1], add);
    check(carrying(0, 0), &[0xFFFF_FFFF, 1, 0], subtract);
}

#[test]
fn add_and_subtract_without_a_carry_input_compute_only_the_outputs_in_use() {
    let flags = |sub: bool, carry: bool, overflow: bool| {
        move |bld: &mut Builder, x: Val, y: Val, _: Val| {
            let zero = bld.constant(Ty::I1, 0);
            let (res, c, v) = if sub {
                bld.sub_borrow(x, y, zero)
            } else {
                bld.add_carry(x, y, zero)
            };
            let mut out = vec![res];
            if carry {
                out.push(c);
            }
            if overflow {
                out.push(v);
            }
            out
        }
    };
    // Carry only, overflow only, both, neither; add (0xFFFF_FFFF + 1 carries) and subtract (0 - 1 borrows).
    check(
        ops(Ty::I32, 0xFFFF_FFFF, 1),
        &[0, 1],
        flags(false, true, false),
    );
    check(
        ops(Ty::I32, 0x7FFF_FFFF, 1),
        &[0x8000_0000, 1],
        flags(false, false, true),
    );
    check(
        ops(Ty::I32, 0xFFFF_FFFF, 1),
        &[0, 1, 0],
        flags(false, true, true),
    );
    check(ops(Ty::I32, 3, 1), &[4], flags(false, false, false));
    check(
        ops(Ty::I32, 0, 1),
        &[0xFFFF_FFFF, 1],
        flags(true, true, false),
    );
    check(
        ops(Ty::I32, 0x8000_0000, 1),
        &[0x7FFF_FFFF, 1],
        flags(true, false, true),
    );
    check(ops(Ty::I32, 3, 1), &[2], flags(true, false, false));
}

#[test]
fn add_and_subtract_with_a_carry_input_at_the_other_widths() {
    let carrying = |ty, a, b| Operands {
        carry: true,
        ..ops(ty, a, b)
    };
    let add = |bld: &mut Builder, x: Val, y: Val, c: Val| {
        let (res, carry, overflow) = bld.add_carry(x, y, c);
        vec![res, carry, overflow]
    };
    let subtract = |bld: &mut Builder, x: Val, y: Val, c: Val| {
        let (res, carry, overflow) = bld.sub_borrow(x, y, c);
        vec![res, carry, overflow]
    };
    check(carrying(Ty::I8, 0xFF, 0), &[0, 1, 0], add);
    check(carrying(Ty::I8, 0x7F, 0), &[0x80, 0, 1], add);
    check(carrying(Ty::I16, 0xFFFF, 0), &[0, 1, 0], add);
    check(carrying(Ty::I64, u64::MAX, 0), &[0, 1, 0], add);
    check(carrying(Ty::I8, 0x80, 0), &[0x7F, 0, 1], subtract);
    check(carrying(Ty::I64, 0, 0), &[u64::MAX, 1, 0], subtract);
}

#[test]
fn arithmetic_and_logic_at_every_width() {
    use BinOp::{Add, And, Mul, Or, Sub, Xor};
    let list = [Add, Sub, Mul, And, Or, Xor];
    // 0xF0..F0 (-16) and 0x20 (32): -16 x 32 = -512.
    bins(
        ops(Ty::I8, 0xF0, 0x20),
        &list,
        &[0x10, 0xD0, 0x00, 0x20, 0xF0, 0xD0],
    );
    bins(
        ops(Ty::I32, 0xFFFF_FFF0, 0x20),
        &list,
        &[
            0x10,
            0xFFFF_FFD0,
            0xFFFF_FE00,
            0x20,
            0xFFFF_FFF0,
            0xFFFF_FFD0,
        ],
    );
    bins(
        ops(Ty::I64, 0xFFFF_FFFF_FFFF_FFF0, 0x20),
        &list,
        &[
            0x10,
            0xFFFF_FFFF_FFFF_FFD0,
            0xFFFF_FFFF_FFFF_FE00,
            0x20,
            0xFFFF_FFFF_FFFF_FFF0,
            0xFFFF_FFFF_FFFF_FFD0,
        ],
    );
    bins(ops(Ty::I1, 1, 1), &[And, Or, Xor], &[1, 1, 0]);
}

#[test]
fn not_inverts_all_bits_of_its_width_and_the_flag() {
    for (ty, a, want) in [
        (Ty::I1, 1, 0),
        (Ty::I1, 0, 1),
        (Ty::I8, 0x0F, 0xF0),
        (Ty::I32, 0x0F0F_0F0F, 0xF0F0_F0F0),
    ] {
        check(ops(ty, a, 0), &[want], |b, x, _, _| {
            vec![b.un(UnOp::Not, x)]
        });
    }
}

#[test]
fn select_takes_the_first_value_for_a_true_condition() {
    for (carry, want) in [(true, 0x1111), (false, 0x2222)] {
        let x = Operands {
            carry,
            ..ops(Ty::I32, 0x1111, 0x2222)
        };
        check(x, &[want], |b, a, bb, c| vec![b.select(c, a, bb)]);
    }
}

#[test]
fn loads_and_stores_at_a_run_time_address_extend_by_their_size_and_signedness() {
    // Store 0xCAFE_BABE at a RAM address held in a register, read it back as word, half and byte, zero- and
    // sign-extended.
    let x = ops(Ty::I32, u64::from(RAM + 0x100), 0xCAFE_BABE);
    check(
        x,
        &[0xCAFE_BABE, 0xBABE, 0xFFFF_BABE, 0xBE, 0xFFFF_FFBE],
        |b, addr, value, _| {
            b.store(addr, value, Size::Word, (AccessKind::Data, false));
            vec![
                b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false)),
                b.load(Ty::I32, addr, Size::Half, (AccessKind::Data, false)),
                b.load_signed(Ty::I32, addr, Size::Half, (AccessKind::Data, false)),
                b.load(Ty::I32, addr, Size::Byte, (AccessKind::Data, false)),
                b.load_signed(Ty::I32, addr, Size::Byte, (AccessKind::Data, false)),
            ]
        },
    );
    // Half and byte stores write only their size.
    check(x, &[0xCAFE_1234], |b, addr, value, _| {
        b.store(addr, value, Size::Word, (AccessKind::Data, false));
        let narrow = b.constant(Ty::I16, 0x1234);
        b.store(addr, narrow, Size::Half, (AccessKind::Data, false));
        vec![b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false))]
    });
    check(x, &[0xCAFE_BA77], |b, addr, value, _| {
        b.store(addr, value, Size::Word, (AccessKind::Data, false));
        let narrow = b.constant(Ty::I8, 0x77);
        b.store(addr, narrow, Size::Byte, (AccessKind::Data, false));
        vec![b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false))]
    });
}

#[test]
fn a_branch_inside_the_instruction_after_a_slow_access_that_requests_an_exit_still_skips() {
    // One instruction: a load from a device register that requests an exit (the test device does for addresses
    // with bits 4..8 set), `if r2 == r3 skip`, `r0 = 1`, the label, `r1 = 2`. The rest of the instruction
    // completes, then the block ends at the exit request.
    for (equal, r0) in [(true, 0), (false, 1)] {
        let block = plain(|b| {
            let (x, y) = (b.get_reg(Ty::I32, RegId(2)), b.get_reg(Ty::I32, RegId(3)));
            let device = b.constant(Ty::I32, u64::from(MMIO + 0xF0));
            let _ = b.load(Ty::I32, device, Size::Word, (AccessKind::Data, false));
            let same = b.cmp(CmpOp::Eq, x, y);
            let skip = b.label();
            b.branch_if(same, skip);
            let one = b.constant(Ty::I32, 1);
            b.set_reg(RegId(0), one);
            b.bind(skip);
            let two = b.constant(Ty::I32, 2);
            b.set_reg(RegId(1), two);
        });
        for config in ENGINES {
            let mut regs = vec![0; 16];
            (regs[2], regs[3]) = (5, if equal { 5 } else { 6 });
            let out = actual(&block, &regs, config);
            assert_eq!(
                (out.exit, out.regs[0], out.regs[1]),
                (Exit::ExitRequested, r0, 2),
                "{config:?}, equal {equal}"
            );
        }
    }
}

/// A block of one instruction that runs `body` (no operands) and stops.
fn plain(body: impl FnOnce(&mut Builder)) -> Block {
    let mut b = Builder::new(ENTRY);
    b.instr(ENTRY, 2);
    body(&mut b);
    b.finish(Terminator::Jump(ENTRY + 4)).unwrap()
}

fn run_plain(config: crate::diff::Config, block: &Block) -> Outcome {
    actual(block, &[0; 16], config)
}

#[test]
fn a_load_or_store_at_an_unmapped_constant_address_faults_at_that_instruction() {
    // The test environment resolves odd unmapped addresses when the block is lowered (`TestEnv::resolve`).
    for config in ENGINES {
        let load = plain(|b| {
            let addr = b.constant(Ty::I32, u64::from(FAULT_BASE) + 1);
            let v = b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false));
            b.set_reg(RegId(0), v);
        });
        let store = plain(|b| {
            let addr = b.constant(Ty::I32, u64::from(FAULT_BASE) + 5);
            let v = b.constant(Ty::I32, 1);
            b.store(addr, v, Size::Word, (AccessKind::Data, false));
        });
        for (block, addr) in [(load, FAULT_BASE + 1), (store, FAULT_BASE + 5)] {
            let out = run_plain(config, &block);
            assert_eq!((out.exit, out.pc), (Exit::Fault(addr), ENTRY), "{config:?}");
        }
    }
}

#[test]
fn an_access_that_faults_when_it_runs_ends_the_block_at_that_instruction() {
    // An even unmapped constant address is not resolved when the block is lowered: the page table answers, and
    // the slow path faults. A helper may fault too.
    for config in ENGINES {
        let load = plain(|b| {
            let addr = b.constant(Ty::I32, u64::from(FAULT_BASE));
            let v = b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false));
            b.set_reg(RegId(0), v);
        });
        let store = plain(|b| {
            let addr = b.constant(Ty::I32, u64::from(FAULT_BASE) + 4);
            let v = b.constant(Ty::I32, 1);
            b.store(addr, v, Size::Word, (AccessKind::Data, false));
        });
        // A store that crosses a page boundary tests the flags of both pages.
        let crossing = plain(|b| {
            let addr = b.constant(Ty::I32, u64::from(FAULT_BASE) + 0xFFE);
            let v = b.constant(Ty::I32, 1);
            b.store(addr, v, Size::Word, (AccessKind::Data, false));
        });
        let helper = plain(|b| b.call(FAULTING_HELPER, &[]));
        for (block, fault) in [
            (load, FAULT_BASE),
            (store, FAULT_BASE + 4),
            (crossing, FAULT_BASE + 0xFFE),
            (helper, 0xDEAD),
        ] {
            let out = run_plain(config, &block);
            assert_eq!(
                (out.exit, out.pc),
                (Exit::Fault(fault), ENTRY),
                "{config:?}"
            );
        }
    }
}

#[test]
fn constants_may_be_defined_in_any_index_order() {
    // Values keep the indices they were given: 9 is defined before 2.
    let ops = vec![
        Op::InstrStart {
            pc: ENTRY,
            cycles: 2,
        },
        Op::Const(forged_val(9, Ty::I32), 3),
        Op::Const(forged_val(2, Ty::I32), 4),
        Op::SetReg(RegId(0), forged_val(2, Ty::I32)),
        Op::SetReg(RegId(1), forged_val(9, Ty::I32)),
    ];
    let block = Block::replay(ENTRY, ops, Terminator::Jump(ENTRY + 4)).unwrap();
    for config in ENGINES {
        let out = run_plain(config, &block);
        assert_eq!((out.regs[0], out.regs[1]), (4, 3), "{config:?}");
    }
}

#[test]
fn slow_path_accesses_keep_their_size_kind_and_value() {
    // A half-word store of a 16-bit, an 8-bit and a 64-bit value to a device register, with the kinds the
    // exception logic uses (stacking, vector fetch), then the halfword read back with the same kinds.
    for config in ENGINES {
        let block = plain(|b| {
            let at = |b: &mut Builder, off| b.constant(Ty::I32, u64::from(MMIO + off));
            let (a16, a8) = (b.constant(Ty::I16, 0xBEEF), b.constant(Ty::I8, 0x5A));
            let a64 = b.constant(Ty::I64, 0x1_2345_6789);
            let (p0, p1, p2) = (at(b, 0), at(b, 4), at(b, 8));
            b.store(p0, a16, Size::Half, (AccessKind::Stack, false));
            b.store(p1, a8, Size::Byte, (AccessKind::Data, false));
            b.store(p2, a64, Size::Word, (AccessKind::VectorFetch, false));
            let back = b.load(Ty::I32, p0, Size::Half, (AccessKind::VectorFetch, false));
            let back2 = b.load(Ty::I32, p2, Size::Word, (AccessKind::Stack, false));
            b.set_reg(RegId(0), back);
            b.set_reg(RegId(1), back2);
        });
        let out = run_plain(config, &block);
        assert_eq!(out.regs[0], 0xBEEF, "{config:?}");
        assert_eq!(out.regs[1], 0x2345_6789, "{config:?}");
        let stored: Vec<(u32, u8)> = out.mmio.bytes.iter().map(|(&a, &v)| (a, v)).collect();
        assert_eq!(
            stored,
            [
                (MMIO, 0xEF),
                (MMIO + 1, 0xBE),
                (MMIO + 4, 0x5A),
                (MMIO + 8, 0x89),
                (MMIO + 9, 0x67),
                (MMIO + 10, 0x45),
                (MMIO + 11, 0x23)
            ]
        );
    }
}

#[test]
fn byte_swap_bit_reverse_and_saturation_to_a_bit_width() {
    let un = |ty, a, op, want| {
        check(ops(ty, a, 0), &[want], move |b, x, _, _| vec![b.un(op, x)]);
    };
    un(Ty::I32, 0x1234_5678, UnOp::ByteSwap, 0x7856_3412);
    un(Ty::I32, 1, UnOp::BitReverse, 0x8000_0000);
    // Signed saturation clamps to -2^(n-1)..2^(n-1)-1 and leaves a value in range alone.
    un(Ty::I32, 0x1FF, UnOp::SatSigned(8), 0x7F);
    un(Ty::I32, 0xFFFF_FE00, UnOp::SatSigned(8), 0xFFFF_FF80);
    un(Ty::I32, 5, UnOp::SatSigned(8), 5);
    un(Ty::I32, 0x8000_0000, UnOp::SatSigned(32), 0x8000_0000);
    // Unsigned saturation of the signed value clamps to 0..2^n-1.
    un(Ty::I32, 0x1FF, UnOp::SatUnsigned(8), 0xFF);
    un(Ty::I32, 0xFFFF_FFFF, UnOp::SatUnsigned(8), 0);
    un(Ty::I32, 7, UnOp::SatUnsigned(8), 7);
}

#[test]
fn add_and_subtract_with_a_carry_input_compute_only_the_outputs_in_use() {
    let carrying = |a, b| Operands {
        carry: true,
        ..ops(Ty::I32, a, b)
    };
    let flags = |sub: bool, carry: bool, overflow: bool| {
        move |bld: &mut Builder, x: Val, y: Val, c: Val| {
            let (res, cf, vf) = if sub {
                bld.sub_borrow(x, y, c)
            } else {
                bld.add_carry(x, y, c)
            };
            let mut out = vec![res];
            if carry {
                out.push(cf);
            }
            if overflow {
                out.push(vf);
            }
            out
        }
    };
    // The carry input is 1: 0xFFFF_FFFF + 0 + 1 carries, 0x7FFF_FFFF + 0 + 1 overflows, 0 - 0 - 1 borrows.
    check(carrying(0xFFFF_FFFF, 0), &[0], flags(false, false, false));
    check(carrying(0xFFFF_FFFF, 0), &[0, 1], flags(false, true, false));
    check(
        carrying(0x7FFF_FFFF, 0),
        &[0x8000_0000, 1],
        flags(false, false, true),
    );
    check(carrying(0, 0), &[0xFFFF_FFFF, 1], flags(true, true, false));
    check(carrying(0, 0), &[0xFFFF_FFFF, 0], flags(true, false, true));
}
