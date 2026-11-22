//! Parallel (SIMD) addition and subtraction (DDI0553 rB.z §C2.3.8.2): each lane is computed exactly in 32
//! bits from the extended lane operands, then wrapped (setting GE), saturated or halved.

use sim_ir::{BinOp, CmpOp, Ty, UnOp, Val};

use super::alu::ext;
use super::emit::Emit;
use crate::ids::StateReg;
use crate::instr::{Parallel, ParallelKind, ParallelOp};

/// Lane `i` of `x` (lanes of `ty`), extended to 32 bits.
fn lane(em: &mut Emit, x: Val, i: u32, ty: Ty, signed: bool) -> Val {
    let shifted = if i == 0 {
        x
    } else {
        em.bin_imm(BinOp::LShr, x, u64::from(i * ty.bits()))
    };
    ext(em, shifted, ty, signed)
}

/// For result lane `i`: the lane of the second operand and whether it is subtracted.
const fn lane_op(op: ParallelOp, i: u32) -> (u32, bool) {
    match op {
        ParallelOp::Add8 | ParallelOp::Add16 => (i, false),
        ParallelOp::Sub8 | ParallelOp::Sub16 => (i, true),
        ParallelOp::Asx => (1 - i, i == 0),
        ParallelOp::Sax => (1 - i, i == 1),
    }
}

/// The GE condition of a modular lane: `sum >= 0`, or for unsigned additions a carry out of the lane.
fn ge_lane(em: &mut Emit, sum: Val, ty: Ty, signed: bool, sub: bool) -> Val {
    if signed || sub {
        em.cmp_imm(CmpOp::GeSigned, sum, 0)
    } else {
        em.cmp_imm(CmpOp::GeUnsigned, sum, 1 << ty.bits())
    }
}

pub(super) fn parallel(em: &mut Emit, par: Parallel) {
    let (vn, vm) = (em.reg(par.rn), em.reg(par.rm));
    let (ty, lanes, bits, mask) = match par.op {
        ParallelOp::Add8 | ParallelOp::Sub8 => (Ty::I8, 4, 8, 0xFF),
        _ => (Ty::I16, 2, 16, 0xFFFF),
    };
    let mut res = em.c32(0);
    let mut ge = em.c32(0);
    for i in 0..lanes {
        let (j, sub) = lane_op(par.op, i);
        let a = lane(em, vn, i, ty, par.signed);
        let b = lane(em, vm, j, ty, par.signed);
        let sum = em.bin(if sub { BinOp::Sub } else { BinOp::Add }, a, b);
        let lane_res = match par.kind {
            ParallelKind::Modular => {
                let ge_bit = ge_lane(em, sum, ty, par.signed, sub);
                let bits = (if ty == Ty::I8 { 1 } else { 3 }) << (i * ty.bits() / 8);
                let (on, off) = (em.c32(bits), em.c32(0));
                let ge_bit = em.select(ge_bit, on, off);
                ge = em.bin(BinOp::Or, ge, ge_bit);
                sum
            }
            ParallelKind::Saturating if par.signed => em.un(UnOp::SatSigned(bits), sum),
            ParallelKind::Saturating => em.un(UnOp::SatUnsigned(bits), sum),
            ParallelKind::Halving => em.bin_imm(BinOp::AShr, sum, 1),
        };
        let lane_res = em.and_imm(lane_res, mask);
        let lane_res = em.bin_imm(BinOp::Shl, lane_res, u64::from(i * ty.bits()));
        res = em.bin(BinOp::Or, res, lane_res);
    }
    em.set_reg(par.rd, res);
    if par.kind == ParallelKind::Modular {
        let ge = em.convert(UnOp::Truncate, Ty::I8, ge);
        em.put(StateReg::Ge, ge);
    }
}
