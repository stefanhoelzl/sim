//! The instructions of the DSP extension the benchmarks run: SMULBB, SMULBT, SMULTB, SMULTT; SMLABB, SMLABT,
//! SMLATB, SMLATT, which set Q on overflow; and UXTAB, UXTAH, SXTAB, SXTAH. Each instance's effects carry the `dsp`
//! mark: without the extension the block code raises UNDEFINSTR after the condition test [DDI0553 rB.z §C1.3.3
//! p.463].

use sim::desc::{Decode, Decoded, RegNotPc, encoding, instruction, x86};

use super::bits::{Ext, Source};
use crate::fields::{Dst, Flag, Register, Rotate, ShouldBe, Src};
use crate::translate::{Effects, Emitter, FlagWord, Mark, Rd};
use crate::{Armv8m, CostClass};

/// The arguments of a multiply of halfwords: `R[d] = R[n]<half> * R[m]<half>`, plus `R[a]` for `SMLAxy`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Halves {
    d: RegNotPc,
    n: RegNotPc,
    m: RegNotPc,
    a: Option<RegNotPc>,
    n_high: bool,
    m_high: bool,
}

impl Halves {
    /// The registers of the encoding: `d`, `n`, `m` 13 or 15, or `a` 13, UNPREDICTABLE [DDI0553 rB.z §C2.4.187
    /// p.852]; N and M select the top halves.
    fn new(
        rd: Dst<4>,
        (rn, rm, ra): (Src<4>, Src<4>, Option<Src<4>>),
        n_high: Flag,
        m_high: Flag,
    ) -> Decoded<Self> {
        if ra.is_some_and(|a| a.number() == 13) {
            return Err(Decode::Unpredictable);
        }
        let (d, n, m) = (rd.not_sp_or_pc()?, rn.not_sp_or_pc()?, rm.not_sp_or_pc()?);
        Ok(Self {
            d,
            n,
            m,
            a: ra.map(Register::not_pc).transpose()?,
            n_high: n_high.is_set(),
            m_high: m_high.is_set(),
        })
    }

    /// The signed halfword of `r` into `into`, the top one if `high`.
    fn half(x: &mut Emitter, r: RegNotPc, high: bool, into: Rd) {
        x.read_into(r.into(), into);
        let i = into.id();
        if high {
            x86!(x; rorx Rd(i), Rd(i), 16);
        }
        x86!(x; movsx Rd(i), Rw(i));
    }

    /// The product, its low word (`mulx` of edx; the product of two halfwords fits 32 bits), plus `R[a]` with Q set
    /// where the signed addition overflows [DDI0553 rB.z §C2.4.187 p.852].
    fn emit(self, x: &mut Emitter) {
        let dx = x.rdx();
        Self::half(x, self.n, self.n_high, dx);
        let s = x.scratch();
        Self::half(x, self.m, self.m_high, s);
        let r = s.id();
        x86!(x; mulx edx, Rd(r), Rd(r));
        x.free(dx);
        if let Some(a) = self.a {
            let a = x.reg(a.into());
            x.clobbers_flags(|f| {
                x86!(f ; add Rd(r), Rd(a.id()) ; jno >kept);
                FlagWord::Q.store_constant(f, 1);
                x86!(f; kept:);
            });
        }
        x.write(self.d, s);
    }

    fn effects() -> Effects {
        Effects {
            mark: Some(Mark::Dsp),
            ..Effects::default()
        }
    }
}

/// SMULBB, SMULBT, SMULTB, SMULTT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smulxy(Halves);

/// SMULBB, SMULBT, SMULTB, SMULTT [DDI0553 rB.z §C2.4.199 p.875]
#[instruction(isa = Armv8m)]
impl Smulxy {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        Halves::effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Multiply
    }

    #[encoding(0b111110110001, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b00, N: Flag[1], M: Flag[1], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Rd: Dst<4>, N: Flag, M: Flag, Rm: Src<4>) -> Decoded<Self> {
        Halves::new(Rd, (Rn, Rm, None), N, M).map(Self)
    }
}

/// SMLABB, SMLABT, SMLATB, SMLATT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smlaxy(Halves);

/// SMLABB, SMLABT, SMLATB, SMLATT [DDI0553 rB.z §C2.4.187 p.852]
#[instruction(isa = Armv8m)]
impl Smlaxy {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        Halves::effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyAccumulate
    }

    /// Ra 15 is SMULBB, the more specific pattern.
    #[encoding(0b111110110001, Rn: Src<4>[4], Ra: Src<4>[4], Rd: Dst<4>[4], 0b00, N: Flag[1], M: Flag[1], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Ra: Src<4>, Rd: Dst<4>, N: Flag, M: Flag, Rm: Src<4>) -> Decoded<Self> {
        Halves::new(Rd, (Rn, Rm, Some(Ra)), N, M).map(Self)
    }
}

/// UXTAB.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Uxtab(Ext);

/// UXTAB [DDI0553 rB.z §C2.4.289 p.1004]
#[instruction(isa = Armv8m)]
impl Uxtab {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Source::UnsignedByte);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// Rn 15 is UXTB, the more specific pattern.
    #[encoding(0b11111010, 0b0101, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Ext::adding(Rn, Rd, (rotate, Rm)).map(Self)
    }
}

/// UXTAH.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Uxtah(Ext);

/// UXTAH [DDI0553 rB.z §C2.4.291 p.1007]
#[instruction(isa = Armv8m)]
impl Uxtah {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Source::UnsignedHalf);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// Rn 15 is UXTH, the more specific pattern.
    #[encoding(0b11111010, 0b0001, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Ext::adding(Rn, Rd, (rotate, Rm)).map(Self)
    }
}

/// SXTAB.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sxtab(Ext);

/// SXTAB [DDI0553 rB.z §C2.4.243 p.948]
#[instruction(isa = Armv8m)]
impl Sxtab {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Source::SignedByte);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// Rn 15 is SXTB, the more specific pattern.
    #[encoding(0b11111010, 0b0100, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Ext::adding(Rn, Rd, (rotate, Rm)).map(Self)
    }
}

/// SXTAH.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sxtah(Ext);

/// SXTAH [DDI0553 rB.z §C2.4.245 p.951]
#[instruction(isa = Armv8m)]
impl Sxtah {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Source::SignedHalf);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// Rn 15 is SXTH, the more specific pattern.
    #[encoding(0b11111010, 0b0000, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Ext::adding(Rn, Rd, (rotate, Rm)).map(Self)
    }
}
