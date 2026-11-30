//! The arithmetic instructions beside feature 1's: ADC, SBC, SUB, and RSB, each of an immediate and of a register;
//! CMP and CMN of a register; ADD (SP plus register), SUB (SP minus immediate), SUB (SP minus register); ADR, MOVT,
//! and MOV, MOVS (register-shifted register). A SEE of another described instruction is its more specific pattern.
//! `RSPCheck` writes the register: the stack limits are stored, not checked.

use sim::desc::{Decode, Decoded, Reg, RegNotPc, encoding, instruction, x86};

use super::alu::{ArithOp, CompareOp, Second, add_second, arith, arith_effects, compare};
use super::emit::{shifted_by_register, writes};
use super::helpers::{
    SP, decode_imm_shift, destination, low, not_pc, not_sp_or_pc, setflags, sp_or_pc,
};
use super::{SRType, SetFlags};
use crate::translate::{Effects, Emitter, Flags, Interworking};
use crate::{Armv8m, CostClass};

/// The arguments of an arithmetic instruction with a destination: `R[d] = R[n] op second`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Arith {
    d: RegNotPc,
    n: Reg,
    second: Second,
    setflags: SetFlags,
}

impl Arith {
    /// The 16-bit encodings of `Rdn`: `Rm` unshifted, the flags set outside an IT block.
    fn short(rdn: u32, rm: u32) -> Self {
        Self::low3(rdn, rdn, Second::low(low(rm)))
    }

    /// The 16-bit encodings of `Rd`, `Rn` (R0 to R7), and `second`, the flags set outside an IT block.
    fn low3(rd: u32, rn: u32, second: Second) -> Self {
        Self {
            d: low(rd),
            n: Reg::new(rn & 0b111),
            second,
            setflags: SetFlags::OutsideItBlock,
        }
    }

    /// The 32-bit encodings: `Rd`, `Rn`, `second`, the flags set if `S`; UNPREDICTABLE where `unpredictable` and
    /// for `Rd` 13 or 15.
    fn wide(rd: u32, rn: u32, second: Second, s: u32, unpredictable: bool) -> Decoded<Self> {
        if unpredictable {
            return Err(Decode::Unpredictable);
        }
        let [d] = not_sp_or_pc([rd])?;
        Ok(Self {
            d,
            n: Reg::new(rn),
            second,
            setflags: setflags(s),
        })
    }

    /// The encodings of SP minus `second`: `Rd` SP or another register but the pc, UNPREDICTABLE where
    /// `unpredictable`.
    fn from_sp(rd: u32, second: Second, s: u32, unpredictable: bool) -> Decoded<Self> {
        if unpredictable {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: not_pc(rd)?,
            n: Reg::new(13),
            second,
            setflags: setflags(s),
        })
    }

    fn emit(self, x: &mut Emitter, op: ArithOp) {
        arith(x, op, (self.d, self.n), self.second, self.setflags);
    }

    fn effects(self, op: ArithOp) -> Effects {
        arith_effects(Some(op), self.second, self.setflags)
    }
}

/// `n IN {13,15}`, or with `m` too: the UNPREDICTABLE registers of ADC, SBC, and RSB beside `d IN {13,15}`
/// [DDI0553 rB.z §C2.4.1 p.528].
fn bad(rn: u32, rm: Option<u32>) -> bool {
    sp_or_pc(rn) || rm.is_some_and(sp_or_pc)
}

/// A shift of SP's destination other than LSL 0 to 3, UNPREDICTABLE [DDI0553 rB.z §C2.4.4 p.534].
fn bad_sp_shift(rd: u32, second: Second) -> bool {
    rd == 13
        && !matches!(
            second,
            Second::Reg {
                t: SRType::Lsl,
                n: 0..=3,
                ..
            }
        )
}

/// ADC (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AdcImm(Arith);

/// ADC (immediate) [DDI0553 rB.z §C2.4.1 p.528]
#[instruction(isa = Armv8m)]
impl AdcImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, ArithOp::Adc);
    }

    fn effects(&self) -> Effects {
        self.0.effects(ArithOp::Adc)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, i[1], 0b0, 0b1010, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t1(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::arithmetic(i, imm3, imm8)?;
        Arith::wide(Rd, Rn, second, S, bad(Rn, None)).map(Self)
    }
}

/// ADC (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AdcReg(Arith);

/// ADC (register) [DDI0553 rB.z §C2.4.2 p.530]
#[instruction(isa = Armv8m)]
impl AdcReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, ArithOp::Adc);
    }

    fn effects(&self) -> Effects {
        self.0.effects(ArithOp::Adc)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100000101, Rm[3], Rdn[3])]
    fn t1(Rm: u32, Rdn: u32) -> Decoded<Self> {
        Ok(Self(Arith::short(Rdn, Rm)))
    }

    #[encoding(0b11101011010, S[1], Rn[4], z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
    fn t2(
        S: u32,
        Rn: u32,
        z: u32,
        imm3: u32,
        Rd: u32,
        imm2: u32,
        sr_type: u32,
        Rm: u32,
    ) -> Decoded<Self> {
        let _ = z;
        let second = Second::shifted(imm3, imm2, sr_type, Rm);
        Arith::wide(Rd, Rn, second, S, bad(Rn, Some(Rm))).map(Self)
    }
}

/// SBC (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SbcImm(Arith);

/// SBC (immediate) [DDI0553 rB.z §C2.4.174 p.835]
#[instruction(isa = Armv8m)]
impl SbcImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, ArithOp::Sbc);
    }

    fn effects(&self) -> Effects {
        self.0.effects(ArithOp::Sbc)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, i[1], 0b0, 0b1011, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t1(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::arithmetic(i, imm3, imm8)?;
        Arith::wide(Rd, Rn, second, S, bad(Rn, None)).map(Self)
    }
}

/// SBC (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SbcReg(Arith);

/// SBC (register) [DDI0553 rB.z §C2.4.175 p.837]
#[instruction(isa = Armv8m)]
impl SbcReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, ArithOp::Sbc);
    }

    fn effects(&self) -> Effects {
        self.0.effects(ArithOp::Sbc)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100000110, Rm[3], Rdn[3])]
    fn t1(Rm: u32, Rdn: u32) -> Decoded<Self> {
        Ok(Self(Arith::short(Rdn, Rm)))
    }

    #[encoding(0b11101011011, S[1], Rn[4], z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
    fn t2(
        S: u32,
        Rn: u32,
        z: u32,
        imm3: u32,
        Rd: u32,
        imm2: u32,
        sr_type: u32,
        Rm: u32,
    ) -> Decoded<Self> {
        let _ = z;
        let second = Second::shifted(imm3, imm2, sr_type, Rm);
        Arith::wide(Rd, Rn, second, S, bad(Rn, Some(Rm))).map(Self)
    }
}

/// SUB (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SubImm(Arith);

/// SUB (immediate) [DDI0553 rB.z §C2.4.239 p.941]
#[instruction(isa = Armv8m)]
impl SubImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, ArithOp::Sub);
    }

    fn effects(&self) -> Effects {
        self.0.effects(ArithOp::Sub)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0001111, imm3[3], Rn[3], Rd[3])]
    fn t1(imm3: u32, Rn: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self(Arith::low3(Rd, Rn, Second::constant(imm3))))
    }

    #[encoding(0b00111, Rdn[3], imm8[8])]
    fn t2(Rdn: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self(Arith::low3(Rdn, Rdn, Second::constant(imm8))))
    }

    /// Rd 15 with S is CMP (immediate), Rn 13 SUB (SP minus immediate): the more specific patterns.
    #[encoding(0b11110, i[1], 0b0, 0b1101, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t3(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::arithmetic(i, imm3, imm8)?;
        Arith::wide(Rd, Rn, second, S, Rn == 15).map(Self)
    }

    /// SUBW. Rn 15 is ADR, Rn 13 SUB (SP minus immediate): the more specific patterns.
    #[encoding(0b11110, i[1], 0b1, 0b0101, 0b0, Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t4(i: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::constant(i << 11 | imm3 << 8 | imm8);
        Arith::wide(Rd, Rn, second, 0, false).map(Self)
    }
}

/// SUB (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SubReg(Arith);

/// SUB (register) [DDI0553 rB.z §C2.4.241 p.945]
#[instruction(isa = Armv8m)]
impl SubReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, ArithOp::Sub);
    }

    fn effects(&self) -> Effects {
        self.0.effects(ArithOp::Sub)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0001101, Rm[3], Rn[3], Rd[3])]
    fn t1(Rm: u32, Rn: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self(Arith::low3(Rd, Rn, Second::low(low(Rm)))))
    }

    /// Rd 15 with S is CMP (register), Rn 13 SUB (SP minus register): the more specific patterns.
    #[encoding(0b11101011101, S[1], Rn[4], z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
    fn t2(
        S: u32,
        Rn: u32,
        z: u32,
        imm3: u32,
        Rd: u32,
        imm2: u32,
        sr_type: u32,
        Rm: u32,
    ) -> Decoded<Self> {
        let _ = z;
        let second = Second::shifted(imm3, imm2, sr_type, Rm);
        Arith::wide(Rd, Rn, second, S, Rn == 15 || sp_or_pc(Rm)).map(Self)
    }
}

/// RSB (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct RsbImm(Arith);

/// RSB (immediate) [DDI0553 rB.z §C2.4.169 p.828]
#[instruction(isa = Armv8m)]
impl RsbImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, ArithOp::Rsb);
    }

    fn effects(&self) -> Effects {
        self.0.effects(ArithOp::Rsb)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// RSBS Rd, Rn, #0.
    #[encoding(0b0100001001, Rn[3], Rd[3])]
    fn t1(Rn: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self(Arith::low3(Rd, Rn, Second::constant(0))))
    }

    #[encoding(0b11110, i[1], 0b0, 0b1110, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t2(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::arithmetic(i, imm3, imm8)?;
        Arith::wide(Rd, Rn, second, S, bad(Rn, None)).map(Self)
    }
}

/// RSB (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct RsbReg(Arith);

/// RSB (register) [DDI0553 rB.z §C2.4.170 p.830]
#[instruction(isa = Armv8m)]
impl RsbReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, ArithOp::Rsb);
    }

    fn effects(&self) -> Effects {
        self.0.effects(ArithOp::Rsb)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11101011110, S[1], Rn[4], z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
    fn t1(
        S: u32,
        Rn: u32,
        z: u32,
        imm3: u32,
        Rd: u32,
        imm2: u32,
        sr_type: u32,
        Rm: u32,
    ) -> Decoded<Self> {
        let _ = z;
        let second = Second::shifted(imm3, imm2, sr_type, Rm);
        Arith::wide(Rd, Rn, second, S, bad(Rn, Some(Rm))).map(Self)
    }
}

/// The arguments of CMP and CMN of a register: the flags of `R[n] op second`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Compare {
    n: Reg,
    m: Reg,
    t: SRType,
    amount: u32,
}

impl Compare {
    /// The 32-bit encodings: `n == 15 || m IN {13,15}` is UNPREDICTABLE [DDI0553 rB.z §C2.4.41 p.602].
    fn wide(rn: u32, imm3: u32, (imm2, sr_type, rm): (u32, u32, u32)) -> Decoded<Self> {
        if rn == 15 || sp_or_pc(rm) {
            return Err(Decode::Unpredictable);
        }
        let (t, amount) = decode_imm_shift(sr_type, imm3 << 2 | imm2);
        Ok(Self {
            n: Reg::new(rn),
            m: Reg::new(rm),
            t,
            amount,
        })
    }

    /// `R[n]` and `R[m]` unshifted.
    const fn unshifted(n: Reg, m: Reg) -> Self {
        Self {
            n,
            m,
            t: SRType::Lsl,
            amount: 0,
        }
    }

    fn emit(self, x: &mut Emitter, op: CompareOp) {
        compare(x, op, self.n, (self.m, self.t, self.amount));
    }

    fn effects(self) -> Effects {
        let (m, t, n) = (self.m, self.t, self.amount);
        arith_effects(None, Second::Reg { m, t, n }, SetFlags::Always)
    }
}

/// CMP (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CmpReg(Compare);

/// CMP (register) [DDI0553 rB.z §C2.4.41 p.602]
#[instruction(isa = Armv8m)]
impl CmpReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, CompareOp::Cmp);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100001010, Rm[3], Rn[3])]
    fn t1(Rm: u32, Rn: u32) -> Decoded<Self> {
        Ok(Self(Compare::unshifted(Reg::new(Rn), low(Rm).into())))
    }

    /// Two low registers, or the pc, are UNPREDICTABLE.
    #[encoding(0b01000101, N[1], Rm[4], Rn[3])]
    fn t2(N: u32, Rm: u32, Rn: u32) -> Decoded<Self> {
        let n = N << 3 | Rn;
        if (n < 8 && Rm < 8) || n == 15 || Rm == 15 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self(Compare::unshifted(Reg::new(n), Reg::new(Rm))))
    }

    #[encoding(0b111010111011, Rn[4], z[1], imm3[3], 0b1111, imm2[2], sr_type[2], Rm[4])]
    fn t3(Rn: u32, z: u32, imm3: u32, imm2: u32, sr_type: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
        Compare::wide(Rn, imm3, (imm2, sr_type, Rm)).map(Self)
    }
}

/// CMN (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CmnReg(Compare);

/// CMN (register) [DDI0553 rB.z §C2.4.39 p.598]
#[instruction(isa = Armv8m)]
impl CmnReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, CompareOp::Cmn);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100001011, Rm[3], Rn[3])]
    fn t1(Rm: u32, Rn: u32) -> Decoded<Self> {
        Ok(Self(Compare::unshifted(Reg::new(Rn), low(Rm).into())))
    }

    #[encoding(0b111010110001, Rn[4], z[1], imm3[3], 0b1111, imm2[2], sr_type[2], Rm[4])]
    fn t2(Rn: u32, z: u32, imm3: u32, imm2: u32, sr_type: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
        Compare::wide(Rn, imm3, (imm2, sr_type, Rm)).map(Self)
    }
}

/// ADD (SP plus register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AddSpReg {
    d: RegNotPc,
    to_pc: bool,
    second: Second,
    setflags: SetFlags,
}

/// ADD (SP plus register) [DDI0553 rB.z §C2.4.4 p.534]
#[instruction(isa = Armv8m)]
impl AddSpReg {
    /// SP plus the register; to the pc, `ALUWritePC`: `BranchWritePC`, bit 0 cleared [DDI0553 rB.z §E2.1.22
    /// p.1934].
    fn emit(&self, x: &mut Emitter<'_>) {
        if self.to_pc {
            let (sp, m) = (x.reg(Reg::new(13)), x.reg(Reg::new(15)));
            let s = x.scratch();
            x86!(x; lea Rd(s.id()), [Rq(sp.id()) + Rq(m.id())]);
            return x.branch_indirect(s, Interworking::No);
        }
        add_second(x, self.d, Reg::new(13), self.second, self.setflags);
    }

    fn effects(&self) -> Effects {
        if self.to_pc {
            return Effects {
                writes_pc: true,
                ..Effects::default()
            };
        }
        arith_effects(None, self.second, self.setflags)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b01000100, DM[1], 0b1101, Rdm[3])]
    fn t1(DM: u32, Rdm: u32) -> Decoded<Self> {
        let (d, to_pc) = destination(DM << 3 | Rdm);
        Ok(Self {
            d,
            to_pc,
            second: Second::reg(Reg::new(DM << 3 | Rdm)),
            setflags: SetFlags::Never,
        })
    }

    /// Rm 13 is T1's ADD SP, SP, SP, as this encoding decodes it.
    #[encoding(0b010001001, Rm[4], 0b101)]
    fn t2(Rm: u32) -> Decoded<Self> {
        Ok(Self {
            d: SP,
            to_pc: false,
            second: Second::reg(Reg::new(Rm)),
            setflags: SetFlags::Never,
        })
    }

    /// Rd 15 with S is CMN (register), the more specific pattern.
    #[encoding(0b11101011000, S[1], 0b1101, z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
    fn t3(S: u32, z: u32, imm3: u32, Rd: u32, imm2: u32, sr_type: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
        let second = Second::shifted(imm3, imm2, sr_type, Rm);
        if bad_sp_shift(Rd, second) || sp_or_pc(Rm) {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: not_pc(Rd)?,
            to_pc: false,
            second,
            setflags: setflags(S),
        })
    }
}

/// SUB (SP minus immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SubSpImm(Arith);

/// SUB (SP minus immediate) [DDI0553 rB.z §C2.4.237 p.937]
#[instruction(isa = Armv8m)]
impl SubSpImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, ArithOp::Sub);
    }

    fn effects(&self) -> Effects {
        self.0.effects(ArithOp::Sub)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b101100001, imm7[7])]
    fn t1(imm7: u32) -> Decoded<Self> {
        Ok(Self(Arith {
            d: SP,
            n: Reg::new(13),
            second: Second::constant(imm7 << 2),
            setflags: SetFlags::Never,
        }))
    }

    /// Rd 15 with S is CMP (immediate), the more specific pattern.
    #[encoding(0b11110, i[1], 0b0, 0b1101, S[1], 0b1101, 0b0, imm3[3], Rd[4], imm8[8])]
    fn t2(i: u32, S: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::arithmetic(i, imm3, imm8)?;
        Arith::from_sp(Rd, second, S, false).map(Self)
    }

    #[encoding(0b11110, i[1], 0b1, 0b0101, 0b0, 0b1101, 0b0, imm3[3], Rd[4], imm8[8])]
    fn t3(i: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::constant(i << 11 | imm3 << 8 | imm8);
        Arith::from_sp(Rd, second, 0, false).map(Self)
    }
}

/// SUB (SP minus register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SubSpReg(Arith);

/// SUB (SP minus register) [DDI0553 rB.z §C2.4.238 p.939]
#[instruction(isa = Armv8m)]
impl SubSpReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, ArithOp::Sub);
    }

    fn effects(&self) -> Effects {
        self.0.effects(ArithOp::Sub)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// Rd 15 with S is CMP (register), the more specific pattern.
    #[encoding(0b11101011101, S[1], 0b1101, z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
    fn t1(S: u32, z: u32, imm3: u32, Rd: u32, imm2: u32, sr_type: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
        let second = Second::shifted(imm3, imm2, sr_type, Rm);
        let unpredictable = bad_sp_shift(Rd, second) || sp_or_pc(Rm);
        Arith::from_sp(Rd, second, S, unpredictable).map(Self)
    }
}

/// ADR.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Adr {
    d: RegNotPc,
    /// `imm32`, added or subtracted.
    offset: i32,
}

/// ADR [DDI0553 rB.z §C2.4.8 p.545]
#[instruction(isa = Armv8m)]
impl Adr {
    /// `Align(PC, 4)` plus the offset: a constant of the instruction's address.
    fn emit(&self, x: &mut Emitter<'_>) {
        let base = x.pc().wrapping_add(4) & !3;
        let t = x.target(self.d);
        x86!(x; mov Rd(t.id()), base.wrapping_add_signed(self.offset).cast_signed());
        x.write(self.d, t);
    }

    fn effects(&self) -> Effects {
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b10100, Rd[3], imm8[8])]
    fn t1(Rd: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Rd),
            offset: (imm8 << 2).cast_signed(),
        })
    }

    #[encoding(0b11110, i[1], 0b1, 0b0101, 0b0, 0b1111, 0b0, imm3[3], Rd[4], imm8[8])]
    fn t2(i: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let [d] = not_sp_or_pc([Rd])?;
        Ok(Self {
            d,
            offset: (i << 11 | imm3 << 8 | imm8).cast_signed().wrapping_neg(),
        })
    }

    #[encoding(0b11110, i[1], 0b1, 0b0000, 0b0, 0b1111, 0b0, imm3[3], Rd[4], imm8[8])]
    fn t3(i: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let [d] = not_sp_or_pc([Rd])?;
        Ok(Self {
            d,
            offset: (i << 11 | imm3 << 8 | imm8).cast_signed(),
        })
    }
}

/// MOVT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Movt {
    d: RegNotPc,
    imm16: u32,
}

/// MOVT [DDI0553 rB.z §C2.4.122 p.750]
#[instruction(isa = Armv8m)]
impl Movt {
    /// `R[d]<31:16> = imm16`: the low halfword zero-extended, the immediate added above it.
    fn emit(&self, x: &mut Emitter<'_>) {
        let t = x.reg_mut(self.d);
        let high = (self.imm16 << 16).cast_signed();
        x86!(x
            ; movzx Rd(t.id()), Rw(t.id())
            ; lea Rd(t.id()), [Rq(t.id()) + high]
        );
        x.write(self.d, t);
    }

    fn effects(&self) -> Effects {
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, i[1], 0b10, 0b1100, imm4[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t1(i: u32, imm4: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let [d] = not_sp_or_pc([Rd])?;
        Ok(Self {
            d,
            imm16: imm4 << 12 | i << 11 | imm3 << 8 | imm8,
        })
    }
}

/// MOV, MOVS (register-shifted register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct MovRsr {
    d: RegNotPc,
    m: RegNotPc,
    s: RegNotPc,
    shift_t: SRType,
    setflags: SetFlags,
}

/// `DecodeRegShift(type)` [DDI0553 rB.z §E2.1.98 p.1959].
const fn reg_shift(t: u32) -> SRType {
    match t & 0b11 {
        0b00 => SRType::Lsl,
        0b01 => SRType::Lsr,
        0b10 => SRType::Asr,
        _ => SRType::Ror,
    }
}

/// MOV, MOVS (register-shifted register) [DDI0553 rB.z §C2.4.121 p.747]
#[instruction(isa = Armv8m)]
impl MovRsr {
    fn emit(&self, x: &mut Emitter<'_>) {
        let flags = super::emit::sets_flags(x, self.setflags);
        let (m, s) = (self.m.into(), self.s.into());
        let v = shifted_by_register(x, m, self.shift_t, s, flags);
        x.write(self.d, v);
    }

    fn effects(&self) -> Effects {
        let reads = if self.setflags == SetFlags::Never {
            Flags::NONE
        } else {
            Flags::C
        };
        Effects {
            reads,
            writes: writes(Flags::N.or(Flags::Z).or(Flags::C), self.setflags),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// The aliases ASRS, LSLS, LSRS, RORS (register); the other `op`s are other instructions' patterns.
    #[encoding(0b010000, op[4], Rs[3], Rdm[3])]
    fn t1(op: u32, Rs: u32, Rdm: u32) -> Decoded<Self> {
        if !matches!(op, 0b0010 | 0b0011 | 0b0100 | 0b0111) {
            return Err(Decode::Undefined);
        }
        Ok(Self {
            d: low(Rdm),
            m: low(Rdm),
            s: low(Rs),
            shift_t: reg_shift((op >> 1 & 0b10) | (op & 1)),
            setflags: SetFlags::OutsideItBlock,
        })
    }

    #[encoding(0b11111010, 0b0, sr_type[2], S[1], Rm[4], 0b1111, Rd[4], 0b0000, Rs[4])]
    fn t2(sr_type: u32, S: u32, Rm: u32, Rd: u32, Rs: u32) -> Decoded<Self> {
        let [d, m, s] = not_sp_or_pc([Rd, Rm, Rs])?;
        Ok(Self {
            d,
            m,
            s,
            shift_t: reg_shift(sr_type),
            setflags: setflags(S),
        })
    }
}
