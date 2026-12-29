//! The FP instructions that only move bits, and the decode tables of `Fpv5Single`
//! (specs/planned/floating-point/fp-state.md, "How"): VLDR, VSTR, VLDM, and VSTM with VPOP and VPUSH; VMOV, VABS, and
//! VNEG; VSEL; VMRS and VMSR. The core's own list holds none of them, so a core without an FPU decodes their words as
//! NOCP.
//!
//! Every word of CP10 and CP11 makes the FP check before anything else, also one that doesn't execute, since the decode
//! checks the coprocessor before it tests for UNDEFINED and UNPREDICTABLE [DDI0553 rB.z §C2.4.362 p.1154-1155]: such a
//! word is an instance too, [`Refused`]. VLLDM and VLSTM alone are UNDEFINED without it ([`decode`]). The emitters
//! write their code behind the check, which the block code writes for the effect `fp_check`.
//!
//! A register is an S register by its number: `D[n]` is S`2n`, its low word, and S`2n + 1`, and a double register above
//! D15 doesn't exist (`VFPSmallRegisterBank` [§E2.1.424 p.2090]).

#![expect(
    clippy::many_single_char_names,
    reason = "the registers are the pseudocode's d, n, m, t; the emitter is x"
)]

use sim::desc::__private::{Group, HALFWORDS, Lowered, Plan, Tables, Wide, table16};
use sim::desc::{
    Decode, Decoded, Instruction, InstructionEntry, RegNotPc, encoding, instruction, x86,
};
use sim::memory::Width;

use super::helpers::SP;
use super::memory::{SEVERAL, signed};
use super::{described, entries};
use crate::fields::{Base, Dst, Flag, FpReg, Imm, Opaque, Register, ShouldBe, Src, WbBase};
use crate::it::Cond;
use crate::translate::{
    Base as Address, Effects, Emit, Emitter, Extend, FlagWord, Flags, Instance, Lowering, Mark,
    Offset, Rd, Writes, cond_reads,
};
use crate::{Armv8m, CostClass, Exception, Unpredictable};

/// The bits of FPSCR that VMSR writes: N, Z, C, V, AHP, DN, FZ, `RMode`, and the cumulative flags [DDI0553 rB.z
/// §C2.4.407 p.1254]; the others are RES0.
const FPSCR_BITS: i32 = 0xF7C0_009F_u32.cast_signed();

/// The effects of every FP instruction: the check.
fn checked() -> Effects {
    Effects {
        fp_check: true,
        ..Effects::default()
    }
}

// ---- loads and stores ----

/// The words of a load or a store from an address up, into or out of consecutive S registers.
#[derive(Clone, Copy, Debug)]
struct Words {
    /// The first S register.
    d: u32,
    /// How many words, at most 32.
    count: u8,
    /// Where the first word lies.
    from: Address,
}

impl Words {
    /// The address of word `k` in the first free scratch register.
    fn address(self, x: &mut Emitter, k: u32) -> Rd {
        match self.from {
            Address::Reg(n, offset) => {
                let base = x.reg(n.into());
                x.address(base, Offset::Imm(offset.wrapping_add_unsigned(4 * k)))
            }
            Address::Address(address) => {
                let a = x.scratch();
                let address = address.wrapping_add(4 * k).cast_signed();
                x86!(x; mov Rd(a.id()), address);
                a
            }
        }
    }

    /// Each word into its register before the next one's load: after a fault the registers loaded before it keep their
    /// new values [DDI0553 rB.z §B3.27.2 p.129, p.131].
    fn load(self, x: &mut Emitter) {
        for k in 0..u32::from(self.count) {
            let a = self.address(x, k);
            let value = x.load(Width::W32, Extend::Zero, SEVERAL, a);
            x.write_s(self.d + k, value);
            x.free(value);
        }
    }

    /// Each register into its word.
    fn store(self, x: &mut Emitter) {
        for k in 0..u32::from(self.count) {
            let (a, value) = (self.address(x, k), x.scratch());
            x.read_s(self.d + k, value);
            x.store(Width::W32, SEVERAL, a, value);
        }
    }
}

/// VLDR.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vldr {
    d: u32,
    count: u8,
    /// The base, none for the pc, and the offset.
    n: Option<RegNotPc>,
    offset: i32,
}

/// VLDR [DDI0553 rB.z §C2.4.363 p.1157]
#[instruction(isa = Armv8m)]
impl Vldr {
    /// The literal's base is `Align(PC, 4)`.
    fn emit(&self, x: &mut Emitter<'_>) {
        let pc = x.pc().wrapping_add(4) & !3;
        let literal = Address::Address(pc.wrapping_add_signed(self.offset));
        Words {
            d: self.d,
            count: self.count,
            from: self.n.map_or(literal, |n| Address::Reg(n, self.offset)),
        }
        .load(x);
    }

    fn effects(&self) -> Effects {
        Effects {
            memory: true,
            ..checked()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::FpLoadMultiple(self.count)
    }

    /// The double-precision form.
    #[encoding(0b11101101, U: Flag[1], D: Flag[1], 0b01, Rn: Base<4>[4], Vd: FpReg[4], 0b1011, imm8: Imm<8>[8])]
    fn t1(U: Flag, D: Flag, Rn: Base<4>, Vd: FpReg, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self {
            d: Vd.double(D)?,
            count: 2,
            n: RegNotPc::new(Rn.number()),
            offset: signed(imm8.value() << 2, U.is_set()),
        })
    }

    /// The single-precision form.
    #[encoding(0b11101101, U: Flag[1], D: Flag[1], 0b01, Rn: Base<4>[4], Vd: FpReg[4], 0b1010, imm8: Imm<8>[8])]
    fn t2(U: Flag, D: Flag, Rn: Base<4>, Vd: FpReg, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self {
            d: Vd.single(D),
            count: 1,
            n: RegNotPc::new(Rn.number()),
            offset: signed(imm8.value() << 2, U.is_set()),
        })
    }
}

/// VSTR.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vstr(Words);

/// VSTR [DDI0553 rB.z §C2.4.483 p.1413]
#[instruction(isa = Armv8m)]
impl Vstr {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.store(x);
    }

    fn effects(&self) -> Effects {
        Effects {
            memory: true,
            writes_memory: true,
            ..checked()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::FpStoreMultiple(self.0.count)
    }

    /// The double-precision form; `n == 15` is UNPREDICTABLE.
    #[encoding(0b11101101, U: Flag[1], D: Flag[1], 0b00, Rn: Base<4>[4], Vd: FpReg[4], 0b1011, imm8: Imm<8>[8])]
    fn t1(U: Flag, D: Flag, Rn: Base<4>, Vd: FpReg, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self(Words {
            d: Vd.double(D)?,
            count: 2,
            from: Address::Reg(Rn.not_pc()?, signed(imm8.value() << 2, U.is_set())),
        }))
    }

    /// The single-precision form; `n == 15` is UNPREDICTABLE.
    #[encoding(0b11101101, U: Flag[1], D: Flag[1], 0b00, Rn: Base<4>[4], Vd: FpReg[4], 0b1010, imm8: Imm<8>[8])]
    fn t2(U: Flag, D: Flag, Rn: Base<4>, Vd: FpReg, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self(Words {
            d: Vd.single(D),
            count: 1,
            from: Address::Reg(Rn.not_pc()?, signed(imm8.value() << 2, U.is_set())),
        }))
    }
}

/// The addressing bits of VLDM and VSTM: `P`, `U`, and `W`.
type Mode = (Flag, Flag, Flag);

/// The arguments of VLDM and VSTM.
#[derive(Clone, Copy, Debug)]
struct Several {
    /// The first S register.
    d: u32,
    /// How many words, at most 32.
    count: u8,
    n: RegNotPc,
    /// What the base adds, subtracted for the decrement-before form: 4 for each of `imm8`, one more than the words of
    /// the deprecated FLDMX and FSTMX [DDI0553 rB.z §C2.4.63 p.639, §C2.4.64].
    step: i32,
    /// Whether the words lie before the base.
    before: bool,
    wback: bool,
}

impl Several {
    /// `count` words of `imm8` from S`d` on: increment-after, `PUW` 010 or with writeback 011, or decrement-before with
    /// writeback, 101; the other values are UNDEFINED, but 1x0, VLDR's and VSTR's. The pc as the base and a list past
    /// S31 are UNPREDICTABLE, UNDEFINSTR on the M33, and so is an empty list, wherever it starts, a NOP there
    /// [100230 r1p0-08 §C.4 p.122].
    fn new((p, u, w): Mode, n: WbBase<4>, d: u32, (count, imm8): (u32, u32)) -> Decoded<Self> {
        if p.is_set() == u.is_set() {
            return Err(Decode::Undefined);
        }
        let n = n.not_pc()?;
        let words = u8::try_from(count)
            .ok()
            .filter(|&words| words == 0 || d + count <= 32);
        Ok(Self {
            d,
            count: words.ok_or(Decode::Unpredictable)?,
            n,
            step: signed(imm8 << 2, u.is_set()),
            before: p.is_set(),
            wback: w.is_set(),
        })
    }

    /// The doubleword form: `imm8` DIV 2 registers, 2 words each, from `D[D:Vd]` on, whose D16 to D31 lie past S31:
    /// UNPREDICTABLE, not UNDEFINED, in a list [DDI0553 rB.z §C2.4.362 p.1153] [§C2.4.482 p.1409].
    fn double(mode: Mode, n: WbBase<4>, (vd, d): (FpReg, Flag), imm8: Imm<8>) -> Decoded<Self> {
        let imm8 = imm8.value();
        let first = u32::from(d.is_set()) << 5 | vd.single(d) & !1;
        Self::new(mode, n, first, (imm8 & !1, imm8))
    }

    /// The single-precision form: `imm8` registers.
    fn single(mode: Mode, n: WbBase<4>, (vd, d): (FpReg, Flag), imm8: Imm<8>) -> Decoded<Self> {
        let imm8 = imm8.value();
        Self::new(mode, n, vd.single(d), (imm8, imm8))
    }

    fn words(self) -> Words {
        let offset = if self.before { self.step } else { 0 };
        Words {
            d: self.d,
            count: self.count,
            from: Address::Reg(self.n, offset),
        }
    }

    /// Whether it writes SP back, with the stack limit's check.
    fn writes_sp(self) -> bool {
        self.wback && self.n == SP
    }

    /// The stack limit's check of a writeback of SP before any access, as LDM's and STM's: a load from SP up checks SP,
    /// "SPLIM exception on invalid memory access" [DDI0553 rB.z §C2.4.362 p.1155-1156]; every other the value written.
    fn sp_limit(self, x: &mut Emitter, load: bool) {
        if !self.writes_sp() {
            return;
        }
        let base = x.reg(self.n.into());
        if load && !self.before {
            return x.sp_limit(base);
        }
        let value = x.address(base, Offset::Imm(self.step));
        x.sp_limit(value);
        x.free(value);
    }

    /// The base after the accesses.
    fn write_back(self, x: &mut Emitter) {
        if self.wback {
            let base = x.reg(self.n.into());
            let value = x.address(base, Offset::Imm(self.step));
            x.write(self.n, value);
        }
    }

    fn effects(self) -> Effects {
        Effects {
            memory: self.count > 0,
            stack_limit: self.writes_sp(),
            case: (self.count == 0).then_some(Unpredictable::EmptyList),
            ..checked()
        }
    }
}

/// VLDM, VPOP, FLDMX.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vldm(Several);

/// VLDM [DDI0553 rB.z §C2.4.362 p.1153]
#[instruction(isa = Armv8m)]
impl Vldm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.sp_limit(x, true);
        self.0.words().load(x);
        self.0.write_back(x);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::FpLoadMultiple(self.0.count)
    }

    #[encoding(0b1110110, P: Flag[1], U: Flag[1], D: Flag[1], W: Flag[1], 0b1, Rn: WbBase<4>[4], Vd: FpReg[4], 0b1011, imm8: Imm<8>[8])]
    fn t1(
        P: Flag,
        U: Flag,
        D: Flag,
        W: Flag,
        Rn: WbBase<4>,
        Vd: FpReg,
        imm8: Imm<8>,
    ) -> Decoded<Self> {
        Several::double((P, U, W), Rn, (Vd, D), imm8).map(Self)
    }

    #[encoding(0b1110110, P: Flag[1], U: Flag[1], D: Flag[1], W: Flag[1], 0b1, Rn: WbBase<4>[4], Vd: FpReg[4], 0b1010, imm8: Imm<8>[8])]
    fn t2(
        P: Flag,
        U: Flag,
        D: Flag,
        W: Flag,
        Rn: WbBase<4>,
        Vd: FpReg,
        imm8: Imm<8>,
    ) -> Decoded<Self> {
        Several::single((P, U, W), Rn, (Vd, D), imm8).map(Self)
    }
}

/// VSTM, VPUSH, FSTMX.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vstm(Several);

/// VSTM [DDI0553 rB.z §C2.4.482 p.1409]
#[instruction(isa = Armv8m)]
impl Vstm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.sp_limit(x, false);
        self.0.words().store(x);
        self.0.write_back(x);
    }

    fn effects(&self) -> Effects {
        let effects = self.0.effects();
        Effects {
            writes_memory: effects.memory,
            ..effects
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::FpStoreMultiple(self.0.count)
    }

    #[encoding(0b1110110, P: Flag[1], U: Flag[1], D: Flag[1], W: Flag[1], 0b0, Rn: WbBase<4>[4], Vd: FpReg[4], 0b1011, imm8: Imm<8>[8])]
    fn t1(
        P: Flag,
        U: Flag,
        D: Flag,
        W: Flag,
        Rn: WbBase<4>,
        Vd: FpReg,
        imm8: Imm<8>,
    ) -> Decoded<Self> {
        Several::double((P, U, W), Rn, (Vd, D), imm8).map(Self)
    }

    #[encoding(0b1110110, P: Flag[1], U: Flag[1], D: Flag[1], W: Flag[1], 0b0, Rn: WbBase<4>[4], Vd: FpReg[4], 0b1010, imm8: Imm<8>[8])]
    fn t2(
        P: Flag,
        U: Flag,
        D: Flag,
        W: Flag,
        Rn: WbBase<4>,
        Vd: FpReg,
        imm8: Imm<8>,
    ) -> Decoded<Self> {
        Several::single((P, U, W), Rn, (Vd, D), imm8).map(Self)
    }
}

// ---- moves between the core's registers and the FPU's ----

/// Moves `R[t]` into S`n`, or S`n` into `R[t]` if `to_core`.
fn transfer(x: &mut Emitter, to_core: bool, t: RegNotPc, n: u32) {
    if to_core {
        let d = x.target(t);
        x.read_s(n, d);
        x.write(t, d);
        x.free(d);
    } else {
        let value = x.reg(t.into());
        x.write_s(n, value);
        x.free(value);
    }
}

/// VMOV between a core register and an S register, or a word of a D register.
#[derive(Clone, Copy, Debug)]
pub(crate) struct VmovCore {
    to_core: bool,
    t: RegNotPc,
    n: u32,
    class: CostClass,
}

/// VMOV [DDI0553 rB.z §C2.4.390 p.1223]
#[instruction(isa = Armv8m)]
impl VmovCore {
    fn emit(&self, x: &mut Emitter<'_>) {
        transfer(x, self.to_core, self.t, self.n);
    }

    fn effects(&self) -> Effects {
        checked()
    }

    fn cost(&self) -> CostClass {
        self.class
    }

    #[encoding(0b11101110000, op: Flag[1], Vn: FpReg[4], Rt: Src<4>[4], 0b1010, N: Flag[1], z1: ShouldBe<0>[2], 0b1, z2: ShouldBe<0>[4])]
    fn t1(
        op: Flag,
        Vn: FpReg,
        Rt: Src<4>,
        N: Flag,
        z1: ShouldBe<0>,
        z2: ShouldBe<0>,
    ) -> Decoded<Self> {
        let _ = (z1, z2);
        Ok(Self {
            to_core: op.is_set(),
            t: Rt.not_sp_or_pc()?,
            n: Vn.single(N),
            class: CostClass::FpTransfer,
        })
    }

    /// A word of a D register, the high one if `H`: the lane forms of 32 bits [DDI0553 rB.z §C2.4.393 p.1228, §C2.4.402
    /// p.1243], the only ones of an FPU without the vector extension.
    #[encoding(0b1110111000, H: Flag[1], op: Flag[1], Vn: FpReg[4], Rt: Src<4>[4], 0b1011, N: Flag[1], 0b001, z1: ShouldBe<0>[4])]
    fn t2(H: Flag, op: Flag, Vn: FpReg, Rt: Src<4>, N: Flag, z1: ShouldBe<0>) -> Decoded<Self> {
        let _ = z1;
        Ok(Self {
            to_core: op.is_set(),
            t: Rt.not_sp_or_pc()?,
            n: Vn.double(N)? + H.value(),
            class: CostClass::FpMove,
        })
    }
}

/// VMOV between two core registers and two S registers or a D register.
#[derive(Clone, Copy, Debug)]
pub(crate) struct VmovTwoCore {
    to_core: bool,
    /// The core registers of the first and the second S register.
    t: [RegNotPc; 2],
    /// The first S register.
    m: u32,
}

impl VmovTwoCore {
    /// SP, the pc, and one core register for both loads are UNPREDICTABLE, UNDEFINSTR on the M33 [100230 r1p0-08 §C.11
    /// p.127].
    fn new(op: Flag, t: [Src<4>; 2], m: u32) -> Decoded<Self> {
        let [t, t2] = [t[0].not_sp_or_pc()?, t[1].not_sp_or_pc()?];
        if op.is_set() && t == t2 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            to_core: op.is_set(),
            t: [t, t2],
            m,
        })
    }
}

/// VMOV [DDI0553 rB.z §C2.4.391 p.1224, §C2.4.392 p.1226]
#[instruction(isa = Armv8m)]
impl VmovTwoCore {
    fn emit(&self, x: &mut Emitter<'_>) {
        for (t, m) in self.t.into_iter().zip(self.m..) {
            transfer(x, self.to_core, t, m);
        }
    }

    fn effects(&self) -> Effects {
        checked()
    }

    fn cost(&self) -> CostClass {
        CostClass::FpTransfer
    }

    /// A D register.
    #[encoding(0b11101100010, op: Flag[1], Rt2: Src<4>[4], Rt: Src<4>[4], 0b101100, M: Flag[1], 0b1, Vm: FpReg[4])]
    fn t1(op: Flag, Rt2: Src<4>, Rt: Src<4>, M: Flag, Vm: FpReg) -> Decoded<Self> {
        Self::new(op, [Rt, Rt2], Vm.double(M)?)
    }

    /// Two S registers, the second after the first: S31 as the first is UNPREDICTABLE.
    #[encoding(0b11101100010, op: Flag[1], Rt2: Src<4>[4], Rt: Src<4>[4], 0b101000, M: Flag[1], 0b1, Vm: FpReg[4])]
    fn t2(op: Flag, Rt2: Src<4>, Rt: Src<4>, M: Flag, Vm: FpReg) -> Decoded<Self> {
        let m = Vm.single(M);
        if m == 31 {
            return Err(Decode::Unpredictable);
        }
        Self::new(op, [Rt, Rt2], m)
    }
}

// ---- moves between S registers ----

/// VMOV of an immediate.
#[derive(Clone, Copy, Debug)]
pub(crate) struct VmovImm {
    d: u32,
    imm32: u32,
}

/// VMOV (immediate) [DDI0553 rB.z §C2.4.395 p.1231]
#[instruction(isa = Armv8m)]
impl VmovImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        x.write_s_imm(self.d, self.imm32);
    }

    fn effects(&self) -> Effects {
        checked()
    }

    fn cost(&self) -> CostClass {
        CostClass::FpMove
    }

    #[encoding(0b111011101, D: Flag[1], 0b11, imm4H: Imm<4>[4], Vd: FpReg[4], 0b1010, z1: ShouldBe<0>[1], 0b0, z2: ShouldBe<0>[1], 0b0, imm4L: Imm<4>[4])]
    fn t2(
        D: Flag,
        imm4H: Imm<4>,
        Vd: FpReg,
        z1: ShouldBe<0>,
        z2: ShouldBe<0>,
        imm4L: Imm<4>,
    ) -> Decoded<Self> {
        let _ = (z1, z2);
        Ok(Self {
            d: Vd.single(D),
            imm32: vfp_expand_imm(imm4H.value() << 4 | imm4L.value()),
        })
    }
}

/// `VFPExpandImm(imm8, 32)` [DDI0553 rB.z §C1.5.3 p.475]: the sign, the exponent `NOT(b):bbbbb:cd`, and the fraction's
/// top 4 bits.
const fn vfp_expand_imm(imm8: u32) -> u32 {
    let (sign, b) = (imm8 >> 7, imm8 >> 6 & 1);
    let exponent = (b ^ 1) << 7 | (b * 0b1_1111) << 2 | imm8 >> 4 & 0b11;
    sign << 31 | exponent << 23 | (imm8 & 0xF) << 19
}

/// What an S register's value becomes on its way into another.
#[derive(Clone, Copy, Debug)]
enum Sign {
    /// It stays.
    Keep,
    /// The sign bit cleared.
    Clear,
    /// The sign bit inverted.
    Invert,
}

/// Writes S`m` into S`d`, its sign bit as `sign` says: no value is a signaling one here.
fn move_s(x: &mut Emitter, (d, m): (u32, u32), sign: Sign) {
    let s = x.scratch();
    let r = s.id();
    x.read_s(m, s);
    match sign {
        Sign::Keep => {}
        Sign::Clear => x.clobbers_flags(|f| x86!(f; btr Rd(r), 31)),
        Sign::Invert => x.clobbers_flags(|f| x86!(f; btc Rd(r), 31)),
    }
    x.write_s(d, s);
}

/// The instructions that write S`m` into S`d` with a [`Sign`]; the double-precision forms are UNDEFINED.
macro_rules! sign_moves {
    ($($(#[$doc:meta])+ $name:ident, $sign:expr, $opc:literal, $bits:literal;)*) => {$(
        $(#[$doc])+
        #[derive(Clone, Copy, Debug)]
        pub(crate) struct $name {
            d: u32,
            m: u32,
        }

        $(#[$doc])+
        #[instruction(isa = Armv8m)]
        impl $name {
            fn emit(&self, x: &mut Emitter<'_>) {
                move_s(x, (self.d, self.m), $sign);
            }

            fn effects(&self) -> Effects {
                checked()
            }

            fn cost(&self) -> CostClass {
                CostClass::FpMove
            }

            #[encoding(0b111011101, D: Flag[1], $opc, Vd: FpReg[4], 0b1010, $bits, M: Flag[1], 0b0, Vm: FpReg[4])]
            fn t2(D: Flag, Vd: FpReg, M: Flag, Vm: FpReg) -> Decoded<Self> {
                Ok(Self {
                    d: Vd.single(D),
                    m: Vm.single(M),
                })
            }
        }
    )*};
}

sign_moves!(
    /// VMOV (register) [DDI0553 rB.z §C2.4.397 p.1235]
    VmovReg, Sign::Keep, 0b110000, 0b01;
    /// VABS [DDI0553 rB.z §C2.4.298 p.1019]
    Vabs, Sign::Clear, 0b110000, 0b11;
    /// VNEG [DDI0553 rB.z §C2.4.416 p.1271]
    Vneg, Sign::Invert, 0b110001, 0b01;
);

/// VSEL.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vsel {
    cond: Cond,
    d: u32,
    n: u32,
    m: u32,
}

/// VSEL [DDI0553 rB.z §C2.4.471 p.1385]
#[instruction(isa = Armv8m)]
impl Vsel {
    /// `S[n]` where the condition holds, else `S[m]`, in rdx, which the condition's test leaves: it clobbers rax and
    /// rcx.
    fn emit(&self, x: &mut Emitter<'_>) {
        let s = x.rdx();
        x.read_s(self.m, s);
        x.if_condition(self.cond, |x| x.read_s(self.n, s));
        x.write_s(self.d, s);
    }

    /// In an IT block it is UNPREDICTABLE; the M33 executes it as conditional [100230 r1p0-08 §C.7 p.123-124].
    fn effects(&self) -> Effects {
        Effects {
            reads: cond_reads(self.cond),
            in_it_block: Some(Unpredictable::SelectInItBlock),
            ..checked()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::FpMove
    }

    /// The conditions EQ, VS, GE, and GT, `cc:(cc<1> EOR cc<0>):'0'`.
    #[encoding(0b111111100, D: Flag[1], cc: Imm<2>[2], Vn: FpReg[4], Vd: FpReg[4], 0b1010, N: Flag[1], 0b0, M: Flag[1], 0b0, Vm: FpReg[4])]
    fn t1(D: Flag, cc: Imm<2>, Vn: FpReg, Vd: FpReg, N: Flag, M: Flag, Vm: FpReg) -> Decoded<Self> {
        let cc = cc.value();
        Ok(Self {
            cond: Cond::new(cc << 2 | ((cc >> 1 ^ cc) & 1) << 1),
            d: Vd.single(D),
            n: Vn.single(N),
            m: Vm.single(M),
        })
    }
}

// ---- FPSCR ----

/// VMRS of FPSCR.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vmrs {
    /// The destination, none for APSR's flags.
    t: Option<RegNotPc>,
}

/// VMRS [DDI0553 rB.z §C2.4.406 p.1250]
#[instruction(isa = Armv8m)]
impl Vmrs {
    /// FPSCR into `R[t]`, or its N, Z, C, and V into APSR's where a later instruction reads them.
    fn emit(&self, x: &mut Emitter<'_>) {
        if let Some(t) = self.t {
            let d = x.target(t);
            x.read_fpscr(d);
            x.write(t, d);
        } else if x.flags_read() != Flags::NONE {
            let (s, t) = (x.scratch(), x.scratch());
            x.read_fpscr(s);
            let words = [
                (FlagWord::N, 31),
                (FlagWord::Z, 30),
                (FlagWord::C, 29),
                (FlagWord::V, 28),
            ];
            x.clobbers_flags(|f| {
                for (word, bit) in words {
                    x86!(f ; mov Rd(t.id()), Rd(s.id()) ; shr Rd(t.id()), bit ; and Rd(t.id()), 1);
                    word.store_low(f, t);
                }
            });
            x.flags_from_words();
        }
    }

    fn effects(&self) -> Effects {
        Effects {
            writes: self
                .t
                .map_or((Flags::ALL, Writes::Always), |_| Default::default()),
            ..checked()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::FpMove
    }

    /// `reg` other than FPSCR's 0001 and SP are UNPREDICTABLE; the pc is APSR's flags.
    #[encoding(0b111011101111, reg: Imm<4>[4], Rt: Dst<4>[4], 0b1010, z1: ShouldBe<0>[3], 0b1, z2: ShouldBe<0>[4])]
    fn t1(reg: Imm<4>, Rt: Dst<4>, z1: ShouldBe<0>, z2: ShouldBe<0>) -> Decoded<Self> {
        let _ = (z1, z2);
        if reg.value() != 1 || Rt.number() == 13 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            t: RegNotPc::new(Rt.number()),
        })
    }
}

/// VMSR of FPSCR.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vmsr {
    t: RegNotPc,
}

/// VMSR [DDI0553 rB.z §C2.4.407 p.1253]
#[instruction(isa = Armv8m)]
impl Vmsr {
    fn emit(&self, x: &mut Emitter<'_>) {
        let s = x.scratch();
        x.read_into(self.t.into(), s);
        x.clobbers_flags(|f| x86!(f; and Rd(s.id()), FPSCR_BITS));
        x.write_fpscr(s);
    }

    fn effects(&self) -> Effects {
        checked()
    }

    fn cost(&self) -> CostClass {
        CostClass::FpMove
    }

    /// `reg` other than FPSCR's 0001, SP, and the pc are UNPREDICTABLE.
    #[encoding(0b111011101110, reg: Imm<4>[4], Rt: Src<4>[4], 0b1010, z1: ShouldBe<0>[3], 0b1, z2: ShouldBe<0>[4])]
    fn t1(reg: Imm<4>, Rt: Src<4>, z1: ShouldBe<0>, z2: ShouldBe<0>) -> Decoded<Self> {
        let _ = (z1, z2);
        if reg.value() != 1 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            t: Rt.not_sp_or_pc()?,
        })
    }
}

// ---- the words that don't execute ----

/// A word of CP10 or CP11 that doesn't execute: UNDEFINED, or UNPREDICTABLE, whose case the core model resolves. The
/// tables hold neither encoding; [`decode`] gives a word to one of them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Refused {
    case: Option<Unpredictable>,
}

/// UNDEFINED [DDI0553 rB.z §E2.1.229 p.2020]
#[instruction(isa = Armv8m)]
impl Refused {
    /// UNDEFINSTR where its condition passes.
    fn emit(&self, x: &mut Emitter<'_>) {
        x.raise(Exception::UndefInstr);
    }

    fn effects(&self) -> Effects {
        Effects {
            case: self.case,
            mark: Some(Mark::EndsBlock),
            ..checked()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Exception
    }

    /// An UNDEFINED word.
    #[encoding(0b111, word: Opaque<29>[29])]
    fn t1(word: Opaque<29>) -> Decoded<Self> {
        let _ = word;
        Ok(Self { case: None })
    }

    /// An UNPREDICTABLE word without an instance.
    #[encoding(0b111, word: Opaque<29>[29])]
    fn t2(word: Opaque<29>) -> Decoded<Self> {
        let _ = word;
        Ok(Self {
            case: Some(Unpredictable::Encoding),
        })
    }
}

// ---- the tables ----

/// The number of described FP instructions.
const COUNT: usize = 13;

/// Every described FP instruction, as [`super::DESCRIBED`].
const DESCRIBED: [(&InstructionEntry<Armv8m>, &[Lowering]); COUNT] = described![
    Vldr,
    Vstr,
    Vldm,
    Vstm,
    VmovCore,
    VmovTwoCore,
    VmovImm,
    VmovReg,
    Vabs,
    Vneg,
    Vsel,
    Vmrs,
    Vmsr,
];

/// The entries of [`DESCRIBED`].
const ENTRIES: [&InstructionEntry<Armv8m>; COUNT] = entries(DESCRIBED);

static TABLE16: [u16; HALFWORDS] = table16(&ENTRIES);
#[expect(
    clippy::large_const_arrays,
    reason = "the plan is const-evaluated only: it sizes the statics of the tables"
)]
const PLAN: Plan = Plan::new(&ENTRIES);
static FIRST: [u16; PLAN.span()] = PLAN.first();
static GROUPS: [Group; PLAN.group_count()] = PLAN.groups();
static POOL: [u16; PLAN.pool_len()] = PLAN.pool(&ENTRIES);

/// The decoder of the described FP instructions.
static TABLES: Tables<Armv8m> =
    Tables::new(&ENTRIES, &TABLE16, Wide::new(&PLAN, &FIRST, &GROUPS, &POOL));

/// Whether `hw1:hw2` is VLLDM or VLSTM, P, U, and W 001 of CP10 [DDI0553 rB.z §C2.3.1.2.3 p.501], whose D and register
/// list are should-be bits.
const fn is_lazy_multiple(hw1: u16, hw2: u16) -> bool {
    hw1 & 0xFFA0 == 0xEC20 && hw2 & 0x0F00 == 0x0A00
}

/// The instance of the word `hw1:hw2` of CP10 or CP11: each makes the check, also a word that doesn't execute
/// ([`Refused`]), but VLLDM and VLSTM. From Non-secure state these are UNDEFINED before they check CP10 [DDI0553 rB.z
/// §C2.4.367 p.1174-1175, §C2.4.368 p.1177-1178], the exceptions to NOCP's precedence [§B3.19 p.111 IGGMG].
pub(crate) fn decode(hw1: u16, hw2: u16) -> Decoded<Instance> {
    let word = u32::from(hw1) << 16 | u32::from(hw2);
    let decoded = TABLES
        .find32(hw1, hw2)
        .ok_or(Decode::Undefined)
        .and_then(|(i, e)| DESCRIBED[i].1[e](word));
    // The encodings t1 and t2.
    let refused = <Refused as Lowered<Emit, Effects, CostClass>>::LOWERINGS;
    match decoded {
        Err(Decode::Undefined) if is_lazy_multiple(hw1, hw2) => Err(Decode::Undefined),
        Err(Decode::Undefined) => refused[0](word),
        Err(Decode::Unpredictable) => refused[1](word),
        instance => instance,
    }
}
