//! The packing instructions of the DSP extension: PKHBT and PKHTB, and the dual extends SXTB16, UXTB16, SXTAB16,
//! UXTAB16, which extend bytes 0 and 2 of a rotated register into the two halfwords, and add the halfwords of
//! another.

#![expect(
    clippy::many_single_char_names,
    reason = "the registers are the pseudocode's d, n, m; the emitter is x"
)]

use sim::desc::{Decode, Decoded, RegNotPc, encoding, instruction, x86};

use crate::fields::{Dst, Flag, Imm, Register, Rotate, ShouldBe, Src};
use crate::translate::{Effects, Emitter, Mark};
use crate::{Armv8m, CostClass};

/// The effects of the instructions here, all of the DSP extension.
fn dsp() -> Effects {
    Effects {
        mark: Some(Mark::Dsp),
        ..Effects::default()
    }
}

/// PKHBT, PKHTB.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pkh {
    d: RegNotPc,
    n: RegNotPc,
    m: RegNotPc,
    /// PKHTB: `R[n]<31:16>` with `(R[m] ASR amount)<15:0>`; else PKHBT, `(R[m] LSL amount)<31:16>` with
    /// `R[n]<15:0>`.
    tb: bool,
    /// The shift amount; for PKHTB 0 is ASR #32, the same in every bit as ASR #31.
    amount: u32,
}

/// PKHBT, PKHTB [DDI0553 rB.z §C2.4.138 p.785]
#[instruction(isa = Armv8m)]
impl Pkh {
    fn emit(&self, x: &mut Emitter<'_>) {
        let (s, t) = (x.scratch(), x.scratch());
        x.read_into(self.m.into(), s);
        x.read_into(self.n.into(), t);
        let (i, j) = (s.id(), t.id());
        let amount = self.amount.to_le_bytes()[0].cast_signed();
        let tb = self.tb;
        x.clobbers_flags(|f| {
            if tb {
                x86!(f
                    ; sar Rd(i), amount
                    ; movzx Rd(i), Rw(i)
                    ; and Rd(j), -0x1_0000
                );
            } else {
                x86!(f
                    ; shl Rd(i), amount
                    ; and Rd(i), -0x1_0000
                    ; movzx Rd(j), Rw(j)
                );
            }
            x86!(f; or Rd(i), Rd(j));
        });
        x.free(t);
        x.write(self.d, s);
    }

    fn effects(&self) -> Effects {
        dsp()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// `d`, `n`, or `m` 13 or 15 UNPREDICTABLE; `DecodeImmShift(tb:'0', imm3:imm2)`, LSL or ASR.
    #[encoding(0b111010101100, Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: Imm<5>[3], Rd: Dst<4>[4], imm5[2], tb: Flag[1], 0b0, Rm: Src<4>[4])]
    fn t1(
        Rn: Src<4>,
        z: ShouldBe<0>,
        imm5: Imm<5>,
        Rd: Dst<4>,
        tb: Flag,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let (d, n, m) = (Rd.not_sp_or_pc()?, Rn.not_sp_or_pc()?, Rm.not_sp_or_pc()?);
        let imm5 = imm5.value();
        Ok(Self {
            d,
            n,
            m,
            tb: tb.is_set(),
            amount: if tb.is_set() && imm5 == 0 { 31 } else { imm5 },
        })
    }
}

/// The arguments of a dual extend: `R[d]` the bytes 0 and 2 of `ROR(R[m], rotation)` extended to halfwords, plus
/// the halfwords of `R[n]` if there is one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Dual {
    d: RegNotPc,
    n: Option<RegNotPc>,
    m: RegNotPc,
    rotation: u32,
}

impl Dual {
    /// `d IN {13,15}`, `n` 13, or `m IN {13,15}` UNPREDICTABLE [DDI0553 rB.z §C2.4.244 p.949].
    fn new(rd: Dst<4>, rn: Option<Src<4>>, (rotate, rm): (Rotate, Src<4>)) -> Decoded<Self> {
        if rn.is_some_and(|n| n.number() == 13) {
            return Err(Decode::Unpredictable);
        }
        let (d, m) = (rd.not_sp_or_pc()?, rm.not_sp_or_pc()?);
        Ok(Self {
            d,
            n: rn.map(Register::not_pc).transpose()?,
            m,
            rotation: rotate.value() << 3,
        })
    }

    /// The rotated register in a scratch, its two bytes extended (a signed one through a second scratch), then each
    /// halfword of `R[n]` added within its lane: the low one by a 16-bit `add`, the high one by a 32-bit one of
    /// `R[n]`'s high halfword alone.
    fn emit(self, x: &mut Emitter, signed: bool) {
        let s = x.scratch();
        x.read_into(self.m.into(), s);
        let i = s.id();
        let rotation = self.rotation.to_le_bytes()[0].cast_signed();
        x86!(x; rorx Rd(i), Rd(i), rotation);
        if signed {
            let t = x.scratch();
            let j = t.id();
            x86!(x; movsx Rd(j), Rb(i));
            x.clobbers_flags(|f| {
                x86!(f
                    ; shr Rd(i), 16
                    ; movsx Rd(i), Rb(i)
                    ; shl Rd(i), 16
                    ; movzx Rd(j), Rw(j)
                    ; or Rd(i), Rd(j)
                );
            });
            x.free(t);
        } else {
            x.clobbers_flags(|f| x86!(f; and Rd(i), 0x00FF_00FF));
        }
        if let Some(n) = self.n {
            let n = x.reg(n.into());
            let c = x.scratch();
            let (k, l) = (n.id(), c.id());
            x.clobbers_flags(|f| {
                x86!(f
                    ; add Rw(i), Rw(k)
                    ; mov Rd(l), Rd(k)
                    ; and Rd(l), -0x1_0000
                    ; add Rd(i), Rd(l)
                );
            });
            x.free(c);
            x.free(n);
        }
        x.write(self.d, s);
    }
}

/// SXTB16.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sxtb16(Dual);

/// SXTB16 [DDI0553 rB.z §C2.4.247 p.954]
#[instruction(isa = Armv8m)]
impl Sxtb16 {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, true);
    }

    fn effects(&self) -> Effects {
        dsp()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11111010, 0b0010, 0b1111, 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t1(Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Dual::new(Rd, None, (rotate, Rm)).map(Self)
    }
}

/// UXTB16.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Uxtb16(Dual);

/// UXTB16 [DDI0553 rB.z §C2.4.293 p.1010]
#[instruction(isa = Armv8m)]
impl Uxtb16 {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, false);
    }

    fn effects(&self) -> Effects {
        dsp()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11111010, 0b0011, 0b1111, 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t1(Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Dual::new(Rd, None, (rotate, Rm)).map(Self)
    }
}

/// SXTAB16.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sxtab16(Dual);

/// SXTAB16 [DDI0553 rB.z §C2.4.244 p.949]
#[instruction(isa = Armv8m)]
impl Sxtab16 {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, true);
    }

    fn effects(&self) -> Effects {
        dsp()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// Rn 15 is SXTB16, the more specific pattern.
    #[encoding(0b11111010, 0b0010, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Dual::new(Rd, Some(Rn), (rotate, Rm)).map(Self)
    }
}

/// UXTAB16.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Uxtab16(Dual);

/// UXTAB16 [DDI0553 rB.z §C2.4.290 p.1005]
#[instruction(isa = Armv8m)]
impl Uxtab16 {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, false);
    }

    fn effects(&self) -> Effects {
        dsp()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// Rn 15 is UXTB16, the more specific pattern.
    #[encoding(0b11111010, 0b0011, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Dual::new(Rd, Some(Rn), (rotate, Rm)).map(Self)
    }
}
