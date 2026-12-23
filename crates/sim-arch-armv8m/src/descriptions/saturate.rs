//! The saturating instructions: SSAT and USAT of the Main Extension; SSAT16, USAT16, QADD, QSUB, QDADD, and QDSUB of
//! the DSP extension. Each sets the sticky Q where it saturates [DDI0553 rB.z §E2.1.383 p.2075, §E2.1.418 p.2085].
//! The comparisons run in the flag-clobbering scope.

#![expect(
    clippy::many_single_char_names,
    reason = "the registers are the pseudocode's d, n, m, a, b; the emitter is x"
)]

use sim::desc::{Decoded, RegNotPc, encoding, instruction, x86};

use crate::fields::{Dst, Flag, Imm, Register, ShouldBe, Src};
use crate::translate::{Effects, Emitter, FlagScope, FlagWord, Mark, Rd};
use crate::{Armv8m, CostClass};

/// The bounds a value saturates to: `-2^(N-1)` to `2^(N-1) - 1` for `SignedSat` of N bits, 0 to `2^N - 1` for
/// `UnsignedSat` [DDI0553 rB.z §E2.1.384 p.2075, §E2.1.419 p.2086].
#[derive(Clone, Copy, Debug)]
struct Bounds {
    min: i32,
    max: i32,
}

impl Bounds {
    /// The bounds of `bits` signed bits, 1 to 32, or unsigned ones, 0 to 31.
    fn new(signed: bool, bits: u32) -> Self {
        let (min, max) = if signed {
            (-(1_i64 << (bits - 1)), (1_i64 << (bits - 1)) - 1)
        } else {
            (0, (1_i64 << bits) - 1)
        };
        Self {
            min: i32::try_from(min).unwrap_or(i32::MIN),
            max: i32::try_from(max).unwrap_or(i32::MAX),
        }
    }
}

/// Saturates the signed value in `r` to `bounds`, setting Q where it does.
fn saturate(f: &mut FlagScope<'_, '_>, r: Rd, bounds: Bounds) {
    let (i, Bounds { min, max }) = (r.id(), bounds);
    x86!(f
        ; cmp Rd(i), max ; jg >high
        ; cmp Rd(i), min ; jge >kept
        ; mov Rd(i), min ; jmp >saturated
        ; high: ; mov Rd(i), max
        ; saturated:
    );
    FlagWord::Q.store_constant(f, 1);
    x86!(f; kept:);
}

/// The shift of SSAT and USAT: `LSL #n` (n 0 to 31) or `ASR #n` (n 1 to 31), as `DecodeImmShift(sh:'0', imm5)`
/// gives them [DDI0553 rB.z §E2.1.97 p.1959].
#[derive(Clone, Copy, Debug)]
enum Shift {
    Lsl(u32),
    Asr(u32),
}

/// The arguments of SSAT and USAT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sat {
    d: RegNotPc,
    n: RegNotPc,
    shift: Shift,
    bounds: Bounds,
}

impl Sat {
    /// `d` or `n` 13 or 15 is UNPREDICTABLE [DDI0553 rB.z §C2.4.209 p.887]; `sh` 1 with an amount of 0 is SSAT16 or
    /// USAT16, the more specific patterns.
    fn new(rd: Dst<4>, rn: Src<4>, (sh, imm5): (Flag, Imm<5>), bounds: Bounds) -> Decoded<Self> {
        let (d, n) = (rd.not_sp_or_pc()?, rn.not_sp_or_pc()?);
        let shift = if sh.is_set() {
            Shift::Asr(imm5.value())
        } else {
            Shift::Lsl(imm5.value())
        };
        Ok(Self {
            d,
            n,
            shift,
            bounds,
        })
    }

    fn emit(self, x: &mut Emitter) {
        let s = x.scratch();
        x.read_into(self.n.into(), s);
        let i = s.id();
        x.clobbers_flags(|f| {
            match self.shift {
                Shift::Lsl(0) => {}
                Shift::Lsl(n) => x86!(f; shl Rd(i), n.to_le_bytes()[0].cast_signed()),
                Shift::Asr(n) => x86!(f; sar Rd(i), n.to_le_bytes()[0].cast_signed()),
            }
            saturate(f, s, self.bounds);
        });
        x.write(self.d, s);
    }
}

/// SSAT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ssat(Sat);

/// SSAT [DDI0553 rB.z §C2.4.209 p.887]
#[instruction(isa = Armv8m)]
impl Ssat {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, z1: ShouldBe<0>[1], 0b1100, sh: Flag[1], 0b0, Rn: Src<4>[4], 0b0, imm5: Imm<5>[3], Rd: Dst<4>[4], imm5[2], z2: ShouldBe<0>[1], sat_imm: Imm<5>[5])]
    fn t1(
        z1: ShouldBe<0>,
        sh: Flag,
        Rn: Src<4>,
        imm5: Imm<5>,
        Rd: Dst<4>,
        z2: ShouldBe<0>,
        sat_imm: Imm<5>,
    ) -> Decoded<Self> {
        z1.fixed(1)?;
        z2.fixed(1)?;
        Sat::new(Rd, Rn, (sh, imm5), Bounds::new(true, sat_imm.value() + 1)).map(Self)
    }
}

/// USAT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Usat(Sat);

/// USAT [DDI0553 rB.z §C2.4.284 p.999]
#[instruction(isa = Armv8m)]
impl Usat {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        Effects::default()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, z1: ShouldBe<0>[1], 0b1110, sh: Flag[1], 0b0, Rn: Src<4>[4], 0b0, imm5: Imm<5>[3], Rd: Dst<4>[4], imm5[2], z2: ShouldBe<0>[1], sat_imm: Imm<5>[5])]
    fn t1(
        z1: ShouldBe<0>,
        sh: Flag,
        Rn: Src<4>,
        imm5: Imm<5>,
        Rd: Dst<4>,
        z2: ShouldBe<0>,
        sat_imm: Imm<5>,
    ) -> Decoded<Self> {
        z1.fixed(1)?;
        z2.fixed(1)?;
        Sat::new(Rd, Rn, (sh, imm5), Bounds::new(false, sat_imm.value())).map(Self)
    }
}

/// The effects of the instructions of the DSP extension here.
fn dsp() -> Effects {
    Effects {
        mark: Some(Mark::Dsp),
        ..Effects::default()
    }
}

/// The arguments of SSAT16 and USAT16.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sat16 {
    d: RegNotPc,
    n: RegNotPc,
    bounds: Bounds,
}

impl Sat16 {
    /// `d` or `n` 13 or 15 is UNPREDICTABLE [DDI0553 rB.z §C2.4.210 p.888].
    fn new(rd: Dst<4>, rn: Src<4>, bounds: Bounds) -> Decoded<Self> {
        let (d, n) = (rd.not_sp_or_pc()?, rn.not_sp_or_pc()?);
        Ok(Self { d, n, bounds })
    }

    /// Each signed halfword saturated: the low one sign-extended, the high one shifted down arithmetically.
    fn emit(self, x: &mut Emitter) {
        let (high, low) = (x.scratch(), x.scratch());
        x.read_into(self.n.into(), high);
        let (h, l) = (high.id(), low.id());
        x86!(x; movsx Rd(l), Rw(h));
        x.clobbers_flags(|f| {
            saturate(f, low, self.bounds);
            x86!(f; sar Rd(h), 16);
            saturate(f, high, self.bounds);
            x86!(f
                ; shl Rd(h), 16
                ; movzx Rd(l), Rw(l)
                ; or Rd(h), Rd(l)
            );
        });
        x.free(low);
        x.write(self.d, high);
    }
}

/// SSAT16.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ssat16(Sat16);

/// SSAT16 [DDI0553 rB.z §C2.4.210 p.888]
#[instruction(isa = Armv8m)]
impl Ssat16 {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        dsp()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, z1: ShouldBe<0>[1], 0b110010, Rn: Src<4>[4], 0b0000, Rd: Dst<4>[4], 0b00, z2: ShouldBe<0b00>[2], sat_imm: Imm<4>[4])]
    fn t1(
        z1: ShouldBe<0>,
        Rn: Src<4>,
        Rd: Dst<4>,
        z2: ShouldBe<0b00>,
        sat_imm: Imm<4>,
    ) -> Decoded<Self> {
        z1.fixed(1)?;
        // Bit 5 of the second halfword; bit 4 the board ignores.
        z2.fixed(0b10)?;
        Sat16::new(Rd, Rn, Bounds::new(true, sat_imm.value() + 1)).map(Self)
    }
}

/// USAT16.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Usat16(Sat16);

/// USAT16 [DDI0553 rB.z §C2.4.285 p.1000]
#[instruction(isa = Armv8m)]
impl Usat16 {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        dsp()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, z1: ShouldBe<0>[1], 0b111010, Rn: Src<4>[4], 0b0000, Rd: Dst<4>[4], 0b00, z2: ShouldBe<0b00>[2], sat_imm: Imm<4>[4])]
    fn t1(
        z1: ShouldBe<0>,
        Rn: Src<4>,
        Rd: Dst<4>,
        z2: ShouldBe<0b00>,
        sat_imm: Imm<4>,
    ) -> Decoded<Self> {
        z1.fixed(1)?;
        // Bit 5 of the second halfword; bit 4 the board ignores.
        z2.fixed(0b10)?;
        Sat16::new(Rd, Rn, Bounds::new(false, sat_imm.value())).map(Self)
    }
}

/// The arguments of QADD, QSUB, QDADD, and QDSUB: `R[d] = SignedSat(R[m] ± R[n])`, `R[n]` doubled with saturation
/// first for QDADD and QDSUB.
#[derive(Clone, Copy, Debug)]
pub(crate) struct QArith {
    d: RegNotPc,
    n: RegNotPc,
    m: RegNotPc,
}

impl QArith {
    /// `d`, `n`, or `m` 13 or 15 is UNPREDICTABLE [DDI0553 rB.z §C2.4.149 p.801].
    fn new(rd: Dst<4>, rn: Src<4>, rm: Src<4>) -> Decoded<Self> {
        let (d, n, m) = (rd.not_sp_or_pc()?, rn.not_sp_or_pc()?, rm.not_sp_or_pc()?);
        Ok(Self { d, n, m })
    }

    /// An `add` or `sub` with a jump past the saturation where it doesn't overflow: the wrapped result's sign is the
    /// opposite of the exact one's, so `(wrapped >> 31) XOR 0x8000_0000` is the bound.
    fn emit(self, x: &mut Emitter, sub: bool, double: bool) {
        let (a, b) = (x.scratch(), x.scratch());
        x.read_into(self.n.into(), a);
        x.read_into(self.m.into(), b);
        let (i, j) = (a.id(), b.id());
        x.clobbers_flags(|f| {
            if double {
                x86!(f
                    ; add Rd(i), Rd(i) ; jno >doubled
                    ; sar Rd(i), 31 ; xor Rd(i), i32::MIN
                );
                FlagWord::Q.store_constant(f, 1);
                x86!(f; doubled:);
            }
            if sub {
                x86!(f; sub Rd(j), Rd(i));
            } else {
                x86!(f; add Rd(j), Rd(i));
            }
            x86!(f
                ; jno >exact
                ; sar Rd(j), 31 ; xor Rd(j), i32::MIN
            );
            FlagWord::Q.store_constant(f, 1);
            x86!(f; exact:);
        });
        x.free(a);
        x.write(self.d, b);
    }
}

/// The saturating adds and subtracts of a word: each struct, its title, its section, its `op1`, and its form.
macro_rules! q_arith {
    ($($ty:ident, $doc:tt, $op:tt, $sub:tt, $double:tt;)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty(QArith);

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                fn emit(&self, x: &mut Emitter<'_>) {
                    self.0.emit(x, $sub, $double);
                }

                fn effects(&self) -> Effects {
                    dsp()
                }

                fn cost(&self) -> CostClass {
                    CostClass::Alu
                }

                #[encoding(0b111110101000, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b10, $op, Rm: Src<4>[4])]
                fn t1(Rn: Src<4>, Rd: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
                    QArith::new(Rd, Rn, Rm).map(Self)
                }
            }
        )*
    };
}

q_arith! {
    Qadd, "QADD [DDI0553 rB.z §C2.4.149 p.801]", 0b00, false, false;
    Qdadd, "QDADD [DDI0553 rB.z §C2.4.153 p.805]", 0b01, false, true;
    Qsub, "QSUB [DDI0553 rB.z §C2.4.156 p.808]", 0b10, true, false;
    Qdsub, "QDSUB [DDI0553 rB.z §C2.4.154 p.806]", 0b11, true, true;
}
