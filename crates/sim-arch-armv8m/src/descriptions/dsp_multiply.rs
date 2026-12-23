//! The other multiplies of the DSP extension: `SMULWy` and `SMLAWy`, the dual multiplies SMUAD, SMUSD, SMLAD, SMLSD,
//! the most significant word multiplies SMMUL, SMMLA, SMMLS, and the long ones `SMLALxy`, SMLALD, SMLSLD, UMAAL. Each
//! computes its exact result in 64 bits with `imul` (whose operands' products fit 64 bits) in the flag-clobbering
//! scope; Q is set where the pseudocode finds a signed overflow.

#![expect(
    clippy::many_single_char_names,
    reason = "the registers are the pseudocode's d, n, m, a; the emitter is x"
)]

use sim::desc::{Decode, Decoded, RegNotPc, encoding, instruction, x86};

use crate::fields::{Dst, Flag, Register, Src, SrcDst};
use crate::translate::{Effects, Emitter, FlagScope, FlagWord, Mark, Rd};
use crate::{Armv8m, CostClass, Unpredictable};

/// The effects of a multiply of the DSP extension, and its UNPREDICTABLE case.
fn dsp(case: Option<Unpredictable>) -> Effects {
    Effects {
        mark: Some(Mark::Dsp),
        case,
        ..Effects::default()
    }
}

/// Sets Q unless the 64-bit `wide` equals its low word sign-extended, using `t`.
fn q_unless_fits(f: &mut FlagScope<'_, '_>, wide: Rd, t: Rd) {
    let (w, t) = (wide.id(), t.id());
    x86!(f ; movsxd Rq(t), Rd(w) ; cmp Rq(t), Rq(w) ; je >fits);
    FlagWord::Q.store_constant(f, 1);
    x86!(f; fits:);
}

/// The registers of a 32-bit result multiply: `d`, `n`, or `m` 13 or 15, or `a` 13, UNPREDICTABLE [DDI0553 rB.z
/// §C2.4.188 p.854]; `a` is none for the forms of Ra 15.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Regs {
    d: RegNotPc,
    n: RegNotPc,
    m: RegNotPc,
    a: Option<RegNotPc>,
}

impl Regs {
    fn new(rd: Dst<4>, (rn, rm): (Src<4>, Src<4>), ra: Option<Src<4>>) -> Decoded<Self> {
        if ra.is_some_and(|a| a.number() == 13) {
            return Err(Decode::Unpredictable);
        }
        let (d, n, m) = (rd.not_sp_or_pc()?, rn.not_sp_or_pc()?, rm.not_sp_or_pc()?);
        Ok(Self {
            d,
            n,
            m,
            a: ra.map(Register::not_pc).transpose()?,
        })
    }
}

/// `SMULWy` and `SMLAWy`: `R[n] * SInt(R[m]<half>)`, plus `SInt(R[a]) << 16`, bits 47:16 into `R[d]`; Q set where
/// the accumulated result shifted down doesn't fit a word [DDI0553 rB.z §C2.4.192 p.862].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Word {
    regs: Regs,
    m_high: bool,
}

impl Word {
    fn emit(self, x: &mut Emitter) {
        let Regs { d, n, m, a } = self.regs;
        let (p, h, t) = (x.scratch(), x.scratch(), x.scratch());
        x.read_into(n.into(), p);
        x.read_into(m.into(), h);
        let (i, j) = (p.id(), h.id());
        let high = self.m_high;
        x.clobbers_flags(|f| {
            if high {
                x86!(f; sar Rd(j), 16);
            } else {
                x86!(f; movsx Rd(j), Rw(j));
            }
            x86!(f ; movsxd Rq(i), Rd(i) ; movsxd Rq(j), Rd(j) ; imul Rq(i), Rq(j));
        });
        if let Some(a) = a {
            x.read_into(a.into(), h);
            x.clobbers_flags(|f| {
                x86!(f
                    ; movsxd Rq(j), Rd(j) ; shl Rq(j), 16 ; add Rq(i), Rq(j)
                    ; sar Rq(i), 16
                );
                q_unless_fits(f, p, t);
            });
        } else {
            x.clobbers_flags(|f| x86!(f; sar Rq(i), 16));
        }
        x.free(h);
        x.free(t);
        x.write(d, p);
    }
}

/// SMULWB, SMULWT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smulwy(Word);

/// SMULWB, SMULWT [DDI0553 rB.z §C2.4.201 p.878]
#[instruction(isa = Armv8m)]
impl Smulwy {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        dsp(None)
    }

    fn cost(&self) -> CostClass {
        CostClass::Multiply
    }

    #[encoding(0b111110110011, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b000, M: Flag[1], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Rd: Dst<4>, M: Flag, Rm: Src<4>) -> Decoded<Self> {
        let regs = Regs::new(Rd, (Rn, Rm), None)?;
        Ok(Self(Word {
            regs,
            m_high: M.is_set(),
        }))
    }
}

/// SMLAWB, SMLAWT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smlawy(Word);

/// SMLAWB, SMLAWT [DDI0553 rB.z §C2.4.192 p.862]
#[instruction(isa = Armv8m)]
impl Smlawy {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        dsp(None)
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyAccumulate
    }

    /// Ra 15 is `SMULWy`, the more specific pattern.
    #[encoding(0b111110110011, Rn: Src<4>[4], Ra: Src<4>[4], Rd: Dst<4>[4], 0b000, M: Flag[1], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Ra: Src<4>, Rd: Dst<4>, M: Flag, Rm: Src<4>) -> Decoded<Self> {
        let regs = Regs::new(Rd, (Rn, Rm), Some(Ra))?;
        Ok(Self(Word {
            regs,
            m_high: M.is_set(),
        }))
    }
}

/// `SInt(R[n]<15:0>) * SInt(R[m]<15:0>) ± SInt(R[n]<31:16>) * SInt(R[m]<31:16>)` in 64 bits into `p`, `R[m]`'s
/// halves exchanged first if `swap`; `h` and `t` clobbered.
fn dual_products(
    x: &mut Emitter,
    (n, m): (RegNotPc, RegNotPc),
    (sub, swap): (bool, bool),
    [p, h, t]: [Rd; 3],
) {
    x.read_into(n.into(), h);
    x.read_into(m.into(), t);
    let (i, j, k) = (p.id(), h.id(), t.id());
    if swap {
        x86!(x; rorx Rd(k), Rd(k), 16);
    }
    x86!(x ; movsx Rd(i), Rw(j) ; movsx Rd(j), Rw(k));
    x.clobbers_flags(|f| x86!(f ; imul Rd(i), Rd(j) ; movsxd Rq(i), Rd(i)));
    x.read_into(n.into(), h);
    x.clobbers_flags(|f| {
        x86!(f
            ; sar Rd(j), 16 ; sar Rd(k), 16
            ; imul Rd(j), Rd(k) ; movsxd Rq(j), Rd(j)
        );
        if sub {
            x86!(f; sub Rq(i), Rq(j));
        } else {
            x86!(f; add Rq(i), Rq(j));
        }
    });
}

/// SMUAD, SMUSD, SMLAD, and SMLSD: the dual products' sum or difference plus `SInt(R[a])`; Q set where it doesn't
/// fit a word, which SMUSD's can't miss [DDI0553 rB.z §C2.4.188 p.854, §C2.4.202 p.879].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Dual {
    regs: Regs,
    swap: bool,
}

impl Dual {
    fn new(
        rd: Dst<4>,
        (rn, rm): (Src<4>, Src<4>),
        ra: Option<Src<4>>,
        swap: Flag,
    ) -> Decoded<Self> {
        Ok(Self {
            regs: Regs::new(rd, (rn, rm), ra)?,
            swap: swap.is_set(),
        })
    }

    fn emit(self, x: &mut Emitter, sub: bool) {
        let Regs { d, n, m, a } = self.regs;
        let regs @ [p, h, t] = [x.scratch(), x.scratch(), x.scratch()];
        dual_products(x, (n, m), (sub, self.swap), regs);
        if let Some(a) = a {
            x.read_into(a.into(), h);
            let (i, j) = (p.id(), h.id());
            x.clobbers_flags(|f| x86!(f ; movsxd Rq(j), Rd(j) ; add Rq(i), Rq(j)));
        }
        if a.is_some() || !sub {
            x.clobbers_flags(|f| q_unless_fits(f, p, t));
        }
        x.free(h);
        x.free(t);
        x.write(d, p);
    }
}

/// The dual multiplies: each struct, its title, whether it subtracts, its class, and its encoding.
macro_rules! dual {
    ($($ty:ident, $doc:tt, $sub:tt, $class:ident, { $($encoding:tt)* };)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty(Dual);

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                fn emit(&self, x: &mut Emitter<'_>) {
                    self.0.emit(x, $sub);
                }

                fn effects(&self) -> Effects {
                    dsp(None)
                }

                fn cost(&self) -> CostClass {
                    CostClass::$class
                }

                $($encoding)*
            }
        )*
    };
}

dual! {
    Smuad, "SMUAD, SMUADX [DDI0553 rB.z §C2.4.198 p.873]", false, Multiply, {
        #[encoding(0b111110110010, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b000, M: Flag[1], Rm: Src<4>[4])]
        fn t1(Rn: Src<4>, Rd: Dst<4>, M: Flag, Rm: Src<4>) -> Decoded<Self> {
            Dual::new(Rd, (Rn, Rm), None, M).map(Self)
        }
    };
    Smusd, "SMUSD, SMUSDX [DDI0553 rB.z §C2.4.202 p.879]", true, Multiply, {
        #[encoding(0b111110110100, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b000, M: Flag[1], Rm: Src<4>[4])]
        fn t1(Rn: Src<4>, Rd: Dst<4>, M: Flag, Rm: Src<4>) -> Decoded<Self> {
            Dual::new(Rd, (Rn, Rm), None, M).map(Self)
        }
    };
    Smlad, "SMLAD, SMLADX [DDI0553 rB.z §C2.4.188 p.854]", false, MultiplyAccumulate, {
        /// Ra 15 is SMUAD, the more specific pattern.
        #[encoding(0b111110110010, Rn: Src<4>[4], Ra: Src<4>[4], Rd: Dst<4>[4], 0b000, M: Flag[1], Rm: Src<4>[4])]
        fn t1(Rn: Src<4>, Ra: Src<4>, Rd: Dst<4>, M: Flag, Rm: Src<4>) -> Decoded<Self> {
            Dual::new(Rd, (Rn, Rm), Some(Ra), M).map(Self)
        }
    };
    Smlsd, "SMLSD, SMLSDX [DDI0553 rB.z §C2.4.193 p.864]", true, MultiplyAccumulate, {
        /// Ra 15 is SMUSD, the more specific pattern.
        #[encoding(0b111110110100, Rn: Src<4>[4], Ra: Src<4>[4], Rd: Dst<4>[4], 0b000, M: Flag[1], Rm: Src<4>[4])]
        fn t1(Rn: Src<4>, Ra: Src<4>, Rd: Dst<4>, M: Flag, Rm: Src<4>) -> Decoded<Self> {
            Dual::new(Rd, (Rn, Rm), Some(Ra), M).map(Self)
        }
    };
}

/// SMMUL, SMMLA, and SMMLS: bits 63:32 of `(SInt(R[a]) << 32) ± SInt(R[n]) * SInt(R[m])`, plus `0x8000_0000`
/// first if `round` [DDI0553 rB.z §C2.4.195 p.868].
#[derive(Clone, Copy, Debug)]
pub(crate) struct MostSignificant {
    regs: Regs,
    round: bool,
}

impl MostSignificant {
    /// The registers: as [`Regs`], and `a` 15 as well as 13 UNPREDICTABLE for SMMLS [DDI0553 rB.z §C2.4.196
    /// p.870].
    fn new(rd: Dst<4>, (rn, rm): (Src<4>, Src<4>), ra: Option<Src<4>>, r: Flag) -> Decoded<Self> {
        Ok(Self {
            regs: Regs::new(rd, (rn, rm), ra)?,
            round: r.is_set(),
        })
    }

    fn emit(self, x: &mut Emitter, sub: bool) {
        let Regs { d, n, m, a } = self.regs;
        let (p, h) = (x.scratch(), x.scratch());
        x.read_into(n.into(), p);
        x.read_into(m.into(), h);
        let (i, j) = (p.id(), h.id());
        x.clobbers_flags(
            |f| x86!(f ; movsxd Rq(i), Rd(i) ; movsxd Rq(j), Rd(j) ; imul Rq(i), Rq(j)),
        );
        if let Some(a) = a {
            x.read_into(a.into(), h);
            x.clobbers_flags(|f| accumulate_top(f, sub, (i, j)));
        }
        let round = self.round;
        x.clobbers_flags(|f| {
            if round {
                x86!(f ; mov Rd(j), i32::MIN ; add Rq(i), Rq(j));
            }
            x86!(f; shr Rq(i), 32);
        });
        x.free(h);
        x.write(d, p);
    }
}

/// The product in host register `i` set to `(R[a] << 32) ± product`, `R[a]` in host register `j`.
fn accumulate_top(f: &mut FlagScope<'_, '_>, sub: bool, (i, j): (u8, u8)) {
    x86!(f; shl Rq(j), 32);
    if sub {
        x86!(f ; sub Rq(j), Rq(i) ; mov Rq(i), Rq(j));
    } else {
        x86!(f; add Rq(i), Rq(j));
    }
}

/// SMMUL, SMMULR.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smmul(MostSignificant);

/// SMMUL, SMMULR [DDI0553 rB.z §C2.4.197 p.872]
#[instruction(isa = Armv8m)]
impl Smmul {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, false);
    }

    fn effects(&self) -> Effects {
        dsp(None)
    }

    fn cost(&self) -> CostClass {
        CostClass::Multiply
    }

    #[encoding(0b111110110101, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b000, R: Flag[1], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Rd: Dst<4>, R: Flag, Rm: Src<4>) -> Decoded<Self> {
        MostSignificant::new(Rd, (Rn, Rm), None, R).map(Self)
    }
}

/// SMMLA, SMMLAR.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smmla(MostSignificant);

/// SMMLA, SMMLAR [DDI0553 rB.z §C2.4.195 p.868]
#[instruction(isa = Armv8m)]
impl Smmla {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, false);
    }

    fn effects(&self) -> Effects {
        dsp(None)
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyAccumulate
    }

    /// Ra 15 is SMMUL, the more specific pattern; Rd 15, AUTG or BXAUT of the PACBTI extension, which is absent,
    /// is UNPREDICTABLE here as a destination.
    #[encoding(0b111110110101, Rn: Src<4>[4], Ra: Src<4>[4], Rd: Dst<4>[4], 0b000, R: Flag[1], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Ra: Src<4>, Rd: Dst<4>, R: Flag, Rm: Src<4>) -> Decoded<Self> {
        MostSignificant::new(Rd, (Rn, Rm), Some(Ra), R).map(Self)
    }
}

/// SMMLS, SMMLSR.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smmls(MostSignificant);

/// SMMLS, SMMLSR [DDI0553 rB.z §C2.4.196 p.870]
#[instruction(isa = Armv8m)]
impl Smmls {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, true);
    }

    fn effects(&self) -> Effects {
        dsp(None)
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyAccumulate
    }

    /// Ra 15 is UNPREDICTABLE (with R 0 it is PACG of the absent PACBTI extension).
    #[encoding(0b111110110110, Rn: Src<4>[4], Ra: Src<4>[4], Rd: Dst<4>[4], 0b000, R: Flag[1], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Ra: Src<4>, Rd: Dst<4>, R: Flag, Rm: Src<4>) -> Decoded<Self> {
        Ra.not_sp_or_pc()?;
        MostSignificant::new(Rd, (Rn, Rm), Some(Ra), R).map(Self)
    }
}

/// The registers of a long multiply of the DSP extension: any of 13 or 15 UNPREDICTABLE, `RdHi` = `RdLo` the case
/// [`Unpredictable::SameRdLoRdHi`] [DDI0553 rB.z §C2.4.190 p.858] [100230 r1p0-08 §C.11 p.127].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Long {
    lo: RegNotPc,
    hi: RegNotPc,
    n: RegNotPc,
    m: RegNotPc,
    case: Option<Unpredictable>,
}

impl Long {
    fn new(rd_lo: SrcDst<4>, rd_hi: SrcDst<4>, rn: Src<4>, rm: Src<4>) -> Decoded<Self> {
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

    /// `p` (64 bits) plus `RdHi:RdLo` into the two halves, using `h` and `t`, `RdHi` first.
    fn accumulate(self, x: &mut Emitter, [p, h, t]: [Rd; 3]) {
        x.read_into(self.hi.into(), h);
        x.read_into(self.lo.into(), t);
        let (i, j, k) = (p.id(), h.id(), t.id());
        x.clobbers_flags(|f| {
            x86!(f
                ; shl Rq(j), 32 ; or Rq(j), Rq(k)
                ; add Rq(i), Rq(j)
            );
        });
        x86!(x; rorx Rq(j), Rq(i), 32);
        x.write(self.hi, h);
        x.write(self.lo, p);
    }
}

/// SMLALBB, SMLALBT, SMLALTB, SMLALTT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smlalxy {
    long: Long,
    n_high: bool,
    m_high: bool,
}

/// SMLALBB, SMLALBT, SMLALTB, SMLALTT [DDI0553 rB.z §C2.4.190 p.858]
#[instruction(isa = Armv8m)]
impl Smlalxy {
    /// `SInt(R[n]<half>) * SInt(R[m]<half>)` sign-extended, plus `RdHi:RdLo`.
    fn emit(&self, x: &mut Emitter<'_>) {
        let regs @ [p, h, _] = [x.scratch(), x.scratch(), x.scratch()];
        x.read_into(self.long.n.into(), p);
        x.read_into(self.long.m.into(), h);
        let (i, j) = (p.id(), h.id());
        let (n_high, m_high) = (self.n_high, self.m_high);
        x.clobbers_flags(|f| {
            for (r, high) in [(i, n_high), (j, m_high)] {
                if high {
                    x86!(f; sar Rd(r), 16);
                } else {
                    x86!(f; movsx Rd(r), Rw(r));
                }
            }
            x86!(f ; imul Rd(i), Rd(j) ; movsxd Rq(i), Rd(i));
        });
        self.long.accumulate(x, regs);
    }

    fn effects(&self) -> Effects {
        dsp(self.long.case)
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyLong
    }

    #[encoding(0b111110111100, Rn: Src<4>[4], RdLo: SrcDst<4>[4], RdHi: SrcDst<4>[4], 0b10, N: Flag[1], M: Flag[1], Rm: Src<4>[4])]
    fn t1(
        Rn: Src<4>,
        RdLo: SrcDst<4>,
        RdHi: SrcDst<4>,
        N: Flag,
        M: Flag,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        Ok(Self {
            long: Long::new(RdLo, RdHi, Rn, Rm)?,
            n_high: N.is_set(),
            m_high: M.is_set(),
        })
    }
}

/// The arguments of SMLALD and SMLSLD.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DualLong {
    long: Long,
    swap: bool,
}

impl DualLong {
    fn new(
        rd_lo: SrcDst<4>,
        rd_hi: SrcDst<4>,
        (rn, rm): (Src<4>, Src<4>),
        swap: Flag,
    ) -> Decoded<Self> {
        Ok(Self {
            long: Long::new(rd_lo, rd_hi, rn, rm)?,
            swap: swap.is_set(),
        })
    }

    /// The dual products' sum or difference plus `RdHi:RdLo` [DDI0553 rB.z §C2.4.191 p.860].
    fn emit(self, x: &mut Emitter, sub: bool) {
        let regs = [x.scratch(), x.scratch(), x.scratch()];
        dual_products(x, (self.long.n, self.long.m), (sub, self.swap), regs);
        self.long.accumulate(x, regs);
    }
}

/// SMLALD, SMLALDX.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smlald(DualLong);

/// SMLALD, SMLALDX [DDI0553 rB.z §C2.4.191 p.860]
#[instruction(isa = Armv8m)]
impl Smlald {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, false);
    }

    fn effects(&self) -> Effects {
        dsp(self.0.long.case)
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyLong
    }

    #[encoding(0b111110111100, Rn: Src<4>[4], RdLo: SrcDst<4>[4], RdHi: SrcDst<4>[4], 0b110, M: Flag[1], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, RdLo: SrcDst<4>, RdHi: SrcDst<4>, M: Flag, Rm: Src<4>) -> Decoded<Self> {
        DualLong::new(RdLo, RdHi, (Rn, Rm), M).map(Self)
    }
}

/// SMLSLD, SMLSLDX.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smlsld(DualLong);

/// SMLSLD, SMLSLDX [DDI0553 rB.z §C2.4.194 p.866]
#[instruction(isa = Armv8m)]
impl Smlsld {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, true);
    }

    fn effects(&self) -> Effects {
        dsp(self.0.long.case)
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyLong
    }

    #[encoding(0b111110111101, Rn: Src<4>[4], RdLo: SrcDst<4>[4], RdHi: SrcDst<4>[4], 0b110, M: Flag[1], Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, RdLo: SrcDst<4>, RdHi: SrcDst<4>, M: Flag, Rm: Src<4>) -> Decoded<Self> {
        DualLong::new(RdLo, RdHi, (Rn, Rm), M).map(Self)
    }
}

/// UMAAL.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Umaal(Long);

/// UMAAL [DDI0553 rB.z §C2.4.267 p.979]
#[instruction(isa = Armv8m)]
impl Umaal {
    /// `UInt(R[n]) * UInt(R[m]) + UInt(R[dLo]) + UInt(R[dHi])`, which fits 64 bits.
    fn emit(&self, x: &mut Emitter<'_>) {
        let (p, h, t) = (x.scratch(), x.scratch(), x.scratch());
        let l = self.0;
        x.read_into(l.n.into(), p);
        x.read_into(l.m.into(), h);
        x.read_into(l.lo.into(), t);
        let (i, j, k) = (p.id(), h.id(), t.id());
        x.clobbers_flags(|f| x86!(f ; imul Rq(i), Rq(j) ; add Rq(i), Rq(k)));
        x.read_into(l.hi.into(), t);
        x.clobbers_flags(|f| x86!(f; add Rq(i), Rq(k)));
        x86!(x; rorx Rq(j), Rq(i), 32);
        x.free(t);
        x.write(l.hi, h);
        x.write(l.lo, p);
    }

    fn effects(&self) -> Effects {
        dsp(self.0.case)
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyLong
    }

    #[encoding(0b111110111110, Rn: Src<4>[4], RdLo: SrcDst<4>[4], RdHi: SrcDst<4>[4], 0b0110, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, RdLo: SrcDst<4>, RdHi: SrcDst<4>, Rm: Src<4>) -> Decoded<Self> {
        Long::new(RdLo, RdHi, Rn, Rm).map(Self)
    }
}
