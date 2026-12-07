//! Multiply and divide: MLA, MLS, UMULL, UMLAL, SMULL, SMLAL, UDIV, SDIV. The long products come from BMI2's `mulx`,
//! which leaves the flags alone; a signed 64-bit product is the low half of the 128-bit product of the operands
//! sign-extended to 64 bits. The divides guard x86's `div` and `idiv`, which trap where Arm gives a result.

#![expect(
    clippy::many_single_char_names,
    reason = "the registers are the pseudocode's d, n, m, a, t; the emitter is x"
)]

use sim::__private::enc::Scale;
use sim::desc::{Decoded, Reg, RegNotPc, encoding, instruction, x86};

use super::emit::product;
use crate::fields::{Dst, Register, ShouldBe, Src, SrcDst};
use crate::translate::{Effects, Emitter, lea_index};
use crate::{Armv8m, CostClass, Unpredictable};

/// The registers of MLA and MLS: `d IN {13,15} || n IN {13,15} || m IN {13,15}` is UNPREDICTABLE, and so is `a` 13
/// (MLA) or `a IN {13,15}` (MLS, whose `a` of 15 has no SEE) [DDI0553 rB.z §C2.4.117 p.738, §C2.4.118 p.740].
fn accumulating(
    rd: Dst<4>,
    rn: Src<4>,
    rm: Src<4>,
    ra: Src<4>,
) -> Decoded<(RegNotPc, RegNotPc, RegNotPc, RegNotPc)> {
    let (d, n) = (rd.not_sp_or_pc()?, rn.not_sp_or_pc()?);
    let (m, a) = (rm.not_sp_or_pc()?, ra.not_sp_or_pc()?);
    Ok((d, n, m, a))
}

/// MLA.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mla {
    d: RegNotPc,
    n: RegNotPc,
    m: RegNotPc,
    a: RegNotPc,
}

/// MLA [DDI0553 rB.z §C2.4.117 p.738]
#[instruction(isa = Armv8m)]
impl Mla {
    /// `R[a] + R[n] * R[m]`, the low word.
    fn emit(&self, x: &mut Emitter<'_>) {
        let lo = x.scratch();
        product(x, lo, self.n, self.m);
        let a = x.reg(self.a.into());
        lea_index(x, lo, lo, a, Scale::One);
        x.write(self.d, lo);
    }

    fn effects(&self) -> Effects {
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyAccumulate
    }

    /// Ra 15 is MUL, the more specific pattern.
    #[encoding(0b111110110000, Rn: Src<4>[4], Ra: Src<4>[4], Rd: Dst<4>[4], 0b0000, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Ra: Src<4>, Rd: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
        let (d, n, m, a) = accumulating(Rd, Rn, Rm, Ra)?;
        Ok(Self { d, n, m, a })
    }
}

/// MLS.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mls {
    d: RegNotPc,
    n: RegNotPc,
    m: RegNotPc,
    a: RegNotPc,
}

/// MLS [DDI0553 rB.z §C2.4.118 p.740]
#[instruction(isa = Armv8m)]
impl Mls {
    /// `R[a] - R[n] * R[m]`, the low word: `R[a] + NOT product + 1`.
    fn emit(&self, x: &mut Emitter<'_>) {
        let lo = x.scratch();
        product(x, lo, self.n, self.m);
        let a = x.reg(self.a.into());
        x86!(x
            ; not Rd(lo.id())
            ; lea Rd(lo.id()), [Rq(lo.id()) + Rq(a.id()) + 1]
        );
        x.write(self.d, lo);
    }

    fn effects(&self) -> Effects {
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyAccumulate
    }

    #[encoding(0b111110110000, Rn: Src<4>[4], Ra: Src<4>[4], Rd: Dst<4>[4], 0b0001, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Ra: Src<4>, Rd: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
        let (d, n, m, a) = accumulating(Rd, Rn, Rm, Ra)?;
        Ok(Self { d, n, m, a })
    }
}

/// The arguments of a long multiply: the halves of the result, the operands, and the case of one register for both
/// halves.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Long {
    lo: RegNotPc,
    hi: RegNotPc,
    n: RegNotPc,
    m: RegNotPc,
    /// The UNPREDICTABLE case of `RdHi == RdLo`, which the core model resolves.
    case: Option<Unpredictable>,
}

impl Long {
    /// The registers of the encoding: any of 13 or 15 is UNPREDICTABLE, `RdHi` = `RdLo` the case
    /// [`Unpredictable::SameRdLoRdHi`] [DDI0553 rB.z §C2.4.269 p.983].
    fn new(rd_lo: impl Register, rd_hi: impl Register, rn: Src<4>, rm: Src<4>) -> Decoded<Self> {
        let (lo, hi) = (rd_lo.not_sp_or_pc()?, rd_hi.not_sp_or_pc()?);
        let (n, m) = (rn.not_sp_or_pc()?, rm.not_sp_or_pc()?);
        Ok(Self {
            lo,
            hi,
            n,
            m,
            case: (rd_lo.number() == rd_hi.number()).then_some(Unpredictable::SameRdLoRdHi),
        })
    }

    /// The 64-bit product of `R[n]` and `R[m]`, signed or not, in a scratch register (64 bits), plus `RdHi:RdLo` if
    /// `accumulate`; written into the two halves, `RdHi` first, as the pseudocode writes them.
    fn emit(self, x: &mut Emitter, signed: bool, accumulate: bool) {
        let dx = x.rdx();
        x.read_into(self.n.into(), dx);
        let s = x.scratch();
        x.read_into(self.m.into(), s);
        let (d, r) = (dx.id(), s.id());
        if signed {
            x86!(x ; movsxd rdx, edx ; movsxd Rq(r), Rd(r));
        }
        x86!(x; mulx Rq(d), Rq(r), Rq(r));
        if accumulate {
            let t = x.scratch();
            x.read_into(self.hi.into(), t);
            x.read_into(self.lo.into(), dx);
            let a = t.id();
            x86!(x
                ; rorx Rq(a), Rq(a), 32
                ; lea Rq(a), [Rq(a) + Rq(d)]
                ; lea Rq(r), [Rq(r) + Rq(a)]
            );
            x.free(t);
        }
        x86!(x; rorx Rq(d), Rq(r), 32);
        x.write(self.hi, dx);
        x.write(self.lo, s);
    }

    fn effects(self) -> Effects {
        Effects {
            case: self.case,
            ..Effects::default()
        }
    }
}

/// UMULL.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Umull(Long);

/// UMULL [DDI0553 rB.z §C2.4.269 p.983]
#[instruction(isa = Armv8m)]
impl Umull {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, false, false);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyLong
    }

    #[encoding(0b111110111010, Rn: Src<4>[4], RdLo: Dst<4>[4], RdHi: Dst<4>[4], 0b0000, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, RdLo: Dst<4>, RdHi: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
        Long::new(RdLo, RdHi, Rn, Rm).map(Self)
    }
}

/// UMLAL.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Umlal(Long);

/// UMLAL [DDI0553 rB.z §C2.4.268 p.981]
#[instruction(isa = Armv8m)]
impl Umlal {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, false, true);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyLong
    }

    #[encoding(0b111110111110, Rn: Src<4>[4], RdLo: SrcDst<4>[4], RdHi: SrcDst<4>[4], 0b0000, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, RdLo: SrcDst<4>, RdHi: SrcDst<4>, Rm: Src<4>) -> Decoded<Self> {
        Long::new(RdLo, RdHi, Rn, Rm).map(Self)
    }
}

/// SMULL.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smull(Long);

/// SMULL [DDI0553 rB.z §C2.4.200 p.877]
#[instruction(isa = Armv8m)]
impl Smull {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, true, false);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyLong
    }

    #[encoding(0b111110111000, Rn: Src<4>[4], RdLo: Dst<4>[4], RdHi: Dst<4>[4], 0b0000, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, RdLo: Dst<4>, RdHi: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
        Long::new(RdLo, RdHi, Rn, Rm).map(Self)
    }
}

/// SMLAL.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smlal(Long);

/// SMLAL [DDI0553 rB.z §C2.4.189 p.856]
#[instruction(isa = Armv8m)]
impl Smlal {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, true, true);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyLong
    }

    #[encoding(0b111110111100, Rn: Src<4>[4], RdLo: SrcDst<4>[4], RdHi: SrcDst<4>[4], 0b0000, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, RdLo: SrcDst<4>, RdHi: SrcDst<4>, Rm: Src<4>) -> Decoded<Self> {
        Long::new(RdLo, RdHi, Rn, Rm).map(Self)
    }
}

/// The arguments of UDIV and SDIV.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Divide {
    d: RegNotPc,
    n: Reg,
    m: Reg,
}

impl Divide {
    /// The registers: any of 13 or 15 is UNPREDICTABLE [DDI0553 rB.z §C2.4.260 p.972].
    fn new(rd: Dst<4>, rn: Src<4>, rm: Src<4>) -> Decoded<Self> {
        let (d, n, m) = (rd.not_sp_or_pc()?, rn.not_sp_or_pc()?, rm.not_sp_or_pc()?);
        Ok(Self {
            d,
            n: n.into(),
            m: m.into(),
        })
    }

    /// The quotient of `R[n]` by `R[m]` in eax, the dividend in eax and the divisor in ecx, its guards before the
    /// `div` or `idiv`: a divisor of 0 gives 0 (`IntegerZeroDivideTrappingEnabled()` false, `CCR.DIV_0_TRP` out of
    /// scope), and `0x8000_0000 / -1`, which `idiv` traps, is the negation.
    fn emit(self, x: &mut Emitter, signed: bool) {
        let (q, divisor, high) = (x.scratch(), x.scratch(), x.scratch());
        x.read_into(self.n, q);
        x.read_into(self.m, divisor);
        if signed {
            x.clobbers_flags(|f| {
                x86!(f
                    ; test ecx, ecx ; jz >zero
                    ; cmp ecx, -1 ; je >negate
                    ; cdq ; idiv ecx ; jmp >done
                    ; negate: ; neg eax ; jmp >done
                    ; zero: ; xor eax, eax
                    ; done:
                );
            });
        } else {
            x.clobbers_flags(|f| {
                x86!(f
                    ; test ecx, ecx ; jz >zero
                    ; xor edx, edx ; div ecx ; jmp >done
                    ; zero: ; xor eax, eax
                    ; done:
                );
            });
        }
        x.free(divisor);
        x.free(high);
        x.write(self.d, q);
    }
}

/// UDIV.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Udiv(Divide);

/// UDIV [DDI0553 rB.z §C2.4.260 p.972]
#[instruction(isa = Armv8m)]
impl Udiv {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, false);
    }

    fn effects(&self) -> Effects {
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Divide
    }

    #[encoding(0b111110111011, Rn: Src<4>[4], z: ShouldBe<0b1111>[4], Rd: Dst<4>[4], 0b1111, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, z: ShouldBe<0b1111>, Rd: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
        let _ = z;
        Divide::new(Rd, Rn, Rm).map(Self)
    }
}

/// SDIV.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sdiv(Divide);

/// SDIV [DDI0553 rB.z §C2.4.177 p.841]
#[instruction(isa = Armv8m)]
impl Sdiv {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, true);
    }

    fn effects(&self) -> Effects {
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Divide
    }

    #[encoding(0b111110111001, Rn: Src<4>[4], z: ShouldBe<0b1111>[4], Rd: Dst<4>[4], 0b1111, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, z: ShouldBe<0b1111>, Rd: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
        let _ = z;
        Divide::new(Rd, Rn, Rm).map(Self)
    }
}
