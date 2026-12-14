//! Bits and extends: CLZ, RBIT, REV, REV16, REVSH, UBFX, SBFX, BFI, BFC, UXTB, UXTH, SXTB, SXTH. The bit fields
//! come from BMI2's `pext` and `pdep`, the extends from `movzx` and `movsx` of a scratch register, the rotations
//! from `rorx`: none changes the host flags but CLZ's `lzcnt` and RBIT's swaps, in the flag-clobbering scope.

#![expect(
    clippy::many_single_char_names,
    reason = "the registers are the pseudocode's d, n, m, a, t; the emitter is x"
)]

use sim::desc::{Decode, Decoded, RegNotPc, encoding, instruction, x86};

use crate::fields::{Dst, Imm, Register, Rotate, ShouldBe, Src, SrcDst};
use crate::translate::{Effects, Emitter, Mark, Rd};
use crate::{Armv8m, CostClass, Unpredictable};

/// The arguments of an operation of one register: `R[d] = f(R[m])`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Unary {
    d: RegNotPc,
    m: RegNotPc,
    /// The case of two `Rm` that differ, or a first of 13 or 15.
    case: Option<Unpredictable>,
}

impl Unary {
    /// The 16-bit encodings, of low registers.
    fn short(rm: Src<3>, rd: Dst<3>) -> Self {
        Self {
            d: rd.reg(),
            m: rm.reg(),
            case: None,
        }
    }

    /// The 32-bit encodings, which name `Rm` twice: `d IN {13,15} || m IN {13,15}` UNPREDICTABLE, and `Rm != Rm2`
    /// [DDI0553 rB.z §C2.4.37 p.595]. The Cortex-M33 reads the second halfword's `Rm` and raises UNDEFINSTR where it is
    /// 13 or 15 or `Rd` is; a first `Rm` that differs, 13 and 15 among them, is the case [`Unpredictable::SecondRm`]
    /// [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/clz.txt, rbit.txt, rev.txt; hw-oracle
    /// feature 4's verification].
    fn wide(rm: Src<4>, rd: Dst<4>, rm2: Src<4>) -> Decoded<Self> {
        let (d, m) = (rd.not_sp_or_pc()?, rm2.not_sp_or_pc()?);
        let case = (rm.number() != rm2.number()).then_some(Unpredictable::SecondRm);
        Ok(Self { d, m, case })
    }

    /// `R[d]` computed in a scratch register from a copy of `R[m]` by `f`, then written.
    fn emit(self, x: &mut Emitter, f: impl FnOnce(&mut Emitter, Rd)) {
        let m = x.reg(self.m.into());
        let t = x.owned(m);
        f(x, t);
        x.write(self.d, t);
    }
}

/// CLZ.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clz(Unary);

/// CLZ [DDI0553 rB.z §C2.4.37 p.595]
#[instruction(isa = Armv8m)]
impl Clz {
    /// `lzcnt` gives 32 for 0, as `CountLeadingZeroBits` does [DDI0553 rB.z §E2.1.64 p.1948].
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, |x, t| {
            let r = t.id();
            x.clobbers_flags(|f| x86!(f; lzcnt Rd(r), Rd(r)));
        });
    }

    fn effects(&self) -> Effects {
        Effects {
            case: self.0.case,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b111110101011, Rm: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1000, Rm2: Src<4>[4])]
    fn t1(Rm: Src<4>, Rd: Dst<4>, Rm2: Src<4>) -> Decoded<Self> {
        Unary::wide(Rm, Rd, Rm2).map(Self)
    }
}

/// RBIT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rbit(Unary);

/// RBIT [DDI0553 rB.z §C2.4.159 p.811]
#[instruction(isa = Armv8m)]
impl Rbit {
    /// The bytes reversed, then the nibbles, the bit pairs, and the bits of each byte swapped.
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, |x, t| {
            let s = x.scratch();
            let (r, h) = (t.id(), s.id());
            x86!(x; bswap Rd(r));
            x.clobbers_flags(|f| {
                for (k, mask) in [(4_i8, 0x0F0F_0F0F_u32), (2, 0x3333_3333), (1, 0x5555_5555)] {
                    let mask = mask.cast_signed();
                    x86!(f
                        ; mov Rd(h), Rd(r) ; shr Rd(h), k ; and Rd(h), mask
                        ; and Rd(r), mask ; shl Rd(r), k ; or Rd(r), Rd(h)
                    );
                }
            });
            x.free(s);
        });
    }

    fn effects(&self) -> Effects {
        Effects {
            case: self.0.case,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b111110101001, Rm: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1010, Rm2: Src<4>[4])]
    fn t1(Rm: Src<4>, Rd: Dst<4>, Rm2: Src<4>) -> Decoded<Self> {
        Unary::wide(Rm, Rd, Rm2).map(Self)
    }
}

/// REV.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rev(Unary);

/// REV [DDI0553 rB.z §C2.4.160 p.812]
#[instruction(isa = Armv8m)]
impl Rev {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, |x, t| x86!(x; bswap Rd(t.id())));
    }

    fn effects(&self) -> Effects {
        Effects {
            case: self.0.case,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b1011101000, Rm: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(Rm: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self(Unary::short(Rm, Rd)))
    }

    #[encoding(0b111110101001, Rm: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1000, Rm2: Src<4>[4])]
    fn t2(Rm: Src<4>, Rd: Dst<4>, Rm2: Src<4>) -> Decoded<Self> {
        Unary::wide(Rm, Rd, Rm2).map(Self)
    }
}

/// REV16.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rev16(Unary);

/// REV16 [DDI0553 rB.z §C2.4.161 p.814]
#[instruction(isa = Armv8m)]
impl Rev16 {
    /// The bytes reversed, then the halfwords swapped back.
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(
            x,
            |x, t| x86!(x ; bswap Rd(t.id()) ; rorx Rd(t.id()), Rd(t.id()), 16),
        );
    }

    fn effects(&self) -> Effects {
        Effects {
            case: self.0.case,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b1011101001, Rm: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(Rm: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self(Unary::short(Rm, Rd)))
    }

    #[encoding(0b111110101001, Rm: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1001, Rm2: Src<4>[4])]
    fn t2(Rm: Src<4>, Rd: Dst<4>, Rm2: Src<4>) -> Decoded<Self> {
        Unary::wide(Rm, Rd, Rm2).map(Self)
    }
}

/// REVSH.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Revsh(Unary);

/// REVSH [DDI0553 rB.z §C2.4.162 p.816]
#[instruction(isa = Armv8m)]
impl Revsh {
    /// The bytes reversed and the halfwords swapped back, the low halfword sign-extended.
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, |x, t| {
            let r = t.id();
            x86!(x ; bswap Rd(r) ; rorx Rd(r), Rd(r), 16 ; movsx Rd(r), Rw(r));
        });
    }

    fn effects(&self) -> Effects {
        Effects {
            case: self.0.case,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b1011101011, Rm: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(Rm: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self(Unary::short(Rm, Rd)))
    }

    #[encoding(0b111110101001, Rm: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1011, Rm2: Src<4>[4])]
    fn t2(Rm: Src<4>, Rd: Dst<4>, Rm2: Src<4>) -> Decoded<Self> {
        Unary::wide(Rm, Rd, Rm2).map(Self)
    }
}

/// The mask of the `width` bits from bit `lsb` on, `lsb + width` at most 32.
fn field(lsb: u32, width: u32) -> i32 {
    let ones = (1_u64 << width) - 1;
    u32::try_from(ones << lsb).unwrap_or(u32::MAX).cast_signed()
}

/// The arguments of a bit field extract.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Extract {
    d: RegNotPc,
    n: RegNotPc,
    lsb: u32,
    width: u32,
    /// The case of a field past bit 31.
    case: Option<Unpredictable>,
}

impl Extract {
    /// The field at `lsb` of `widthm1 + 1` bits; `d` or `n` 13 or 15 UNPREDICTABLE, past bit 31 the case
    /// [`Unpredictable::WideBitfield`] [DDI0553 rB.z §C2.4.258 p.969], whose field the Cortex-M33 cuts at bit 31
    /// [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/sbfx.txt, ubfx.txt; hw-oracle feature 4's
    /// verification].
    fn new(rd: Dst<4>, rn: Src<4>, (lsb, widthm1): (Imm<5>, Imm<5>)) -> Decoded<Self> {
        let (lsb, widthm1) = (lsb.value(), widthm1.value());
        let (d, n) = (rd.not_sp_or_pc()?, rn.not_sp_or_pc()?);
        let wide = lsb + widthm1 > 31;
        Ok(Self {
            d,
            n,
            lsb,
            width: widthm1.min(31 - lsb) + 1,
            case: wide.then_some(Unpredictable::WideBitfield),
        })
    }
}

/// UBFX.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ubfx(Extract);

/// UBFX [DDI0553 rB.z §C2.4.258 p.969]
#[instruction(isa = Armv8m)]
impl Ubfx {
    /// The field's bits gathered by `pext` of its mask.
    fn emit(&self, x: &mut Emitter<'_>) {
        let e = self.0;
        let n = x.reg(e.n.into());
        let t = x.scratch();
        x86!(x
            ; mov Rd(t.id()), field(e.lsb, e.width)
            ; pext Rd(t.id()), Rd(n.id()), Rd(t.id())
        );
        x.write(e.d, t);
    }

    fn effects(&self) -> Effects {
        Effects {
            case: self.0.case,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, z1: ShouldBe<0>[1], 0b11, 0b1100, Rn: Src<4>[4], 0b0, lsb: Imm<5>[3], Rd: Dst<4>[4], lsb[2], z2: ShouldBe<0>[1], widthm1: Imm<5>[5])]
    fn t1(
        z1: ShouldBe<0>,
        Rn: Src<4>,
        lsb: Imm<5>,
        Rd: Dst<4>,
        z2: ShouldBe<0>,
        widthm1: Imm<5>,
    ) -> Decoded<Self> {
        z1.fixed(1)?;
        z2.fixed(1)?;
        Extract::new(Rd, Rn, (lsb, widthm1)).map(Self)
    }
}

/// SBFX.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sbfx(Extract);

/// SBFX [DDI0553 rB.z §C2.4.176 p.839]
#[instruction(isa = Armv8m)]
impl Sbfx {
    /// The field shifted to the top, then arithmetically down to the bottom.
    fn emit(&self, x: &mut Emitter<'_>) {
        let e = self.0;
        let n = x.reg(e.n.into());
        let (t, c) = (x.scratch(), x.scratch());
        let (up, down) = (32 - e.lsb - e.width, 32 - e.width);
        x86!(x
            ; mov Rd(c.id()), up.cast_signed()
            ; shlx Rd(t.id()), Rd(n.id()), Rd(c.id())
            ; mov Rd(c.id()), down.cast_signed()
            ; sarx Rd(t.id()), Rd(t.id()), Rd(c.id())
        );
        x.write(e.d, t);
    }

    fn effects(&self) -> Effects {
        Effects {
            case: self.0.case,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, z1: ShouldBe<0>[1], 0b11, 0b0100, Rn: Src<4>[4], 0b0, lsb: Imm<5>[3], Rd: Dst<4>[4], lsb[2], z2: ShouldBe<0>[1], widthm1: Imm<5>[5])]
    fn t1(
        z1: ShouldBe<0>,
        Rn: Src<4>,
        lsb: Imm<5>,
        Rd: Dst<4>,
        z2: ShouldBe<0>,
        widthm1: Imm<5>,
    ) -> Decoded<Self> {
        z1.fixed(1)?;
        z2.fixed(1)?;
        Extract::new(Rd, Rn, (lsb, widthm1)).map(Self)
    }
}

/// The arguments of a bit field insert or clear: the field `lsb` to `msb` of `R[d]`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Insert {
    d: RegNotPc,
    n: Option<RegNotPc>,
    lsb: u32,
    msb: u32,
}

impl Insert {
    /// The field from `lsb` to `msb`; `d` 13 or 15, or `n` 13, UNPREDICTABLE, `msb` below `lsb` the case
    /// [`Unpredictable::ReversedBitfield`] [DDI0553 rB.z §C2.4.22 p.573].
    fn new(rd: SrcDst<4>, rn: Option<Src<4>>, (lsb, msb): (Imm<5>, Imm<5>)) -> Decoded<Self> {
        let (lsb, msb) = (lsb.value(), msb.value());
        if rn.is_some_and(|n| n.number() == 13) {
            return Err(Decode::Unpredictable);
        }
        let d = rd.not_sp_or_pc()?;
        Ok(Self {
            d,
            n: rn.map(Register::not_pc).transpose()?,
            lsb,
            msb,
        })
    }

    /// The case of `msb` below `lsb`.
    fn case(self) -> Option<Unpredictable> {
        (self.msb < self.lsb).then_some(Unpredictable::ReversedBitfield)
    }

    /// `R[d]<msb:lsb> = R[n]<width-1:0>`, or 0 without `n`: `R[n]`'s bits deposited by `pdep`, `R[d]`'s outside the
    /// field kept by `pext` and `pdep` of the complement, the two added; a reversed field, which the core's table
    /// resolves, an empty one.
    fn emit(self, x: &mut Emitter) {
        let mask = field(self.lsb, (self.msb + 1).saturating_sub(self.lsb));
        let m = x.scratch();
        x86!(x; mov Rd(m.id()), mask);
        let inserted = self.n.map(|n| {
            let n = x.reg(n.into());
            let p = x.owned(n);
            x86!(x; pdep Rd(p.id()), Rd(p.id()), Rd(m.id()));
            p
        });
        let d = x.reg_mut(self.d);
        x86!(x
            ; not Rd(m.id())
            ; pext Rd(d.id()), Rd(d.id()), Rd(m.id())
            ; pdep Rd(d.id()), Rd(d.id()), Rd(m.id())
        );
        if let Some(p) = inserted {
            x86!(x; lea Rd(d.id()), [Rq(d.id()) + Rq(p.id())]);
        }
        x.write(self.d, d);
    }
}

/// BFI.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bfi(Insert);

/// BFI [DDI0553 rB.z §C2.4.22 p.573]
#[instruction(isa = Armv8m)]
impl Bfi {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        Effects {
            case: self.0.case(),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// Rn 15 is BFC, the more specific pattern.
    #[encoding(0b11110, z1: ShouldBe<0>[1], 0b11, 0b0110, Rn: Src<4>[4], 0b0, lsb: Imm<5>[3], Rd: SrcDst<4>[4], lsb[2], z2: ShouldBe<0>[1], msb: Imm<5>[5])]
    fn t1(
        z1: ShouldBe<0>,
        Rn: Src<4>,
        lsb: Imm<5>,
        Rd: SrcDst<4>,
        z2: ShouldBe<0>,
        msb: Imm<5>,
    ) -> Decoded<Self> {
        z1.fixed(1)?;
        z2.fixed(1)?;
        Insert::new(Rd, Some(Rn), (lsb, msb)).map(Self)
    }
}

/// BFC.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bfc(Insert);

/// BFC [DDI0553 rB.z §C2.4.21 p.571]
#[instruction(isa = Armv8m)]
impl Bfc {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        Effects {
            case: self.0.case(),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, z1: ShouldBe<0>[1], 0b11, 0b0110, 0b1111, 0b0, lsb: Imm<5>[3], Rd: SrcDst<4>[4], lsb[2], z2: ShouldBe<0>[1], msb: Imm<5>[5])]
    fn t1(
        z1: ShouldBe<0>,
        lsb: Imm<5>,
        Rd: SrcDst<4>,
        z2: ShouldBe<0>,
        msb: Imm<5>,
    ) -> Decoded<Self> {
        z1.fixed(1)?;
        z2.fixed(1)?;
        Insert::new(Rd, None, (lsb, msb)).map(Self)
    }
}

/// What an extend takes from the rotated register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// The low byte, zero-extended.
    UnsignedByte,
    /// The low halfword, zero-extended.
    UnsignedHalf,
    /// The low byte, sign-extended.
    SignedByte,
    /// The low halfword, sign-extended.
    SignedHalf,
}

/// The arguments of an extend: `R[d] = R[n] + Extend(ROR(R[m], rotation)<..>)`, without `n` for the plain ones.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ext {
    d: RegNotPc,
    n: Option<RegNotPc>,
    m: RegNotPc,
    rotation: u32,
}

impl Ext {
    /// The 16-bit encodings, of low registers, unrotated.
    fn short(rm: Src<3>, rd: Dst<3>) -> Self {
        Self {
            d: rd.reg(),
            n: None,
            m: rm.reg(),
            rotation: 0,
        }
    }

    /// The 32-bit encodings: `d IN {13,15}`, `n` 13, or `m IN {13,15}` UNPREDICTABLE [DDI0553 rB.z §C2.4.243
    /// p.948].
    fn wide(rd: Dst<4>, rn: Option<Src<4>>, (rotate, rm): (Rotate, Src<4>)) -> Decoded<Self> {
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

    /// The rotated register extended in a scratch register, then added to `R[n]` if there is one.
    pub(crate) fn emit(self, x: &mut Emitter, from: Source) {
        let m = x.reg(self.m.into());
        let s = x.scratch();
        let r = s.id();
        if self.rotation == 0 {
            x86!(x; mov Rd(r), Rd(m.id()));
        } else {
            x86!(x; rorx Rd(r), Rd(m.id()), i8::try_from(self.rotation).unwrap_or_default());
        }
        x.free(m);
        match from {
            Source::UnsignedByte => x86!(x; movzx Rd(r), Rb(r)),
            Source::UnsignedHalf => x86!(x; movzx Rd(r), Rw(r)),
            Source::SignedByte => x86!(x; movsx Rd(r), Rb(r)),
            Source::SignedHalf => x86!(x; movsx Rd(r), Rw(r)),
        }
        if let Some(n) = self.n {
            let n = x.reg(n.into());
            x86!(x; lea Rd(r), [Rq(r) + Rq(n.id())]);
        }
        x.write(self.d, s);
    }

    /// The effects, of the DSP extension where it adds.
    pub(crate) fn effects(self) -> Effects {
        Effects {
            mark: self.n.map(|_| Mark::Dsp),
            ..Effects::default()
        }
    }

    /// The 32-bit encodings of the adding forms (UXTAB, UXTAH, SXTAB, SXTAH), of the DSP extension.
    pub(crate) fn adding(rn: Src<4>, rd: Dst<4>, (rotate, rm): (Rotate, Src<4>)) -> Decoded<Self> {
        Self::wide(rd, Some(rn), (rotate, rm))
    }
}

/// UXTB.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Uxtb(Ext);

/// UXTB [DDI0553 rB.z §C2.4.292 p.1008]
#[instruction(isa = Armv8m)]
impl Uxtb {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Source::UnsignedByte);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b1011001011, Rm: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(Rm: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self(Ext::short(Rm, Rd)))
    }

    #[encoding(0b11111010, 0b0101, 0b1111, 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t2(Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Ext::wide(Rd, None, (rotate, Rm)).map(Self)
    }
}

/// UXTH.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Uxth(Ext);

/// UXTH [DDI0553 rB.z §C2.4.294 p.1011]
#[instruction(isa = Armv8m)]
impl Uxth {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Source::UnsignedHalf);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b1011001010, Rm: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(Rm: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self(Ext::short(Rm, Rd)))
    }

    #[encoding(0b11111010, 0b0001, 0b1111, 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t2(Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Ext::wide(Rd, None, (rotate, Rm)).map(Self)
    }
}

/// SXTB.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sxtb(Ext);

/// SXTB [DDI0553 rB.z §C2.4.246 p.952]
#[instruction(isa = Armv8m)]
impl Sxtb {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Source::SignedByte);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b1011001001, Rm: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(Rm: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self(Ext::short(Rm, Rd)))
    }

    #[encoding(0b11111010, 0b0100, 0b1111, 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t2(Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Ext::wide(Rd, None, (rotate, Rm)).map(Self)
    }
}

/// SXTH.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sxth(Ext);

/// SXTH [DDI0553 rB.z §C2.4.248 p.955]
#[instruction(isa = Armv8m)]
impl Sxth {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Source::SignedHalf);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b1011001000, Rm: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(Rm: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self(Ext::short(Rm, Rd)))
    }

    #[encoding(0b11111010, 0b0000, 0b1111, 0b1111, Rd: Dst<4>[4], 0b1, z: ShouldBe<0>[1], rotate: Rotate[2], Rm: Src<4>[4])]
    fn t2(Rd: Dst<4>, z: ShouldBe<0>, rotate: Rotate, Rm: Src<4>) -> Decoded<Self> {
        z.fixed(1)?;
        Ext::wide(Rd, None, (rotate, Rm)).map(Self)
    }
}
