//! Floating-point encodings of the coprocessor space with coproc = 101x (C2.3.1): extension register
//! load/store (C2.3.1.2.2-3), 64-bit and 32-bit transfers with VMRS/VMSR (C2.3.1.2.3, C2.3.1.1.4) and data
//! processing (C2.3.1.1.3) [DDI0553 rB.z §C2.3.1 p.489-504]. `w` = hw1:hw2 with bit 28 (T) = 0.
//!
//! The M33 implements single precision only (MVFR0.FPDP = 0) and 16 D registers: `sz` = 1 data processing and a
//! D register number above 15 are UNDEFINED [DDI0553 rB.z §C2.4.302 p.1027]. Encodings the core does not
//! execute (yet) decode as [`Fp::Undefined`], which raises NOCP before UNDEFINED.

use super::{bad, bit, field, is_pc, reg};
use crate::fp::{FpOp, Rounding};
use crate::ids::SReg;
use crate::instr::{Fp, FpUnary, SRegs};
use crate::it::Cond;

/// Decodes a CP10/CP11 encoding.
pub(super) fn decode(w: u32) -> Fp {
    let op1 = field(w, 25, 20);
    match op1 >> 4 {
        0b00 | 0b01 if op1 & 0b11_1110 == 0b00_0100 => two_registers(w),
        0b00 | 0b01 => load_store(w),
        _ if bit(w, 4) => core_transfer(w),
        _ => data_processing(w),
    }
}

/// `S[Vx:X]` from the 4-bit field at `lo` and the extra bit `x`.
const fn single(w: u32, lo: u32, x: u32) -> SReg {
    SReg::new(field(w, lo + 3, lo) << 1 | (w >> x) & 1)
}

/// `D[X:Vx]` as its first S register; `None` for D16-D31, which this core does not have.
const fn double(w: u32, lo: u32, x: u32) -> Option<SReg> {
    if bit(w, x) {
        None
    } else {
        Some(SReg::new(field(w, lo + 3, lo) << 1))
    }
}

/// `VLDR`, `VSTR`, `VLDM`, `VSTM` (`VPUSH`, `VPOP`): P, U, W, L in bits 24, 23, 21, 20; `sz` (bit 8) selects D
/// registers [DDI0553 rB.z §C2.3.1.2.2 p.499-500].
fn load_store(w: u32) -> Fp {
    let (p, u, wback, store) = (bit(w, 24), bit(w, 23), bit(w, 21), !bit(w, 20));
    let (rn, imm8, is_double) = (reg(w, 16), field(w, 7, 0), bit(w, 8));
    let first = if is_double {
        double(w, 12, 22)
    } else {
        Some(single(w, 12, 22))
    };
    let Some(first) = first else {
        return Fp::Undefined;
    };
    match (p, u, wback) {
        (true, _, false) => {
            if store && is_pc(rn) {
                return Fp::Undefined;
            }
            let offset = (imm8 << 2).cast_signed();
            Fp::Transfer {
                store,
                regs: SRegs {
                    first,
                    count: if is_double { 2 } else { 1 },
                },
                rn,
                offset: if u { offset } else { -offset },
            }
        }
        (false, true, _) | (true, false, true) => {
            // Words transferred: `imm8` (D registers: two per register; an odd `imm8` is FLDMX/FSTMX). Past S31
            // (D15), no words, or Rn = PC is UNPREDICTABLE.
            let end = u32::from(first.index()) + imm8;
            let unpredictable = imm8 == 0 || end > 32 || is_pc(rn) || (is_double && imm8 & 1 == 1);
            if unpredictable {
                return Fp::Undefined;
            }
            Fp::Multiple {
                store,
                regs: SRegs {
                    first,
                    count: super::low8(imm8),
                },
                rn,
                wback,
                before: p,
            }
        }
        _ => Fp::Undefined,
    }
}

/// `VMOV` between two general-purpose registers and two S registers or one D register (`to_core` = bit 20)
/// [DDI0553 rB.z §C2.3.1.2.3 p.500-501].
fn two_registers(w: u32) -> Fp {
    let (to_core, rt2, rt) = (bit(w, 20), reg(w, 16), reg(w, 12));
    let sm = if bit(w, 8) {
        double(w, 0, 5)
    } else {
        Some(single(w, 0, 5)).filter(|s| s.index() != 31)
    };
    match sm {
        Some(sm) if field(w, 7, 6) == 0 && bit(w, 4) => {
            if bad(rt) || bad(rt2) || (to_core && rt == rt2) {
                Fp::Undefined
            } else {
                Fp::MovPair {
                    to_core,
                    rt,
                    rt2,
                    sm,
                }
            }
        }
        _ => Fp::Undefined,
    }
}

/// 32-bit transfers: `VMOV` S register or 32-bit D scalar with a general-purpose register, `VMRS`, `VMSR`
/// (only FPSCR, reg = 0001, on Armv8.0-M [DDI0553 rB.z §C2.4.406 p.1250]) [DDI0553 rB.z §C2.3.1.1.4 p.492-493].
fn core_transfer(w: u32) -> Fp {
    let (to_core, rt) = (bit(w, 20), reg(w, 12));
    let scalar = bit(w, 8);
    match (scalar, field(w, 23, 21)) {
        (false, 0b000) if !bad(rt) => Fp::MovCore {
            to_core,
            rt,
            sn: single(w, 16, 7),
        },
        (false, 0b111) if field(w, 19, 16) == 0b0001 => match (to_core, rt.index()) {
            (true, 15) => Fp::Vmrs { rt: None },
            (_, 13 | 15) => Fp::Undefined,
            (true, _) => Fp::Vmrs { rt: Some(rt) },
            (false, _) => Fp::Vmsr { rt },
        },
        // The 32-bit scalar forms (opc1 = 0:H, opc2 = 00); the 8-bit and 16-bit ones need MVE.
        (true, 0b000 | 0b001) if field(w, 6, 5) == 0 && !bad(rt) => match double(w, 16, 7) {
            Some(d) => Fp::MovCore {
                to_core,
                rt,
                sn: SReg::new(u32::from(d.index()) | field(w, 21, 21)),
            },
            None => Fp::Undefined,
        },
        _ => Fp::Undefined,
    }
}

/// Data processing (`sz` = 0): opc1 = bits 23, 21, 20 (bit 22 is D), opc2 = bits 19:16, opc3 = bits 7:6
/// [DDI0553 rB.z §C2.3.1.1.3 p.491-492]. Built here: `VADD`, `VSUB`, `VMUL`, `VNMUL`, `VDIV`, the multiply-accumulate
/// families `VMLA`, `VFMA`, `VMOV` (immediate and register), `VABS`, `VNEG`, `VSQRT`, `VCMP{E}`, `VRINT{R,X,Z}`,
/// `VCVT{R}` between F32 and S32/U32, `VCVT` between F32 and fixed point, and `VCVTB`/`VCVTT`: every encoding of
/// the single-precision Armv8-M Floating-point Extension.
fn data_processing(w: u32) -> Fp {
    if bit(w, 8) {
        return Fp::Undefined;
    }
    let opc1 = field(w, 23, 20) & 0b1011;
    let (opc2, opc3) = (field(w, 19, 16), field(w, 7, 6));
    let (sd, sn, sm) = (single(w, 12, 22), single(w, 16, 7), single(w, 0, 5));
    let binary = |op| Fp::Binary { op, sd, sn, sm };
    let mul_add = |fused, negate_product, negate_addend| Fp::MulAdd {
        op: FpOp::MulAdd {
            fused,
            negate_product,
            negate_addend,
        },
        sd,
        sn,
        sm,
    };
    // The `op` bit (bit 6) selects the second instruction of each pair.
    match (opc1, opc3 & 1) {
        (0b0011, 0) => binary(FpOp::Add),
        (0b0011, _) => binary(FpOp::Sub),
        (0b0010, 0) => binary(FpOp::Mul),
        (0b0010, _) => binary(FpOp::Nmul),
        (0b1000, 0) => binary(FpOp::Div),
        (0b0000, op) => mul_add(false, op == 1, false),
        (0b0001, op) => mul_add(false, op == 1, true),
        (0b1010, op) => mul_add(true, op == 1, false),
        (0b1001, op) => mul_add(true, op == 1, true),
        (0b1011, 0) => Fp::MovImm {
            sd,
            imm: vfp_expand_imm(opc2 << 4 | field(w, 3, 0)),
        },
        (0b1011, _) => other(w, sd, sm),
        _ => Fp::Undefined,
    }
}

/// The Armv8 FP encodings with T = 1 (hw1 = 0xFE..): `VSEL`, `VMAXNM`, `VMINNM`, `VRINTA/N/P/M`, `VCVTA/N/P/M` (`sz` = 0)
/// [DDI0553 rB.z §C2.3.1.1.3 p.491-492].
pub(super) fn unconditional(w: u32) -> Fp {
    if field(w, 27, 24) != 0b1110 || bit(w, 8) || bit(w, 4) {
        return Fp::Undefined;
    }
    let (sd, sn, sm) = (single(w, 12, 22), single(w, 16, 7), single(w, 0, 5));
    match (bit(w, 23), field(w, 21, 20), bit(w, 6)) {
        (false, cc, false) => Fp::Select {
            cond: match cc {
                0b00 => Cond::Eq,
                0b01 => Cond::Vs,
                0b10 => Cond::Ge,
                _ => Cond::Gt,
            },
            sd,
            sn,
            sm,
        },
        (true, 0b00, minimum) => Fp::Binary {
            op: if minimum { FpOp::MinNum } else { FpOp::MaxNum },
            sd,
            sn,
            sm,
        },
        // opc2 = 10rr: VRINTA/N/P/M (bit 7 clear); 11rr: VCVTA/N/P/M (bit 7: signed). Bit 6 is set.
        (true, 0b11, true) if field(w, 19, 18) == 0b10 && !bit(w, 7) => Fp::Monadic {
            op: FpOp::round_int(Some(directed(w)), false),
            sd,
            sm,
        },
        (true, 0b11, true) if field(w, 19, 18) == 0b11 => Fp::Monadic {
            op: FpOp::to_int(bit(w, 7), Some(directed(w))),
            sd,
            sm,
        },
        _ => Fp::Undefined,
    }
}

/// `VCVT` between F32 and fixed point (opc2 = 1o1U, `o`: to fixed point, `U`: unsigned): `sx` (bit 7) selects 32
/// bits, else 16; `fbits = size - UInt(imm4:i)`, and a negative one is UNPREDICTABLE (UNDEFINED here)
/// [DDI0553 rB.z §C2.4.324 p.1075-1076].
fn fixed(w: u32, sd: SReg) -> Fp {
    let (half, unsigned) = (!bit(w, 7), bit(w, 16));
    let size: u32 = if half { 16 } else { 32 };
    let Some(fbits) = size.checked_sub(field(w, 3, 0) << 1 | field(w, 5, 5)) else {
        return Fp::Undefined;
    };
    let signed = !unsigned;
    Fp::Fixed {
        op: if bit(w, 18) {
            FpOp::to_fixed(signed, half)
        } else {
            FpOp::from_fixed(signed, half)
        },
        sd,
        fbits: super::low8(fbits),
    }
}

/// `VCVTB`/`VCVTT` (opc2 = 001o, `o`: to half precision; `T` = bit 7: the top halfword)
/// [DDI0553 rB.z §C2.4.332 p.1092] [DDI0553 rB.z §C2.4.337 p.1102].
fn half(w: u32, sd: SReg, sm: SReg) -> Fp {
    Fp::Half {
        op: if bit(w, 16) {
            FpOp::SingleToHalf
        } else {
            FpOp::HalfToSingle
        },
        top: bit(w, 7),
        sd,
        sm,
    }
}

/// The "other" data-processing group (opc1 = 1x11, opc3 = x1).
fn other(w: u32, sd: SReg, sm: SReg) -> Fp {
    let (opc2, opc3) = (field(w, 19, 16), field(w, 7, 6));
    let op = opc3 >> 1 == 1;
    let unary = |op| Fp::Unary { op, sd, sm };
    let monadic = |op| Fp::Monadic { op, sd, sm };
    match (opc2, opc3) {
        (0b0000, 0b01) => unary(FpUnary::Mov),
        (0b0000, _) => unary(FpUnary::Abs),
        (0b0001, 0b01) => unary(FpUnary::Neg),
        (0b0001, _) => monadic(FpOp::Sqrt),
        (0b0100 | 0b0101, _) => Fp::Compare {
            op: FpOp::Compare { signal_nans: op },
            sd,
            sm: (opc2 == 0b0100).then_some(sm),
        },
        (0b0110, 0b01) => monadic(FpOp::round_int(None, false)),
        (0b0110, _) => monadic(FpOp::round_int(Some(Rounding::Zero), false)),
        (0b0111, 0b01) => monadic(FpOp::round_int(None, true)),
        (0b1000, _) => monadic(FpOp::FromInt { signed: op }),
        (0b1100 | 0b1101, _) => monadic(FpOp::to_int(opc2 & 1 == 1, op.then_some(Rounding::Zero))),
        (0b0010 | 0b0011, _) => half(w, sd, sm),
        (0b1010 | 0b1011 | 0b1110 | 0b1111, _) => fixed(w, sd),
        _ => Fp::Undefined,
    }
}

/// The rounding of `VRINTA/N/P/M` and `VCVTA/N/P/M`: `RM` = bits 17:16.
fn directed(w: u32) -> Rounding {
    match field(w, 17, 16) {
        0b00 => Rounding::TieAway,
        0b01 => Rounding::TieEven,
        0b10 => Rounding::PosInf,
        _ => Rounding::NegInf,
    }
}

/// `VFPExpandImm(imm8)` for single precision: sign, `NOT(b6):b6 x 5:b5:b4` exponent, `b3:b0` and 19 zeros
/// [DDI0553 rB.z §C1.5.3 p.475].
pub(super) const fn vfp_expand_imm(imm8: u32) -> u32 {
    let b6 = imm8 >> 6 & 1;
    let exp = (b6 ^ 1) << 7 | (if b6 == 1 { 0b1_1111 } else { 0 }) << 2 | (imm8 >> 4 & 3);
    (imm8 >> 7 & 1) << 31 | exp << 23 | (imm8 & 0xF) << 19
}
