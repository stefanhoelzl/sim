//! The data-processing operations the instructions share: the logic operations (AND, BIC, ORR, ORN, EOR, MVN, TST,
//! TEQ) and the arithmetic ones (ADD, ADC, SUB, SBC, RSB, CMP, CMN) of a register and a second operand, a modified
//! immediate or a register shifted by an immediate [DDI0553 rB.z §C1.5 p.473, §E2.1.379 p.2073]. x86 has no logic
//! or subtraction that keeps its flags: an instance that sets no flag computes in the flag-clobbering scope.

#![expect(
    clippy::many_single_char_names,
    reason = "the registers are the pseudocode's d, n, m, a, t; the emitter is x"
)]

use sim::__private::Assemble;
use sim::__private::enc::Alu;
use sim::desc::{Decode, Decoded, Reg, RegNotPc, x86};

use super::emit::{
    Operand, add, imm8, rrx_reads, rsp_write, sets_flags, shift_by, shifted, writes,
};
use super::{Carry, SRType, SetFlags};
use crate::facts::SpSource;
use crate::fields::{ModImm, ShiftAmount, ShiftType};
use crate::translate::{
    Carry as FlagCarry, Effects, Emitter, FlagKind, FlagScope, FlagWord, Flags, HostFlag, Rd, mov,
    mov_imm,
};

/// The second operand of a data-processing instruction.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Second {
    /// A modified immediate and the carry `T32ExpandImm_C` gives it [DDI0553 rB.z §E2.1.399 p.2078].
    Imm {
        /// The value.
        value: u32,
        /// Its carry.
        carry: Carry,
    },
    /// A register shifted by an immediate (`DecodeImmShift` [DDI0553 rB.z §E2.1.97 p.1959]).
    Reg {
        /// The register.
        m: Reg,
        /// The shift.
        t: SRType,
        /// Its amount.
        n: u32,
    },
}

impl Second {
    /// The modified immediate `imm12` with its carry (`T32ExpandImm_C`); UNPREDICTABLE for the constants it rejects.
    pub(crate) const fn modified(imm12: ModImm) -> Decoded<Self> {
        match imm12.expand_c() {
            Some((value, carry)) => Ok(Self::Imm { value, carry }),
            None => Err(Decode::Unpredictable),
        }
    }

    /// The modified immediate `imm12` of an arithmetic instruction, which has no carry (`T32ExpandImm`).
    pub(crate) const fn arithmetic(imm12: ModImm) -> Decoded<Self> {
        match Self::modified(imm12) {
            Ok(Self::Imm { value, .. }) => Ok(Self::constant(value)),
            other => other,
        }
    }

    /// The constant `value`, without a carry.
    pub(crate) const fn constant(value: u32) -> Self {
        Self::Imm {
            value,
            carry: Carry::Unchanged,
        }
    }

    /// Register `m` shifted by `DecodeImmShift(sr_type, imm5)`.
    pub(crate) const fn shifted(sr_type: ShiftType, imm5: ShiftAmount, m: Reg) -> Self {
        let (t, n) = sr_type.decode(imm5);
        Self::Reg { m, t, n }
    }

    /// The flags it reads: C for RRX.
    pub(crate) fn reads(self) -> Flags {
        match self {
            Self::Reg { t, .. } => rrx_reads(t),
            Self::Imm { .. } => Flags::NONE,
        }
    }

    /// The register `m` unshifted.
    pub(crate) const fn reg(m: Reg) -> Self {
        Self::Reg {
            m,
            t: SRType::Lsl,
            n: 0,
        }
    }

    /// The register `m` of the 16-bit encodings, never the pc.
    pub(crate) fn low(m: RegNotPc) -> Self {
        Self::reg(m.into())
    }

    /// Whether its carry is the carry before the instruction: an immediate whose expansion gives none, or a register
    /// shifted by LSL 0.
    pub(crate) const fn keeps_carry(self) -> bool {
        matches!(
            self,
            Self::Imm {
                carry: Carry::Unchanged,
                ..
            } | Self::Reg {
                t: SRType::Lsl,
                n: 0,
                ..
            }
        )
    }
}

/// A logic operation of `R[n]` (none for MVN) and the second operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LogicOp {
    /// AND, and TST without a destination.
    And,
    /// AND NOT.
    Bic,
    /// OR.
    Orr,
    /// OR NOT.
    Orn,
    /// Exclusive OR, and TEQ without a destination.
    Eor,
    /// NOT of the second operand.
    Mvn,
    /// The second operand itself: MOV, MOVS (register) and its aliases ASR, LSL, LSR, ROR, RRX (immediate).
    Mov,
}

/// The bit of the shifted register that is the shifter's carry out: `Shift_C`'s for an immediate shift other than
/// LSL 0 [DDI0553 rB.z §E2.1.282 p.2037, §E2.1.284 p.2038, §E2.1.26 p.1935, §E2.1.349 p.2066, §E2.1.355 p.2067].
const fn carry_bit(t: SRType, n: u32) -> u32 {
    match t {
        SRType::Lsl => 32 - n,
        SRType::Rrx => 0,
        _ => n - 1,
    }
}

/// Where the carry bit is read: the register `m`, or its state word.
#[derive(Clone, Copy, Debug)]
enum BitAt {
    Reg(Rd),
    Word(i8),
}

/// The value of the second operand, inverted where `invert`: a constant, or a register.
fn value(x: &mut Emitter, second: Second, invert: bool) -> Operand {
    match second {
        Second::Imm { value, .. } => Operand::Imm(if invert { !value } else { value }),
        Second::Reg { m, t, n } => {
            let v = shifted(x, m, t, n);
            if !invert {
                return Operand::Reg(v);
            }
            let v = x.owned(v);
            x86!(x; not Rd(v.id()));
            Operand::Reg(v)
        }
    }
}

/// The flag kind of a logic instruction with `second`, and where its code reads the carry bit when it stores it: a carry
/// that isn't `kept` takes no code.
fn logic_kind(second: Second, kept: bool) -> (FlagKind, Option<(BitAt, i8)>) {
    let (carry, bit) = match second {
        _ if second.keeps_carry() => (FlagCarry::Unchanged, None),
        Second::Imm { carry, .. } => (FlagCarry::Constant(carry == Carry::Set), None),
        Second::Reg { .. } if !kept => (FlagCarry::Dead, None),
        Second::Reg { m, t, n } => {
            let at = match Emitter::mapped_reg(m) {
                Some(r) => BitAt::Reg(r),
                None => BitAt::Word(Emitter::field_of_reg(m)),
            };
            let k = i8::try_from(carry_bit(t, n)).unwrap_or_default();
            (FlagCarry::Stored, Some((at, k)))
        }
    };
    (FlagKind::Logic { carry }, bit)
}

/// The shifter's carry bit stored in C's state word: `bt` then `setc`, before the logic operation sets N and Z.
fn store_carry(f: &mut FlagScope<'_, '_>, bit: Option<(BitAt, i8)>) {
    match bit {
        Some((BitAt::Reg(r), k)) => x86!(f; bt Rd(r.id()), k),
        Some((BitAt::Word(at), k)) => x86!(f; bt DWORD [BYTE r14 + at], k),
        None => return,
    }
    FlagWord::C.store_host(f, HostFlag::Carry);
}

/// `t = t op v`.
fn logic_op(f: &mut FlagScope<'_, '_>, op: LogicOp, t: Rd, v: Operand) {
    let (target, t) = (t, t.id());
    match (op, v) {
        (LogicOp::And | LogicOp::Bic, Operand::Imm(i)) => {
            f.op_imm(Alu::And, target, i.cast_signed());
        }
        (LogicOp::And | LogicOp::Bic, Operand::Reg(r)) => x86!(f; and Rd(t), Rd(r.id())),
        (LogicOp::Orr | LogicOp::Orn, Operand::Imm(i)) => {
            f.op_imm(Alu::Or, target, i.cast_signed());
        }
        (LogicOp::Orr | LogicOp::Orn, Operand::Reg(r)) => x86!(f; or Rd(t), Rd(r.id())),
        (LogicOp::Eor, Operand::Imm(i)) => f.op_imm(Alu::Xor, target, i.cast_signed()),
        (LogicOp::Eor, Operand::Reg(r)) => x86!(f; xor Rd(t), Rd(r.id())),
        (LogicOp::Mvn | LogicOp::Mov, _) => x86!(f; test Rd(t), Rd(t)),
    }
}

/// `mov t, v`, unless `v` is `t`.
fn copy<A: Assemble>(f: &mut A, t: Rd, v: Operand) {
    match v {
        Operand::Imm(i) => mov_imm(f, t, i.cast_signed()),
        Operand::Reg(r) if r == t => {}
        Operand::Reg(r) => mov(f, t, r),
    }
}

/// The register of `v`, if it is one.
const fn reg_of(v: Operand) -> Option<Rd> {
    match v {
        Operand::Reg(r) => Some(r),
        Operand::Imm(_) => None,
    }
}

/// The shift by an immediate that a flag-setting move of a shifted register is, if x86's own shift gives its flags, SF, ZF,
/// and the last bit out in CF: LSL, LSR, or ASR by 1 to 31.
fn native_shift(op: LogicOp, second: Second) -> Option<(Reg, SRType, i8)> {
    match (op, second) {
        (LogicOp::Mov, Second::Reg { m, t, n: n @ 1..32 })
            if matches!(t, SRType::Lsl | SRType::Lsr | SRType::Asr) =>
        {
            Some((m, t, imm8(n)))
        }
        _ => None,
    }
}

/// `R[d] = R[m]` shifted as [`native_shift`] says, N, Z, and C written.
fn shift(x: &mut Emitter, d: RegNotPc, (m, kind, n): (Reg, SRType, i8)) {
    let source = x.reg(m);
    let t = x.target(d);
    let flags = FlagKind::Logic {
        carry: FlagCarry::FromHost,
    };
    x.set_flags(flags, |f| {
        copy(f, t, Operand::Reg(source));
        shift_by(f, kind, t, n);
    });
    x.write(d, t);
}

/// `R[d] = R[n] op second`, the flags of a logic instruction written if `setflags` applies: N and Z of the result,
/// C the second operand's carry, V kept. Without `d`, TST or TEQ: only the flags. MVN and MOV have no `n`.
pub(crate) fn logic(
    x: &mut Emitter,
    op: LogicOp,
    (d, n): (Option<RegNotPc>, Option<Reg>),
    second: Second,
    setflags: SetFlags,
) {
    let flags = sets_flags(x, setflags);
    if d.is_none() && !flags {
        return;
    }
    if let (true, Some(d), Some(by)) = (flags, d, native_shift(op, second)) {
        return shift(x, d, by);
    }
    let v = value(
        x,
        second,
        matches!(op, LogicOp::Bic | LogicOp::Orn | LogicOp::Mvn),
    );
    let first = n.map(|n| Operand::Reg(x.reg(n)));
    let (kind, bit) = logic_kind(second, flags && x.keeps_carry());
    if let (None, Some(Operand::Reg(r)), LogicOp::And) = (d, first, op) {
        // TST: `test` is the AND that writes nothing.
        return x.set_flags(kind, |f| {
            store_carry(f, bit);
            match v {
                Operand::Imm(i) => x86!(f; test Rd(r.id()), i.cast_signed()),
                Operand::Reg(m) => x86!(f; test Rd(r.id()), Rd(m.id())),
            }
        });
    }
    let t = match d {
        Some(d) => x.target_avoiding(d, reg_of(v)),
        None => x.scratch(),
    };
    let (start, second_value) = match first {
        Some(first) => (first, v),
        None => (v, v),
    };
    let body = |f: &mut FlagScope<'_, '_>| {
        store_carry(f, bit);
        copy(f, t, start);
        logic_op(f, op, t, second_value);
    };
    if flags {
        x.set_flags(kind, body);
    } else if matches!(op, LogicOp::Mvn | LogicOp::Mov) {
        copy(x, t, start);
    } else {
        x.clobbers_flags(body);
    }
    // MOV to SP sets no flag [DDI0553 rB.z §C2.4.120 p.745].
    if let Some(d) = d {
        rsp_write(x, d, t);
    }
}

/// An arithmetic operation of `R[n]` and the second operand, beside ADD (`add_second`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArithOp {
    /// ADD with carry.
    Adc,
    /// SUB.
    Sub,
    /// SUB with carry: NOT C subtracted.
    Sbc,
    /// The second operand minus `R[n]`.
    Rsb,
}

impl ArithOp {
    /// Whether it reads C: ADC and SBC.
    const fn reads_carry(self) -> bool {
        matches!(self, Self::Adc | Self::Sbc)
    }
}

/// `t = t op v`, x86's own: CF is the carry of `adc`, the borrow of `sub` and `sbb`.
fn arith_op(f: &mut FlagScope<'_, '_>, op: ArithOp, t: Rd, v: Operand) {
    let (target, t) = (t, t.id());
    match (op, v) {
        (ArithOp::Adc, Operand::Imm(i)) => x86!(f; adc Rd(t), i.cast_signed()),
        (ArithOp::Adc, Operand::Reg(r)) => x86!(f; adc Rd(t), Rd(r.id())),
        (ArithOp::Sub | ArithOp::Rsb, Operand::Imm(i)) => {
            f.op_imm(Alu::Sub, target, i.cast_signed());
        }
        (ArithOp::Sub | ArithOp::Rsb, Operand::Reg(r)) => x86!(f; sub Rd(t), Rd(r.id())),
        (ArithOp::Sbc, Operand::Imm(i)) => x86!(f; sbb Rd(t), i.cast_signed()),
        (ArithOp::Sbc, Operand::Reg(r)) => x86!(f; sbb Rd(t), Rd(r.id())),
    }
}

/// `R[d] = R[n] + second`, `AddWithCarry(.., '0')` [DDI0553 rB.z §E2.1.20 p.1933], the flags N, Z, C, V written if
/// `setflags` applies.
pub(crate) fn add_second(x: &mut Emitter, d: RegNotPc, n: Reg, second: Second, setflags: SetFlags) {
    let flags = sets_flags(x, setflags);
    let v = value(x, second, false);
    let first = x.reg(n);
    add(x, d, first, v, flags);
}

/// `R[d] = AddWithCarry(..)` of `R[n]` and the second operand as `op` says [DDI0553 rB.z §E2.1.20 p.1933], the
/// flags N, Z, C, V written if `setflags` applies.
pub(crate) fn arith(
    x: &mut Emitter,
    op: ArithOp,
    (d, n): (RegNotPc, Reg),
    second: Second,
    setflags: SetFlags,
) {
    let flags = sets_flags(x, setflags);
    let v = value(x, second, false);
    let first = x.reg(n);
    let kind = match op {
        ArithOp::Adc => FlagKind::AddCarryIn,
        ArithOp::Sub | ArithOp::Rsb => FlagKind::Sub,
        ArithOp::Sbc => FlagKind::SubCarryIn,
    };
    if let (ArithOp::Sub, Operand::Imm(i), false) = (op, v, flags) {
        let t = x.target(d);
        x.lea(t, first, i.wrapping_neg().cast_signed());
        return rsp_write(x, d, t);
    }
    let (start, subtrahend) = if op == ArithOp::Rsb {
        (v, Operand::Reg(first))
    } else {
        (Operand::Reg(first), v)
    };
    if d.number() == 13 {
        sp_limit_of(x, op, (start, subtrahend));
    }
    let t = x.target_avoiding(d, reg_of(subtrahend));
    let body = |f: &mut FlagScope<'_, '_>| {
        copy(f, t, start);
        arith_op(f, op, t, subtrahend);
    };
    match (flags, op) {
        (true, _) => x.set_flags(kind, body),
        (false, ArithOp::Adc) => x.clobbers_flags_with_carry(false, body),
        (false, ArithOp::Sbc) => x.clobbers_flags_with_carry(true, body),
        (false, _) => x.clobbers_flags(body),
    }
    x.write(d, t);
}

/// The stack limit's check of SP minus a register, or of SUBS to SP, before its flags: `start op subtrahend` into a
/// scratch register first, the flags kept (`RSPCheck` [DDI0553 rB.z §C2.4.237 p.938, §C2.4.238 p.940, §E2.1.356
/// p.2067]).
fn sp_limit_of(x: &mut Emitter, op: ArithOp, (start, subtrahend): (Operand, Operand)) {
    let probe = x.scratch();
    x.clobbers_flags(|f| {
        copy(f, probe, start);
        arith_op(f, op, probe, subtrahend);
    });
    x.sp_limit(probe);
    x.free(probe);
}

/// A comparison of a register and a register shifted by an immediate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompareOp {
    /// CMP: the flags of `R[n] - shifted`.
    Cmp,
    /// CMN: the flags of `R[n] + shifted`.
    Cmn,
}

/// CMP or CMN of `R[n]` and `R[m]` shifted by `amount` [DDI0553 rB.z §E2.1.20 p.1933]: only the flags, no code
/// where nothing reads them.
pub(crate) fn compare(x: &mut Emitter, op: CompareOp, n: Reg, (m, t, amount): (Reg, SRType, u32)) {
    if !sets_flags(x, SetFlags::Always) {
        return;
    }
    let v = shifted(x, m, t, amount);
    let first = x.reg(n);
    let (r, m) = (first.id(), v.id());
    match op {
        CompareOp::Cmp => x.set_flags(FlagKind::Sub, |f| x86!(f; cmp Rd(r), Rd(m))),
        CompareOp::Cmn => {
            let s = x.owned(first).id();
            x.set_flags(FlagKind::Add, |f| x86!(f; add Rd(s), Rd(m)));
        }
    }
}

/// Where a write of the destination `d` of a value of `second` takes SP's value from, if `d` is SP: the second operand's
/// register, or an immediate.
pub(crate) fn sp_write(d: RegNotPc, second: Second) -> Option<SpSource> {
    (d.number() == 13).then_some(match second {
        Second::Reg { m, .. } => SpSource::Register(m.number()),
        Second::Imm { .. } => SpSource::Immediate,
    })
}

/// The effects of a logic instruction with `second`: N and Z written, and C unless the second operand keeps it.
pub(crate) fn logic_effects(second: Second, setflags: SetFlags) -> Effects {
    let c = if second.keeps_carry() {
        Flags::NONE
    } else {
        Flags::C
    };
    Effects {
        reads: second.reads(),
        writes: writes(Flags::N.or(Flags::Z).or(c), setflags),
        ..Effects::default()
    }
}

/// The effects of an arithmetic instruction with `second`, `op` none for ADD, CMP, and CMN: every flag written; C
/// read by ADC and SBC.
pub(crate) fn arith_effects(op: Option<ArithOp>, second: Second, setflags: SetFlags) -> Effects {
    let carry_in = if op.is_some_and(ArithOp::reads_carry) {
        Flags::C
    } else {
        Flags::NONE
    };
    Effects {
        reads: second.reads().or(carry_in),
        writes: writes(Flags::ALL, setflags),
        ..Effects::default()
    }
}
