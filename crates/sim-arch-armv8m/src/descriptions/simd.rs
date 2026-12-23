//! The SIMD instructions of the DSP extension: the parallel adds and subtracts (the prefixes S, Q, SH, U, UQ, UH,
//! each with ADD8, ADD16, SUB8, SUB16, ASX, SAX), SEL, USAD8, and USADA8. The lanes are computed in the low dword of
//! SSE2 registers, whose integer instructions change no host flag; they run in the flag-clobbering scope, since
//! `x86!` knows only the general-purpose flag-keeping mnemonics. The xmm registers are caller-saved (System V), and
//! none holds a value across an access or an instruction.
//!
//! The halving forms take the average of the operands' lanes, `pavg` rounding up, corrected: `(a + b) >> 1` is
//! `pavg(a, b) - ((a ^ b) & 1)`, `(a - b) >> 1` is `pavg(a, NOT b) ^ top` (the lane's top bit), and the signed forms
//! bias both operands by `top` first.

#![expect(
    clippy::many_single_char_names,
    reason = "the registers are the pseudocode's d, n, m, a; the emitter is x"
)]

use sim::desc::{Decode, Decoded, RegNotPc, encoding, instruction, x86};

use crate::facts::{Facts, State};
use crate::fields::{Dst, Register, Src};
use crate::translate::{Effects, Emitter, FlagScope, FlagWord, Mark};
use crate::{Armv8m, CostClass};

/// The lanes of a parallel instruction and what it does in them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// Four byte lanes, `R[n] + R[m]` or `R[n] - R[m]` in each.
    Bytes { sub: bool },
    /// Two halfword lanes, `R[n] + R[m]` or `R[n] - R[m]` in each.
    Halves { sub: bool },
    /// The high halfwords' `R[n] + R[m]` with `R[m]`'s halves exchanged, the low ones' difference (ASX); or the
    /// high ones' difference and the low ones' sum (SAX).
    Exchanged { high_sub: bool },
}

/// How a parallel instruction treats a lane's exact result: its low bits with GE set from it (S, U), saturated (Q,
/// UQ), or halved (SH, UH); signed or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Modular,
    Saturating,
    Halving,
}

/// A parallel instruction's form.
#[derive(Clone, Copy, Debug)]
struct Form {
    shape: Shape,
    kind: Kind,
    signed: bool,
}

/// xmm0 holds `R[n]`, xmm1 `R[m]`; the lane operations write their result and GE mask into the registers they are
/// given, using xmm6 to xmm8 for themselves; xmm15 holds the lane's top bits, xmm14 its ones, xmm13 all ones.
const N: u8 = 0;
const M: u8 = 1;
const TOP: u8 = 15;
const ONE: u8 = 14;
const ONES: u8 = 13;

/// The `pshuflw` order that exchanges the halfwords of each word: 1, 0, 3, 2 (0xB1).
const EXCHANGE: i8 = 0xB1_u8.cast_signed();

/// The arguments of a parallel add or subtract.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parallel {
    d: RegNotPc,
    n: RegNotPc,
    m: RegNotPc,
}

impl Parallel {
    /// `d`, `n`, or `m` 13 or 15 is UNPREDICTABLE [DDI0553 rB.z §C2.4.172 p.833].
    fn new(rd: Dst<4>, rn: Src<4>, rm: Src<4>) -> Decoded<Self> {
        let (d, n, m) = (rd.not_sp_or_pc()?, rn.not_sp_or_pc()?, rm.not_sp_or_pc()?);
        Ok(Self { d, n, m })
    }

    fn effects() -> Effects {
        Effects {
            mark: Some(Mark::Dsp),
            ..Effects::default()
        }
    }

    /// The lanes of `form`: the result into `R[d]`, GE for the modular forms.
    fn emit(self, x: &mut Emitter, form: Form) {
        operands(x, self.n, self.m);
        let t = x.target(self.d);
        let c = x.scratch();
        let (r, k) = (t.id(), c.id());
        let bytes = matches!(form.shape, Shape::Bytes { .. });
        let (top, one) = if bytes {
            (0x8080_8080_u32, 0x0101_0101_u32)
        } else {
            (0x8000_8000, 0x0001_0001)
        };
        x.clobbers_flags(|f| {
            x86!(f
                ; mov Rd(k), top.cast_signed() ; movd Rx(TOP), Rd(k)
                ; mov Rd(k), one.cast_signed() ; movd Rx(ONE), Rd(k)
                ; pcmpeqb Rx(ONES), Rx(ONES)
            );
            match form.shape {
                Shape::Bytes { sub } | Shape::Halves { sub } => {
                    lane(f, form, (bytes, sub), (2, 3));
                }
                Shape::Exchanged { high_sub } => {
                    x86!(f; pshuflw Rx(M), Rx(M), EXCHANGE);
                    lane(f, form, (false, high_sub), (2, 3));
                    lane(f, form, (false, !high_sub), (4, 5));
                    high_and_low(f, 2, 4);
                    high_and_low(f, 3, 5);
                }
            }
            x86!(f; movd Rd(r), Rx(2));
            if form.kind == Kind::Modular {
                x86!(f ; pmovmskb Rd(k), Rx(3) ; and Rd(k), 0xF);
            }
        });
        if form.kind == Kind::Modular {
            FlagWord::GE.store_low(x, c);
        }
        x.free(c);
        x.write(self.d, t);
    }
}

/// `R[n]` into xmm0 and `R[m]` into xmm1.
fn operands(x: &mut Emitter, n: RegNotPc, m: RegNotPc) {
    let a = x.reg(n.into());
    let b = x.reg(m.into());
    let (ra, rb) = (a.id(), b.id());
    x.clobbers_flags(|f| {
        x86!(f ; movd Rx(N), Rd(ra) ; movd Rx(M), Rd(rb));
    });
    x.free(a);
    x.free(b);
}

/// xmm `out` with its high halfwords from `out`, its low ones from `low`.
fn high_and_low(f: &mut FlagScope<'_, '_>, out: u8, low: u8) {
    x86!(f
        ; psrld Rx(out), 16 ; pslld Rx(out), 16
        ; pslld Rx(low), 16 ; psrld Rx(low), 16
        ; por Rx(out), Rx(low)
    );
}

/// `form`'s lanes of xmm0 and xmm1, of bytes or halfwords (`bytes`), their sums or differences (`sub`): the result
/// into xmm `out.0`, the lanes whose GE is set as all ones into xmm `out.1` (modular forms only).
fn lane(f: &mut FlagScope<'_, '_>, form: Form, (bytes, sub): (bool, bool), (out, ge): (u8, u8)) {
    match (form.kind, form.signed) {
        (Kind::Modular, signed) => {
            wrapping(f, (bytes, sub), out, (N, M));
            x86!(f; movdqa Rx(ge), Rx(N));
            if signed {
                // GE where the exact lane result is at least 0: the sign of the saturated one.
                saturating(f, (bytes, sub, true), ge);
                x86!(f ; pxor Rx(6), Rx(6));
                compare(f, bytes, true, 6, ge);
                x86!(f ; movdqa Rx(ge), Rx(6) ; pxor Rx(ge), Rx(ONES));
            } else {
                // GE where an add carries out of the lane (saturated and wrapped results differ) or a subtract
                // doesn't borrow (they are equal).
                saturating(f, (bytes, sub, false), ge);
                compare(f, bytes, false, ge, out);
                if !sub {
                    x86!(f; pxor Rx(ge), Rx(ONES));
                }
            }
        }
        (Kind::Saturating, signed) => {
            x86!(f; movdqa Rx(out), Rx(N));
            saturating(f, (bytes, sub, signed), out);
        }
        (Kind::Halving, signed) => halving(f, (bytes, sub, signed), out),
    }
}

/// xmm `out` = xmm `a` + or - xmm `b`, wrapping in each lane.
fn wrapping(f: &mut FlagScope<'_, '_>, (bytes, sub): (bool, bool), out: u8, (a, b): (u8, u8)) {
    x86!(f; movdqa Rx(out), Rx(a));
    match (bytes, sub) {
        (true, false) => x86!(f; paddb Rx(out), Rx(b)),
        (true, true) => x86!(f; psubb Rx(out), Rx(b)),
        (false, false) => x86!(f; paddw Rx(out), Rx(b)),
        (false, true) => x86!(f; psubw Rx(out), Rx(b)),
    }
}

/// xmm `out` + or - xmm1, saturating in each lane, signed or not.
fn saturating(f: &mut FlagScope<'_, '_>, (bytes, sub, signed): (bool, bool, bool), out: u8) {
    match (bytes, sub, signed) {
        (true, false, true) => x86!(f; paddsb Rx(out), Rx(M)),
        (true, true, true) => x86!(f; psubsb Rx(out), Rx(M)),
        (true, false, false) => x86!(f; paddusb Rx(out), Rx(M)),
        (true, true, false) => x86!(f; psubusb Rx(out), Rx(M)),
        (false, false, true) => x86!(f; paddsw Rx(out), Rx(M)),
        (false, true, true) => x86!(f; psubsw Rx(out), Rx(M)),
        (false, false, false) => x86!(f; paddusw Rx(out), Rx(M)),
        (false, true, false) => x86!(f; psubusw Rx(out), Rx(M)),
    }
}

/// xmm `out` = all ones in each lane where xmm `out` is greater than xmm `b` (signed, `greater`) or equal to it.
fn compare(f: &mut FlagScope<'_, '_>, bytes: bool, greater: bool, out: u8, b: u8) {
    match (bytes, greater) {
        (true, true) => x86!(f; pcmpgtb Rx(out), Rx(b)),
        (true, false) => x86!(f; pcmpeqb Rx(out), Rx(b)),
        (false, true) => x86!(f; pcmpgtw Rx(out), Rx(b)),
        (false, false) => x86!(f; pcmpeqw Rx(out), Rx(b)),
    }
}

/// The lane average, `pavgb` or `pavgw` of xmm `out` and xmm `b`, rounding up.
fn average(f: &mut FlagScope<'_, '_>, bytes: bool, out: u8, b: u8) {
    if bytes {
        x86!(f; pavgb Rx(out), Rx(b));
    } else {
        x86!(f; pavgw Rx(out), Rx(b));
    }
}

/// xmm `out` = the halved sum or difference of xmm0's and xmm1's lanes, signed or not.
fn halving(f: &mut FlagScope<'_, '_>, (bytes, sub, signed): (bool, bool, bool), out: u8) {
    x86!(f ; movdqa Rx(out), Rx(N) ; movdqa Rx(7), Rx(M));
    if signed {
        x86!(f ; pxor Rx(out), Rx(TOP) ; pxor Rx(7), Rx(TOP));
    }
    if sub {
        x86!(f; pxor Rx(7), Rx(ONES));
        average(f, bytes, out, 7);
    } else {
        average(f, bytes, out, 7);
        x86!(f ; movdqa Rx(8), Rx(N) ; pxor Rx(8), Rx(M) ; pand Rx(8), Rx(ONE));
        wrapping(f, (bytes, true), 6, (out, 8));
        x86!(f; movdqa Rx(out), Rx(6));
    }
    if sub || signed {
        x86!(f; pxor Rx(out), Rx(TOP));
    }
}

/// The parallel instructions: each its struct, its title, its section, and its form.
macro_rules! parallel {
    ($($ty:ident, $doc:tt, $op:tt, $u:tt, $h:tt, $s:tt, $shape:expr, $kind:ident, $signed:tt;)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty(Parallel);

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                fn emit(&self, x: &mut Emitter<'_>) {
                    let form = Form { shape: $shape, kind: Kind::$kind, signed: $signed };
                    self.0.emit(x, form);
                }

                fn effects(&self) -> Effects {
                    Parallel::effects()
                }

                fn cost(&self) -> CostClass {
                    CostClass::Alu
                }

                #[encoding(0b111110101, $op, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b0, $u, $h, $s, Rm: Src<4>[4])]
                fn t1(Rn: Src<4>, Rd: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
                    Parallel::new(Rd, Rn, Rm).map(Self)
                }
            }
        )*
    };
}

const ADD8: Shape = Shape::Bytes { sub: false };
const SUB8: Shape = Shape::Bytes { sub: true };
const ADD16: Shape = Shape::Halves { sub: false };
const SUB16: Shape = Shape::Halves { sub: true };
const ASX: Shape = Shape::Exchanged { high_sub: false };
const SAX: Shape = Shape::Exchanged { high_sub: true };

parallel! {
    Sadd8, "SADD8 [DDI0553 rB.z §C2.4.172 p.833]", 0b000, 0b0, 0b0, 0b0, ADD8, Modular, true;
    Sadd16, "SADD16 [DDI0553 rB.z §C2.4.171 p.832]", 0b001, 0b0, 0b0, 0b0, ADD16, Modular, true;
    Ssub8, "SSUB8 [DDI0553 rB.z §C2.4.214 p.892]", 0b100, 0b0, 0b0, 0b0, SUB8, Modular, true;
    Ssub16, "SSUB16 [DDI0553 rB.z §C2.4.213 p.891]", 0b101, 0b0, 0b0, 0b0, SUB16, Modular, true;
    Sasx, "SASX [DDI0553 rB.z §C2.4.173 p.834]", 0b010, 0b0, 0b0, 0b0, ASX, Modular, true;
    Ssax, "SSAX [DDI0553 rB.z §C2.4.211 p.889]", 0b110, 0b0, 0b0, 0b0, SAX, Modular, true;
    Qadd8, "QADD8 [DDI0553 rB.z §C2.4.151 p.803]", 0b000, 0b0, 0b0, 0b1, ADD8, Saturating, true;
    Qadd16, "QADD16 [DDI0553 rB.z §C2.4.150 p.802]", 0b001, 0b0, 0b0, 0b1, ADD16, Saturating, true;
    Qsub8, "QSUB8 [DDI0553 rB.z §C2.4.158 p.810]", 0b100, 0b0, 0b0, 0b1, SUB8, Saturating, true;
    Qsub16, "QSUB16 [DDI0553 rB.z §C2.4.157 p.809]", 0b101, 0b0, 0b0, 0b1, SUB16, Saturating, true;
    Qasx, "QASX [DDI0553 rB.z §C2.4.152 p.804]", 0b010, 0b0, 0b0, 0b1, ASX, Saturating, true;
    Qsax, "QSAX [DDI0553 rB.z §C2.4.155 p.807]", 0b110, 0b0, 0b0, 0b1, SAX, Saturating, true;
    Shadd8, "SHADD8 [DDI0553 rB.z §C2.4.182 p.847]", 0b000, 0b0, 0b1, 0b0, ADD8, Halving, true;
    Shadd16, "SHADD16 [DDI0553 rB.z §C2.4.181 p.846]", 0b001, 0b0, 0b1, 0b0, ADD16, Halving, true;
    Shsub8, "SHSUB8 [DDI0553 rB.z §C2.4.186 p.851]", 0b100, 0b0, 0b1, 0b0, SUB8, Halving, true;
    Shsub16, "SHSUB16 [DDI0553 rB.z §C2.4.185 p.850]", 0b101, 0b0, 0b1, 0b0, SUB16, Halving, true;
    Shasx, "SHASX [DDI0553 rB.z §C2.4.183 p.848]", 0b010, 0b0, 0b1, 0b0, ASX, Halving, true;
    Shsax, "SHSAX [DDI0553 rB.z §C2.4.184 p.849]", 0b110, 0b0, 0b1, 0b0, SAX, Halving, true;
    Uadd8, "UADD8 [DDI0553 rB.z §C2.4.256 p.967]", 0b000, 0b1, 0b0, 0b0, ADD8, Modular, false;
    Uadd16, "UADD16 [DDI0553 rB.z §C2.4.255 p.966]", 0b001, 0b1, 0b0, 0b0, ADD16, Modular, false;
    Usub8, "USUB8 [DDI0553 rB.z §C2.4.288 p.1003]", 0b100, 0b1, 0b0, 0b0, SUB8, Modular, false;
    Usub16, "USUB16 [DDI0553 rB.z §C2.4.287 p.1002]", 0b101, 0b1, 0b0, 0b0, SUB16, Modular, false;
    Uasx, "UASX [DDI0553 rB.z §C2.4.257 p.968]", 0b010, 0b1, 0b0, 0b0, ASX, Modular, false;
    Usax, "USAX [DDI0553 rB.z §C2.4.286 p.1001]", 0b110, 0b1, 0b0, 0b0, SAX, Modular, false;
    Uqadd8, "UQADD8 [DDI0553 rB.z §C2.4.271 p.986]", 0b000, 0b1, 0b0, 0b1, ADD8, Saturating, false;
    Uqadd16, "UQADD16 [DDI0553 rB.z §C2.4.270 p.985]", 0b001, 0b1, 0b0, 0b1, ADD16, Saturating, false;
    Uqsub8, "UQSUB8 [DDI0553 rB.z §C2.4.279 p.994]", 0b100, 0b1, 0b0, 0b1, SUB8, Saturating, false;
    Uqsub16, "UQSUB16 [DDI0553 rB.z §C2.4.278 p.993]", 0b101, 0b1, 0b0, 0b1, SUB16, Saturating, false;
    Uqasx, "UQASX [DDI0553 rB.z §C2.4.272 p.987]", 0b010, 0b1, 0b0, 0b1, ASX, Saturating, false;
    Uqsax, "UQSAX [DDI0553 rB.z §C2.4.275 p.990]", 0b110, 0b1, 0b0, 0b1, SAX, Saturating, false;
    Uhadd8, "UHADD8 [DDI0553 rB.z §C2.4.262 p.974]", 0b000, 0b1, 0b1, 0b0, ADD8, Halving, false;
    Uhadd16, "UHADD16 [DDI0553 rB.z §C2.4.261 p.973]", 0b001, 0b1, 0b1, 0b0, ADD16, Halving, false;
    Uhsub8, "UHSUB8 [DDI0553 rB.z §C2.4.266 p.978]", 0b100, 0b1, 0b1, 0b0, SUB8, Halving, false;
    Uhsub16, "UHSUB16 [DDI0553 rB.z §C2.4.265 p.977]", 0b101, 0b1, 0b1, 0b0, SUB16, Halving, false;
    Uhasx, "UHASX [DDI0553 rB.z §C2.4.263 p.975]", 0b010, 0b1, 0b1, 0b0, ASX, Halving, false;
    Uhsax, "UHSAX [DDI0553 rB.z §C2.4.264 p.976]", 0b110, 0b1, 0b1, 0b0, SAX, Halving, false;
}

/// SEL.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sel(Parallel);

/// SEL [DDI0553 rB.z §C2.4.178 p.842]
#[instruction(isa = Armv8m)]
impl Sel {
    /// Byte i of `R[n]` where GE\[i\] is set, else of `R[m]`: the GE bits deposited into the bytes' low bits
    /// (`pdep`) times 0xFF is the mask, then `(n AND mask) OR (m AND NOT mask)`.
    fn emit(&self, x: &mut Emitter<'_>) {
        let p = self.0;
        let (mask, s) = (x.scratch(), x.scratch());
        let (k, r) = (mask.id(), s.id());
        FlagWord::GE.load(x, s);
        x86!(x
            ; mov Rd(k), 0x0101_0101
            ; pdep Rd(k), Rd(r), Rd(k)
        );
        x.read_into(p.m.into(), s);
        let n = x.reg(p.n.into());
        let t = n.id();
        x.clobbers_flags(|f| {
            x86!(f
                ; imul Rd(k), Rd(k), 0xFF
                ; andn Rd(r), Rd(k), Rd(r)
                ; and Rd(k), Rd(t)
                ; or Rd(r), Rd(k)
            );
        });
        x.free(n);
        x.free(mask);
        x.write(p.d, s);
    }

    fn effects(&self) -> Effects {
        Parallel::effects()
    }

    fn facts(&self) -> Facts {
        Facts::reading(State::GE)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b111110101010, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b1000, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Rd: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
        Parallel::new(Rd, Rn, Rm).map(Self)
    }
}

/// The arguments of USAD8 and USADA8.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Absolute {
    p: Parallel,
    a: Option<RegNotPc>,
}

impl Absolute {
    /// `d`, `n`, `m` 13 or 15, or `a` 13, UNPREDICTABLE [DDI0553 rB.z §C2.4.283 p.998].
    fn new(rd: Dst<4>, (rn, rm): (Src<4>, Src<4>), ra: Option<Src<4>>) -> Decoded<Self> {
        if ra.is_some_and(|a| a.number() == 13) {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            p: Parallel::new(rd, rn, rm)?,
            a: ra.map(Register::not_pc).transpose()?,
        })
    }

    /// The sum of the bytes' absolute differences, `psadbw`, plus `R[a]`.
    fn emit(self, x: &mut Emitter) {
        operands(x, self.p.n, self.p.m);
        let s = x.scratch();
        let r = s.id();
        x.clobbers_flags(|f| x86!(f ; psadbw Rx(N), Rx(M) ; movd Rd(r), Rx(N)));
        if let Some(a) = self.a {
            let a = x.reg(a.into());
            x86!(x; lea Rd(r), [Rq(r) + Rq(a.id())]);
            x.free(a);
        }
        x.write(self.p.d, s);
    }
}

/// USAD8.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Usad8(Absolute);

/// USAD8 [DDI0553 rB.z §C2.4.282 p.997]
#[instruction(isa = Armv8m)]
impl Usad8 {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        Parallel::effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Multiply
    }

    #[encoding(0b111110110111, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b0000, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Rd: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
        Absolute::new(Rd, (Rn, Rm), None).map(Self)
    }
}

/// USADA8.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Usada8(Absolute);

/// USADA8 [DDI0553 rB.z §C2.4.283 p.998]
#[instruction(isa = Armv8m)]
impl Usada8 {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x);
    }

    fn effects(&self) -> Effects {
        Parallel::effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::MultiplyAccumulate
    }

    /// Ra 15 is USAD8, the more specific pattern.
    #[encoding(0b111110110111, Rn: Src<4>[4], Ra: Src<4>[4], Rd: Dst<4>[4], 0b0000, Rm: Src<4>[4])]
    fn t1(Rn: Src<4>, Ra: Src<4>, Rd: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
        Absolute::new(Rd, (Rn, Rm), Some(Ra)).map(Self)
    }
}
