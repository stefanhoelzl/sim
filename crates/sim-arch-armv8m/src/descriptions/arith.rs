//! The arithmetic instructions beside feature 1's: ADC, SBC, SUB, and RSB, each of an immediate and of a register;
//! CMP and CMN of a register; ADD (SP plus register), SUB (SP minus immediate), SUB (SP minus register); ADR, MOVT,
//! and MOV, MOVS (register-shifted register). A SEE of another described instruction is its more specific pattern.
//! `RSPCheck` of SP checks its stack's limit before the write, and raises STKOF below it.

use sim::desc::{Decode, Decoded, Reg, RegNotPc, encoding, instruction, x86};

use super::alu::{ArithOp, CompareOp, Second, add_second, arith, arith_effects, compare, sp_write};
use super::emit::{shifted_by_register, writes};
use super::helpers::SP;
use super::{SRType, SetFlags};
use crate::facts::{Facts, PcRelative, State};
use crate::fields::{
    Destination, Dst, Imm, ModImm, Op, RegShiftType, Register, SBit, ShiftAmount, ShiftType,
    ShouldBe, Src, SrcDst, SrcDstPc,
};
use crate::translate::{Effects, Emitter, Flags, Interworking};
use crate::{Armv8m, CostClass, Unpredictable};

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
    fn short(rdn: SrcDst<3>, rm: Src<3>) -> Self {
        Self::low3(rdn.reg(), rdn.reg(), Second::low(rm.reg()))
    }

    /// The 16-bit encodings of `Rd`, `Rn` (R0 to R7), and `second`, the flags set outside an IT block.
    fn low3(rd: RegNotPc, rn: RegNotPc, second: Second) -> Self {
        Self {
            d: rd,
            n: rn.into(),
            second,
            setflags: SetFlags::OutsideItBlock,
        }
    }

    /// The 32-bit encodings: `Rd`, `Rn`, `second`, the flags set as `setflags`; UNPREDICTABLE where `unpredictable` and
    /// for `Rd` 13 or 15.
    fn wide(
        rd: Dst<4>,
        rn: Src<4>,
        second: Second,
        setflags: SetFlags,
        unpredictable: bool,
    ) -> Decoded<Self> {
        if unpredictable {
            return Err(Decode::Unpredictable);
        }
        let d = rd.not_sp_or_pc()?;
        Ok(Self {
            d,
            n: rn.reg(),
            second,
            setflags,
        })
    }

    /// The encodings of SP minus `second`: `Rd` SP or another register but the pc, UNPREDICTABLE where
    /// `unpredictable`.
    fn from_sp(
        rd: Dst<4>,
        second: Second,
        setflags: SetFlags,
        unpredictable: bool,
    ) -> Decoded<Self> {
        if unpredictable {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: rd.not_pc()?,
            n: Reg::new(13),
            second,
            setflags,
        })
    }

    fn emit(self, x: &mut Emitter, op: ArithOp) {
        arith(x, op, (self.d, self.n), self.second, self.setflags);
    }

    fn effects(self, op: ArithOp) -> Effects {
        Effects {
            stack_limit: self.d.number() == 13,
            ..arith_effects(Some(op), self.second, self.setflags)
        }
    }

    /// The facts of `op`: the flags it reads, SP of the encodings of SP, which name no field for it, and a write of
    /// SP.
    fn facts(self, op: ArithOp) -> Facts {
        let flags = Facts::reading_flags(self.effects(op).reads);
        let stack = if self.n.number() == 13 {
            State::SPSEL
        } else {
            State::NONE
        };
        Facts {
            reads: flags.reads.or(stack),
            sp_write: sp_write(self.d, self.second),
            ..flags
        }
        .with_stack()
    }
}

/// `n IN {13,15}`, or with `m` too: the UNPREDICTABLE registers of ADC, SBC, and RSB beside `d IN {13,15}`
/// [DDI0553 rB.z §C2.4.1 p.528].
fn bad(rn: Src<4>, rm: Option<Src<4>>) -> bool {
    rn.sp_or_pc() || rm.is_some_and(Register::sp_or_pc)
}

/// A shift of SP's destination other than LSL 0 to 3, UNPREDICTABLE [DDI0553 rB.z §C2.4.4 p.534].
fn bad_sp_shift(rd: Dst<4>, second: Second) -> bool {
    rd.number() == 13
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

    fn facts(&self) -> Facts {
        self.0.facts(ArithOp::Adc)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b1010, S: SBit[1], Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t1(imm12: ModImm, S: SBit, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::arithmetic(imm12)?;
        Arith::wide(Rd, Rn, second, S.setflags(), bad(Rn, None)).map(Self)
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

    fn facts(&self) -> Facts {
        self.0.facts(ArithOp::Adc)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100000101, Rm: Src<3>[3], Rdn: SrcDst<3>[3])]
    fn t1(Rm: Src<3>, Rdn: SrcDst<3>) -> Decoded<Self> {
        Ok(Self(Arith::short(Rdn, Rm)))
    }

    #[encoding(0b11101011010, S: SBit[1], Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t2(
        S: SBit,
        Rn: Src<4>,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        Rd: Dst<4>,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let second = Second::shifted(sr_type, imm5, Rm.reg());
        Arith::wide(Rd, Rn, second, S.setflags(), bad(Rn, Some(Rm))).map(Self)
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

    fn facts(&self) -> Facts {
        self.0.facts(ArithOp::Sbc)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b1011, S: SBit[1], Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t1(imm12: ModImm, S: SBit, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::arithmetic(imm12)?;
        Arith::wide(Rd, Rn, second, S.setflags(), bad(Rn, None)).map(Self)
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

    fn facts(&self) -> Facts {
        self.0.facts(ArithOp::Sbc)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100000110, Rm: Src<3>[3], Rdn: SrcDst<3>[3])]
    fn t1(Rm: Src<3>, Rdn: SrcDst<3>) -> Decoded<Self> {
        Ok(Self(Arith::short(Rdn, Rm)))
    }

    #[encoding(0b11101011011, S: SBit[1], Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t2(
        S: SBit,
        Rn: Src<4>,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        Rd: Dst<4>,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let second = Second::shifted(sr_type, imm5, Rm.reg());
        Arith::wide(Rd, Rn, second, S.setflags(), bad(Rn, Some(Rm))).map(Self)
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

    #[encoding(0b0001111, imm3: Imm<3>[3], Rn: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(imm3: Imm<3>, Rn: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self(Arith::low3(
            Rd.reg(),
            Rn.reg(),
            Second::constant(imm3.value()),
        )))
    }

    #[encoding(0b00111, Rdn: SrcDst<3>[3], imm8: Imm<8>[8])]
    fn t2(Rdn: SrcDst<3>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self(Arith::low3(
            Rdn.reg(),
            Rdn.reg(),
            Second::constant(imm8.value()),
        )))
    }

    /// Rd 15 with S is CMP (immediate), Rn 13 SUB (SP minus immediate): the more specific patterns.
    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b1101, S: SBit[1], Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t3(imm12: ModImm, S: SBit, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::arithmetic(imm12)?;
        Arith::wide(Rd, Rn, second, S.setflags(), Rn.number() == 15).map(Self)
    }

    /// SUBW. Rn 15 is ADR, Rn 13 SUB (SP minus immediate): the more specific patterns.
    #[encoding(0b11110, imm12: Imm<12>[1], 0b1, 0b0101, 0b0, Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t4(imm12: Imm<12>, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::constant(imm12.value());
        Arith::wide(Rd, Rn, second, SetFlags::Never, false).map(Self)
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

    fn facts(&self) -> Facts {
        self.0.facts(ArithOp::Sub)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0001101, Rm: Src<3>[3], Rn: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(Rm: Src<3>, Rn: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self(Arith::low3(Rd.reg(), Rn.reg(), Second::low(Rm.reg()))))
    }

    /// Rd 15 with S is CMP (register), Rn 13 SUB (SP minus register): the more specific patterns.
    #[encoding(0b11101011101, S: SBit[1], Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t2(
        S: SBit,
        Rn: Src<4>,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        Rd: Dst<4>,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let second = Second::shifted(sr_type, imm5, Rm.reg());
        Arith::wide(
            Rd,
            Rn,
            second,
            S.setflags(),
            Rn.number() == 15 || Rm.sp_or_pc(),
        )
        .map(Self)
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
    #[encoding(0b0100001001, Rn: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(Rn: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self(Arith::low3(Rd.reg(), Rn.reg(), Second::constant(0))))
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b1110, S: SBit[1], Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t2(imm12: ModImm, S: SBit, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::arithmetic(imm12)?;
        Arith::wide(Rd, Rn, second, S.setflags(), bad(Rn, None)).map(Self)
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

    fn facts(&self) -> Facts {
        self.0.facts(ArithOp::Rsb)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11101011110, S: SBit[1], Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t1(
        S: SBit,
        Rn: Src<4>,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        Rd: Dst<4>,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let second = Second::shifted(sr_type, imm5, Rm.reg());
        Arith::wide(Rd, Rn, second, S.setflags(), bad(Rn, Some(Rm))).map(Self)
    }
}

/// The arguments of CMP and CMN of a register: the flags of `R[n] op second`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Compare {
    n: Reg,
    m: Reg,
    t: SRType,
    amount: u32,
    /// The case of CMP T2 of two low registers.
    case: Option<Unpredictable>,
}

impl Compare {
    /// The 32-bit encodings: `n == 15 || m IN {13,15}` is UNPREDICTABLE [DDI0553 rB.z §C2.4.41 p.602].
    fn wide(rn: Src<4>, imm5: ShiftAmount, (sr_type, rm): (ShiftType, Src<4>)) -> Decoded<Self> {
        if rn.number() == 15 || rm.sp_or_pc() {
            return Err(Decode::Unpredictable);
        }
        let (t, amount) = sr_type.decode(imm5);
        Ok(Self {
            n: rn.reg(),
            m: rm.reg(),
            t,
            amount,
            case: None,
        })
    }

    /// `R[n]` and `R[m]` unshifted.
    const fn unshifted(n: Reg, m: Reg) -> Self {
        Self {
            n,
            m,
            t: SRType::Lsl,
            amount: 0,
            case: None,
        }
    }

    fn emit(self, x: &mut Emitter, op: CompareOp) {
        compare(x, op, self.n, (self.m, self.t, self.amount));
    }

    fn effects(self) -> Effects {
        let (m, t, n) = (self.m, self.t, self.amount);
        Effects {
            case: self.case,
            ..arith_effects(None, Second::Reg { m, t, n }, SetFlags::Always)
        }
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

    fn facts(&self) -> Facts {
        Facts::reading_flags(self.effects().reads)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100001010, Rm: Src<3>[3], Rn: Src<3>[3])]
    fn t1(Rm: Src<3>, Rn: Src<3>) -> Decoded<Self> {
        Ok(Self(Compare::unshifted(Rn.reg().into(), Rm.reg().into())))
    }

    /// The pc is UNPREDICTABLE; two low registers the case [`Unpredictable::LowCompare`], which the Cortex-M33 compares
    /// [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/cmp-register.txt].
    #[encoding(0b01000101, Rn: Src<4>[1], Rm: Src<4>[4], Rn[3])]
    fn t2(Rn: Src<4>, Rm: Src<4>) -> Decoded<Self> {
        let (n, m) = (Rn.number(), Rm.number());
        if n == 15 || m == 15 {
            return Err(Decode::Unpredictable);
        }
        let low = (n < 8 && m < 8).then_some(Unpredictable::LowCompare);
        Ok(Self(Compare {
            case: low,
            ..Compare::unshifted(Rn.reg(), Rm.reg())
        }))
    }

    #[encoding(0b111010111011, Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], 0b1111, imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t3(
        Rn: Src<4>,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        Compare::wide(Rn, imm5, (sr_type, Rm)).map(Self)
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

    fn facts(&self) -> Facts {
        Facts::reading_flags(self.effects().reads)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100001011, Rm: Src<3>[3], Rn: Src<3>[3])]
    fn t1(Rm: Src<3>, Rn: Src<3>) -> Decoded<Self> {
        Ok(Self(Compare::unshifted(Rn.reg().into(), Rm.reg().into())))
    }

    #[encoding(0b111010110001, Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], 0b1111, imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t2(
        Rn: Src<4>,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        Compare::wide(Rn, imm5, (sr_type, Rm)).map(Self)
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
        Effects {
            stack_limit: self.d.number() == 13,
            ..arith_effects(None, self.second, self.setflags)
        }
    }

    /// SP, which the encodings name in no field, and a write of SP.
    fn facts(&self) -> Facts {
        let flags = if self.to_pc {
            Facts::default()
        } else {
            Facts {
                sp_write: sp_write(self.d, self.second),
                ..Facts::reading_flags(self.effects().reads)
            }
        };
        Facts {
            reads: flags.reads.or(State::SPSEL),
            ..flags
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b01000100, Rdm: SrcDstPc[1], 0b1101, Rdm[3])]
    fn t1(Rdm: SrcDstPc) -> Decoded<Self> {
        let (d, to_pc) = Rdm.destination();
        Ok(Self {
            d,
            to_pc,
            second: Second::reg(Rdm.reg()),
            setflags: SetFlags::Never,
        })
    }

    /// Rm 13 is T1's ADD SP, SP, SP, as this encoding decodes it.
    #[encoding(0b010001001, Rm: Src<4>[4], 0b101)]
    fn t2(Rm: Src<4>) -> Decoded<Self> {
        Ok(Self {
            d: SP,
            to_pc: false,
            second: Second::reg(Rm.reg()),
            setflags: SetFlags::Never,
        })
    }

    /// Rd 15 with S is CMN (register), the more specific pattern.
    #[encoding(0b11101011000, S: SBit[1], 0b1101, z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t3(
        S: SBit,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        Rd: Dst<4>,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let second = Second::shifted(sr_type, imm5, Rm.reg());
        if bad_sp_shift(Rd, second) || Rm.sp_or_pc() {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: Rd.not_pc()?,
            to_pc: false,
            second,
            setflags: S.setflags(),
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

    fn facts(&self) -> Facts {
        self.0.facts(ArithOp::Sub)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b101100001, imm7: Imm<7>[7])]
    fn t1(imm7: Imm<7>) -> Decoded<Self> {
        Ok(Self(Arith {
            d: SP,
            n: Reg::new(13),
            second: Second::constant(imm7.value() << 2),
            setflags: SetFlags::Never,
        }))
    }

    /// Rd 15 with S is CMP (immediate), the more specific pattern.
    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b1101, S: SBit[1], 0b1101, 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t2(imm12: ModImm, S: SBit, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::arithmetic(imm12)?;
        Arith::from_sp(Rd, second, S.setflags(), false).map(Self)
    }

    #[encoding(0b11110, imm12: Imm<12>[1], 0b1, 0b0101, 0b0, 0b1101, 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t3(imm12: Imm<12>, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::constant(imm12.value());
        Arith::from_sp(Rd, second, SetFlags::Never, false).map(Self)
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

    fn facts(&self) -> Facts {
        self.0.facts(ArithOp::Sub)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// Rd 15 with S is CMP (register), the more specific pattern.
    #[encoding(0b11101011101, S: SBit[1], 0b1101, z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t1(
        S: SBit,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        Rd: Dst<4>,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let second = Second::shifted(sr_type, imm5, Rm.reg());
        let unpredictable = bad_sp_shift(Rd, second) || Rm.sp_or_pc();
        Arith::from_sp(Rd, second, S.setflags(), unpredictable).map(Self)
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

    fn facts(&self) -> Facts {
        Facts {
            pc_relative: Some(PcRelative::Address),
            ..Facts::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b10100, Rd: Dst<3>[3], imm8: Imm<8>[8])]
    fn t1(Rd: Dst<3>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self {
            d: Rd.reg(),
            offset: (imm8.value() << 2).cast_signed(),
        })
    }

    #[encoding(0b11110, imm12: Imm<12>[1], 0b1, 0b0101, 0b0, 0b1111, 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t2(imm12: Imm<12>, Rd: Dst<4>) -> Decoded<Self> {
        let d = Rd.not_sp_or_pc()?;
        Ok(Self {
            d,
            offset: imm12.value().cast_signed().wrapping_neg(),
        })
    }

    #[encoding(0b11110, imm12: Imm<12>[1], 0b1, 0b0000, 0b0, 0b1111, 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t3(imm12: Imm<12>, Rd: Dst<4>) -> Decoded<Self> {
        let d = Rd.not_sp_or_pc()?;
        Ok(Self {
            d,
            offset: imm12.value().cast_signed(),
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

    #[encoding(0b11110, imm12: Imm<12>[1], 0b10, 0b1100, imm4: Imm<4>[4], 0b0, imm12[3], Rd: SrcDst<4>[4], imm12[8])]
    fn t1(imm12: Imm<12>, imm4: Imm<4>, Rd: SrcDst<4>) -> Decoded<Self> {
        let d = Rd.not_sp_or_pc()?;
        Ok(Self {
            d,
            imm16: imm4.value() << 12 | imm12.value(),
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
    #[encoding(0b010000, op: Op<4>[4], Rs: Src<3>[3], Rdm: SrcDst<3>[3])]
    fn t1(op: Op<4>, Rs: Src<3>, Rdm: SrcDst<3>) -> Decoded<Self> {
        let op = op.value();
        if !matches!(op, 0b0010 | 0b0011 | 0b0100 | 0b0111) {
            return Err(Decode::Undefined);
        }
        Ok(Self {
            d: Rdm.reg(),
            m: Rdm.reg(),
            s: Rs.reg(),
            shift_t: reg_shift((op >> 1 & 0b10) | (op & 1)),
            setflags: SetFlags::OutsideItBlock,
        })
    }

    #[encoding(0b11111010, 0b0, sr_type: RegShiftType[2], S: SBit[1], Rm: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b0000, Rs: Src<4>[4])]
    fn t2(sr_type: RegShiftType, S: SBit, Rm: Src<4>, Rd: Dst<4>, Rs: Src<4>) -> Decoded<Self> {
        let (d, m, s) = (Rd.not_sp_or_pc()?, Rm.not_sp_or_pc()?, Rs.not_sp_or_pc()?);
        Ok(Self {
            d,
            m,
            s,
            shift_t: reg_shift(sr_type.value()),
            setflags: S.setflags(),
        })
    }
}
