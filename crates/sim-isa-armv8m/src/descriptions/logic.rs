//! The logic instructions: AND, BIC, ORR, ORN, EOR, MVN, TST, and TEQ, each of an immediate and of a register. A
//! SEE of another described instruction is its more specific pattern (TST of ANDS to the pc, MOV of ORR from the pc,
//! MVN of ORN from the pc, TEQ of EORS to the pc).

use sim::desc::{Decode, Decoded, Reg, RegNotPc, encoding, instruction};

use super::SetFlags;
use super::alu::{LogicOp, Second, logic, logic_effects};
use super::helpers::{low, not_sp_or_pc, setflags, sp_or_pc};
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
    fn short(rdn: u32, rm: u32) -> Self {
        Self {
            d: low(rdn),
            n: Reg::new(rdn & 0b111),
            second: Second::low(low(rm)),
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
fn bad(rn: u32, rm: Option<u32>) -> bool {
    sp_or_pc(rn) || rm.is_some_and(sp_or_pc)
}

/// `n == 13`, or with `m IN {13,15}`: the UNPREDICTABLE registers of ORR and ORN beside `d IN {13,15}`, whose `n` of 15
/// is MOV and MVN [DDI0553 rB.z §C2.4.133 p.775].
fn bad_or(rn: u32, rm: Option<u32>) -> bool {
    rn == 13 || rm.is_some_and(sp_or_pc)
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

    #[encoding(0b11110, i[1], 0b0, 0b0000, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t1(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::modified(i, imm3, imm8)?;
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

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100000000, Rm[3], Rdn[3])]
    fn t1(Rm: u32, Rdn: u32) -> Decoded<Self> {
        Ok(Self(Logic::short(Rdn, Rm)))
    }

    #[encoding(0b11101010000, S[1], Rn[4], z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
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

    #[encoding(0b11110, i[1], 0b0, 0b0001, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t1(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::modified(i, imm3, imm8)?;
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

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100001110, Rm[3], Rdn[3])]
    fn t1(Rm: u32, Rdn: u32) -> Decoded<Self> {
        Ok(Self(Logic::short(Rdn, Rm)))
    }

    #[encoding(0b11101010001, S[1], Rn[4], z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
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

    #[encoding(0b11110, i[1], 0b0, 0b0010, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t1(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::modified(i, imm3, imm8)?;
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

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100001100, Rm[3], Rdn[3])]
    fn t1(Rm: u32, Rdn: u32) -> Decoded<Self> {
        Ok(Self(Logic::short(Rdn, Rm)))
    }

    /// The wide shifts of Armv8.1-M aren't Armv8.0-M's: bit 15 of the second halfword is `(0)` here.
    #[encoding(0b11101010010, S[1], Rn[4], z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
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

    #[encoding(0b11110, i[1], 0b0, 0b0011, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t1(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::modified(i, imm3, imm8)?;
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

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11101010011, S[1], Rn[4], z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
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

    #[encoding(0b11110, i[1], 0b0, 0b0100, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t1(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::modified(i, imm3, imm8)?;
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

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100000001, Rm[3], Rdn[3])]
    fn t1(Rm: u32, Rdn: u32) -> Decoded<Self> {
        Ok(Self(Logic::short(Rdn, Rm)))
    }

    #[encoding(0b11101010100, S[1], Rn[4], z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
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
    fn wide(rd: u32, second: Second, s: u32, unpredictable: bool) -> Decoded<Self> {
        if unpredictable {
            return Err(Decode::Unpredictable);
        }
        let [d] = not_sp_or_pc([rd])?;
        Ok(Self {
            d,
            second,
            setflags: setflags(s),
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

    #[encoding(0b11110, i[1], 0b0, 0b0011, S[1], 0b1111, 0b0, imm3[3], Rd[4], imm8[8])]
    fn t1(i: u32, S: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::modified(i, imm3, imm8)?;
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

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100001111, Rm[3], Rd[3])]
    fn t1(Rm: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self(Not {
            d: low(Rd),
            second: Second::low(low(Rm)),
            setflags: SetFlags::OutsideItBlock,
        }))
    }

    #[encoding(0b11101010011, S[1], 0b1111, z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
    fn t2(S: u32, z: u32, imm3: u32, Rd: u32, imm2: u32, sr_type: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
        let second = Second::shifted(imm3, imm2, sr_type, Rm);
        Not::wide(Rd, second, S, sp_or_pc(Rm)).map(Self)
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
    fn wide(rn: u32, second: Second, rm: Option<u32>) -> Decoded<Self> {
        if sp_or_pc(rn) || rm.is_some_and(sp_or_pc) {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            n: Reg::new(rn),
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

    #[encoding(0b11110, i[1], 0b0, 0b0000, 0b1, Rn[4], 0b0, imm3[3], 0b1111, imm8[8])]
    fn t1(i: u32, Rn: u32, imm3: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::modified(i, imm3, imm8)?;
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

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0100001000, Rm[3], Rn[3])]
    fn t1(Rm: u32, Rn: u32) -> Decoded<Self> {
        Ok(Self(Test {
            n: Reg::new(Rn),
            second: Second::low(low(Rm)),
        }))
    }

    #[encoding(0b111010100001, Rn[4], z[1], imm3[3], 0b1111, imm2[2], sr_type[2], Rm[4])]
    fn t2(Rn: u32, z: u32, imm3: u32, imm2: u32, sr_type: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
        let second = Second::shifted(imm3, imm2, sr_type, Rm);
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

    #[encoding(0b11110, i[1], 0b0, 0b0100, 0b1, Rn[4], 0b0, imm3[3], 0b1111, imm8[8])]
    fn t1(i: u32, Rn: u32, imm3: u32, imm8: u32) -> Decoded<Self> {
        let second = Second::modified(i, imm3, imm8)?;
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

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b111010101001, Rn[4], z[1], imm3[3], 0b1111, imm2[2], sr_type[2], Rm[4])]
    fn t1(Rn: u32, z: u32, imm3: u32, imm2: u32, sr_type: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
        let second = Second::shifted(imm3, imm2, sr_type, Rm);
        Test::wide(Rn, second, Some(Rm)).map(Self)
    }
}
