//! The logic instructions: AND, BIC, ORR, ORN, EOR, MVN, TST, and TEQ, each of an immediate and of a register. A
//! SEE of another described instruction is its more specific pattern (TST of ANDS to the pc, MOV of ORR from the pc,
//! MVN of ORN from the pc, TEQ of EORS to the pc).

use sim::desc::{Decode, Decoded, Reg, RegNotPc, encoding, instruction};

use super::SetFlags;
use super::alu::{LogicOp, Second, logic, logic_effects};
use crate::facts::Facts;
use crate::fields::{Dst, ModImm, Register, SBit, ShiftAmount, ShiftType, ShouldBe, Src, SrcDst};
use crate::translate::{Effects, Emitter};
use crate::{Armv8m, CostClass};

/// The arguments of a logic instruction with a destination: `R[d] = R[n] op second`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Logic {
    d: RegNotPc,
    n: Reg,
    second: Second,
    setflags: SetFlags,
}

impl Logic {
    /// The 16-bit encodings: `Rdn` both, `Rm` unshifted, the flags set outside an IT block.
    fn short(rdn: SrcDst<3>, rm: Src<3>) -> Self {
        Self {
            d: rdn.reg(),
            n: rdn.reg().into(),
            second: Second::low(rm.reg()),
            setflags: SetFlags::OutsideItBlock,
        }
    }

    /// The 32-bit encodings: `Rd`, `Rn`, `second`, the flags set if `S`; UNPREDICTABLE where `unpredictable` and
    /// for `Rd` 13 or 15.
    fn wide(rd: Dst<4>, rn: Src<4>, second: Second, s: SBit, unpredictable: bool) -> Decoded<Self> {
        if unpredictable {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: rd.not_sp_or_pc()?,
            n: rn.reg(),
            second,
            setflags: s.setflags(),
        })
    }

    fn emit(self, x: &mut Emitter, op: LogicOp) {
        logic(
            x,
            op,
            (Some(self.d), Some(self.n)),
            self.second,
            self.setflags,
        );
    }

    fn effects(self) -> Effects {
        logic_effects(self.second, self.setflags)
    }
}

/// `n IN {13,15}`, or with `m` too: the UNPREDICTABLE registers of AND, BIC, and EOR beside `d IN {13,15}`
/// [DDI0553 rB.z §C2.4.9 p.547]; AND and EOR to the pc with S are TST and TEQ, the more specific patterns.
fn bad(rn: Src<4>, rm: Option<Src<4>>) -> bool {
    rn.sp_or_pc() || rm.is_some_and(Register::sp_or_pc)
}

/// `n == 13`, or with `m IN {13,15}`: the UNPREDICTABLE registers of ORR and ORN beside `d IN {13,15}`, whose `n` of 15
/// is MOV and MVN [DDI0553 rB.z §C2.4.133 p.775].
fn bad_or(rn: Src<4>, rm: Option<Src<4>>) -> bool {
    rn.number() == 13 || rm.is_some_and(Register::sp_or_pc)
}

/// AND (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AndImm(Logic);

/// AND (immediate) [DDI0553 rB.z §C2.4.9 p.547]
#[instruction(isa = Armv8m)]
impl AndImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::And);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b0000, S: SBit[1], Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t1(imm12: ModImm, S: SBit, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::modified(imm12)?;
        Logic::wide(Rd, Rn, second, S, bad(Rn, None)).map(Self)
    }
}

/// AND (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AndReg(Logic);

/// AND (register) [DDI0553 rB.z §C2.4.10 p.549]
#[instruction(isa = Armv8m)]
impl AndReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::And);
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

    #[encoding(0b0100000000, Rm: Src<3>[3], Rdn: SrcDst<3>[3])]
    fn t1(Rm: Src<3>, Rdn: SrcDst<3>) -> Decoded<Self> {
        Ok(Self(Logic::short(Rdn, Rm)))
    }

    #[encoding(0b11101010000, S: SBit[1], Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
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
        Logic::wide(Rd, Rn, second, S, bad(Rn, Some(Rm))).map(Self)
    }
}

/// BIC (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct BicImm(Logic);

/// BIC (immediate) [DDI0553 rB.z §C2.4.23 p.575]
#[instruction(isa = Armv8m)]
impl BicImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::Bic);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b0001, S: SBit[1], Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t1(imm12: ModImm, S: SBit, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::modified(imm12)?;
        Logic::wide(Rd, Rn, second, S, bad(Rn, None)).map(Self)
    }
}

/// BIC (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct BicReg(Logic);

/// BIC (register) [DDI0553 rB.z §C2.4.24 p.577]
#[instruction(isa = Armv8m)]
impl BicReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::Bic);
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

    #[encoding(0b0100001110, Rm: Src<3>[3], Rdn: SrcDst<3>[3])]
    fn t1(Rm: Src<3>, Rdn: SrcDst<3>) -> Decoded<Self> {
        Ok(Self(Logic::short(Rdn, Rm)))
    }

    #[encoding(0b11101010001, S: SBit[1], Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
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
        Logic::wide(Rd, Rn, second, S, bad(Rn, Some(Rm))).map(Self)
    }
}

/// ORR (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct OrrImm(Logic);

/// ORR (immediate) [DDI0553 rB.z §C2.4.133 p.775]
#[instruction(isa = Armv8m)]
impl OrrImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::Orr);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b0010, S: SBit[1], Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t1(imm12: ModImm, S: SBit, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::modified(imm12)?;
        Logic::wide(Rd, Rn, second, S, bad_or(Rn, None)).map(Self)
    }
}

/// ORR (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct OrrReg(Logic);

/// ORR (register) [DDI0553 rB.z §C2.4.134 p.777]
#[instruction(isa = Armv8m)]
impl OrrReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::Orr);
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

    #[encoding(0b0100001100, Rm: Src<3>[3], Rdn: SrcDst<3>[3])]
    fn t1(Rm: Src<3>, Rdn: SrcDst<3>) -> Decoded<Self> {
        Ok(Self(Logic::short(Rdn, Rm)))
    }

    /// The wide shifts of Armv8.1-M aren't Armv8.0-M's: bit 15 of the second halfword is `(0)` here.
    #[encoding(0b11101010010, S: SBit[1], Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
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
        Logic::wide(Rd, Rn, second, S, bad_or(Rn, Some(Rm))).map(Self)
    }
}

/// ORN (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct OrnImm(Logic);

/// ORN (immediate) [DDI0553 rB.z §C2.4.131 p.771]
#[instruction(isa = Armv8m)]
impl OrnImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::Orn);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b0011, S: SBit[1], Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t1(imm12: ModImm, S: SBit, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::modified(imm12)?;
        Logic::wide(Rd, Rn, second, S, bad_or(Rn, None)).map(Self)
    }
}

/// ORN (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct OrnReg(Logic);

/// ORN (register) [DDI0553 rB.z §C2.4.132 p.773]
#[instruction(isa = Armv8m)]
impl OrnReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::Orn);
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

    #[encoding(0b11101010011, S: SBit[1], Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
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
        Logic::wide(Rd, Rn, second, S, bad_or(Rn, Some(Rm))).map(Self)
    }
}

/// EOR (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct EorImm(Logic);

/// EOR (immediate) [DDI0553 rB.z §C2.4.60 p.634]
#[instruction(isa = Armv8m)]
impl EorImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::Eor);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b0100, S: SBit[1], Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t1(imm12: ModImm, S: SBit, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::modified(imm12)?;
        Logic::wide(Rd, Rn, second, S, bad(Rn, None)).map(Self)
    }
}

/// EOR (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct EorReg(Logic);

/// EOR (register) [DDI0553 rB.z §C2.4.61 p.636]
#[instruction(isa = Armv8m)]
impl EorReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::Eor);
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

    #[encoding(0b0100000001, Rm: Src<3>[3], Rdn: SrcDst<3>[3])]
    fn t1(Rm: Src<3>, Rdn: SrcDst<3>) -> Decoded<Self> {
        Ok(Self(Logic::short(Rdn, Rm)))
    }

    #[encoding(0b11101010100, S: SBit[1], Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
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
        Logic::wide(Rd, Rn, second, S, bad(Rn, Some(Rm))).map(Self)
    }
}

/// The arguments of MVN: `R[d] = NOT second`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Not {
    d: RegNotPc,
    second: Second,
    setflags: SetFlags,
}

impl Not {
    /// The 32-bit encodings; `d IN {13,15}` (or `m` too) is UNPREDICTABLE [DDI0553 rB.z §C2.4.128 p.767].
    fn wide(rd: Dst<4>, second: Second, s: SBit, unpredictable: bool) -> Decoded<Self> {
        if unpredictable {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: rd.not_sp_or_pc()?,
            second,
            setflags: s.setflags(),
        })
    }

    fn emit(self, x: &mut Emitter) {
        logic(
            x,
            LogicOp::Mvn,
            (Some(self.d), None),
            self.second,
            self.setflags,
        );
    }

    fn effects(self) -> Effects {
        logic_effects(self.second, self.setflags)
    }
}

/// MVN (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct MvnImm(Not);

/// MVN (immediate) [DDI0553 rB.z §C2.4.128 p.767]
#[instruction(isa = Armv8m)]
impl MvnImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b0011, S: SBit[1], 0b1111, 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t1(imm12: ModImm, S: SBit, Rd: Dst<4>) -> Decoded<Self> {
        let second = Second::modified(imm12)?;
        Not::wide(Rd, second, S, false).map(Self)
    }
}

/// MVN (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct MvnReg(Not);

/// MVN (register) [DDI0553 rB.z §C2.4.129 p.768]
#[instruction(isa = Armv8m)]
impl MvnReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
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

    #[encoding(0b0100001111, Rm: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(Rm: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self(Not {
            d: Rd.reg(),
            second: Second::low(Rm.reg()),
            setflags: SetFlags::OutsideItBlock,
        }))
    }

    #[encoding(0b11101010011, S: SBit[1], 0b1111, z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t2(
        S: SBit,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        Rd: Dst<4>,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let second = Second::shifted(sr_type, imm5, Rm.reg());
        Not::wide(Rd, second, S, Rm.sp_or_pc()).map(Self)
    }
}

/// The arguments of TST and TEQ: the flags of `R[n] op second`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Test {
    n: Reg,
    second: Second,
}

impl Test {
    /// The 32-bit encodings; `n IN {13,15}` (or `m` too) is UNPREDICTABLE [DDI0553 rB.z §C2.4.252 p.961].
    fn wide(rn: Src<4>, second: Second, rm: Option<Src<4>>) -> Decoded<Self> {
        if rn.sp_or_pc() || rm.is_some_and(Register::sp_or_pc) {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            n: rn.reg(),
            second,
        })
    }

    fn emit(self, x: &mut Emitter, op: LogicOp) {
        logic(x, op, (None, Some(self.n)), self.second, SetFlags::Always);
    }

    fn effects(self) -> Effects {
        logic_effects(self.second, SetFlags::Always)
    }
}

/// TST (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TstImm(Test);

/// TST (immediate) [DDI0553 rB.z §C2.4.252 p.961]
#[instruction(isa = Armv8m)]
impl TstImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::And);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b0000, 0b1, Rn: Src<4>[4], 0b0, imm12[3], 0b1111, imm12[8])]
    fn t1(imm12: ModImm, Rn: Src<4>) -> Decoded<Self> {
        let second = Second::modified(imm12)?;
        Test::wide(Rn, second, None).map(Self)
    }
}

/// TST (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TstReg(Test);

/// TST (register) [DDI0553 rB.z §C2.4.253 p.962]
#[instruction(isa = Armv8m)]
impl TstReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::And);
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

    #[encoding(0b0100001000, Rm: Src<3>[3], Rn: Src<3>[3])]
    fn t1(Rm: Src<3>, Rn: Src<3>) -> Decoded<Self> {
        Ok(Self(Test {
            n: Rn.reg().into(),
            second: Second::low(Rm.reg()),
        }))
    }

    #[encoding(0b111010100001, Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], 0b1111, imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t2(
        Rn: Src<4>,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let second = Second::shifted(sr_type, imm5, Rm.reg());
        Test::wide(Rn, second, Some(Rm)).map(Self)
    }
}

/// TEQ (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TeqImm(Test);

/// TEQ (immediate) [DDI0553 rB.z §C2.4.250 p.958]
#[instruction(isa = Armv8m)]
impl TeqImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::Eor);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b0100, 0b1, Rn: Src<4>[4], 0b0, imm12[3], 0b1111, imm12[8])]
    fn t1(imm12: ModImm, Rn: Src<4>) -> Decoded<Self> {
        let second = Second::modified(imm12)?;
        Test::wide(Rn, second, None).map(Self)
    }
}

/// TEQ (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TeqReg(Test);

/// TEQ (register) [DDI0553 rB.z §C2.4.251 p.959]
#[instruction(isa = Armv8m)]
impl TeqReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, LogicOp::Eor);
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

    #[encoding(0b111010101001, Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], 0b1111, imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t1(
        Rn: Src<4>,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let second = Second::shifted(sr_type, imm5, Rm.reg());
        Test::wide(Rn, second, Some(Rm)).map(Self)
    }
}
