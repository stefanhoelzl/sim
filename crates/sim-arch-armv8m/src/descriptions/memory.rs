//! Loads and stores: LDR, LDRB, LDRH, LDRSB, LDRSH (immediate, literal, register); STR, STRB, STRH (immediate,
//! register), with the aliases POP and PUSH of one register; LDRD (immediate, literal), STRD (immediate); LDM,
//! LDMDB, STM, STMDB, with POP and PUSH of several. `MemU[]` is an access of any alignment, `MemA[]` one of natural
//! alignment. A writeback of SP checks the stack limit before any access (`ViolatesSPLim`, `RSPCheck`), and a
//! violation accesses nothing, at or above the limit either, the simulator's choice [DDI0553 rB.z §B3.21 p.117]; a load
//! into SP doesn't check, the board's choice [§B3.21 p.116]. The unprivileged forms (LDRT and the others) are
//! unprivileged in every mode [DDI0553 rB.z §E2.1.301 p.2045]: they fault at the core's own registers and access as the
//! privileged ones elsewhere, since with no MPU modeled privilege changes no other access, which the backlog item
//! `A-mpu-enforce` takes. The memory hints (PLD, PLI, and the reserved ones) are NOPs.

use sim::Align;
use sim::desc::{Decode, Decoded, Reg, RegNotPc, encoding, instruction, x86};
use sim::memory::Width;

use super::helpers::SP;
use crate::facts::{self, Access, Facts, Size, SpSource, Transfer};
use crate::fields::{
    Base, BaseNotPc, Destination, Dst, DstPc, Flag, Hint, Imm, Index, RegList, Register, ShouldBe,
    Src, WbBase,
};
use crate::translate::{
    self, Effects, Emitter, Extend, Interworking, Offset, PC_LOAD_ALIGNMENT, Rd,
};
use crate::{Armv8m, CostClass, Unpredictable};

/// The alignment of a single load or store, `MemU[]`: none.
const SINGLE: Align = Align::Any;

/// The alignment of each word of a dual or multiple load or store, `MemA[]`: a word's.
pub(super) const SEVERAL: Align = Align::Natural;

/// The width and extension of a single load.
type Shape = (Width, Extend);

/// A base register where 15 is another instruction or UNDEFINED: a SEE of the literal form, a memory hint, or the
/// UNDEFINED base of a store.
fn base(n: impl Register) -> Decoded<RegNotPc> {
    RegNotPc::new(n.number()).ok_or(Decode::Undefined)
}

/// `imm32` added (`add`) or subtracted, as a displacement.
pub(super) const fn signed(imm32: u32, add: bool) -> i32 {
    if add {
        imm32.cast_signed()
    } else {
        imm32.wrapping_neg().cast_signed()
    }
}

/// An immediate form: `[Rn, #offset]`, pre-indexed `[Rn, #offset]!`, or post-indexed `[Rn], #offset`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Indexed {
    /// The base.
    n: RegNotPc,
    /// `imm32`, added or subtracted.
    offset: i32,
    /// Whether the address is the offset one.
    index: bool,
    /// Whether the base takes the offset address.
    wback: bool,
}

impl Indexed {
    /// The form of the bits `P`, `U`, `W` (`index`, `add`, `wback`) and `imm32` on `n`.
    const fn new(n: RegNotPc, imm32: u32, (index, add, wback): (u32, u32, u32)) -> Self {
        Self {
            n,
            offset: signed(imm32, add == 1),
            index: index == 1,
            wback: wback == 1,
        }
    }

    /// The case of a writeback into the transfer register `t`, which the M33 resolves [100230 r1p0-08 §C.11
    /// p.126-127].
    fn case(self, t: u32) -> Option<Unpredictable> {
        (self.wback && self.n.number() == t).then_some(Unpredictable::BaseIsTransfer)
    }

    /// The address of the access into a scratch register: `index` the offset address, else the base.
    fn emit(self, x: &mut Emitter) -> Rd {
        let base = x.reg(self.n.into());
        x.address(base, Offset::Imm(if self.index { self.offset } else { 0 }))
    }

    /// The address of the access as a base of several words: `index` the offset address, else the base.
    const fn first(self) -> translate::Base {
        translate::Base::Reg(self.n, if self.index { self.offset } else { 0 })
    }

    /// The base's new value of a writeback form, in a scratch register: the offset address.
    fn offset_address(self, x: &mut Emitter) -> Option<(RegNotPc, Rd)> {
        if !self.wback {
            return None;
        }
        let base = x.reg(self.n.into());
        Some((self.n, x.address(base, Offset::Imm(self.offset))))
    }

    /// Whether it writes SP back, with the stack limit's check.
    const fn writes_sp(self) -> bool {
        self.wback && self.n.number() == 13
    }

    /// The stack limit's check of a writeback of SP, before the access: of the offset address, the value written
    /// (`ViolatesSPLim` of `offset_addr` [DDI0553 rB.z §C2.4.78 p.669 lines 6-12, §C2.4.224 p.913 lines 6-17]).
    fn sp_limit(self, x: &mut Emitter) {
        if self.writes_sp() {
            let base = x.reg(self.n.into());
            let value = x.address(base, Offset::Imm(self.offset));
            x.sp_limit(value);
            x.free(value);
        }
    }
}

/// Where a single access goes.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Address {
    /// An immediate form.
    Imm(Indexed),
    /// `[Rn, Rm, LSL #shift]`.
    Reg {
        /// The base.
        n: RegNotPc,
        /// The index.
        m: RegNotPc,
        /// The shift, 0 to 3.
        shift: u8,
    },
    /// `[PC, #offset]`: `Align(PC, 4)` plus or minus `imm32`.
    Literal {
        /// `imm32`, added or subtracted.
        offset: i32,
    },
}

impl Address {
    /// The immediate forms of the bits `P`, `U`, `W` (`index`, `add`, `wback`) and `imm32` on `n`.
    const fn imm(n: RegNotPc, imm32: u32, puw: (u32, u32, u32)) -> Self {
        Self::Imm(Indexed::new(n, imm32, puw))
    }

    /// The offset form `[Rn, #imm32]`.
    const fn offset(n: RegNotPc, imm32: u32) -> Self {
        Self::imm(n, imm32, (1, 1, 0))
    }

    /// The register form `[Rn, Rm, LSL #shift]`.
    const fn reg(n: RegNotPc, m: RegNotPc, shift: u32) -> Self {
        Self::Reg {
            n,
            m,
            shift: (shift & 0b11) as u8,
        }
    }

    /// The literal form of `U` and `imm32`.
    const fn literal(add: u32, imm32: u32) -> Self {
        Self::Literal {
            offset: signed(imm32, add == 1),
        }
    }

    /// The case of a writeback into the transfer register `t`, which the M33 resolves [100230 r1p0-08 §C.11
    /// p.126-127].
    fn case(self, t: u32) -> Option<Unpredictable> {
        match self {
            Self::Imm(indexed) => indexed.case(t),
            Self::Reg { .. } | Self::Literal { .. } => None,
        }
    }

    /// The address of the access into a scratch register.
    fn emit(self, x: &mut Emitter) -> Rd {
        match self {
            Self::Imm(indexed) => indexed.emit(x),
            Self::Reg { n, m, shift } => {
                let (base, index) = (x.reg(n.into()), x.reg(m.into()));
                x.address(base, Offset::Index(index, shift))
            }
            Self::Literal { offset } => {
                let a = x.scratch();
                let address = (x.pc().wrapping_add(4) & !3).wrapping_add_signed(offset);
                x86!(x; mov Rd(a.id()), address.cast_signed());
                a
            }
        }
    }

    /// The base's new value of a writeback form, in a scratch register: the offset address.
    fn offset_address(self, x: &mut Emitter) -> Option<(RegNotPc, Rd)> {
        match self {
            Self::Imm(indexed) => indexed.offset_address(x),
            Self::Reg { .. } | Self::Literal { .. } => None,
        }
    }

    /// The stack limit's check of a writeback of SP, before the access ([`Indexed::sp_limit`]).
    fn sp_limit(self, x: &mut Emitter) {
        if let Self::Imm(indexed) = self {
            indexed.sp_limit(x);
        }
    }

    /// Whether it writes SP back, with the stack limit's check.
    const fn writes_sp(self) -> bool {
        matches!(self, Self::Imm(indexed) if indexed.writes_sp())
    }

    /// The access of `transfer` at this address, of the alignment `align`.
    fn access(self, transfer: Transfer, align: Align) -> Access {
        let (base, offset, writeback, post) = match self {
            Self::Imm(i) => (
                facts::Base::Register(i.n.number()),
                facts::Offset::Immediate(i.offset),
                i.wback,
                !i.index,
            ),
            Self::Reg { n, m, shift } => (
                facts::Base::Register(n.number()),
                facts::Offset::Index {
                    register: m.number(),
                    shift: u32::from(shift),
                },
                false,
                false,
            ),
            Self::Literal { offset } => (
                facts::Base::Pc,
                facts::Offset::Immediate(offset),
                false,
                false,
            ),
        };
        Access {
            transfer,
            exclusive: false,
            align,
            base,
            offset,
            writeback,
            post,
        }
    }
}

/// The arguments of a single load: its transfer register, which may be the pc, and its address.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Load {
    t: RegNotPc,
    to_pc: bool,
    address: Address,
    /// The UNPREDICTABLE case of the encoding, which the core model resolves.
    case: Option<Unpredictable>,
}

impl Load {
    /// The load into the destination `t`, or the pc where `to_pc` ([`Destination::destination`]), from `address`, its
    /// writeback into `t` a case: the base is never the pc.
    fn new((t, to_pc): (RegNotPc, bool), address: Address) -> Self {
        Self {
            t,
            to_pc,
            address,
            case: if to_pc {
                None
            } else {
                address.case(t.number())
            },
        }
    }

    /// The load of a byte or a halfword into `rt`: 13 UNPREDICTABLE [DDI0553 rB.z §C2.4.81 p.675]; 15 is a memory
    /// hint, whose pattern fixes more bits and decodes it first, else UNPREDICTABLE too.
    fn narrow(rt: impl Register, address: Address) -> Decoded<Self> {
        let t = rt.not_sp_or_pc()?;
        Ok(Self::new((t, false), address))
    }

    /// The register forms: `m IN {13,15}` UNPREDICTABLE; `n` 15 is the literal form, the encodings' SEE, which the
    /// tables give the literal form.
    fn register(rn: BaseNotPc, (imm2, rm): (Imm<2>, Index<4>)) -> Decoded<Address> {
        let m = rm.not_sp_or_pc()?;
        Ok(Address::reg(rn.reg(), m, imm2.value()))
    }

    /// The access of `(width, extend)`, then the base's writeback, then the transfer register: with writeback into it,
    /// the loaded value stays [100230 r1p0-08 §C.11 p.126]. A load of the pc is `LoadWritePC`, its address tested
    /// where the core doesn't execute an unaligned one.
    fn emit(self, x: &mut Emitter, (width, extend): Shape) {
        self.address.sp_limit(x);
        let a = self.address.emit(x);
        let data = x.load(width, extend, SINGLE, a);
        let written = self.address.offset_address(x);
        if self.to_pc {
            let at = match (self.address, written) {
                (Address::Imm(Indexed { index: true, .. }), Some((_, offset))) => offset,
                _ => self.address.emit(x),
            };
            x.unless_aligned_pc_load(at);
        }
        if let Some((n, value)) = written {
            x.write(n, value);
        }
        if self.to_pc {
            x.branch_indirect(data, Interworking::Bx);
        } else {
            x.write(self.t, data);
        }
    }

    fn effects(self) -> Effects {
        Effects {
            memory: true,
            case: self.case,
            writes_pc: self.to_pc,
            stack_limit: self.address.writes_sp(),
            ..Effects::default()
        }
    }

    /// The facts of the load of `(width, _)`: a load of the pc, from an address that must be a multiple of 4 where
    /// the core doesn't execute another ([`Emitter::unless_aligned_pc_load`]), or a load into SP.
    fn facts(self, (width, _): Shape) -> Facts {
        let facts = Facts::accessing(self.address.access(Transfer::load(width), SINGLE));
        let facts = if self.to_pc {
            Facts {
                pc_load: Some(PC_LOAD_ALIGNMENT),
                ..facts
            }
        } else if self.t.number() == 13 {
            Facts {
                sp_write: Some(SpSource::Memory),
                ..facts
            }
        } else {
            facts
        };
        facts.with_stack()
    }
}

/// The arguments of a single store: its source register and its address.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Store {
    t: RegNotPc,
    address: Address,
    /// The UNPREDICTABLE case of the encoding, which the core model resolves.
    case: Option<Unpredictable>,
}

impl Store {
    /// The store of `t` at `address`, its writeback of `t` a case.
    fn new(t: RegNotPc, address: Address) -> Self {
        Self {
            t,
            address,
            case: address.case(t.number()),
        }
    }

    /// The store of a byte or a halfword of `rt`: 13 or 15 UNPREDICTABLE [DDI0553 rB.z §C2.4.226 p.916].
    fn narrow(rt: Src<4>, address: Address) -> Decoded<Self> {
        let t = rt.not_sp_or_pc()?;
        Ok(Self::new(t, address))
    }

    /// The register forms: `n` 15 UNDEFINED, `m IN {13,15}` UNPREDICTABLE [DDI0553 rB.z §C2.4.225 p.914].
    fn register(rn: Base<4>, (imm2, rm): (Imm<2>, Index<4>)) -> Decoded<Address> {
        let n = base(rn)?;
        let m = rm.not_sp_or_pc()?;
        Ok(Address::reg(n, m, imm2.value()))
    }

    /// The access, then the base's writeback: with writeback of the stored register, its initial value is stored
    /// [100230 r1p0-08 §C.11 p.127].
    fn emit(self, x: &mut Emitter, width: Width) {
        self.address.sp_limit(x);
        let a = self.address.emit(x);
        let value = x.reg(self.t.into());
        x.store(width, SINGLE, a, value);
        if let Some((n, value)) = self.address.offset_address(x) {
            x.write(n, value);
        }
    }

    fn effects(self) -> Effects {
        Effects {
            memory: true,
            writes_memory: true,
            stack_limit: self.address.writes_sp(),
            case: self.case,
            ..Effects::default()
        }
    }

    /// The facts of the store of `width`.
    fn facts(self, width: Width) -> Facts {
        let access = self.address.access(Transfer::store(width), SINGLE);
        Facts::accessing(access).with_stack()
    }
}

/// The 32-bit immediate forms with `P`, `U`, `W` of LDR, LDRB, LDRH, LDRSB, LDRSH, STR, STRB, STRH: P and W 0
/// UNDEFINED; P, U 1 and W 0 the unprivileged form (SEE LDRT and the others [DDI0553 rB.z §C2.4.78 p.667]), whose
/// pattern fixes more bits and decodes it first.
fn indexed(rn: WbBase<4>, imm8: Imm<8>, (p, u, w): (Flag, Flag, Flag)) -> Decoded<Address> {
    let n = base(rn)?;
    if !w.is_set() && !p.is_set() {
        return Err(Decode::Undefined);
    }
    Ok(Address::imm(
        n,
        imm8.value(),
        (p.value(), u.value(), w.value()),
    ))
}

/// The `T3` form of a narrow load (`P`, `U`, `W`): `Rt` 15 with P 1 and U, W 0 is a memory hint; `Rt` 15 with W 1
/// UNPREDICTABLE [DDI0553 rB.z §C2.4.81 p.676], which [`Load::narrow`] rejects.
fn narrow_indexed(
    rt: Dst<4>,
    rn: WbBase<4>,
    imm8: Imm<8>,
    puw: (Flag, Flag, Flag),
) -> Decoded<Load> {
    Load::narrow(rt, indexed(rn, imm8, puw)?)
}

/// LDR (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrImm(Load);

impl LdrImm {
    /// A word: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W32, Extend::Zero);
}

/// LDR (immediate) [DDI0553 rB.z §C2.4.78 p.667]
#[instruction(isa = Armv8m)]
impl LdrImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b01101, imm5: Imm<5>[5], Rn: Base<3>[3], Rt: Dst<3>[3])]
    fn t1(imm5: Imm<5>, Rn: Base<3>, Rt: Dst<3>) -> Decoded<Self> {
        Ok(Self(Load::new(
            (Rt.reg(), false),
            Address::offset(Rn.reg(), imm5.value() << 2),
        )))
    }

    #[encoding(0b10011, Rt: Dst<3>[3], imm8: Imm<8>[8])]
    fn t2(Rt: Dst<3>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self(Load::new(
            (Rt.reg(), false),
            Address::offset(SP, imm8.value() << 2),
        )))
    }

    #[encoding(0b111110001101, Rn: Base<4>[4], Rt: DstPc[4], imm12: Imm<12>[12])]
    fn t3(Rn: Base<4>, Rt: DstPc, imm12: Imm<12>) -> Decoded<Self> {
        let address = Address::offset(base(Rn)?, imm12.value());
        Ok(Self(Load::new(Rt.destination(), address)))
    }

    /// POP of one register is its form of SP plus 4, post-indexed.
    #[encoding(0b111110000101, Rn: WbBase<4>[4], Rt: DstPc[4], 0b1, P: Flag[1], U: Flag[1], W: Flag[1], imm8: Imm<8>[8])]
    fn t4(Rn: WbBase<4>, Rt: DstPc, P: Flag, U: Flag, W: Flag, imm8: Imm<8>) -> Decoded<Self> {
        let address = indexed(Rn, imm8, (P, U, W))?;
        Ok(Self(Load::new(Rt.destination(), address)))
    }
}

/// LDR (literal).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrLit(Load);

impl LdrLit {
    /// A word: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W32, Extend::Zero);
}

/// LDR (literal) [DDI0553 rB.z §C2.4.79 p.671]
#[instruction(isa = Armv8m)]
impl LdrLit {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b01001, Rt: Dst<3>[3], imm8: Imm<8>[8])]
    fn t1(Rt: Dst<3>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self(Load::new(
            (Rt.reg(), false),
            Address::literal(1, imm8.value() << 2),
        )))
    }

    #[encoding(0b11111000, U: Flag[1], 0b1011111, Rt: DstPc[4], imm12: Imm<12>[12])]
    fn t2(U: Flag, Rt: DstPc, imm12: Imm<12>) -> Decoded<Self> {
        let address = Address::literal(U.value(), imm12.value());
        Ok(Self(Load::new(Rt.destination(), address)))
    }
}

/// LDR (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrReg(Load);

impl LdrReg {
    /// A word: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W32, Extend::Zero);
}

/// LDR (register) [DDI0553 rB.z §C2.4.80 p.673]
#[instruction(isa = Armv8m)]
impl LdrReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b0101100, Rm: Index<3>[3], Rn: Base<3>[3], Rt: Dst<3>[3])]
    fn t1(Rm: Index<3>, Rn: Base<3>, Rt: Dst<3>) -> Decoded<Self> {
        Ok(Self(Load::new(
            (Rt.reg(), false),
            Address::reg(Rn.reg(), Rm.reg(), 0),
        )))
    }

    #[encoding(0b111110000101, Rn: BaseNotPc[4] != 0b1111, Rt: DstPc[4], 0b000000, imm2: Imm<2>[2], Rm: Index<4>[4])]
    fn t2(Rn: BaseNotPc, Rt: DstPc, imm2: Imm<2>, Rm: Index<4>) -> Decoded<Self> {
        let address = Load::register(Rn, (imm2, Rm))?;
        Ok(Self(Load::new(Rt.destination(), address)))
    }
}

/// LDRB (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrbImm(Load);

impl LdrbImm {
    /// A byte, zero-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W8, Extend::Zero);
}

/// LDRB (immediate) [DDI0553 rB.z §C2.4.81 p.675]
#[instruction(isa = Armv8m)]
impl LdrbImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b01111, imm5: Imm<5>[5], Rn: Base<3>[3], Rt: Dst<3>[3])]
    fn t1(imm5: Imm<5>, Rn: Base<3>, Rt: Dst<3>) -> Decoded<Self> {
        Ok(Self(Load::new(
            (Rt.reg(), false),
            Address::offset(Rn.reg(), imm5.value()),
        )))
    }

    #[encoding(0b111110001001, Rn: Base<4>[4], Rt: Dst<4>[4], imm12: Imm<12>[12])]
    fn t2(Rn: Base<4>, Rt: Dst<4>, imm12: Imm<12>) -> Decoded<Self> {
        Load::narrow(Rt, Address::offset(base(Rn)?, imm12.value())).map(Self)
    }

    #[encoding(0b111110000001, Rn: WbBase<4>[4], Rt: Dst<4>[4], 0b1, P: Flag[1], U: Flag[1], W: Flag[1], imm8: Imm<8>[8])]
    fn t3(Rn: WbBase<4>, Rt: Dst<4>, P: Flag, U: Flag, W: Flag, imm8: Imm<8>) -> Decoded<Self> {
        narrow_indexed(Rt, Rn, imm8, (P, U, W)).map(Self)
    }
}

/// LDRB (literal).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrbLit(Load);

impl LdrbLit {
    /// A byte, zero-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W8, Extend::Zero);
}

/// LDRB (literal) [DDI0553 rB.z §C2.4.82 p.678]
#[instruction(isa = Armv8m)]
impl LdrbLit {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b11111000, U: Flag[1], 0b0011111, Rt: Dst<4>[4], imm12: Imm<12>[12])]
    fn t1(U: Flag, Rt: Dst<4>, imm12: Imm<12>) -> Decoded<Self> {
        Load::narrow(Rt, Address::literal(U.value(), imm12.value())).map(Self)
    }
}

/// LDRB (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrbReg(Load);

impl LdrbReg {
    /// A byte, zero-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W8, Extend::Zero);
}

/// LDRB (register) [DDI0553 rB.z §C2.4.83 p.680]
#[instruction(isa = Armv8m)]
impl LdrbReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b0101110, Rm: Index<3>[3], Rn: Base<3>[3], Rt: Dst<3>[3])]
    fn t1(Rm: Index<3>, Rn: Base<3>, Rt: Dst<3>) -> Decoded<Self> {
        Ok(Self(Load::new(
            (Rt.reg(), false),
            Address::reg(Rn.reg(), Rm.reg(), 0),
        )))
    }

    #[encoding(0b111110000001, Rn: BaseNotPc[4] != 0b1111, Rt: Dst<4>[4], 0b000000, imm2: Imm<2>[2], Rm: Index<4>[4])]
    fn t2(Rn: BaseNotPc, Rt: Dst<4>, imm2: Imm<2>, Rm: Index<4>) -> Decoded<Self> {
        Load::narrow(Rt, Load::register(Rn, (imm2, Rm))?).map(Self)
    }
}

/// LDRH (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrhImm(Load);

impl LdrhImm {
    /// A halfword, zero-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W16, Extend::Zero);
}

/// LDRH (immediate) [DDI0553 rB.z §C2.4.90 p.690]
#[instruction(isa = Armv8m)]
impl LdrhImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b10001, imm5: Imm<5>[5], Rn: Base<3>[3], Rt: Dst<3>[3])]
    fn t1(imm5: Imm<5>, Rn: Base<3>, Rt: Dst<3>) -> Decoded<Self> {
        Ok(Self(Load::new(
            (Rt.reg(), false),
            Address::offset(Rn.reg(), imm5.value() << 1),
        )))
    }

    #[encoding(0b111110001011, Rn: Base<4>[4], Rt: Dst<4>[4], imm12: Imm<12>[12])]
    fn t2(Rn: Base<4>, Rt: Dst<4>, imm12: Imm<12>) -> Decoded<Self> {
        Load::narrow(Rt, Address::offset(base(Rn)?, imm12.value())).map(Self)
    }

    #[encoding(0b111110000011, Rn: WbBase<4>[4], Rt: Dst<4>[4], 0b1, P: Flag[1], U: Flag[1], W: Flag[1], imm8: Imm<8>[8])]
    fn t3(Rn: WbBase<4>, Rt: Dst<4>, P: Flag, U: Flag, W: Flag, imm8: Imm<8>) -> Decoded<Self> {
        narrow_indexed(Rt, Rn, imm8, (P, U, W)).map(Self)
    }
}

/// LDRH (literal).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrhLit(Load);

impl LdrhLit {
    /// A halfword, zero-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W16, Extend::Zero);
}

/// LDRH (literal) [DDI0553 rB.z §C2.4.91 p.693]
#[instruction(isa = Armv8m)]
impl LdrhLit {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b11111000, U: Flag[1], 0b0111111, Rt: Dst<4>[4], imm12: Imm<12>[12])]
    fn t1(U: Flag, Rt: Dst<4>, imm12: Imm<12>) -> Decoded<Self> {
        Load::narrow(Rt, Address::literal(U.value(), imm12.value())).map(Self)
    }
}

/// LDRH (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrhReg(Load);

impl LdrhReg {
    /// A halfword, zero-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W16, Extend::Zero);
}

/// LDRH (register) [DDI0553 rB.z §C2.4.92 p.695]
#[instruction(isa = Armv8m)]
impl LdrhReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b0101101, Rm: Index<3>[3], Rn: Base<3>[3], Rt: Dst<3>[3])]
    fn t1(Rm: Index<3>, Rn: Base<3>, Rt: Dst<3>) -> Decoded<Self> {
        Ok(Self(Load::new(
            (Rt.reg(), false),
            Address::reg(Rn.reg(), Rm.reg(), 0),
        )))
    }

    #[encoding(0b111110000011, Rn: BaseNotPc[4] != 0b1111, Rt: Dst<4>[4], 0b000000, imm2: Imm<2>[2], Rm: Index<4>[4])]
    fn t2(Rn: BaseNotPc, Rt: Dst<4>, imm2: Imm<2>, Rm: Index<4>) -> Decoded<Self> {
        Load::narrow(Rt, Load::register(Rn, (imm2, Rm))?).map(Self)
    }
}

/// LDRSB (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrsbImm(Load);

impl LdrsbImm {
    /// A byte, sign-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W8, Extend::Sign);
}

/// LDRSB (immediate) [DDI0553 rB.z §C2.4.94 p.698]
#[instruction(isa = Armv8m)]
impl LdrsbImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b111110011001, Rn: Base<4>[4], Rt: Dst<4>[4], imm12: Imm<12>[12])]
    fn t1(Rn: Base<4>, Rt: Dst<4>, imm12: Imm<12>) -> Decoded<Self> {
        Load::narrow(Rt, Address::offset(base(Rn)?, imm12.value())).map(Self)
    }

    #[encoding(0b111110010001, Rn: WbBase<4>[4], Rt: Dst<4>[4], 0b1, P: Flag[1], U: Flag[1], W: Flag[1], imm8: Imm<8>[8])]
    fn t2(Rn: WbBase<4>, Rt: Dst<4>, P: Flag, U: Flag, W: Flag, imm8: Imm<8>) -> Decoded<Self> {
        narrow_indexed(Rt, Rn, imm8, (P, U, W)).map(Self)
    }
}

/// LDRSB (literal).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrsbLit(Load);

impl LdrsbLit {
    /// A byte, sign-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W8, Extend::Sign);
}

/// LDRSB (literal) [DDI0553 rB.z §C2.4.95 p.700]
#[instruction(isa = Armv8m)]
impl LdrsbLit {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b11111001, U: Flag[1], 0b0011111, Rt: Dst<4>[4], imm12: Imm<12>[12])]
    fn t1(U: Flag, Rt: Dst<4>, imm12: Imm<12>) -> Decoded<Self> {
        Load::narrow(Rt, Address::literal(U.value(), imm12.value())).map(Self)
    }
}

/// LDRSB (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrsbReg(Load);

impl LdrsbReg {
    /// A byte, sign-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W8, Extend::Sign);
}

/// LDRSB (register) [DDI0553 rB.z §C2.4.96 p.702]
#[instruction(isa = Armv8m)]
impl LdrsbReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b0101011, Rm: Index<3>[3], Rn: Base<3>[3], Rt: Dst<3>[3])]
    fn t1(Rm: Index<3>, Rn: Base<3>, Rt: Dst<3>) -> Decoded<Self> {
        Ok(Self(Load::new(
            (Rt.reg(), false),
            Address::reg(Rn.reg(), Rm.reg(), 0),
        )))
    }

    #[encoding(0b111110010001, Rn: BaseNotPc[4] != 0b1111, Rt: Dst<4>[4], 0b000000, imm2: Imm<2>[2], Rm: Index<4>[4])]
    fn t2(Rn: BaseNotPc, Rt: Dst<4>, imm2: Imm<2>, Rm: Index<4>) -> Decoded<Self> {
        Load::narrow(Rt, Load::register(Rn, (imm2, Rm))?).map(Self)
    }
}

/// LDRSH (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrshImm(Load);

impl LdrshImm {
    /// A halfword, sign-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W16, Extend::Sign);
}

/// LDRSH (immediate) [DDI0553 rB.z §C2.4.98 p.705]
#[instruction(isa = Armv8m)]
impl LdrshImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b111110011011, Rn: Base<4>[4], Rt: Dst<4>[4], imm12: Imm<12>[12])]
    fn t1(Rn: Base<4>, Rt: Dst<4>, imm12: Imm<12>) -> Decoded<Self> {
        Load::narrow(Rt, Address::offset(base(Rn)?, imm12.value())).map(Self)
    }

    #[encoding(0b111110010011, Rn: WbBase<4>[4], Rt: Dst<4>[4], 0b1, P: Flag[1], U: Flag[1], W: Flag[1], imm8: Imm<8>[8])]
    fn t2(Rn: WbBase<4>, Rt: Dst<4>, P: Flag, U: Flag, W: Flag, imm8: Imm<8>) -> Decoded<Self> {
        narrow_indexed(Rt, Rn, imm8, (P, U, W)).map(Self)
    }
}

/// LDRSH (literal).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrshLit(Load);

impl LdrshLit {
    /// A halfword, sign-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W16, Extend::Sign);
}

/// LDRSH (literal) [DDI0553 rB.z §C2.4.99 p.707]
#[instruction(isa = Armv8m)]
impl LdrshLit {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b11111001, U: Flag[1], 0b0111111, Rt: Dst<4>[4], imm12: Imm<12>[12])]
    fn t1(U: Flag, Rt: Dst<4>, imm12: Imm<12>) -> Decoded<Self> {
        Load::narrow(Rt, Address::literal(U.value(), imm12.value())).map(Self)
    }
}

/// LDRSH (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrshReg(Load);

impl LdrshReg {
    /// A halfword, sign-extended: the shape `emit` and `facts` read.
    const SHAPE: Shape = (Width::W16, Extend::Sign);
}

/// LDRSH (register) [DDI0553 rB.z §C2.4.100 p.709]
#[instruction(isa = Armv8m)]
impl LdrshReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::SHAPE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::SHAPE)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b0101111, Rm: Index<3>[3], Rn: Base<3>[3], Rt: Dst<3>[3])]
    fn t1(Rm: Index<3>, Rn: Base<3>, Rt: Dst<3>) -> Decoded<Self> {
        Ok(Self(Load::new(
            (Rt.reg(), false),
            Address::reg(Rn.reg(), Rm.reg(), 0),
        )))
    }

    #[encoding(0b111110010011, Rn: BaseNotPc[4] != 0b1111, Rt: Dst<4>[4], 0b000000, imm2: Imm<2>[2], Rm: Index<4>[4])]
    fn t2(Rn: BaseNotPc, Rt: Dst<4>, imm2: Imm<2>, Rm: Index<4>) -> Decoded<Self> {
        Load::narrow(Rt, Load::register(Rn, (imm2, Rm))?).map(Self)
    }
}

/// STR (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrImm(Store);

impl StrImm {
    /// A word: the width `emit` and `facts` read.
    const WIDTH: Width = Width::W32;
}

/// STR (immediate) [DDI0553 rB.z §C2.4.224 p.911]
#[instruction(isa = Armv8m)]
impl StrImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::WIDTH);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::WIDTH)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b01100, imm5: Imm<5>[5], Rn: Base<3>[3], Rt: Src<3>[3])]
    fn t1(imm5: Imm<5>, Rn: Base<3>, Rt: Src<3>) -> Decoded<Self> {
        Ok(Self(Store::new(
            Rt.reg(),
            Address::offset(Rn.reg(), imm5.value() << 2),
        )))
    }

    #[encoding(0b10010, Rt: Src<3>[3], imm8: Imm<8>[8])]
    fn t2(Rt: Src<3>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self(Store::new(
            Rt.reg(),
            Address::offset(SP, imm8.value() << 2),
        )))
    }

    #[encoding(0b111110001100, Rn: Base<4>[4], Rt: Src<4>[4], imm12: Imm<12>[12])]
    fn t3(Rn: Base<4>, Rt: Src<4>, imm12: Imm<12>) -> Decoded<Self> {
        let n = base(Rn)?;
        Ok(Self(Store::new(
            Rt.not_pc()?,
            Address::offset(n, imm12.value()),
        )))
    }

    /// PUSH of one register is its form of SP minus 4, pre-indexed with writeback.
    #[encoding(0b111110000100, Rn: WbBase<4>[4], Rt: Src<4>[4], 0b1, P: Flag[1], U: Flag[1], W: Flag[1], imm8: Imm<8>[8])]
    fn t4(Rn: WbBase<4>, Rt: Src<4>, P: Flag, U: Flag, W: Flag, imm8: Imm<8>) -> Decoded<Self> {
        let address = indexed(Rn, imm8, (P, U, W))?;
        Ok(Self(Store::new(Rt.not_pc()?, address)))
    }
}

/// STR (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrReg(Store);

impl StrReg {
    /// A word: the width `emit` and `facts` read.
    const WIDTH: Width = Width::W32;
}

/// STR (register) [DDI0553 rB.z §C2.4.225 p.914]
#[instruction(isa = Armv8m)]
impl StrReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::WIDTH);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::WIDTH)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b0101000, Rm: Index<3>[3], Rn: Base<3>[3], Rt: Src<3>[3])]
    fn t1(Rm: Index<3>, Rn: Base<3>, Rt: Src<3>) -> Decoded<Self> {
        Ok(Self(Store::new(
            Rt.reg(),
            Address::reg(Rn.reg(), Rm.reg(), 0),
        )))
    }

    #[encoding(0b111110000100, Rn: Base<4>[4], Rt: Src<4>[4], 0b000000, imm2: Imm<2>[2], Rm: Index<4>[4])]
    fn t2(Rn: Base<4>, Rt: Src<4>, imm2: Imm<2>, Rm: Index<4>) -> Decoded<Self> {
        let address = Store::register(Rn, (imm2, Rm))?;
        Ok(Self(Store::new(Rt.not_pc()?, address)))
    }
}

/// STRB (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrbImm(Store);

impl StrbImm {
    /// A byte: the width `emit` and `facts` read.
    const WIDTH: Width = Width::W8;
}

/// STRB (immediate) [DDI0553 rB.z §C2.4.226 p.916]
#[instruction(isa = Armv8m)]
impl StrbImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::WIDTH);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::WIDTH)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b01110, imm5: Imm<5>[5], Rn: Base<3>[3], Rt: Src<3>[3])]
    fn t1(imm5: Imm<5>, Rn: Base<3>, Rt: Src<3>) -> Decoded<Self> {
        Ok(Self(Store::new(
            Rt.reg(),
            Address::offset(Rn.reg(), imm5.value()),
        )))
    }

    #[encoding(0b111110001000, Rn: Base<4>[4], Rt: Src<4>[4], imm12: Imm<12>[12])]
    fn t2(Rn: Base<4>, Rt: Src<4>, imm12: Imm<12>) -> Decoded<Self> {
        Store::narrow(Rt, Address::offset(base(Rn)?, imm12.value())).map(Self)
    }

    #[encoding(0b111110000000, Rn: WbBase<4>[4], Rt: Src<4>[4], 0b1, P: Flag[1], U: Flag[1], W: Flag[1], imm8: Imm<8>[8])]
    fn t3(Rn: WbBase<4>, Rt: Src<4>, P: Flag, U: Flag, W: Flag, imm8: Imm<8>) -> Decoded<Self> {
        Store::narrow(Rt, indexed(Rn, imm8, (P, U, W))?).map(Self)
    }
}

/// STRB (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrbReg(Store);

impl StrbReg {
    /// A byte: the width `emit` and `facts` read.
    const WIDTH: Width = Width::W8;
}

/// STRB (register) [DDI0553 rB.z §C2.4.227 p.919]
#[instruction(isa = Armv8m)]
impl StrbReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::WIDTH);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::WIDTH)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b0101010, Rm: Index<3>[3], Rn: Base<3>[3], Rt: Src<3>[3])]
    fn t1(Rm: Index<3>, Rn: Base<3>, Rt: Src<3>) -> Decoded<Self> {
        Ok(Self(Store::new(
            Rt.reg(),
            Address::reg(Rn.reg(), Rm.reg(), 0),
        )))
    }

    #[encoding(0b111110000000, Rn: Base<4>[4], Rt: Src<4>[4], 0b000000, imm2: Imm<2>[2], Rm: Index<4>[4])]
    fn t2(Rn: Base<4>, Rt: Src<4>, imm2: Imm<2>, Rm: Index<4>) -> Decoded<Self> {
        Store::narrow(Rt, Store::register(Rn, (imm2, Rm))?).map(Self)
    }
}

/// STRH (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrhImm(Store);

impl StrhImm {
    /// A halfword: the width `emit` and `facts` read.
    const WIDTH: Width = Width::W16;
}

/// STRH (immediate) [DDI0553 rB.z §C2.4.233 p.930]
#[instruction(isa = Armv8m)]
impl StrhImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::WIDTH);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::WIDTH)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b10000, imm5: Imm<5>[5], Rn: Base<3>[3], Rt: Src<3>[3])]
    fn t1(imm5: Imm<5>, Rn: Base<3>, Rt: Src<3>) -> Decoded<Self> {
        Ok(Self(Store::new(
            Rt.reg(),
            Address::offset(Rn.reg(), imm5.value() << 1),
        )))
    }

    #[encoding(0b111110001010, Rn: Base<4>[4], Rt: Src<4>[4], imm12: Imm<12>[12])]
    fn t2(Rn: Base<4>, Rt: Src<4>, imm12: Imm<12>) -> Decoded<Self> {
        Store::narrow(Rt, Address::offset(base(Rn)?, imm12.value())).map(Self)
    }

    #[encoding(0b111110000010, Rn: WbBase<4>[4], Rt: Src<4>[4], 0b1, P: Flag[1], U: Flag[1], W: Flag[1], imm8: Imm<8>[8])]
    fn t3(Rn: WbBase<4>, Rt: Src<4>, P: Flag, U: Flag, W: Flag, imm8: Imm<8>) -> Decoded<Self> {
        Store::narrow(Rt, indexed(Rn, imm8, (P, U, W))?).map(Self)
    }
}

/// STRH (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrhReg(Store);

impl StrhReg {
    /// A halfword: the width `emit` and `facts` read.
    const WIDTH: Width = Width::W16;
}

/// STRH (register) [DDI0553 rB.z §C2.4.234 p.933]
#[instruction(isa = Armv8m)]
impl StrhReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Self::WIDTH);
    }

    fn facts(&self) -> Facts {
        self.0.facts(Self::WIDTH)
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b0101001, Rm: Index<3>[3], Rn: Base<3>[3], Rt: Src<3>[3])]
    fn t1(Rm: Index<3>, Rn: Base<3>, Rt: Src<3>) -> Decoded<Self> {
        Ok(Self(Store::new(
            Rt.reg(),
            Address::reg(Rn.reg(), Rm.reg(), 0),
        )))
    }

    #[encoding(0b111110000010, Rn: Base<4>[4], Rt: Src<4>[4], 0b000000, imm2: Imm<2>[2], Rm: Index<4>[4])]
    fn t2(Rn: Base<4>, Rt: Src<4>, imm2: Imm<2>, Rm: Index<4>) -> Decoded<Self> {
        Store::narrow(Rt, Store::register(Rn, (imm2, Rm))?).map(Self)
    }
}

/// The transfer registers of LDRD and STRD.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Dual {
    t: RegNotPc,
    t2: RegNotPc,
    /// The UNPREDICTABLE case of the encoding, which the core model resolves.
    case: Option<Unpredictable>,
}

impl Dual {
    /// The transfer registers `rt` and `rt2` at `indexed`, if any: 13 or 15 UNPREDICTABLE, equal UNPREDICTABLE for a
    /// load; writeback into either a case [DDI0553 rB.z §C2.4.85 p.683] [100230 r1p0-08 §C.11 p.126-127].
    fn new<R: Register>(rt: R, rt2: R, load: bool, indexed: Option<Indexed>) -> Decoded<Self> {
        if load && rt.number() == rt2.number() {
            return Err(Decode::Unpredictable);
        }
        let (t, t2) = (rt.not_sp_or_pc()?, rt2.not_sp_or_pc()?);
        let case = indexed.and_then(|i| i.case(rt.number()).or(i.case(rt2.number())));
        Ok(Self { t, t2, case })
    }

    /// LDRD from `first`, the address of the first word: both words staged, then the writeback of `indexed`, if
    /// any, then the two registers: a loaded base takes the loaded value [100230 r1p0-08 §C.11 p.126].
    fn load(self, x: &mut Emitter, first: translate::Base, indexed: Option<Indexed>) {
        if let Some(indexed) = indexed {
            indexed.sp_limit(x);
        }
        let stage = x.load_multiple(first, 2, SEVERAL);
        if let Some((n, value)) = indexed.and_then(|i| i.offset_address(x)) {
            x.write(n, value);
            x.free(value);
        }
        for (k, t) in [(0, self.t), (1, self.t2)] {
            let v = x.staged(&stage, k);
            x.write(t, v);
            x.free(v);
        }
        x.unstage(stage);
    }

    /// STRD at `indexed`: the first word, then the second, each addressed from the base, then the writeback; a stored
    /// base is stored with its initial value [100230 r1p0-08 §C.11 p.127].
    fn store(self, x: &mut Emitter, indexed: Indexed) {
        indexed.sp_limit(x);
        for (k, t) in [(0, self.t), (4, self.t2)] {
            let a = indexed.emit(x);
            if k != 0 {
                x.lea(a, a, k);
            }
            let value = x.reg(t.into());
            x.store(Width::W32, SEVERAL, a, value);
        }
        if let Some((n, value)) = indexed.offset_address(x) {
            x.write(n, value);
        }
    }

    /// The effects of the two words at `indexed`, if any.
    fn effects(self, indexed: Option<Indexed>) -> Effects {
        Effects {
            memory: true,
            case: self.case,
            stack_limit: indexed.is_some_and(Indexed::writes_sp),
            ..Effects::default()
        }
    }

    /// The facts of the two words, loaded (`load`) or stored, at `address`.
    fn facts(load: bool, address: Address) -> Facts {
        let words = Size::Words(2);
        let transfer = if load {
            Transfer::Load(words)
        } else {
            Transfer::Store(words)
        };
        Facts::accessing(address.access(transfer, SEVERAL)).with_stack()
    }
}

/// The immediate forms of LDRD and STRD, of `P`, `U`, `W` and `imm8` times 4 on `Rn`: P and W 0 are other
/// instructions' patterns [DDI0553 rB.z §C2.4.85 p.683, SEE "Related encodings"], UNDEFINED until they are described,
/// before `Rn` 15 is UNPREDICTABLE [DDI0553 rB.z §C2.4.229 p.922] (LDRD's `Rn` 15 is its literal form, the more
/// specific pattern).
fn dual_indexed(rn: WbBase<4>, imm8: Imm<8>, (p, u, w): (Flag, Flag, Flag)) -> Decoded<Indexed> {
    if !p.is_set() && !w.is_set() {
        return Err(Decode::Undefined);
    }
    Ok(Indexed::new(
        rn.not_pc()?,
        imm8.value() << 2,
        (p.value(), u.value(), w.value()),
    ))
}

/// LDRD (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrdImm(Dual, Indexed);

/// LDRD (immediate) [DDI0553 rB.z §C2.4.85 p.683]
#[instruction(isa = Armv8m)]
impl LdrdImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.load(x, self.1.first(), Some(self.1));
    }

    fn facts(&self) -> Facts {
        Dual::facts(true, Address::Imm(self.1))
    }

    fn effects(&self) -> Effects {
        self.0.effects(Some(self.1))
    }

    fn cost(&self) -> CostClass {
        CostClass::LoadDual
    }

    /// Rn 15 is LDRD (literal), the more specific pattern.
    #[encoding(0b1110100, P: Flag[1], U: Flag[1], 0b1, W: Flag[1], 0b1, Rn: WbBase<4>[4], Rt: Dst<4>[4], Rt2: Dst<4>[4], imm8: Imm<8>[8])]
    fn t1(
        P: Flag,
        U: Flag,
        W: Flag,
        Rn: WbBase<4>,
        Rt: Dst<4>,
        Rt2: Dst<4>,
        imm8: Imm<8>,
    ) -> Decoded<Self> {
        let indexed = dual_indexed(Rn, imm8, (P, U, W))?;
        Dual::new(Rt, Rt2, true, Some(indexed)).map(|dual| Self(dual, indexed))
    }
}

/// LDRD (literal): the transfer registers and `imm32`, added or subtracted.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrdLit(Dual, i32);

/// LDRD (literal) [DDI0553 rB.z §C2.4.86 p.685]
#[instruction(isa = Armv8m)]
impl LdrdLit {
    /// From `Align(PC, 4)` plus or minus `imm32`.
    fn emit(&self, x: &mut Emitter<'_>) {
        let first = (x.pc().wrapping_add(4) & !3).wrapping_add_signed(self.1);
        self.0.load(x, translate::Base::Address(first), None);
    }

    fn facts(&self) -> Facts {
        Dual::facts(true, Address::Literal { offset: self.1 })
    }

    fn effects(&self) -> Effects {
        Effects {
            unaligned: Some(Unpredictable::UnalignedLdrdLiteral),
            ..self.0.effects(None)
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::LoadDual
    }

    /// W 1 is UNPREDICTABLE.
    #[encoding(0b1110100, P: Flag[1], U: Flag[1], 0b1, W: Flag[1], 0b1, 0b1111, Rt: Dst<4>[4], Rt2: Dst<4>[4], imm8: Imm<8>[8])]
    fn t1(P: Flag, U: Flag, W: Flag, Rt: Dst<4>, Rt2: Dst<4>, imm8: Imm<8>) -> Decoded<Self> {
        if !P.is_set() && !W.is_set() {
            return Err(Decode::Undefined);
        }
        if W.is_set() {
            return Err(Decode::Unpredictable);
        }
        Dual::new(Rt, Rt2, true, None).map(|dual| Self(dual, signed(imm8.value() << 2, U.is_set())))
    }
}

/// STRD (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrdImm(Dual, Indexed);

/// STRD (immediate) [DDI0553 rB.z §C2.4.229 p.922]
#[instruction(isa = Armv8m)]
impl StrdImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.store(x, self.1);
    }

    fn facts(&self) -> Facts {
        Dual::facts(false, Address::Imm(self.1))
    }

    fn effects(&self) -> Effects {
        Effects {
            writes_memory: true,
            ..self.0.effects(Some(self.1))
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::StoreDual
    }

    #[encoding(0b1110100, P: Flag[1], U: Flag[1], 0b1, W: Flag[1], 0b0, Rn: WbBase<4>[4], Rt: Src<4>[4], Rt2: Src<4>[4], imm8: Imm<8>[8])]
    fn t1(
        P: Flag,
        U: Flag,
        W: Flag,
        Rn: WbBase<4>,
        Rt: Src<4>,
        Rt2: Src<4>,
        imm8: Imm<8>,
    ) -> Decoded<Self> {
        let indexed = dual_indexed(Rn, imm8, (P, U, W))?;
        Dual::new(Rt, Rt2, false, Some(indexed)).map(|dual| Self(dual, indexed))
    }
}

/// The registers of a list and their count.
const fn list(registers: u32) -> (u32, u32) {
    (registers, registers.count_ones())
}

/// The case of a 32-bit list of `count` registers: UNPREDICTABLE of none and of one.
const fn list_case(count: u32) -> Option<Unpredictable> {
    match count {
        0 => Some(Unpredictable::EmptyList),
        1 => Some(Unpredictable::OneRegister),
        _ => None,
    }
}

/// The arguments of a load or store multiple.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Multiple {
    n: RegNotPc,
    registers: u32,
    count: u32,
    wback: bool,
    /// The UNPREDICTABLE case of the encoding, which the core model resolves.
    case: Option<Unpredictable>,
}

impl Multiple {
    /// A 32-bit list of `registers` (the pc and the LR included) on `rn`: no register, one register, and a listed
    /// base with writeback are cases [DDI0553 rB.z §C2.4.77 p.664].
    fn wide(rn: WbBase<4>, registers: u32, wback: bool) -> Decoded<Self> {
        let base_in_list = wback && registers >> rn.number() & 1 == 1;
        let (registers, count) = list(registers);
        Ok(Self {
            n: rn.not_pc()?,
            registers,
            count,
            wback,
            case: list_case(count).or(base_in_list.then_some(Unpredictable::BaseInList)),
        })
    }

    /// The offset of the first word from the base: below it for the decrement-before forms.
    fn start(self, before: bool) -> i32 {
        if before {
            (4 * self.count).wrapping_neg().cast_signed()
        } else {
            0
        }
    }

    /// The stack limit's check of a writeback of SP, before any access: a load from SP up, LDM and POP, checks SP before
    /// its loads, the board's choice of "SPLIM exception on invalid memory access" [DDI0553 rB.z §C2.4.76 p.662 lines
    /// 4-18] (specs/hardware/cortex-m33/ref/registers-and-modes.md section 7); every other the value written, the base
    /// after the access (LDMDB [§C2.4.77 p.665-666 lines 3-9], STM [§C2.4.222 p.907 lines 3-10], STMDB [§C2.4.223
    /// p.909 lines 3-9]).
    fn sp_limit(self, x: &mut Emitter, before: bool, load: bool) {
        if !self.writes_sp() {
            return;
        }
        let base = x.reg(self.n.into());
        if load && !before {
            return x.sp_limit(base);
        }
        let value = x.scratch();
        x.lea(value, base, self.end(before));
        x.sp_limit(value);
        x.free(value);
    }

    /// The base after the access: the count of words added or, `before`, subtracted.
    fn end(self, before: bool) -> i32 {
        if before {
            self.start(true)
        } else {
            (4 * self.count).cast_signed()
        }
    }

    /// LDM and LDMDB: every word staged before the first register write; the base's own word, if listed, is its
    /// new value [100230 r1p0-08 §C.4 p.122]; the pc's word, if listed, `LoadWritePC`.
    fn load(self, x: &mut Emitter, before: bool) {
        self.sp_limit(x, before, true);
        let registers = self.registers;
        let set_pc = registers >> 15 & 1 == 1;
        let n = self.n.number();
        let stage = x.load_multiple(
            translate::Base::Reg(self.n, self.start(before)),
            self.count,
            SEVERAL,
        );
        let mut k = 0;
        for r in (0..15)
            .filter_map(RegNotPc::new)
            .filter(|r| registers >> r.number() & 1 == 1)
        {
            if r.number() != n {
                let v = x.staged(&stage, k);
                x.write(r, v);
                x.free(v);
            }
            k += 1;
        }
        let new_base = if registers >> n & 1 == 1 {
            let slot = (registers & ((1 << n) - 1)).count_ones();
            Some(x.staged(&stage, slot))
        } else if self.wback {
            let (base, s) = (x.reg(self.n.into()), x.scratch());
            x.lea(s, base, self.end(before));
            Some(s)
        } else {
            None
        };
        let pc = set_pc.then(|| x.staged(&stage, k));
        x.unstage(stage);
        if let Some(v) = new_base {
            x.write(self.n, v);
        }
        if let Some(pc) = pc {
            x.branch_indirect(pc, Interworking::Bx);
        }
    }

    /// STM and STMDB: each store addressed from the base again, which no store changes; a fault keeps the stores
    /// before it; a listed base is stored with its initial value [100230 r1p0-08 §C.4 p.122].
    fn store(self, x: &mut Emitter, before: bool) {
        self.sp_limit(x, before, false);
        let registers = self.registers;
        let mut offset = self.start(before);
        for r in (0..15)
            .map(Reg::new)
            .filter(|r| registers >> r.number() & 1 == 1)
        {
            let (base, a) = (x.reg(self.n.into()), x.scratch());
            x.lea(a, base, offset);
            x.free(base);
            let value = x.reg(r);
            x.store(Width::W32, SEVERAL, a, value);
            offset += 4;
        }
        if self.wback {
            let (base, s) = (x.reg(self.n.into()), x.scratch());
            x.lea(s, base, self.end(before));
            x.write(self.n, s);
        }
    }

    fn load_effects(self) -> Effects {
        Effects {
            memory: true,
            case: self.case,
            writes_pc: self.registers >> 15 & 1 == 1,
            stack_limit: self.writes_sp(),
            ..Effects::default()
        }
    }

    fn store_effects(self) -> Effects {
        Effects {
            memory: self.count > 0,
            writes_memory: self.count > 0,
            stack_limit: self.writes_sp(),
            case: self.case,
            ..Effects::default()
        }
    }

    /// Whether it writes SP back, with the stack limit's check.
    const fn writes_sp(self) -> bool {
        self.wback && self.n.number() == 13
    }

    fn count(self) -> u8 {
        u8::try_from(self.count).unwrap_or(u8::MAX)
    }

    /// The facts of its words, loaded (`load`) or stored, `before` the base or from it: the base adds the words'
    /// bytes, subtracted `before`, and a load of the pc needs a word's alignment as each word does.
    fn facts(self, load: bool, before: bool) -> Facts {
        let words = Size::Words(self.count);
        let transfer = if load {
            Transfer::Load(words)
        } else {
            Transfer::Store(words)
        };
        let access = Access {
            transfer,
            exclusive: false,
            align: SEVERAL,
            base: facts::Base::Register(self.n.number()),
            offset: facts::Offset::Immediate(self.end(before)),
            writeback: self.wback,
            post: !before,
        };
        let pc_load = (load && self.registers >> 15 & 1 == 1).then_some(PC_LOAD_ALIGNMENT);
        Facts {
            pc_load,
            ..Facts::accessing(access)
        }
        .with_stack()
    }
}

/// LDM, LDMIA, LDMFD.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ldm(Multiple);

impl Ldm {
    /// From the base up: whether the words lie before the base, which `emit` and `facts` read.
    const BEFORE: bool = false;
}

/// LDM, LDMIA, LDMFD [DDI0553 rB.z §C2.4.76 p.659]
#[instruction(isa = Armv8m)]
impl Ldm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.load(x, Self::BEFORE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(true, Self::BEFORE)
    }

    fn effects(&self) -> Effects {
        self.0.load_effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::LoadMultiple(self.0.count())
    }

    #[encoding(0b11001, Rn: WbBase<3>[3], register_list: RegList<8>[8])]
    fn t1(Rn: WbBase<3>, register_list: RegList<8>) -> Decoded<Self> {
        let (registers, count) = list(register_list.value());
        Ok(Self(Multiple {
            n: Rn.reg(),
            registers,
            count,
            wback: register_list.value() >> Rn.reg().number() & 1 == 0,
            case: (register_list.value() == 0).then_some(Unpredictable::EmptyList),
        }))
    }

    /// The SP in the list (bit 13, a (0) bit) is UNPREDICTABLE with no instance: an encoding the decoding rejects; the
    /// M33 raises UNDEFINSTR for it [100230 r1p0-08 §C.4 p.122]. A list that names both the pc and the LR is the case
    /// [`Unpredictable::LoadPcAndLr`], which the Cortex-M33 loads [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`,
    /// tests/vectors/results/ldm-ldmia-ldmfd.txt, ldmdb-ldmea.txt; hw-oracle feature 4's verification].
    #[encoding(0b1110100010, W: Flag[1], 0b1, Rn: WbBase<4>[4], P: Flag[1], M: Flag[1], z: ShouldBe<0>[1], register_list: RegList<13>[13])]
    fn t2(
        W: Flag,
        Rn: WbBase<4>,
        P: Flag,
        M: Flag,
        z: ShouldBe<0>,
        register_list: RegList<13>,
    ) -> Decoded<Self> {
        if !z.holds() {
            return Err(Decode::Unpredictable);
        }
        Multiple::wide(
            Rn,
            P.value() << 15 | M.value() << 14 | register_list.value(),
            W.is_set(),
        )
        .map(|m| {
            let both = (P.is_set() && M.is_set()).then_some(Unpredictable::LoadPcAndLr);
            Self(Multiple {
                case: both.or(m.case),
                ..m
            })
        })
    }

    /// POP (registers).
    #[encoding(0b1011110, P: Flag[1], register_list: RegList<8>[8])]
    fn t3(P: Flag, register_list: RegList<8>) -> Decoded<Self> {
        let (registers, count) = list(P.value() << 15 | register_list.value());
        Ok(Self(Multiple {
            n: SP,
            registers,
            count,
            wback: true,
            case: (count == 0).then_some(Unpredictable::EmptyList),
        }))
    }
}

/// LDMDB, LDMEA.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ldmdb(Multiple);

impl Ldmdb {
    /// Below the base: whether the words lie before the base, which `emit` and `facts` read.
    const BEFORE: bool = true;
}

/// LDMDB, LDMEA [DDI0553 rB.z §C2.4.77 p.664]
#[instruction(isa = Armv8m)]
impl Ldmdb {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.load(x, Self::BEFORE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(true, Self::BEFORE)
    }

    fn effects(&self) -> Effects {
        self.0.load_effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::LoadMultiple(self.0.count())
    }

    /// The SP in the list (bit 13, a (0) bit) is UNPREDICTABLE with no instance: an encoding the decoding rejects; the
    /// M33 raises UNDEFINSTR for it [100230 r1p0-08 §C.4 p.122]. A list that names both the pc and the LR is the case
    /// [`Unpredictable::LoadPcAndLr`], which the Cortex-M33 loads [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`,
    /// tests/vectors/results/ldm-ldmia-ldmfd.txt, ldmdb-ldmea.txt; hw-oracle feature 4's verification].
    #[encoding(0b1110100100, W: Flag[1], 0b1, Rn: WbBase<4>[4], P: Flag[1], M: Flag[1], z: ShouldBe<0>[1], register_list: RegList<13>[13])]
    fn t1(
        W: Flag,
        Rn: WbBase<4>,
        P: Flag,
        M: Flag,
        z: ShouldBe<0>,
        register_list: RegList<13>,
    ) -> Decoded<Self> {
        if !z.holds() {
            return Err(Decode::Unpredictable);
        }
        Multiple::wide(
            Rn,
            P.value() << 15 | M.value() << 14 | register_list.value(),
            W.is_set(),
        )
        .map(|m| {
            let both = (P.is_set() && M.is_set()).then_some(Unpredictable::LoadPcAndLr);
            Self(Multiple {
                case: both.or(m.case),
                ..m
            })
        })
    }
}

/// STM, STMIA, STMEA.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stm(Multiple);

impl Stm {
    /// From the base up: whether the words lie before the base, which `emit` and `facts` read.
    const BEFORE: bool = false;
}

/// STM, STMIA, STMEA [DDI0553 rB.z §C2.4.222 p.905]
#[instruction(isa = Armv8m)]
impl Stm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.store(x, Self::BEFORE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(false, Self::BEFORE)
    }

    fn effects(&self) -> Effects {
        self.0.store_effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::StoreMultiple(self.0.count())
    }

    /// A listed base other than the lowest stores an UNKNOWN value: the M33 stores the initial one
    /// [100230 r1p0-08 §C.4 p.122], the case of a listed base.
    #[encoding(0b11000, Rn: WbBase<3>[3], register_list: RegList<8>[8])]
    fn t1(Rn: WbBase<3>, register_list: RegList<8>) -> Decoded<Self> {
        let (n, list_bits) = (Rn.reg(), register_list.value());
        let (registers, count) = list(list_bits);
        let lowest = list_bits.trailing_zeros() == n.number();
        let base_in_list = list_bits >> n.number() & 1 == 1 && !lowest;
        let case = if list_bits == 0 {
            Some(Unpredictable::EmptyList)
        } else {
            base_in_list.then_some(Unpredictable::BaseInList)
        };
        Ok(Self(Multiple {
            n,
            registers,
            count,
            wback: true,
            case,
        }))
    }

    /// A list that names the pc or the SP (bits 15 and 13, (0) bits) is UNPREDICTABLE with no instance: an encoding
    /// the decoding rejects; the M33 raises UNDEFINSTR for either [100230 r1p0-08 §C.4 p.122].
    #[encoding(0b1110100010, W: Flag[1], 0b0, Rn: WbBase<4>[4], z1: ShouldBe<0>[1], M: Flag[1], z2: ShouldBe<0>[1], register_list: RegList<13>[13])]
    fn t2(
        W: Flag,
        Rn: WbBase<4>,
        z1: ShouldBe<0>,
        M: Flag,
        z2: ShouldBe<0>,
        register_list: RegList<13>,
    ) -> Decoded<Self> {
        if !z1.holds() || !z2.holds() {
            return Err(Decode::Unpredictable);
        }
        Multiple::wide(Rn, M.value() << 14 | register_list.value(), W.is_set()).map(Self)
    }
}

/// STMDB, STMFD.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stmdb(Multiple);

impl Stmdb {
    /// Below the base: whether the words lie before the base, which `emit` and `facts` read.
    const BEFORE: bool = true;
}

/// STMDB, STMFD [DDI0553 rB.z §C2.4.223 p.908]
#[instruction(isa = Armv8m)]
impl Stmdb {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.store(x, Self::BEFORE);
    }

    fn facts(&self) -> Facts {
        self.0.facts(false, Self::BEFORE)
    }

    fn effects(&self) -> Effects {
        self.0.store_effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::StoreMultiple(self.0.count())
    }

    /// A list that names the pc or the SP (bits 15 and 13, (0) bits) is UNPREDICTABLE with no instance: an encoding
    /// the decoding rejects; the M33 raises UNDEFINSTR for either [100230 r1p0-08 §C.4 p.122].
    #[encoding(0b1110100100, W: Flag[1], 0b0, Rn: WbBase<4>[4], z1: ShouldBe<0>[1], M: Flag[1], z2: ShouldBe<0>[1], register_list: RegList<13>[13])]
    fn t1(
        W: Flag,
        Rn: WbBase<4>,
        z1: ShouldBe<0>,
        M: Flag,
        z2: ShouldBe<0>,
        register_list: RegList<13>,
    ) -> Decoded<Self> {
        if !z1.holds() || !z2.holds() {
            return Err(Decode::Unpredictable);
        }
        Multiple::wide(Rn, M.value() << 14 | register_list.value(), W.is_set()).map(Self)
    }

    /// PUSH (registers).
    #[encoding(0b1011010, M: Flag[1], register_list: RegList<8>[8])]
    fn t2(M: Flag, register_list: RegList<8>) -> Decoded<Self> {
        let (registers, count) = list(M.value() << 14 | register_list.value());
        Ok(Self(Multiple {
            n: SP,
            registers,
            count,
            wback: true,
            case: (count == 0).then_some(Unpredictable::EmptyList),
        }))
    }
}

/// LDRT of `rt` from `[Rn, #imm8]`: `t IN {13,15}` UNPREDICTABLE [DDI0553 rB.z §C2.4.102 p.712]; `n` 15 is LDR
/// (literal), the encoding's SEE, which the tables give the literal form.
fn unprivileged_load(rt: DstPc, rn: BaseNotPc, imm8: Imm<8>) -> Decoded<Load> {
    let address = Address::offset(rn.reg(), imm8.value());
    Ok(Load::new((rt.not_sp_or_pc()?, false), address))
}

/// The unprivileged load of a byte or a halfword into `rt` from `[Rn, #imm8]` ([`Load::narrow`]); `n` 15 is the literal
/// form, the encoding's SEE.
fn unprivileged_narrow_load(rt: Dst<4>, rn: BaseNotPc, imm8: Imm<8>) -> Decoded<Load> {
    Load::narrow(rt, Address::offset(rn.reg(), imm8.value()))
}

/// The unprivileged store of `rt` at `[Rn, #imm8]`: `n` 15 UNDEFINED, `t IN {13,15}` UNPREDICTABLE [DDI0553 rB.z
/// §C2.4.236 p.936].
fn unprivileged_store(rt: Src<4>, rn: Base<4>, imm8: Imm<8>) -> Decoded<Store> {
    Store::narrow(rt, Address::offset(base(rn)?, imm8.value()))
}

/// The unprivileged loads: each struct, its title, its encoding's first halfword, the type of its Rt, its width, its
/// extension, and its decode helper, of a word or narrower.
macro_rules! unprivileged_loads {
    ($($ty:ident, $doc:tt, $hw1:tt, $rt:ty, $width:ident, $extend:ident, $load:ident;)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty(Load);

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                fn emit(&self, x: &mut Emitter<'_>) {
                    x.unprivileged();
                    self.0.emit(x, (Width::$width, Extend::$extend));
                }

                fn facts(&self) -> Facts {
                    self.0.facts((Width::$width, Extend::$extend))
                }

                fn effects(&self) -> Effects {
                    self.0.effects()
                }

                fn cost(&self) -> CostClass {
                    CostClass::Load
                }

                /// `Rn` 1111 is the literal form of the same width (SEE), whose pattern fixes fewer bits.
                #[encoding($hw1, Rn: BaseNotPc[4] != 0b1111, Rt: $rt[4], 0b1110, imm8: Imm<8>[8])]
                fn t1(Rn: BaseNotPc, Rt: $rt, imm8: Imm<8>) -> Decoded<Self> {
                    $load(Rt, Rn, imm8).map(Self)
                }
            }
        )*
    };
}

unprivileged_loads! {
    Ldrt, "LDRT [DDI0553 rB.z §C2.4.102 p.712]", 0b111110000101, DstPc, W32, Zero, unprivileged_load;
    Ldrbt, "LDRBT [DDI0553 rB.z §C2.4.84 p.682]", 0b111110000001, Dst<4>, W8, Zero, unprivileged_narrow_load;
    Ldrht, "LDRHT [DDI0553 rB.z §C2.4.93 p.697]", 0b111110000011, Dst<4>, W16, Zero, unprivileged_narrow_load;
    Ldrsbt, "LDRSBT [DDI0553 rB.z §C2.4.97 p.704]", 0b111110010001, Dst<4>, W8, Sign, unprivileged_narrow_load;
    Ldrsht, "LDRSHT [DDI0553 rB.z §C2.4.101 p.711]", 0b111110010011, Dst<4>, W16, Sign, unprivileged_narrow_load;
}

/// The unprivileged stores: each struct, its title, its encoding's first halfword, and its width.
macro_rules! unprivileged_stores {
    ($($ty:ident, $doc:tt, $hw1:tt, $width:ident;)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty(Store);

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                fn emit(&self, x: &mut Emitter<'_>) {
                    x.unprivileged();
                    self.0.emit(x, Width::$width);
                }

                fn facts(&self) -> Facts {
                    self.0.facts(Width::$width)
                }

                fn effects(&self) -> Effects {
                    self.0.effects()
                }

                fn cost(&self) -> CostClass {
                    CostClass::Store
                }

                #[encoding($hw1, Rn: Base<4>[4], Rt: Src<4>[4], 0b1110, imm8: Imm<8>[8])]
                fn t1(Rn: Base<4>, Rt: Src<4>, imm8: Imm<8>) -> Decoded<Self> {
                    unprivileged_store(Rt, Rn, imm8).map(Self)
                }
            }
        )*
    };
}

unprivileged_stores! {
    Strt, "STRT [DDI0553 rB.z §C2.4.236 p.936]", 0b111110000100, W32;
    Strbt, "STRBT [DDI0553 rB.z §C2.4.228 p.921]", 0b111110000000, W8;
    Strht, "STRHT [DDI0553 rB.z §C2.4.235 p.935]", 0b111110000010, W16;
}

/// A register form of a memory hint's UNPREDICTABLE case, of its index `m`: none is accessed. `Rn` 15 is the literal
/// form, the encodings' SEE [DDI0553 rB.z §C2.4.141 p.790]. An index `m IN {13,15}` is UNPREDICTABLE: a PLDW's
/// (`pldw`) the case [`Unpredictable::Preload`], which the Cortex-M33 executes, one of the choices DDI0553 permits
/// [DDI0553 rB.z §C1.4.3 p.468 RWMVJ] (NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`: of `Rm` 13,
/// tests/vectors/results/pld-pldw-register.txt T1 `unpredictable-Rm-sameRn`; of `Rm` 15, the same file's T1
/// `unpredictable-Rm-pc-preload`, `f83e f00f`); a PLD's and a PLI's UNPREDICTABLE in decoding, which raises
/// UNDEFINSTR (T1 `unpredictable-Rm-pc`, `f818 f02f`; pli-register.txt).
fn hint(pldw: bool, m: Index<4>) -> Decoded<Option<Unpredictable>> {
    if m.sp_or_pc() && pldw {
        return Ok(Some(Unpredictable::Preload));
    }
    m.not_sp_or_pc().map(|_| None)
}

/// The case of PLD (literal) with its bit 21 (`W` of PLDW's encodings) set, a (0) of its diagram [DDI0553 rB.z
/// §C2.4.139 p.787]: a PLDW with `Rn` 15 is "SEE "PLD (literal)"" [§C2.4.140 p.788, §C2.4.141 p.790], and a (0) that
/// is 1 is UNPREDICTABLE [§C1.4.1 p.467 RJMVZ], the case [`Unpredictable::Preload`], which the Cortex-M33 executes as
/// a PLD [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/pld-literal.txt,
/// pld-pldw-immediate.txt].
fn pld_literal(bit_21: bool) -> Option<Unpredictable> {
    bit_21.then_some(Unpredictable::Preload)
}

/// A memory hint's address: its base and what the base adds.
type Hinted = (facts::Base, facts::Offset);

/// The facts of a memory hint's preload at `(base, offset)`, which accesses nothing.
fn preload((base, offset): Hinted) -> Facts {
    Facts::accessing(Access {
        transfer: Transfer::Preload,
        exclusive: false,
        align: SINGLE,
        base,
        offset,
        writeback: false,
        post: false,
    })
    .with_stack()
}

/// The address of a memory hint's form of a base register `rn` plus `offset`; `Rn` 15 is the literal form, the
/// encodings' SEE, which the tables give the literal form.
fn hinted(rn: BaseNotPc, offset: facts::Offset) -> Hinted {
    (facts::Base::Register(rn.reg().number()), offset)
}

/// The address of a literal form, `imm12` added where `add`.
fn literal_hint(add: Flag, imm12: Imm<12>) -> Hinted {
    let offset = signed(imm12.value(), add.is_set());
    (facts::Base::Pc, facts::Offset::Immediate(offset))
}

/// A memory hint's index register `rm` shifted by `shift`.
fn indexed_hint(shift: Imm<2>, rm: Index<4>) -> facts::Offset {
    facts::Offset::Index {
        register: rm.number(),
        shift: shift.value(),
    }
}

/// A memory hint's negative immediate `imm8`.
const fn negative_hint(imm8: Imm<8>) -> facts::Offset {
    facts::Offset::Immediate(signed(imm8.value(), false))
}

/// A memory hint's positive immediate `imm12`.
const fn positive_hint(imm12: Imm<12>) -> facts::Offset {
    facts::Offset::Immediate(signed(imm12.value(), true))
}

/// The memory hints, NOPs with no cache to preload, each holding the address it names, none for a reserved hint of no
/// address: each struct, its title, and its encodings.
macro_rules! memory_hints {
    ($($ty:ident, $doc:tt, { $($encoding:tt)* };)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty(Option<Hinted>, Option<Unpredictable>);

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                /// Nothing but its cycles.
                fn emit(&self, x: &mut Emitter<'_>) {
                    let _ = x;
                }

                fn facts(&self) -> Facts {
                    self.0.map_or_else(Facts::default, preload)
                }

                fn effects(&self) -> Effects {
                    Effects {
                        case: self.1,
                        ..Effects::default()
                    }
                }

                fn cost(&self) -> CostClass {
                    CostClass::Hint
                }

                $($encoding)*
            }
        )*
    };
}

memory_hints! {
    PldLit, "PLD (literal) [DDI0553 rB.z §C2.4.139 p.787]", {
        #[encoding(0b11111000, U: Flag[1], 0b0, z: ShouldBe<0>[1], 0b11111, 0b1111, imm12: Imm<12>[12])]
        fn t1(U: Flag, z: ShouldBe<0>, imm12: Imm<12>) -> Decoded<Self> {
            Ok(Self(Some(literal_hint(U, imm12)), pld_literal(!z.holds())))
        }
    };
    PldImm, "PLD, PLDW (immediate) [DDI0553 rB.z §C2.4.140 p.788]", {
        /// Rn 15 is the literal form, the encoding's SEE.
        #[encoding(0b1111100010, W: Flag[1], 0b1, Rn: BaseNotPc[4] != 0b1111, 0b1111, imm12: Imm<12>[12])]
        fn t1(W: Flag, Rn: BaseNotPc, imm12: Imm<12>) -> Decoded<Self> {
            let _ = W;
            let offset = positive_hint(imm12);
            Ok(Self(Some(hinted(Rn, offset)), None))
        }

        #[encoding(0b1111100000, W: Flag[1], 0b1, Rn: BaseNotPc[4] != 0b1111, 0b1111, 0b1100, imm8: Imm<8>[8])]
        fn t2(W: Flag, Rn: BaseNotPc, imm8: Imm<8>) -> Decoded<Self> {
            let _ = W;
            let offset = negative_hint(imm8);
            Ok(Self(Some(hinted(Rn, offset)), None))
        }
    };
    PldReg, "PLD, PLDW (register) [DDI0553 rB.z §C2.4.141 p.790]", {
        #[encoding(0b1111100000, W: Flag[1], 0b1, Rn: BaseNotPc[4] != 0b1111, 0b1111, 0b000000, shift: Imm<2>[2], Rm: Index<4>[4])]
        fn t1(W: Flag, Rn: BaseNotPc, shift: Imm<2>, Rm: Index<4>) -> Decoded<Self> {
            let offset = indexed_hint(shift, Rm);
            let case = hint(W.is_set(), Rm)?;
            Ok(Self(Some(hinted(Rn, offset)), case))
        }
    };
    PliImm, "PLI (immediate, literal) [DDI0553 rB.z §C2.4.142 p.791]", {
        /// Rn 15 is the literal form T3, the encoding's SEE.
        #[encoding(0b111110011001, Rn: BaseNotPc[4] != 0b1111, 0b1111, imm12: Imm<12>[12])]
        fn t1(Rn: BaseNotPc, imm12: Imm<12>) -> Decoded<Self> {
            let offset = positive_hint(imm12);
            Ok(Self(Some(hinted(Rn, offset)), None))
        }

        #[encoding(0b111110010001, Rn: BaseNotPc[4] != 0b1111, 0b1111, 0b1100, imm8: Imm<8>[8])]
        fn t2(Rn: BaseNotPc, imm8: Imm<8>) -> Decoded<Self> {
            let offset = negative_hint(imm8);
            Ok(Self(Some(hinted(Rn, offset)), None))
        }

        #[encoding(0b11111001, U: Flag[1], 0b0011111, 0b1111, imm12: Imm<12>[12])]
        fn t3(U: Flag, imm12: Imm<12>) -> Decoded<Self> {
            Ok(Self(Some(literal_hint(U, imm12)), None))
        }
    };
    PliReg, "PLI (register) [DDI0553 rB.z §C2.4.143 p.793]", {
        #[encoding(0b111110010001, Rn: BaseNotPc[4] != 0b1111, 0b1111, 0b000000, imm2: Imm<2>[2], Rm: Index<4>[4])]
        fn t1(Rn: BaseNotPc, imm2: Imm<2>, Rm: Index<4>) -> Decoded<Self> {
            let offset = indexed_hint(imm2, Rm);
            let case = hint(false, Rm)?;
            Ok(Self(Some(hinted(Rn, offset)), case))
        }
    };
    ReservedHint, "Reserved hint [DDI0553 rB.z §C2.2.9.4 p.486, §C2.3.4.1 p.511, §C2.3.7.8 p.520]", {
        /// A 16-bit hint other than NOP, YIELD, WFE, WFI, SEV, whose patterns are more specific, and IT's of mask 0
        /// [DDI0553 rB.z §C2.2.9.4 p.486].
        #[encoding(0b10111111, hint: Hint[4], 0b0000)]
        fn t1(hint: Hint) -> Decoded<Self> {
            let _ = hint;
            Ok(Self(None, None))
        }

        /// A 32-bit hint other than NOP, YIELD, WFE, WFI, SEV, CSDB; also those of the absent PACBTI and RAS
        /// extensions and DBG, which behave as NOP here [DDI0553 rB.z §C2.3.4.1 p.511].
        #[encoding(0b111100111010, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0>[1], 0b000, hint: Hint[8])]
        fn t2(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0>, hint: Hint) -> Decoded<Self> {
            let _ = (z1, z3, hint);
            z2.fixed(1)?;
            Ok(Self(None, None))
        }

        /// LDRSH (register)'s shape with Rt 15 [DDI0553 rB.z §C2.3.7.8 p.520]: a preload's address.
        #[encoding(0b111110010011, Rn: BaseNotPc[4] != 0b1111, 0b1111, 0b000000, imm2: Imm<2>[2], Rm: Index<4>[4])]
        fn register(Rn: BaseNotPc, imm2: Imm<2>, Rm: Index<4>) -> Decoded<Self> {
            let offset = indexed_hint(imm2, Rm);
            Ok(Self(Some(hinted(Rn, offset)), None))
        }

        /// LDRSH (immediate) T2's negative offset with Rt 15 [DDI0553 rB.z §C2.3.7.10 p.520].
        #[encoding(0b111110010011, Rn: BaseNotPc[4] != 0b1111, 0b1111, 0b1100, imm8: Imm<8>[8])]
        fn negative(Rn: BaseNotPc, imm8: Imm<8>) -> Decoded<Self> {
            let offset = negative_hint(imm8);
            Ok(Self(Some(hinted(Rn, offset)), None))
        }

        /// LDRSH (immediate) T1 with Rt 15 [DDI0553 rB.z §C2.3.7.13 p.521]; Rn 15 is the literal form, the
        /// encoding's SEE.
        #[encoding(0b111110011011, Rn: BaseNotPc[4] != 0b1111, 0b1111, imm12: Imm<12>[12])]
        fn positive(Rn: BaseNotPc, imm12: Imm<12>) -> Decoded<Self> {
            let offset = positive_hint(imm12);
            Ok(Self(Some(hinted(Rn, offset)), None))
        }

        /// LDRSH (literal) with Rt 15 [DDI0553 rB.z §C2.3.7.14 p.522].
        #[encoding(0b11111001, U: Flag[1], 0b0111111, 0b1111, imm12: Imm<12>[12])]
        fn literal(U: Flag, imm12: Imm<12>) -> Decoded<Self> {
            Ok(Self(Some(literal_hint(U, imm12)), None))
        }
    };
}
