//! Bits and extends: CLZ, RBIT, REV, REV16, REVSH, UBFX, SBFX, BFI, BFC, UXTB, UXTH, SXTB, SXTH. The bit fields
//! come from BMI2's `pext` and `pdep`, the extends from `movzx` and `movsx` of a scratch register, the rotations
//! from `rorx`: none changes the host flags but CLZ's `lzcnt` and RBIT's swaps, in the flag-clobbering scope.

#![expect(
    clippy::many_single_char_names,
    reason = "the registers are the pseudocode's d, n, m, a, t; the emitter is x"
)]

use sim::desc::{Decode, Decoded, RegNotPc, encoding, instruction, x86};

use super::helpers::{low, not_pc, not_sp_or_pc};
use crate::translate::{Effects, Emitter, Mark, Rd};
use crate::{Armv8m, CostClass};

/// `d IN {13,15} || m IN {13,15}`, and `Rm != Rm2` of the 32-bit encodings that name Rm twice: UNPREDICTABLE
/// [DDI0553 rB.z §C2.4.37 p.595].
fn registers(rd: u32, rm: u32, rm2: u32) -> Decoded<(RegNotPc, RegNotPc)> {
    if rm != rm2 {
        return Err(Decode::Unpredictable);
    }
    let [d, m] = not_sp_or_pc([rd, rm])?;
    Ok((d, m))
}

/// The arguments of an operation of one register: `R[d] = f(R[m])`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Unary {
    d: RegNotPc,
    m: RegNotPc,
}

impl Unary {
    /// The 16-bit encodings, of low registers.
    fn short(rm: u32, rd: u32) -> Self {
        Self {
            d: low(rd),
            m: low(rm),
        }
    }

    /// The 32-bit encodings.
    fn wide(rm: u32, rd: u32, rm2: u32) -> Decoded<Self> {
        let (d, m) = registers(rd, rm, rm2)?;
        Ok(Self { d, m })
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
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b111110101011, Rm[4], 0b1111, Rd[4], 0b1000, Rm2[4])]
    fn t1(Rm: u32, Rd: u32, Rm2: u32) -> Decoded<Self> {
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
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b111110101001, Rm[4], 0b1111, Rd[4], 0b1010, Rm2[4])]
    fn t1(Rm: u32, Rd: u32, Rm2: u32) -> Decoded<Self> {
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
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b1011101000, Rm[3], Rd[3])]
    fn t1(Rm: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self(Unary::short(Rm, Rd)))
    }

    #[encoding(0b111110101001, Rm[4], 0b1111, Rd[4], 0b1000, Rm2[4])]
    fn t2(Rm: u32, Rd: u32, Rm2: u32) -> Decoded<Self> {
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
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b1011101001, Rm[3], Rd[3])]
    fn t1(Rm: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self(Unary::short(Rm, Rd)))
    }

    #[encoding(0b111110101001, Rm[4], 0b1111, Rd[4], 0b1001, Rm2[4])]
    fn t2(Rm: u32, Rd: u32, Rm2: u32) -> Decoded<Self> {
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
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b1011101011, Rm[3], Rd[3])]
    fn t1(Rm: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self(Unary::short(Rm, Rd)))
    }

    #[encoding(0b111110101001, Rm[4], 0b1111, Rd[4], 0b1011, Rm2[4])]
    fn t2(Rm: u32, Rd: u32, Rm2: u32) -> Decoded<Self> {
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
}

impl Extract {
    /// The field `lsb` (`imm3:imm2`) of `widthm1 + 1` bits; past bit 31, or `d` or `n` 13 or 15, UNPREDICTABLE
    /// [DDI0553 rB.z §C2.4.258 p.969].
    fn new(rd: u32, rn: u32, (imm3, imm2, widthm1): (u32, u32, u32)) -> Decoded<Self> {
        let lsb = imm3 << 2 | imm2;
        if lsb + widthm1 > 31 {
            return Err(Decode::Unpredictable);
        }
        let [d, n] = not_sp_or_pc([rd, rn])?;
        Ok(Self {
            d,
            n,
            lsb,
            width: widthm1 + 1,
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
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, z1[1], 0b11, 0b1100, Rn[4], 0b0, imm3[3], Rd[4], imm2[2], z2[1], widthm1[5])]
    fn t1(z1: u32, Rn: u32, imm3: u32, Rd: u32, imm2: u32, z2: u32, widthm1: u32) -> Decoded<Self> {
        let _ = (z1, z2);
        Extract::new(Rd, Rn, (imm3, imm2, widthm1)).map(Self)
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
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, z1[1], 0b11, 0b0100, Rn[4], 0b0, imm3[3], Rd[4], imm2[2], z2[1], widthm1[5])]
    fn t1(z1: u32, Rn: u32, imm3: u32, Rd: u32, imm2: u32, z2: u32, widthm1: u32) -> Decoded<Self> {
        let _ = (z1, z2);
        Extract::new(Rd, Rn, (imm3, imm2, widthm1)).map(Self)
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
    /// The field `imm3:imm2` to `msb`; `msb` below `lsb`, `d` 13 or 15, or `n` 13, UNPREDICTABLE
    /// [DDI0553 rB.z §C2.4.22 p.573].
    fn new(rd: u32, rn: Option<u32>, (imm3, imm2, msb): (u32, u32, u32)) -> Decoded<Self> {
        let lsb = imm3 << 2 | imm2;
        if msb < lsb || rn == Some(13) {
            return Err(Decode::Unpredictable);
        }
        let [d] = not_sp_or_pc([rd])?;
        Ok(Self {
            d,
            n: rn.map(not_pc).transpose()?,
            lsb,
            msb,
        })
    }

    /// `R[d]<msb:lsb> = R[n]<width-1:0>`, or 0 without `n`: R[n]'s bits deposited by `pdep`, R[d]'s outside the
    /// field kept by `pext` and `pdep` of the complement, the two added.
    fn emit(self, x: &mut Emitter) {
        let mask = field(self.lsb, self.msb - self.lsb + 1);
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
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    /// Rn 15 is BFC, the more specific pattern.
    #[encoding(0b11110, z1[1], 0b11, 0b0110, Rn[4], 0b0, imm3[3], Rd[4], imm2[2], z2[1], msb[5])]
    fn t1(z1: u32, Rn: u32, imm3: u32, Rd: u32, imm2: u32, z2: u32, msb: u32) -> Decoded<Self> {
        let _ = (z1, z2);
        Insert::new(Rd, Some(Rn), (imm3, imm2, msb)).map(Self)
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
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, z1[1], 0b11, 0b0110, 0b1111, 0b0, imm3[3], Rd[4], imm2[2], z2[1], msb[5])]
    fn t1(z1: u32, imm3: u32, Rd: u32, imm2: u32, z2: u32, msb: u32) -> Decoded<Self> {
        let _ = (z1, z2);
        Insert::new(Rd, None, (imm3, imm2, msb)).map(Self)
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
    fn short(rm: u32, rd: u32) -> Self {
        Self {
            d: low(rd),
            n: None,
            m: low(rm),
            rotation: 0,
        }
    }

    /// The 32-bit encodings: `d IN {13,15}`, `n` 13, or `m IN {13,15}` UNPREDICTABLE [DDI0553 rB.z §C2.4.243
    /// p.948].
    fn wide(rd: u32, rn: Option<u32>, (rotate, rm): (u32, u32)) -> Decoded<Self> {
        if rn == Some(13) {
            return Err(Decode::Unpredictable);
        }
        let [d, m] = not_sp_or_pc([rd, rm])?;
        Ok(Self {
            d,
            n: rn.map(not_pc).transpose()?,
            m,
            rotation: rotate << 3,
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
    pub(crate) fn adding(rn: u32, rd: u32, (rotate, rm): (u32, u32)) -> Decoded<Self> {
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

    #[encoding(0b1011001011, Rm[3], Rd[3])]
    fn t1(Rm: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self(Ext::short(Rm, Rd)))
    }

    #[encoding(0b11111010, 0b0101, 0b1111, 0b1111, Rd[4], 0b1, z[1], rotate[2], Rm[4])]
    fn t2(Rd: u32, z: u32, rotate: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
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

    #[encoding(0b1011001010, Rm[3], Rd[3])]
    fn t1(Rm: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self(Ext::short(Rm, Rd)))
    }

    #[encoding(0b11111010, 0b0001, 0b1111, 0b1111, Rd[4], 0b1, z[1], rotate[2], Rm[4])]
    fn t2(Rd: u32, z: u32, rotate: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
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

    #[encoding(0b1011001001, Rm[3], Rd[3])]
    fn t1(Rm: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self(Ext::short(Rm, Rd)))
    }

    #[encoding(0b11111010, 0b0100, 0b1111, 0b1111, Rd[4], 0b1, z[1], rotate[2], Rm[4])]
    fn t2(Rd: u32, z: u32, rotate: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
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

    #[encoding(0b1011001000, Rm[3], Rd[3])]
    fn t1(Rm: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self(Ext::short(Rm, Rd)))
    }

    #[encoding(0b11111010, 0b0000, 0b1111, 0b1111, Rd[4], 0b1, z[1], rotate[2], Rm[4])]
    fn t2(Rd: u32, z: u32, rotate: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
        Ext::wide(Rd, None, (rotate, Rm)).map(Self)
    }
}
