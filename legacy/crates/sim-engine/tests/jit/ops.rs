//! Directed lowering and interpreter tests of every pure op on run-time operands. The JIT runs
//! `sim_ir::optimize` on every block, which folds ops on constants before lowering (or precompiling for the
//! interpreter), and random blocks compute mostly from constants; so
//! these blocks take their operands from registers: a value `x`, a second value, zero, the signed minimum
//! and -1 (division by zero, `MIN / -1`), all unknown at translation time. Each block folds its results into
//! one register (exclusive or), so every result is live.

use sim_ir::{
    BinOp, Block, Builder, CmpOp, DivByZero, DivOverflow, DivSemantics, Op, RegId, Terminator, Ty,
    UnOp, Val,
};

use crate::diff::{CONFIGS, INTERPRETED, actual, differences, expected};
use crate::support::{ENTRY, seeded_regs};

/// The test register of each type.
fn reg(ty: Ty) -> RegId {
    RegId(match ty {
        Ty::I1 => 8,
        Ty::I8 => 12,
        Ty::I16 => 13,
        Ty::I64 => 14,
        _ => 1,
    })
}

const WIDE: [Ty; 4] = [Ty::I8, Ty::I16, Ty::I32, Ty::I64];
const ALL: [Ty; 5] = [Ty::I1, Ty::I8, Ty::I16, Ty::I32, Ty::I64];

/// Run-time operands of type `ty`: `[x, y, zero, min, minus_one]` (only the first three for `I1`).
fn operands(b: &mut Builder, ty: Ty) -> Vec<Val> {
    let x = b.get_reg(ty, reg(ty));
    let pattern = b.constant(ty, 0x5A5A_5A5A_5A5A_5A5A & ty.mask());
    let y = b.bin(BinOp::Xor, x, pattern);
    let zero = b.bin(BinOp::Xor, x, x);
    if ty == Ty::I1 {
        return vec![x, y, zero];
    }
    let min = b.constant(ty, 1 << (ty.bits() - 1));
    let min = b.bin(BinOp::Or, zero, min);
    let ones = b.constant(ty, ty.mask());
    let minus_one = b.bin(BinOp::Or, x, ones);
    vec![x, y, zero, min, minus_one]
}

/// A block that runs `body` on the operands of `ty` and stores the exclusive or of its results in the
/// register of `out`.
fn block(ty: Ty, out: Ty, body: impl FnOnce(&mut Builder, &[Val]) -> Vec<Val>) -> Block {
    let mut b = Builder::new(ENTRY);
    b.instr(ENTRY, 2);
    let ops = operands(&mut b, ty);
    let results = body(&mut b, &ops);
    let folded = results
        .into_iter()
        .reduce(|acc, r| b.bin(BinOp::Xor, acc, r))
        .unwrap();
    b.set_reg(reg(out), folded);
    b.finish(Terminator::Jump(ENTRY + 4)).unwrap()
}

/// The JIT and the interpreter run `block` as the evaluator does, from several register states.
fn check(block: &Block) {
    for seed in 0..3 {
        let regs = seeded_regs(seed);
        for config in [CONFIGS[0], INTERPRETED] {
            let d = differences(&actual(block, &regs, config), &expected(block, &regs));
            assert!(d.is_empty(), "{config:?}: {d}{block:#?}");
        }
    }
}

/// Every binary op at every width, on pairs including division by zero and `MIN / -1`.
#[test]
fn binary_ops_on_run_time_operands() {
    let divs = [
        DivSemantics {
            by_zero: DivByZero::Zero,
            overflow: DivOverflow::Wrap,
        },
        DivSemantics {
            by_zero: DivByZero::AllOnes,
            overflow: DivOverflow::Saturate,
        },
        DivSemantics {
            by_zero: DivByZero::Dividend,
            overflow: DivOverflow::Wrap,
        },
    ];
    let mut ops = vec![
        BinOp::Add,
        BinOp::Sub,
        BinOp::Mul,
        BinOp::MulHiSigned,
        BinOp::MulHiUnsigned,
        BinOp::MulHiSignedUnsigned,
        BinOp::And,
        BinOp::Or,
        BinOp::Xor,
        BinOp::Shl,
        BinOp::LShr,
        BinOp::AShr,
        BinOp::RotR,
        BinOp::RotL,
        BinOp::SatAddSigned,
        BinOp::SatAddUnsigned,
        BinOp::SatSubSigned,
        BinOp::SatSubUnsigned,
    ];
    for s in divs {
        ops.extend([
            BinOp::DivUnsigned(s.by_zero),
            BinOp::RemUnsigned(s.by_zero),
            BinOp::DivSigned(s),
            BinOp::RemSigned(s),
        ]);
    }
    for ty in WIDE {
        check(&block(ty, ty, |b, v| {
            let pairs = [(v[0], v[1]), (v[1], v[0]), (v[0], v[2]), (v[3], v[4])];
            ops.iter()
                .flat_map(|&op| pairs.map(|(l, r)| (op, l, r)))
                .map(|(op, l, r)| b.bin(op, l, r))
                .collect()
        }));
    }
    for op in [BinOp::And, BinOp::Or, BinOp::Xor] {
        check(&block(Ty::I1, Ty::I1, |b, v| vec![b.bin(op, v[0], v[1])]));
    }
}

/// Every comparison at every width, and selects.
#[test]
fn comparisons_and_selects_on_run_time_operands() {
    let cmps = [
        CmpOp::Eq,
        CmpOp::Ne,
        CmpOp::LtSigned,
        CmpOp::LeSigned,
        CmpOp::GtSigned,
        CmpOp::GeSigned,
        CmpOp::LtUnsigned,
        CmpOp::LeUnsigned,
        CmpOp::GtUnsigned,
        CmpOp::GeUnsigned,
    ];
    for ty in ALL {
        check(&block(ty, Ty::I1, |b, v| {
            cmps.iter()
                .flat_map(|&op| [b.cmp(op, v[0], v[1]), b.cmp(op, v[1], v[0])])
                .collect()
        }));
        check(&block(ty, ty, |b, v| {
            let c = b.cmp(CmpOp::LtUnsigned, v[0], v[1]);
            vec![b.select(c, v[0], v[1]), b.select(c, v[1], v[2])]
        }));
    }
}

/// Every unary op at every width it takes, and every conversion.
#[test]
fn unary_ops_and_conversions_on_run_time_operands() {
    for ty in WIDE {
        let bits = u8::try_from(ty.bits()).unwrap();
        check(&block(ty, ty, |b, v| {
            let mut ops = vec![
                UnOp::Not,
                UnOp::Neg,
                UnOp::Clz,
                UnOp::BitReverse,
                UnOp::SatSigned(1),
                UnOp::SatSigned(bits / 2),
                UnOp::SatSigned(bits),
                UnOp::SatUnsigned(0),
                UnOp::SatUnsigned(bits / 2),
                UnOp::SatUnsigned(bits - 1),
            ];
            if ty != Ty::I8 {
                ops.push(UnOp::ByteSwap);
            }
            ops.iter()
                .flat_map(|&op| [b.un(op, v[0]), b.un(op, v[3]), b.un(op, v[4])])
                .collect()
        }));
    }
    check(&block(Ty::I1, Ty::I1, |b, v| vec![b.un(UnOp::Not, v[0])]));
    for from in ALL {
        for to in ALL {
            let op = match to.bits().cmp(&from.bits()) {
                std::cmp::Ordering::Greater => [UnOp::ZeroExtend, UnOp::SignExtend],
                std::cmp::Ordering::Less => [UnOp::Truncate, UnOp::Truncate],
                std::cmp::Ordering::Equal => continue,
            };
            check(&block(from, to, |b, v| {
                op.iter().map(|&op| b.convert(op, to, v[0])).collect()
            }));
        }
    }
}

/// Carry arithmetic with a run-time carry input, flags in use.
#[test]
fn carry_arithmetic_on_run_time_operands() {
    for ty in WIDE {
        for add in [true, false] {
            let mut b = Builder::new(ENTRY);
            b.instr(ENTRY, 2);
            let v = operands(&mut b, ty);
            let cin = b.get_reg(Ty::I1, reg(Ty::I1));
            let (res, carry, overflow) = if add {
                b.add_carry(v[0], v[1], cin)
            } else {
                b.sub_borrow(v[0], v[1], cin)
            };
            b.set_reg(reg(ty), res);
            let flags = b.bin(BinOp::Xor, carry, overflow);
            let both = b.bin(BinOp::Or, carry, overflow);
            b.set_reg(RegId(9), flags);
            b.set_reg(RegId(10), both);
            check(&b.finish(Terminator::Jump(ENTRY + 4)).unwrap());
        }
    }
}

const EDGE_PAIRS: usize = 8;

/// Run-time edge operands of `ty` (not `I1`) and the pairs they form: random values both ways, `a == b`,
/// `0 ∓ 1`, `MAX + 1`, `MIN - 1`, `MIN - -1` and `-1 ∓ -1`.
fn edge_pairs(b: &mut Builder, ty: Ty) -> [(Val, Val); EDGE_PAIRS] {
    let v = operands(b, ty);
    let (x, y, zero, min, minus_one) = (v[0], v[1], v[2], v[3], v[4]);
    let one = b.constant(ty, 1);
    let one = b.bin(BinOp::Or, zero, one);
    let max = b.bin(BinOp::Xor, min, minus_one);
    [
        (x, y),
        (y, x),
        (x, x),
        (zero, one),
        (max, one),
        (min, one),
        (min, minus_one),
        (minus_one, minus_one),
    ]
}

/// Folds `values` (each widened to `I64`) into one `I64` so that a change in any of them changes the result:
/// `acc * K + v`.
fn fold64(b: &mut Builder, values: &[Val]) -> Val {
    let k = b.constant(Ty::I64, 0x9E37_79B9_7F4A_7C15);
    let mut acc = b.constant(Ty::I64, 0);
    for &v in values {
        let wide = if v.ty() == Ty::I64 {
            v
        } else {
            b.convert(UnOp::ZeroExtend, Ty::I64, v)
        };
        let scaled = b.bin(BinOp::Mul, acc, k);
        acc = b.bin(BinOp::Add, scaled, wide);
    }
    acc
}

/// Which carry op a block computes and which of its flag outputs are in use.
#[derive(Clone, Copy, Debug)]
struct CarryCase {
    add: bool,
    carry: bool,
    overflow: bool,
}

/// A block running the carry op of `case` with a constant carry input of 0 on every edge pair of `ty`; returns
/// it and the constant carry input.
fn carry_block(ty: Ty, case: CarryCase) -> (Block, Val) {
    let mut b = Builder::new(ENTRY);
    b.instr(ENTRY, 2);
    let pairs = edge_pairs(&mut b, ty);
    let zero_in = b.constant(Ty::I1, 0);
    let mut live = Vec::new();
    for (l, r) in pairs {
        let (res, carry, overflow) = if case.add {
            b.add_carry(l, r, zero_in)
        } else {
            b.sub_borrow(l, r, zero_in)
        };
        live.push(res);
        live.extend(case.carry.then_some(carry));
        live.extend(case.overflow.then_some(overflow));
    }
    let folded = fold64(&mut b, &live);
    b.set_reg(reg(Ty::I64), folded);
    (b.finish(Terminator::Jump(ENTRY + 4)).unwrap(), zero_in)
}

/// The carry ops of the optimized `block` (what the JIT lowers) that take the path of `case`: constant carry
/// input `zero_in` (asserted to stay defined as 0), operands not constant, exactly the flag outputs of `case`.
fn reached(block: &Block, zero_in: Val, case: CarryCase) -> usize {
    let mut optimized = block.clone();
    sim_ir::optimize(&mut optimized);
    let consts: Vec<(Val, u64)> = optimized
        .ops()
        .iter()
        .filter_map(|op| match *op {
            Op::Const(d, c) => Some((d, c)),
            _ => None,
        })
        .collect();
    let is_const = |v: Val| consts.iter().any(|&(d, _)| d == v);
    assert!(
        consts.contains(&(zero_in, 0)),
        "the carry input stays constant 0"
    );
    let taken = |op: &Op| match *op {
        Op::AddCarry {
            carry: c,
            overflow: o,
            a,
            b,
            carry_in: cin,
            ..
        }
        | Op::SubBorrow {
            borrow: c,
            overflow: o,
            a,
            b,
            borrow_in: cin,
            ..
        } => {
            matches!(op, Op::AddCarry { .. }) == case.add
                && (cin, c.is_some(), o.is_some()) == (zero_in, case.carry, case.overflow)
                && !is_const(a)
                && !is_const(b)
        }
        _ => false,
    };
    optimized.ops().iter().filter(|op| taken(op)).count()
}

/// Carry arithmetic with a constant carry input of 0 (the `*_overflow` lowering) at every width, for every
/// combination of flag outputs in use, on run-time edge operands. Reach: after `optimize`, every carry op of
/// the block still has the constant-0 carry input, run-time operands and exactly the flag outputs of its case.
#[test]
fn carry_arithmetic_without_carry_input_on_run_time_operands() {
    for ty in WIDE {
        for add in [true, false] {
            for (carry, overflow) in [(false, false), (true, false), (false, true), (true, true)] {
                let case = CarryCase {
                    add,
                    carry,
                    overflow,
                };
                let (block, zero_in) = carry_block(ty, case);
                assert_eq!(
                    reached(&block, zero_in, case),
                    EDGE_PAIRS,
                    "{ty:?} {case:?}"
                );
                check(&block);
            }
        }
    }
}

/// Signed saturating add and subtract (lowered through `sadd_overflow` / `ssub_overflow`) at every width on
/// the edge pairs: `MAX + 1` and `MIN - 1` saturate.
#[test]
fn signed_saturation_on_run_time_edge_operands() {
    for ty in WIDE {
        let mut b = Builder::new(ENTRY);
        b.instr(ENTRY, 2);
        let pairs = edge_pairs(&mut b, ty);
        let live: Vec<Val> = [BinOp::SatAddSigned, BinOp::SatSubSigned]
            .into_iter()
            .flat_map(|op| pairs.iter().map(move |&p| (op, p)))
            .map(|(op, (l, r))| b.bin(op, l, r))
            .collect();
        let folded = fold64(&mut b, &live);
        b.set_reg(reg(Ty::I64), folded);
        check(&b.finish(Terminator::Jump(ENTRY + 4)).unwrap());
    }
}
