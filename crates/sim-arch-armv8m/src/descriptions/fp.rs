//! The FP instructions, and the decode tables of `Fpv5Single` (specs/architecture/floating-point.md). Those that only
//! move bits: VLDR, VSTR, VLDM, and VSTM with VPOP and VPUSH; VMOV, VABS, and VNEG; VSEL; VMRS and VMSR. Those that
//! round, compare, or convert each name an operation, whose native path or soft float the emitter writes
//! ([`FpOperation`], specs/architecture/floating-point.md): VADD to VSQRT, the multiply-accumulates, VCMP, VCVT, VRINT,
//! VMAXNM, and VMINNM. The core's own list holds none of them, so a core without an FPU decodes their words as NOCP.
//!
//! Every word of CP10 and CP11 that the encoding tables of Armv8.0-M allocate makes the FP check before anything else.
//! One that doesn't execute checks CP10 alone, since its decode checks the coprocessor before it tests for UNDEFINED
//! and UNPREDICTABLE [DDI0553 rB.z §C2.4.362 p.1154-1155], and only the operation behind it saves and makes a context:
//! such a word is an instance too, [`Refused`]. A word that they don't allocate has no decode that could check, and is
//! UNDEFINED without an instance ([`is_allocated`]). The emitters write their code behind the check, which the block
//! code writes for the effect `fp_check`.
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
use crate::facts::{self, Access, Facts, Size, State, Transfer};
use crate::fields::{
    Base, Double, Dst, Flag, Imm, Opaque, Register, ShouldBe, Single, Src, WbBase,
};
use crate::it::Cond;
use crate::softfloat::TOWARDS_ZERO;
use crate::translate::native::{self, FpOperation, Integer};
use crate::translate::{
    Base as Address, Effects, Emit, Emitter, Extend, FlagWord, Flags, Instance, Lowering, Mark,
    Offset, Rd, Writes, cond_reads,
};
use crate::{Armv8m, CostClass, Exception, Unpredictable};

/// The bits of FPSCR that VMSR writes: N, Z, C, V, AHP, DN, FZ, `RMode`, and the cumulative flags [DDI0553 rB.z
/// §C2.4.407 p.1254]; the others are RES0.
pub(crate) const FPSCR_BITS: i32 = 0xF7C0_009F_u32.cast_signed();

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

    /// The facts of its load or, if `store`, its store, which reads the registers: the base adds `offset`, after the
    /// access if `post`, and takes the sum if `writeback`.
    fn facts(self, store: bool, offset: i32, (post, writeback): (bool, bool)) -> Facts {
        let size = match self.count {
            1 => Size::Bytes(4),
            words => Size::Words(words.into()),
        };
        let base = match self.from {
            Address::Reg(n, _) => facts::Base::Register(n.number()),
            Address::Address(_) => facts::Base::Pc,
        };
        let facts = Facts::accessing(Access {
            transfer: if store {
                Transfer::Store(size)
            } else {
                Transfer::Load(size)
            },
            exclusive: false,
            align: SEVERAL,
            base,
            offset: facts::Offset::Immediate(offset),
            writeback,
            post,
        })
        .with_stack();
        if store {
            facts.with_singles(self.d, self.count)
        } else {
            facts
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
        // #[gamma::skip(literal.int_increment, reason = "the pc is even, and bits 1:0 of the sum are dropped")]
        let pc = x.pc().wrapping_add(4);
        // #[gamma::skip(literal.int_decrement, reason = "bit 0 of the pc is 0")]
        self.words(pc & !3).load(x);
    }

    /// The facts don't read the literal's address, which a word's own doesn't give.
    fn facts(&self) -> Facts {
        self.words(0).facts(false, self.offset, (false, false))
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
    #[encoding(0b11101101, U: Flag[1], Vd: Double<0>[1], 0b01, Rn: Base<4>[4], Vd[4], 0b1011, imm8: Imm<8>[8])]
    fn t1(U: Flag, Vd: Double<0>, Rn: Base<4>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self {
            d: Vd.first()?,
            count: 2,
            n: RegNotPc::new(Rn.number()),
            offset: signed(imm8.value() << 2, U.is_set()),
        })
    }

    /// The single-precision form.
    #[encoding(0b11101101, U: Flag[1], Vd: Single<1>[1], 0b01, Rn: Base<4>[4], Vd[4], 0b1010, imm8: Imm<8>[8])]
    fn t2(U: Flag, Vd: Single<1>, Rn: Base<4>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self {
            d: Vd.number(),
            count: 1,
            n: RegNotPc::new(Rn.number()),
            offset: signed(imm8.value() << 2, U.is_set()),
        })
    }
}

impl Vldr {
    /// Its words, `pc` the literal's base.
    fn words(&self, pc: u32) -> Words {
        let literal = Address::Address(pc.wrapping_add_signed(self.offset));
        Words {
            d: self.d,
            count: self.count,
            from: self.n.map_or(literal, |n| Address::Reg(n, self.offset)),
        }
    }
}

/// VSTR.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vstr {
    d: u32,
    count: u8,
    n: RegNotPc,
    offset: i32,
}

/// VSTR [DDI0553 rB.z §C2.4.483 p.1413]
#[instruction(isa = Armv8m)]
impl Vstr {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.words().store(x);
    }

    fn facts(&self) -> Facts {
        self.words().facts(true, self.offset, (false, false))
    }

    fn effects(&self) -> Effects {
        Effects {
            memory: true,
            writes_memory: true,
            ..checked()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::FpStoreMultiple(self.count)
    }

    /// The double-precision form; `n == 15` is UNPREDICTABLE.
    #[encoding(0b11101101, U: Flag[1], Vd: Double<0>[1], 0b00, Rn: Base<4>[4], Vd[4], 0b1011, imm8: Imm<8>[8])]
    fn t1(U: Flag, Vd: Double<0>, Rn: Base<4>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self {
            d: Vd.first()?,
            count: 2,
            n: Rn.not_pc()?,
            offset: signed(imm8.value() << 2, U.is_set()),
        })
    }

    /// The single-precision form; `n == 15` is UNPREDICTABLE.
    #[encoding(0b11101101, U: Flag[1], Vd: Single<1>[1], 0b00, Rn: Base<4>[4], Vd[4], 0b1010, imm8: Imm<8>[8])]
    fn t2(U: Flag, Vd: Single<1>, Rn: Base<4>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self {
            d: Vd.number(),
            count: 1,
            n: Rn.not_pc()?,
            offset: signed(imm8.value() << 2, U.is_set()),
        })
    }
}

impl Vstr {
    fn words(&self) -> Words {
        Words {
            d: self.d,
            count: self.count,
            from: Address::Reg(self.n, self.offset),
        }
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
    fn double(mode: Mode, n: WbBase<4>, d: Double<0>, imm8: Imm<8>) -> Decoded<Self> {
        let imm8 = imm8.value();
        Self::new(mode, n, d.number() << 1, (imm8 & !1, imm8))
    }

    /// The single-precision form: `imm8` registers.
    fn single(mode: Mode, n: WbBase<4>, d: Single<1>, imm8: Imm<8>) -> Decoded<Self> {
        let imm8 = imm8.value();
        Self::new(mode, n, d.number(), (imm8, imm8))
    }

    fn words(self) -> Words {
        let offset = if self.before { self.step } else { 0 };
        Words {
            d: self.d,
            count: self.count,
            from: Address::Reg(self.n, offset),
        }
    }

    /// The facts of its load or, if `store`, its store.
    fn facts(self, store: bool) -> Facts {
        self.words()
            .facts(store, self.step, (!self.before, self.wback))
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

    fn facts(&self) -> Facts {
        self.0.facts(false)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::FpLoadMultiple(self.0.count)
    }

    #[encoding(0b1110110, P: Flag[1], U: Flag[1], Vd: Double<0>[1], W: Flag[1], 0b1, Rn: WbBase<4>[4], Vd[4], 0b1011, imm8: Imm<8>[8])]
    fn t1(P: Flag, U: Flag, Vd: Double<0>, W: Flag, Rn: WbBase<4>, imm8: Imm<8>) -> Decoded<Self> {
        Several::double((P, U, W), Rn, Vd, imm8).map(Self)
    }

    #[encoding(0b1110110, P: Flag[1], U: Flag[1], Vd: Single<1>[1], W: Flag[1], 0b1, Rn: WbBase<4>[4], Vd[4], 0b1010, imm8: Imm<8>[8])]
    fn t2(P: Flag, U: Flag, Vd: Single<1>, W: Flag, Rn: WbBase<4>, imm8: Imm<8>) -> Decoded<Self> {
        Several::single((P, U, W), Rn, Vd, imm8).map(Self)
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

    fn facts(&self) -> Facts {
        self.0.facts(true)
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

    #[encoding(0b1110110, P: Flag[1], U: Flag[1], Vd: Double<0>[1], W: Flag[1], 0b0, Rn: WbBase<4>[4], Vd[4], 0b1011, imm8: Imm<8>[8])]
    fn t1(P: Flag, U: Flag, Vd: Double<0>, W: Flag, Rn: WbBase<4>, imm8: Imm<8>) -> Decoded<Self> {
        Several::double((P, U, W), Rn, Vd, imm8).map(Self)
    }

    #[encoding(0b1110110, P: Flag[1], U: Flag[1], Vd: Single<1>[1], W: Flag[1], 0b0, Rn: WbBase<4>[4], Vd[4], 0b1010, imm8: Imm<8>[8])]
    fn t2(P: Flag, U: Flag, Vd: Single<1>, W: Flag, Rn: WbBase<4>, imm8: Imm<8>) -> Decoded<Self> {
        Several::single((P, U, W), Rn, Vd, imm8).map(Self)
    }
}

// ---- moves between the core's registers and the FPU's ----

/// Moves `R[t]` into S`n`, or S`n` into `R[t]` if `to_core`.
fn transfer(x: &mut Emitter, to_core: bool, t: RegNotPc, n: u32) {
    if to_core {
        let d = x.target(t);
        x.read_s(n, d);
        x.write(t, d);
    } else {
        let value = x.reg(t.into());
        x.write_s(n, value);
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

/// VMOV (between general-purpose register and single-precision register) [DDI0553 rB.z §C2.4.390 p.1223]
#[instruction(isa = Armv8m)]
impl VmovCore {
    fn emit(&self, x: &mut Emitter<'_>) {
        // #[gamma::skip(call_result.default, reason = "it returns nothing")]
        transfer(x, self.to_core, self.t, self.n);
    }

    fn facts(&self) -> Facts {
        Facts::default().with_singles(self.n, self.to_core.into())
    }

    fn effects(&self) -> Effects {
        checked()
    }

    fn cost(&self) -> CostClass {
        self.class
    }

    #[encoding(0b11101110000, op: Flag[1], Vn: Single<0>[4], Rt: Src<4>[4], 0b1010, Vn[1], z1: ShouldBe<0>[2], 0b1, z2: ShouldBe<0>[4])]
    fn t1(op: Flag, Vn: Single<0>, Rt: Src<4>, z1: ShouldBe<0>, z2: ShouldBe<0>) -> Decoded<Self> {
        let _ = (z1, z2);
        Ok(Self {
            to_core: op.is_set(),
            t: Rt.not_sp_or_pc()?,
            n: Vn.number(),
            class: CostClass::FpTransfer,
        })
    }

    /// A word of a D register, the high one if `H`: the lane forms of 32 bits [DDI0553 rB.z §C2.4.393 p.1228, §C2.4.402
    /// p.1243], the only ones of an FPU without the vector extension.
    #[encoding(0b1110111000, H: Flag[1], op: Flag[1], Vn: Double<4>[4], Rt: Src<4>[4], 0b1011, Vn[1], 0b001, z1: ShouldBe<0>[4])]
    fn t2(H: Flag, op: Flag, Vn: Double<4>, Rt: Src<4>, z1: ShouldBe<0>) -> Decoded<Self> {
        let _ = z1;
        Ok(Self {
            to_core: op.is_set(),
            t: Rt.not_sp_or_pc()?,
            n: Vn.first()? + H.value(),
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

/// VMOV (between two general-purpose registers and two single-precision registers) [DDI0553 rB.z §C2.4.391 p.1224,
/// §C2.4.392 p.1226]
#[instruction(isa = Armv8m)]
impl VmovTwoCore {
    fn emit(&self, x: &mut Emitter<'_>) {
        for (t, m) in self.t.into_iter().zip(self.m..) {
            // #[gamma::skip(call_result.default, reason = "it returns nothing")]
            transfer(x, self.to_core, t, m);
        }
    }

    fn facts(&self) -> Facts {
        Facts::default().with_singles(self.m, if self.to_core { 2 } else { 0 })
    }

    fn effects(&self) -> Effects {
        checked()
    }

    fn cost(&self) -> CostClass {
        CostClass::FpTransfer
    }

    /// A D register.
    #[encoding(0b11101100010, op: Flag[1], Rt2: Src<4>[4], Rt: Src<4>[4], 0b101100, Vm: Double<0>[1], 0b1, Vm[4])]
    fn t1(op: Flag, Rt2: Src<4>, Rt: Src<4>, Vm: Double<0>) -> Decoded<Self> {
        Self::new(op, [Rt, Rt2], Vm.first()?)
    }

    /// Two S registers, the second after the first: S31 as the first is UNPREDICTABLE.
    #[encoding(0b11101100010, op: Flag[1], Rt2: Src<4>[4], Rt: Src<4>[4], 0b101000, Vm: Single<1>[1], 0b1, Vm[4])]
    fn t2(op: Flag, Rt2: Src<4>, Rt: Src<4>, Vm: Single<1>) -> Decoded<Self> {
        let m = Vm.number();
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

    #[encoding(0b111011101, Vd: Single<1>[1], 0b11, imm4H: Imm<4>[4], Vd[4], 0b1010, z1: ShouldBe<0>[1], 0b0, z2: ShouldBe<0>[1], 0b0, imm4L: Imm<4>[4])]
    fn t2(
        Vd: Single<1>,
        imm4H: Imm<4>,
        z1: ShouldBe<0>,
        z2: ShouldBe<0>,
        imm4L: Imm<4>,
    ) -> Decoded<Self> {
        let _ = (z1, z2);
        Ok(Self {
            d: Vd.number(),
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

            fn facts(&self) -> Facts {
                Facts::default().with_singles(self.m, 1)
            }

            fn effects(&self) -> Effects {
                checked()
            }

            fn cost(&self) -> CostClass {
                CostClass::FpMove
            }

            #[encoding(0b111011101, Vd: Single<1>[1], $opc, Vd[4], 0b1010, $bits, Vm: Single<1>[1], 0b0, Vm[4])]
            fn t2(Vd: Single<1>, Vm: Single<1>) -> Decoded<Self> {
                Ok(Self {
                    d: Vd.number(),
                    m: Vm.number(),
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

    fn facts(&self) -> Facts {
        Facts::reading_flags(cond_reads(self.cond))
            .with_singles(self.n, 1)
            .with_singles(self.m, 1)
    }

    /// In an IT block it is UNPREDICTABLE; the M33 executes it as conditional [100230 r1p0-08 §C.7 p.123-124].
    fn effects(&self) -> Effects {
        Effects {
            reads: cond_reads(self.cond),
            in_it_block: Some(Unpredictable::UnconditionalFpInItBlock),
            ..checked()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::FpMove
    }

    /// The conditions EQ, VS, GE, and GT, `cc:(cc<1> EOR cc<0>):'0'`.
    #[encoding(0b111111100, Vd: Single<1>[1], cc: Imm<2>[2], Vn: Single<0>[4], Vd[4], 0b1010, Vn[1], 0b0, Vm: Single<1>[1], 0b0, Vm[4])]
    fn t1(Vd: Single<1>, cc: Imm<2>, Vn: Single<0>, Vm: Single<1>) -> Decoded<Self> {
        let cc = cc.value();
        Ok(Self {
            cond: Cond::new(cc << 2 | ((cc >> 1 ^ cc) & 1) << 1),
            d: Vd.number(),
            n: Vn.number(),
            m: Vm.number(),
        })
    }
}

// ---- arithmetic, comparisons, and conversions ----

/// The case of an instruction that has no condition, in an IT block: the M33 executes it as conditional [100230
/// r1p0-08 §C.7 p.123-124].
const UNCONDITIONAL: Option<Unpredictable> = Some(Unpredictable::UnconditionalFpInItBlock);

/// The instructions that round, compare, or convert, each with its cost class, its case in an IT block, and its
/// encodings. The double-precision forms are UNDEFINED.
macro_rules! operations {
    ($($(#[$doc:meta])+ $name:ident, $class:ident, $case:expr, { $($encodings:tt)+ })*) => {$(
        $(#[$doc])+
        #[derive(Clone, Copy, Debug)]
        pub(crate) struct $name(FpOperation);

        $(#[$doc])+
        #[instruction(isa = Armv8m)]
        impl $name {
            fn emit(&self, x: &mut Emitter<'_>) {
                x.fp_operation(&self.0);
            }

            fn facts(&self) -> Facts {
                self.0.facts()
            }

            fn effects(&self) -> Effects {
                Effects {
                    case: self.0.case(),
                    in_it_block: $case,
                    ..checked()
                }
            }

            fn cost(&self) -> CostClass {
                CostClass::$class
            }

            $($encodings)+
        }
    )*};
}

/// The instructions of three registers: the encoding's name, its bits 31:23, 21:20, and 6, and the operation's row.
macro_rules! three_registers {
    ($($(#[$doc:meta])+ $name:ident, $class:ident, $case:expr, $encoding:ident [$opc0:literal, $opc1:literal, $op:literal], $row:expr;)*) => {
        operations!($(
            $(#[$doc])+
            $name, $class, $case, {
                #[encoding($opc0, Vd: Single<1>[1], $opc1, Vn: Single<0>[4], Vd[4], 0b1010, Vn[1], $op, Vm: Single<1>[1], 0b0, Vm[4])]
                fn $encoding(Vd: Single<1>, Vn: Single<0>, Vm: Single<1>) -> Decoded<Self> {
                    let registers = [Vd.number(), Vn.number(), Vm.number()];
                    Ok(Self($row.of(registers)))
                }
            }
        )*);
    };
}

three_registers!(
    /// VADD [DDI0553 rB.z §C2.4.302 p.1027]
    Vadd, FpArithmetic, None, t2 [0b111011100, 0b11, 0b0], native::ADD;
    /// VSUB [DDI0553 rB.z §C2.4.487 p.1429]
    Vsub, FpArithmetic, None, t2 [0b111011100, 0b11, 0b1], native::SUBTRACT;
    /// VMUL [DDI0553 rB.z §C2.4.408 p.1256]
    Vmul, FpArithmetic, None, t2 [0b111011100, 0b10, 0b0], native::MULTIPLY;
    /// VNMUL [DDI0553 rB.z §C2.4.421 p.1281]
    Vnmul, FpArithmetic, None, t2 [0b111011100, 0b10, 0b1], native::NEGATED_MULTIPLY;
    /// VDIV [DDI0553 rB.z §C2.4.345 p.1119]
    Vdiv, FpDivide, None, t1 [0b111011101, 0b00, 0b0], native::DIVIDE;
    /// VMAXNM [DDI0553 rB.z §C2.4.370 p.1183]
    Vmaxnm, FpArithmetic, UNCONDITIONAL, t2 [0b111111101, 0b00, 0b0], native::MAXIMUM;
    /// VMINNM [DDI0553 rB.z §C2.4.375 p.1194]
    Vminnm, FpArithmetic, UNCONDITIONAL, t2 [0b111111101, 0b00, 0b1], native::MINIMUM;
    /// VMLA [DDI0553 rB.z §C2.4.379 p.1202]
    Vmla, FpMultiplyAccumulate, None, t2 [0b111011100, 0b00, 0b0], native::chained::<false, false>();
    /// VMLS [DDI0553 rB.z §C2.4.386 p.1215]
    Vmls, FpMultiplyAccumulate, None, t2 [0b111011100, 0b00, 0b1], native::chained::<true, false>();
    /// VNMLA [DDI0553 rB.z §C2.4.419 p.1277]
    Vnmla, FpMultiplyAccumulate, None, t1 [0b111011100, 0b01, 0b1], native::chained::<true, true>();
    /// VNMLS [DDI0553 rB.z §C2.4.420 p.1279]
    Vnmls, FpMultiplyAccumulate, None, t1 [0b111011100, 0b01, 0b0], native::chained::<false, true>();
    /// VFMA [DDI0553 rB.z §C2.4.348 p.1125]
    Vfma, FpMultiplyAccumulate, None, t2 [0b111011101, 0b10, 0b0], native::fused::<false, false>();
    /// VFMS [DDI0553 rB.z §C2.4.352 p.1133]
    Vfms, FpMultiplyAccumulate, None, t2 [0b111011101, 0b10, 0b1], native::fused::<true, false>();
    /// VFNMA [DDI0553 rB.z §C2.4.353 p.1135]
    Vfnma, FpMultiplyAccumulate, None, t1 [0b111011101, 0b01, 0b1], native::fused::<true, true>();
    /// VFNMS [DDI0553 rB.z §C2.4.354 p.1137]
    Vfnms, FpMultiplyAccumulate, None, t1 [0b111011101, 0b01, 0b0], native::fused::<false, true>();
);

/// The instructions of two registers that have no other field: bits 31:23, 21:16, and 7:6 of T1, and the operation's row.
macro_rules! two_registers {
    ($($(#[$doc:meta])+ $name:ident, $class:ident, $case:expr, [$opc0:literal, $opc1:literal, $op:literal], $row:expr;)*) => {
        operations!($(
            $(#[$doc])+
            $name, $class, $case, {
                #[encoding($opc0, Vd: Single<1>[1], $opc1, Vd[4], 0b1010, $op, Vm: Single<1>[1], 0b0, Vm[4])]
                fn t1(Vd: Single<1>, Vm: Single<1>) -> Decoded<Self> {
                    let registers = [Vd.number(), Vm.number()];
                    Ok(Self($row.of(registers)))
                }
            }
        )*);
    };
}

two_registers!(
    /// VSQRT [DDI0553 rB.z §C2.4.478 p.1402]
    Vsqrt, FpDivide, None, [0b111011101, 0b110001, 0b11], native::SQUARE_ROOT;
    /// VRINTR [DDI0553 rB.z §C2.4.460 p.1364]
    Vrintr, FpArithmetic, None, [0b111011101, 0b110110, 0b01], native::ROUND;
    /// VRINTX [DDI0553 rB.z §C2.4.461 p.1366]
    Vrintx, FpArithmetic, None, [0b111011101, 0b110111, 0b01], native::ROUND_EXACT;
    /// VRINTZ [DDI0553 rB.z §C2.4.462 p.1368]
    Vrintz, FpArithmetic, None, [0b111011101, 0b110110, 0b11], native::round_directed(TOWARDS_ZERO);
    /// VRINTA [DDI0553 rB.z §C2.4.456 p.1356]
    Vrinta, FpArithmetic, UNCONDITIONAL, [0b111111101, 0b111000, 0b01], native::round_directed(0b00);
    /// VRINTN [DDI0553 rB.z §C2.4.458 p.1360]
    Vrintn, FpArithmetic, UNCONDITIONAL, [0b111111101, 0b111001, 0b01], native::round_directed(0b01);
    /// VRINTP [DDI0553 rB.z §C2.4.459 p.1362]
    Vrintp, FpArithmetic, UNCONDITIONAL, [0b111111101, 0b111010, 0b01], native::round_directed(0b10);
    /// VRINTM [DDI0553 rB.z §C2.4.457 p.1358]
    Vrintm, FpArithmetic, UNCONDITIONAL, [0b111111101, 0b111011, 0b01], native::round_directed(0b11);
);

/// An integer of 32 bits.
const fn word(signed: Flag) -> Integer {
    if signed.is_set() {
        Integer::S32
    } else {
        Integer::U32
    }
}

/// VCVTA, VCVTN, VCVTP, and VCVTM: bits 21:16 of T1, whose last two are `RM`, the number of the rounding.
macro_rules! directed_conversions {
    ($($(#[$doc:meta])+ $name:ident, $opc1:literal, $rm:literal;)*) => {
        operations!($(
            $(#[$doc])+
            $name, FpArithmetic, UNCONDITIONAL, {
                #[encoding(0b111111101, Vd: Single<1>[1], $opc1, Vd[4], 0b1010, op: Flag[1], 0b1, Vm: Single<1>[1], 0b0, Vm[4])]
                fn t1(Vd: Single<1>, op: Flag, Vm: Single<1>) -> Decoded<Self> {
                    let registers = [Vd.number(), Vm.number()];
                    Ok(Self(native::to_fixed(word(op), 0, $rm).of(registers)))
                }
            }
        )*);
    };
}

directed_conversions!(
    /// VCVTA [DDI0553 rB.z §C2.4.331 p.1090]
    Vcvta, 0b111100, 0b00;
    /// VCVTN [DDI0553 rB.z §C2.4.334 p.1096]
    Vcvtn, 0b111101, 0b01;
    /// VCVTP [DDI0553 rB.z §C2.4.335 p.1098]
    Vcvtp, 0b111110, 0b10;
    /// VCVTM [DDI0553 rB.z §C2.4.333 p.1094]
    Vcvtm, 0b111111, 0b11;
);

operations!(
    /// VCVT (floating-point to integer) [DDI0553 rB.z §C2.4.328 p.1084]
    ///
    /// Towards zero.
    VcvtToInt, FpArithmetic, None, {
        #[encoding(0b111011101, Vd: Single<1>[1], 0b11110, opc2: Flag[1], Vd[4], 0b1010, 0b11, Vm: Single<1>[1], 0b0, Vm[4])]
        fn t1(Vd: Single<1>, opc2: Flag, Vm: Single<1>) -> Decoded<Self> {
            let registers = [Vd.number(), Vm.number()];
            Ok(Self(native::to_fixed(word(opc2), 0, TOWARDS_ZERO).of(registers)))
        }
    }

    /// VCVTR [DDI0553 rB.z §C2.4.336 p.1100]
    Vcvtr, FpArithmetic, None, {
        #[encoding(0b111011101, Vd: Single<1>[1], 0b11110, opc2: Flag[1], Vd[4], 0b1010, 0b01, Vm: Single<1>[1], 0b0, Vm[4])]
        fn t1(Vd: Single<1>, opc2: Flag, Vm: Single<1>) -> Decoded<Self> {
            Ok(Self(native::to_integer(opc2.is_set()).of([Vd.number(), Vm.number()])))
        }
    }

    /// VCVT (integer to floating-point) [DDI0553 rB.z §C2.4.330 p.1088]
    VcvtFromInt, FpArithmetic, None, {
        #[encoding(0b111011101, Vd: Single<1>[1], 0b111000, Vd[4], 0b1010, op: Flag[1], 0b1, Vm: Single<1>[1], 0b0, Vm[4])]
        fn t1(Vd: Single<1>, op: Flag, Vm: Single<1>) -> Decoded<Self> {
            Ok(Self(native::from_integer(op.is_set()).of([Vd.number(), Vm.number()])))
        }
    }

    /// VCVT (between floating-point and fixed-point) [DDI0553 rB.z §C2.4.324 p.1075]
    VcvtFixed, FpArithmetic, None, {
        /// A count of fraction bits below 0 is UNPREDICTABLE [§C2.4.324 p.1076]; its instance converts 16 bits with 32
        /// less `imm4:i` fraction bits, as the M33 does.
        #[encoding(0b111011101, Vd: Single<1>[1], 0b111, op: Flag[1], 0b1, U: Flag[1], Vd[4], 0b1010, sx: Flag[1], 0b1, i: Flag[1], 0b0, imm4: Imm<4>[4])]
        fn t1(Vd: Single<1>, op: Flag, U: Flag, sx: Flag, i: Flag, imm4: Imm<4>) -> Decoded<Self> {
            let esize = if sx.is_set() { 32_u32 } else { 16 };
            let taken = imm4.value() << 1 | i.value();
            let (fract, case) = match esize.checked_sub(taken) {
                Some(fract) => (fract, None),
                None => (32 - taken, Some(Unpredictable::NegativeFractionBits)),
            };
            let integer = match (sx.is_set(), U.is_set()) {
                (false, false) => Integer::S16,
                (false, true) => Integer::U16,
                (true, false) => Integer::S32,
                (true, true) => Integer::U32,
            };
            let row = if op.is_set() {
                native::to_fixed(integer, fract, TOWARDS_ZERO)
            } else {
                native::from_fixed(integer, fract)
            };
            let d = Vd.number();
            Ok(Self(row.of([d, d]).with_case(case)))
        }
    }

    /// VCVTB [DDI0553 rB.z §C2.4.332 p.1092]
    Vcvtb, FpArithmetic, None, {
        #[encoding(0b111011101, Vd: Single<1>[1], 0b11001, op: Flag[1], Vd[4], 0b1010, 0b01, Vm: Single<1>[1], 0b0, Vm[4])]
        fn t1(Vd: Single<1>, op: Flag, Vm: Single<1>) -> Decoded<Self> {
            Ok(Self(half_precision(op, [Vd.number(), Vm.number()], 0)))
        }
    }

    /// VCVTT [DDI0553 rB.z §C2.4.337 p.1102]
    Vcvtt, FpArithmetic, None, {
        #[encoding(0b111011101, Vd: Single<1>[1], 0b11001, op: Flag[1], Vd[4], 0b1010, 0b11, Vm: Single<1>[1], 0b0, Vm[4])]
        fn t1(Vd: Single<1>, op: Flag, Vm: Single<1>) -> Decoded<Self> {
            Ok(Self(half_precision(op, [Vd.number(), Vm.number()], 1)))
        }
    }

    /// VCMP [DDI0553 rB.z §C2.4.317 p.1057]
    Vcmp, FpArithmetic, None, {
        #[encoding(0b111011101, Vd: Single<1>[1], 0b110100, Vd[4], 0b1010, 0b01, Vm: Single<1>[1], 0b0, Vm[4])]
        fn t1(Vd: Single<1>, Vm: Single<1>) -> Decoded<Self> {
            Ok(Self(native::compare(Vd.number(), Some(Vm.number()), false)))
        }

        /// With zero.
        #[encoding(0b111011101, Vd: Single<1>[1], 0b110101, Vd[4], 0b1010, 0b01, z1: ShouldBe<0>[1], 0b0, z2: ShouldBe<0>[4])]
        fn t2(Vd: Single<1>, z1: ShouldBe<0>, z2: ShouldBe<0>) -> Decoded<Self> {
            let _ = (z1, z2);
            Ok(Self(native::compare(Vd.number(), None, false)))
        }
    }

    /// VCMPE [DDI0553 rB.z §C2.4.320 p.1067]
    Vcmpe, FpArithmetic, None, {
        #[encoding(0b111011101, Vd: Single<1>[1], 0b110100, Vd[4], 0b1010, 0b11, Vm: Single<1>[1], 0b0, Vm[4])]
        fn t1(Vd: Single<1>, Vm: Single<1>) -> Decoded<Self> {
            Ok(Self(native::compare(Vd.number(), Some(Vm.number()), true)))
        }

        /// With zero.
        #[encoding(0b111011101, Vd: Single<1>[1], 0b110101, Vd[4], 0b1010, 0b11, z1: ShouldBe<0>[1], 0b0, z2: ShouldBe<0>[4])]
        fn t2(Vd: Single<1>, z1: ShouldBe<0>, z2: ShouldBe<0>) -> Decoded<Self> {
            let _ = (z1, z2);
            Ok(Self(native::compare(Vd.number(), None, true)))
        }
    }
);

/// VCVTB's conversion, or VCVTT's with `top` 1: to half precision if `to_half`, else from it.
const fn half_precision(to_half: Flag, registers: [u32; 2], top: u32) -> FpOperation {
    if to_half.is_set() {
        native::narrow(registers, top)
    } else {
        native::widen(top).of(registers)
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
        // #[gamma::skip(cond.always_true, reason = "a shortcut: a flag that nothing reads may be written")]
        } else if x.flags_read() != Flags::NONE {
            let (s, t) = (x.scratch(), x.scratch());
            x.read_fpscr(s);
            // #[gamma::skip(collection.reverse_array, reason = "four words, written in any order")]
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

    /// FPSCR whole, or its flags alone into APSR's.
    fn facts(&self) -> Facts {
        let whole = native::ROUNDS.or(State::AHP).or(State::CUMULATIVE);
        let rest = self.t.map_or(State::NONE, |_| whole);
        Facts::reading(State::FP_FLAGS.or(rest))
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
            mark: Some(Mark::RefusedFp),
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
const COUNT: usize = 48;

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
    Vadd,
    Vsub,
    Vmul,
    Vnmul,
    Vdiv,
    Vmaxnm,
    Vminnm,
    Vmla,
    Vmls,
    Vnmla,
    Vnmls,
    Vfma,
    Vfms,
    Vfnma,
    Vfnms,
    Vsqrt,
    Vrintr,
    Vrintx,
    Vrintz,
    Vrinta,
    Vrintn,
    Vrintp,
    Vrintm,
    Vcvta,
    Vcvtn,
    Vcvtp,
    Vcvtm,
    VcvtToInt,
    Vcvtr,
    VcvtFromInt,
    VcvtFixed,
    Vcvtb,
    Vcvtt,
    Vcmp,
    Vcmpe,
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
pub static TABLES: Tables<Armv8m> =
    Tables::new(&ENTRIES, &TABLE16, Wide::new(&PLAN, &FIRST, &GROUPS, &POOL));

/// Whether the encoding tables of Armv8.0-M allocate the UNDEFINED word `hw1:hw2` of CP10 or CP11 [DDI0553 rB.z §C2.3.1
/// p.489-501] to an instruction whose decode checks CP10: a word of the tables here, but VLDM's and VSTM's, UNDEFINED
/// with P equal to U alone, which is no addressing mode of theirs [§C2.3.1.2.3 p.500-501]; the double-precision form of
/// a data-processing one, bit 8 of `hw2` set and bit 4 clear [§C2.3.1.1.3 p.491]; and VCVT between the two precisions
/// [§C2.4.323]. VLLDM and VLSTM, P, U, and W 001 of CP10, are none: from Non-secure state they are UNDEFINED before
/// they check CP10 [§C2.4.367 p.1174-1175, §C2.4.368 p.1177-1178]. Nor is VMOV of a lane of 8 or 16 bits, the vector
/// extension's [§C2.4.393 p.1228, §C2.4.402 p.1243].
///
/// With CP10 off, the board raises NOCP for the allocated words alone, and UNDEFINSTR for each other one
/// [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, specs/planned/floating-point/spikes/fp-vectors.md at c819a1fab,
/// "The differences", number 1], the M33's choice where the architecture leaves it to the implementation [§E2.1.229
/// p.2021-2022].
fn is_allocated(hw1: u16, hw2: u16) -> bool {
    const DOUBLE: u16 = 1 << 8;
    const TRANSFER: u16 = 1 << 4;
    // #[gamma::skip(collection.reverse_array, reason = "a set")]
    let lists =
        [&<Vldm as Instruction>::ENTRY, &<Vstm as Instruction>::ENTRY].map(InstructionEntry::name);
    let found = |hw2: u16| {
        let entry = TABLES.lookup32(hw1, hw2).map(|(entry, _)| entry.name());
        entry.is_some_and(|name| !lists.contains(&name))
    };
    let between_precisions = hw1 & 0xFFBF == 0xEEB7 && hw2 & 0x0ED0 == 0x0AC0;
    let double = hw2 & (DOUBLE | TRANSFER) == DOUBLE && found(hw2 & !DOUBLE);
    found(hw2) || double || between_precisions
}

/// The instance of the word `hw1:hw2` of CP10 or CP11: each allocated one ([`is_allocated`]) makes the check, one that
/// doesn't execute CP10's alone ([`Refused`]); any other is UNDEFINED.
pub(crate) fn decode(hw1: u16, hw2: u16) -> Decoded<Instance> {
    let word = u32::from(hw1) << 16 | u32::from(hw2);
    let decoded = TABLES
        .find32(hw1, hw2)
        .ok_or(Decode::Undefined)
        .and_then(|(i, e)| DESCRIBED[i].1[e](word));
    // The encodings t1 and t2.
    let refused = <Refused as Lowered<Emit, Effects, CostClass>>::LOWERINGS;
    match decoded {
        Err(Decode::Undefined) if is_allocated(hw1, hw2) => refused[0](word),
        Err(Decode::Unpredictable) => refused[1](word),
        decoded => decoded,
    }
}
