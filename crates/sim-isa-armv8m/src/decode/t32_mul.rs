//! Multiply, multiply-accumulate, and absolute difference [DDI0553 rB.z §C2.3.9 p.525]; long multiply and divide
//! [DDI0553 rB.z §C2.3.10 p.525]. `w` is hw1:hw2.

use super::{bad, bit, field, is_pc, reg, unless};
use crate::instr::{DspMul, DspMulOp, Instr, LongMulOp, MulAcc, MulLong, Reg};

/// 32-bit result multiplies; `Ra` = PC selects the non-accumulating form.
pub(super) fn multiply(w: u32) -> Instr {
    let (rn, ra, rd, rm) = (reg(w, 16), reg(w, 12), reg(w, 8), reg(w, 0));
    let acc = (!is_pc(ra)).then_some(ra);
    let (n_high, m_high) = (bit(w, 5), bit(w, 4));
    let dsp = |op| {
        Instr::DspMul(DspMul {
            op,
            rd,
            rn,
            rm,
            ra: acc,
        })
    };
    let instr = match (field(w, 22, 20), field(w, 5, 4)) {
        _ if field(w, 7, 6) != 0 => return Instr::Undefined,
        (0b000, 0b00) if acc.is_none() => Instr::Mul {
            flags: false,
            rd,
            rn,
            rm,
        },
        (0b000, 0b01) if acc.is_none() => Instr::Undefined,
        (0b000, 0b00 | 0b01) => Instr::MulAcc(MulAcc {
            sub: m_high,
            rd,
            rn,
            rm,
            ra,
        }),
        (0b001, _) => dsp(DspMulOp::Halves {
            n: n_high,
            m: m_high,
        }),
        (0b010 | 0b100, 0b00 | 0b01) => dsp(DspMulOp::Dual {
            sub: bit(w, 22),
            exchange: m_high,
        }),
        (0b011, 0b00 | 0b01) => dsp(DspMulOp::Word { m: m_high }),
        (0b101 | 0b110, 0b00 | 0b01) => {
            let sub = bit(w, 21);
            unless(
                sub && acc.is_none(),
                dsp(DspMulOp::MostSignificant { sub, round: m_high }),
            )
        }
        (0b111, 0b00) => Instr::Usad8 {
            rd,
            rn,
            rm,
            ra: acc,
        },
        _ => return Instr::Undefined,
    };
    unless(bad(rd) || bad(rn) || bad(rm) || ra == Reg::SP, instr)
}

/// 64-bit result multiplies and divides.
pub(super) fn long_multiply(w: u32) -> Instr {
    let (rn, lo, hi, rm) = (reg(w, 16), reg(w, 12), reg(w, 8), reg(w, 0));
    let op2 = field(w, 7, 4);
    let long = |op| {
        unless(
            bad(lo) || lo == hi,
            Instr::MulLong(MulLong { op, lo, hi, rn, rm }),
        )
    };
    let instr = match (field(w, 22, 20), op2) {
        (0b001 | 0b011, 0b1111) => Instr::Div {
            signed: !bit(w, 21),
            rd: hi,
            rn,
            rm,
        },
        (0b000, 0) => long(LongMulOp::Smull),
        (0b010, 0) => long(LongMulOp::Umull),
        (0b100, 0) => long(LongMulOp::Smlal),
        (0b110, 0) => long(LongMulOp::Umlal),
        (0b110, 0b0110) => long(LongMulOp::Umaal),
        (0b100, 0b1000..=0b1011) => long(LongMulOp::SmlalHalves {
            n: bit(w, 5),
            m: bit(w, 4),
        }),
        (0b100 | 0b101, 0b1100 | 0b1101) => long(LongMulOp::SmlalDual {
            sub: bit(w, 20),
            exchange: bit(w, 4),
        }),
        _ => Instr::Undefined,
    };
    unless(bad(hi) || bad(rn) || bad(rm), instr)
}
