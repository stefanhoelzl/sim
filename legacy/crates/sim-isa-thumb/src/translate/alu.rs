//! Data processing, conditions, shifts, saturation, packing, extension, bit-field and SIMD instructions.

use sim_ir::{BinOp, CmpOp, Ty, UnOp, Val};

use super::emit::Emit;
use crate::ids::{Gpr, StateReg};
use crate::instr::{
    BitExtract, BitsOp, DataProc, DpOp, Extend, ExtendFrom, Operand, Pkh, QOp, Sat, Shift,
    ShiftKind,
};
use crate::it::Cond;

/// `ConditionHolds(cond)` (DDI0553 rB.z §C1.3 p.461) as an `I1`.
pub(super) fn cond_holds(em: &mut Emit, c: Cond) -> Val {
    let flag = |em: &mut Emit, r| em.get(r);
    match c {
        Cond::Eq => z_is(em, true),
        Cond::Ne => z_is(em, false),
        Cond::Cs => flag(em, StateReg::C),
        Cond::Cc => negated(em, StateReg::C),
        Cond::Mi => n_is(em, true),
        Cond::Pl => n_is(em, false),
        Cond::Vs => flag(em, StateReg::V),
        Cond::Vc => negated(em, StateReg::V),
        Cond::Hi | Cond::Ls => {
            let (carry, nz) = (flag(em, StateReg::C), z_is(em, false));
            let hi = em.bin(BinOp::And, carry, nz);
            not_if(em, hi, c == Cond::Ls)
        }
        Cond::Ge | Cond::Lt => {
            let lt = n_ne_v(em);
            not_if(em, lt, c == Cond::Ge)
        }
        Cond::Gt | Cond::Le => {
            let lt = n_ne_v(em);
            let z = z_is(em, true);
            let le = em.bin(BinOp::Or, z, lt);
            not_if(em, le, c == Cond::Gt)
        }
    }
}

/// `N == set` as an `I1`: N is bit 31 of its word ([`crate::flags::n_of`]), so the word is negative.
fn n_is(em: &mut Emit, set: bool) -> Val {
    let nf = em.get(StateReg::N);
    let op = if set {
        CmpOp::LtSigned
    } else {
        CmpOp::GeSigned
    };
    em.cmp_imm(op, nf, 0)
}

/// `Z == set` as an `I1`: Z is set when its word is 0 ([`crate::flags::z_of`]).
fn z_is(em: &mut Emit, set: bool) -> Val {
    let zf = em.get(StateReg::Z);
    let op = if set { CmpOp::Eq } else { CmpOp::Ne };
    em.cmp_imm(op, zf, 0)
}

fn negated(em: &mut Emit, r: StateReg) -> Val {
    let v = em.get(r);
    em.not(v)
}

fn not_if(em: &mut Emit, v: Val, invert: bool) -> Val {
    if invert { em.not(v) } else { v }
}

/// `N != V`.
fn n_ne_v(em: &mut Emit) -> Val {
    let n = n_is(em, true);
    let v = em.get(StateReg::V);
    em.bin(BinOp::Xor, n, v)
}

/// Sets N and Z from the 32-bit `res`: both words are the result ([`crate::flags`]).
pub(super) fn set_nz(em: &mut Emit, res: Val) {
    em.put(StateReg::N, res);
    em.put(StateReg::Z, res);
}

/// `Q |= q`.
pub(super) fn set_q(em: &mut Emit, q: Val) {
    let old = em.get(StateReg::Q);
    let v = em.bin(BinOp::Or, old, q);
    em.put(StateReg::Q, v);
}

/// `Shift_C` with an immediate amount; the carry is computed only if `carry` is requested (`None`: unchanged).
pub(super) fn shift_imm(em: &mut Emit, x: Val, s: Shift, carry: bool) -> (Val, Option<Val>) {
    let (res, carry_bit) = match s {
        Shift::Lsl(0) => return (x, None),
        Shift::Lsl(n) => (
            em.bin_imm(BinOp::Shl, x, n.into()),
            Some((x, 32 - u32::from(n))),
        ),
        Shift::Lsr(n) => (
            em.bin_imm(BinOp::LShr, x, n.into()),
            Some((x, u32::from(n) - 1)),
        ),
        Shift::Asr(n) => (
            em.bin_imm(BinOp::AShr, x, n.into()),
            Some((x, u32::from(n) - 1)),
        ),
        Shift::Ror(n) => (em.bin_imm(BinOp::RotR, x, n.into()), None),
        Shift::Rrx => {
            let c = em.get(StateReg::C);
            let c32 = em.convert(UnOp::ZeroExtend, Ty::I32, c);
            let top = em.bin_imm(BinOp::Shl, c32, 31);
            let rest = em.bin_imm(BinOp::LShr, x, 1);
            (em.bin(BinOp::Or, top, rest), Some((x, 0)))
        }
    };
    if !carry {
        return (res, None);
    }
    let (src, bit) = carry_bit.unwrap_or((res, 31));
    (res, Some(em.bit(src, bit)))
}

/// `Shift_C` by the low byte of a register.
fn shift_reg(em: &mut Emit, x: Val, kind: ShiftKind, rs: Val, carry: bool) -> (Val, Option<Val>) {
    let amount = em.and_imm(rs, 0xFF);
    let (op, carry_bit) = match kind {
        ShiftKind::Lsl => (BinOp::Shl, 31),
        ShiftKind::Lsr => (BinOp::LShr, 0),
        ShiftKind::Asr => (BinOp::AShr, 0),
        ShiftKind::Ror => (BinOp::RotR, 31),
    };
    let res = em.bin(op, x, amount);
    if !carry {
        return (res, None);
    }
    // The last bit shifted out is bit 31 (LSL) or bit 0 of the value shifted by `amount - 1`.
    let last = if kind == ShiftKind::Ror {
        res
    } else {
        let less = em.bin_imm(BinOp::Sub, amount, 1);
        em.bin(op, x, less)
    };
    let c_new = em.bit(last, carry_bit);
    let zero = em.cmp_imm(CmpOp::Eq, amount, 0);
    let c_old = em.get(StateReg::C);
    (res, Some(em.select(zero, c_old, c_new)))
}

/// The value of a flexible operand and its shifter carry.
pub(super) fn operand(em: &mut Emit, op2: Operand, carry: bool) -> (Val, Option<Val>) {
    match op2 {
        Operand::Imm { value, carry: c } => {
            let v = em.c32(value);
            (v, c.filter(|_| carry).map(|c| em.c(Ty::I1, c.into())))
        }
        Operand::Reg(rm, shift) => {
            let x = em.reg(rm);
            shift_imm(em, x, shift, carry)
        }
        Operand::RegShifted { rm, kind, rs } => {
            let (x, s) = (em.reg(rm), em.reg(rs));
            shift_reg(em, x, kind, s, carry)
        }
    }
}

const fn is_logical(op: DpOp) -> bool {
    matches!(
        op,
        DpOp::And
            | DpOp::Bic
            | DpOp::Orr
            | DpOp::Orn
            | DpOp::Eor
            | DpOp::Mov
            | DpOp::Mvn
            | DpOp::Tst
            | DpOp::Teq
    )
}

/// Data processing (`AND` .. `CMN`).
pub(super) fn dp(em: &mut Emit, d: DataProc) {
    let (b, carry) = operand(em, d.op2, d.flags && is_logical(d.op));
    let res = if is_logical(d.op) {
        let res = logical(em, d, b);
        if d.flags {
            set_nz(em, res);
            if let Some(c) = carry {
                em.put(StateReg::C, c);
            }
        }
        res
    } else {
        arithmetic(em, d, b)
    };
    if !matches!(d.op, DpOp::Tst | DpOp::Teq | DpOp::Cmp | DpOp::Cmn) {
        em.set_reg(d.rd, res);
    }
}

fn logical(em: &mut Emit, d: DataProc, b: Val) -> Val {
    let op = match d.op {
        DpOp::Mov => return b,
        DpOp::Mvn => return em.not(b),
        DpOp::Bic | DpOp::Orn => {
            let nb = em.not(b);
            let a = em.reg(d.rn);
            let op = if d.op == DpOp::Bic {
                BinOp::And
            } else {
                BinOp::Or
            };
            return em.bin(op, a, nb);
        }
        DpOp::Orr => BinOp::Or,
        DpOp::Eor | DpOp::Teq => BinOp::Xor,
        _ => BinOp::And,
    };
    let a = em.reg(d.rn);
    em.bin(op, a, b)
}

/// `AddWithCarry` forms; sets NZCV if requested.
fn arithmetic(em: &mut Emit, d: DataProc, op2: Val) -> Val {
    let op1 = em.reg(d.rn);
    // The result and, if flags are set, (C, V). Without a carry input, C is its own comparison instead of
    // the carry (borrow) output of the arithmetic op, so the host computes the result and V in one
    // operation and C in a compare (`cmp; setae`, no inversion of a borrow).
    let (res, carry_overflow) = match d.op {
        // `Rn ± #0` (`CMP Rn, #0`, `ADDS Rd, Rn, #0`): AddWithCarry(x, 0, 0) and AddWithCarry(x, !0, 1) are
        // `x` with V = 0 and C = 0 for the addition, C = 1 (no borrow) for the subtraction, so no arithmetic
        // is emitted.
        DpOp::Add | DpOp::Cmn | DpOp::Sub | DpOp::Cmp
            if matches!(d.op2, Operand::Imm { value: 0, .. }) =>
        {
            let subtraction = matches!(d.op, DpOp::Sub | DpOp::Cmp);
            let flags = d
                .flags
                .then(|| (em.c(Ty::I1, subtraction.into()), em.c(Ty::I1, 0)));
            (op1, flags)
        }
        DpOp::Add | DpOp::Cmn => {
            let zero = em.c(Ty::I1, 0);
            let (res, _, overflow) = em.add_carry(op1, op2, zero);
            // The sum carries out iff it wrapped below an operand.
            let flags = d
                .flags
                .then(|| (em.cmp(CmpOp::LtUnsigned, res, op1), overflow));
            (res, flags)
        }
        DpOp::Adc => {
            let carry_in = em.get(StateReg::C);
            let (res, carry, overflow) = em.add_carry(op1, op2, carry_in);
            (res, d.flags.then_some((carry, overflow)))
        }
        DpOp::Sbc => {
            let carry_in = em.get(StateReg::C);
            let borrow = em.not(carry_in);
            let (res, borrow_out, overflow) = em.sub_borrow(op1, op2, borrow);
            (res, d.flags.then(|| (em.not(borrow_out), overflow)))
        }
        _ => {
            let (lhs, rhs) = if d.op == DpOp::Rsb {
                (op2, op1)
            } else {
                (op1, op2)
            };
            let zero = em.c(Ty::I1, 0);
            let (res, _, overflow) = em.sub_borrow(lhs, rhs, zero);
            // C = NOT borrow = `lhs >= rhs` unsigned.
            let flags = d
                .flags
                .then(|| (em.cmp(CmpOp::GeUnsigned, lhs, rhs), overflow));
            (res, flags)
        }
    };
    if let Some((carry, overflow)) = carry_overflow {
        set_nz(em, res);
        em.put(StateReg::C, carry);
        em.put(StateReg::V, overflow);
    }
    res
}

/// `ADR`.
pub(super) fn adr(em: &mut Emit, rd: Gpr, offset: i32) {
    let base = em.pc_value() & !3;
    let v = em.c32(base.wrapping_add_signed(offset));
    em.set_reg(rd, v);
}

/// `MOVT`.
pub(super) fn movt(em: &mut Emit, rd: Gpr, imm: u16) {
    let low = em.reg(rd);
    let low = em.and_imm(low, 0xFFFF);
    let v = em.bin_imm(BinOp::Or, low, u64::from(imm) << 16);
    em.set_reg(rd, v);
}

/// `CLZ`, `RBIT`, `REV`, `REV16`, `REVSH`.
pub(super) fn bits(em: &mut Emit, op: BitsOp, rd: Gpr, rm: Gpr) {
    let x = em.reg(rm);
    let v = match op {
        BitsOp::Clz => em.un(UnOp::Clz, x),
        BitsOp::Rbit => em.un(UnOp::BitReverse, x),
        BitsOp::Rev => em.un(UnOp::ByteSwap, x),
        BitsOp::Rev16 => {
            let hi = em.bin_imm(BinOp::LShr, x, 8);
            let hi = em.and_imm(hi, 0x00FF_00FF);
            let lo = em.bin_imm(BinOp::Shl, x, 8);
            let lo = em.and_imm(lo, 0xFF00_FF00);
            em.bin(BinOp::Or, hi, lo)
        }
        BitsOp::Revsh => {
            let h = em.convert(UnOp::Truncate, Ty::I16, x);
            let h = em.un(UnOp::ByteSwap, h);
            em.convert(UnOp::SignExtend, Ty::I32, h)
        }
    };
    em.set_reg(rd, v);
}

/// Sign- or zero-extends the low `ty` bits of `x` to 32 bits.
pub(super) fn ext(em: &mut Emit, x: Val, ty: Ty, signed: bool) -> Val {
    let t = em.convert(UnOp::Truncate, ty, x);
    let op = if signed {
        UnOp::SignExtend
    } else {
        UnOp::ZeroExtend
    };
    em.convert(op, Ty::I32, t)
}

/// `SXT*`, `UXT*` and the accumulating forms.
pub(super) fn extend(em: &mut Emit, x: Extend) {
    let m = em.reg(x.rm);
    let rotated = em.bin_imm(BinOp::RotR, m, x.rot.into());
    let v = match x.from {
        ExtendFrom::Byte | ExtendFrom::Half => {
            let ty = if x.from == ExtendFrom::Byte {
                Ty::I8
            } else {
                Ty::I16
            };
            let v = ext(em, rotated, ty, x.signed);
            match x.rn {
                Some(rn) => {
                    let n = em.reg(rn);
                    em.bin(BinOp::Add, n, v)
                }
                None => v,
            }
        }
        ExtendFrom::DualByte => dual_byte(em, x, rotated),
    };
    em.set_reg(x.rd, v);
}

/// `*XTB16` / `*XTAB16`: bytes 0 and 2 extended to the two halfwords (each added to Rn's halfword).
fn dual_byte(em: &mut Emit, x: Extend, rotated: Val) -> Val {
    let lo = ext(em, rotated, Ty::I8, x.signed);
    let hi_src = em.bin_imm(BinOp::LShr, rotated, 16);
    let hi = ext(em, hi_src, Ty::I8, x.signed);
    let (lo, hi) = match x.rn {
        Some(rn) => {
            let n = em.reg(rn);
            let n_hi = em.bin_imm(BinOp::LShr, n, 16);
            (em.bin(BinOp::Add, n, lo), em.bin(BinOp::Add, n_hi, hi))
        }
        None => (lo, hi),
    };
    pack_halves(em, lo, hi)
}

/// `(hi << 16) | (lo & 0xFFFF)`.
pub(super) fn pack_halves(em: &mut Emit, lo: Val, hi: Val) -> Val {
    let lo = em.and_imm(lo, 0xFFFF);
    let hi = em.bin_imm(BinOp::Shl, hi, 16);
    em.bin(BinOp::Or, hi, lo)
}

/// `BFI` / `BFC`.
pub(super) fn bit_insert(em: &mut Emit, rd: Gpr, rn: Option<Gpr>, lsb: u8, width: u8) {
    let mask = (u32::MAX >> (32 - u32::from(width))) << lsb;
    let d = em.reg(rd);
    let kept = em.and_imm(d, !mask);
    let v = match rn {
        Some(rn) => {
            let n = em.reg(rn);
            let shifted = em.bin_imm(BinOp::Shl, n, lsb.into());
            let ins = em.and_imm(shifted, mask);
            em.bin(BinOp::Or, kept, ins)
        }
        None => kept,
    };
    em.set_reg(rd, v);
}

/// `SBFX` / `UBFX`.
pub(super) fn bit_extract(em: &mut Emit, x: BitExtract) {
    let n = em.reg(x.rn);
    let up = em.bin_imm(BinOp::Shl, n, u64::from(32 - x.lsb - x.width));
    let op = if x.signed { BinOp::AShr } else { BinOp::LShr };
    let v = em.bin_imm(op, up, u64::from(32 - x.width));
    em.set_reg(x.rd, v);
}

/// Saturates `v` to `bits` (signed or unsigned); returns the result and whether it saturated.
fn saturate(em: &mut Emit, v: Val, bits: u8, signed: bool) -> (Val, Val) {
    let op = if signed {
        UnOp::SatSigned(bits)
    } else {
        UnOp::SatUnsigned(bits)
    };
    let res = em.un(op, v);
    let sat = em.cmp(CmpOp::Ne, res, v);
    (res, sat)
}

/// `SSAT`, `USAT`.
pub(super) fn sat(em: &mut Emit, s: Sat) {
    let n = em.reg(s.rn);
    let (operand, _) = shift_imm(em, n, s.shift, false);
    let (res, q) = saturate(em, operand, s.bits, s.signed);
    em.set_reg(s.rd, res);
    set_q(em, q);
}

/// `SSAT16`, `USAT16`.
pub(super) fn sat16(em: &mut Emit, signed: bool, rd: Gpr, rn: Gpr, bits: u8) {
    let n = em.reg(rn);
    let lo = ext(em, n, Ty::I16, true);
    let hi = em.bin_imm(BinOp::AShr, n, 16);
    let (lo, q_lo) = saturate(em, lo, bits, signed);
    let (hi, q_hi) = saturate(em, hi, bits, signed);
    let v = pack_halves(em, lo, hi);
    em.set_reg(rd, v);
    let q = em.bin(BinOp::Or, q_lo, q_hi);
    set_q(em, q);
}

/// Saturating signed `a op b`; returns the result and whether it saturated.
fn sat_arith(em: &mut Emit, sub: bool, a: Val, b: Val) -> (Val, Val) {
    let (sat_op, wrap_op) = if sub {
        (BinOp::SatSubSigned, BinOp::Sub)
    } else {
        (BinOp::SatAddSigned, BinOp::Add)
    };
    let res = em.bin(sat_op, a, b);
    let wrapped = em.bin(wrap_op, a, b);
    let sat = em.cmp(CmpOp::Ne, res, wrapped);
    (res, sat)
}

/// `QADD`, `QSUB`, `QDADD`, `QDSUB`.
pub(super) fn qarith(em: &mut Emit, op: QOp, rd: Gpr, rm: Gpr, rn: Gpr) {
    let (m, n) = (em.reg(rm), em.reg(rn));
    let (n, q_double) = if op.double {
        let (d, q) = sat_arith(em, false, n, n);
        (d, Some(q))
    } else {
        (n, None)
    };
    let (res, q) = sat_arith(em, op.sub, m, n);
    em.set_reg(rd, res);
    let q = match q_double {
        Some(qd) => em.bin(BinOp::Or, q, qd),
        None => q,
    };
    set_q(em, q);
}

/// `SEL`: byte i from Rn if GE\[i\], else from Rm.
pub(super) fn sel(em: &mut Emit, rd: Gpr, rn: Gpr, rm: Gpr) {
    let ge = em.get(StateReg::Ge);
    let ge = em.convert(UnOp::ZeroExtend, Ty::I32, ge);
    let mut mask = em.c32(0);
    for i in 0..4 {
        let bit = em.bit(ge, i);
        let byte = em.c32(0xFF << (8 * i));
        let zero = em.c32(0);
        let lane = em.select(bit, byte, zero);
        mask = em.bin(BinOp::Or, mask, lane);
    }
    let (n, m) = (em.reg(rn), em.reg(rm));
    let from_n = em.bin(BinOp::And, n, mask);
    let not_mask = em.not(mask);
    let from_m = em.bin(BinOp::And, m, not_mask);
    let v = em.bin(BinOp::Or, from_n, from_m);
    em.set_reg(rd, v);
}

/// `PKHBT`, `PKHTB`.
pub(super) fn pkh(em: &mut Emit, p: Pkh) {
    let (n, m) = (em.reg(p.rn), em.reg(p.rm));
    let (shifted, _) = shift_imm(em, m, p.shift, false);
    let (lo, hi) = if p.top { (shifted, n) } else { (n, shifted) };
    let hi = em.and_imm(hi, 0xFFFF_0000);
    let lo = em.and_imm(lo, 0xFFFF);
    let v = em.bin(BinOp::Or, hi, lo);
    em.set_reg(p.rd, v);
}
