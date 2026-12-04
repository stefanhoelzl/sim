//! Loads and stores: LDR, LDRB, LDRH, LDRSB, LDRSH (immediate, literal, register); STR, STRB, STRH (immediate,
//! register), with the aliases POP and PUSH of one register; LDRD (immediate, literal), STRD (immediate); LDM,
//! LDMDB, STM, STMDB, with POP and PUSH of several. `MemU[]` is an access of any alignment, `MemA[]` one of natural
//! alignment. The stack limit checks (`RSPCheck`, `ViolatesSPLim`) aren't described: the limits are stored, not
//! checked. The unprivileged forms (LDRT and the others) access as the privileged ones: with no MPU modeled,
//! privilege changes no access, which the backlog item `A-mpu-enforce` takes; they are unprivileged in every mode
//! [DDI0553 rB.z §E2.1.301 p.2045]. The memory hints (PLD, PLI, and the reserved ones) are NOPs.

use sim::desc::{Decode, Decoded, Reg, RegNotPc, encoding, instruction, x86};
use sim::memory::{Align, Width};

use super::helpers::{SP, destination, low, not_pc, not_sp_or_pc};
use crate::translate::{Base, Effects, Emitter, Extend, Interworking, Offset, Rd};
use crate::{Armv8m, CostClass, Unpredictable};

/// A base register where 15 is another instruction or UNDEFINED: a SEE of the literal form, a memory hint, or the
/// UNDEFINED base of a store.
fn base(n: u32) -> Decoded<RegNotPc> {
    RegNotPc::new(n).ok_or(Decode::Undefined)
}

/// `imm32` added (`add`) or subtracted, as a displacement.
const fn signed(imm32: u32, add: bool) -> i32 {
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
    const fn first(self) -> Base {
        Base::Reg(self.n, if self.index { self.offset } else { 0 })
    }

    /// The base's new value of a writeback form, in a scratch register: the offset address.
    fn offset_address(self, x: &mut Emitter) -> Option<(RegNotPc, Rd)> {
        if !self.wback {
            return None;
        }
        let base = x.reg(self.n.into());
        Some((self.n, x.address(base, Offset::Imm(self.offset))))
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
    /// The load into `rt` from `address`, its writeback into `rt` a case.
    fn new(rt: u32, address: Address) -> Self {
        let (t, to_pc) = destination(rt);
        Self {
            t,
            to_pc,
            address,
            case: address.case(rt),
        }
    }

    /// The load of a byte or a halfword into `rt`: 13 UNPREDICTABLE [DDI0553 rB.z §C2.4.81 p.675]; 15 is a memory
    /// hint, whose pattern fixes more bits and decodes it first, else UNPREDICTABLE too.
    fn narrow(rt: u32, address: Address) -> Decoded<Self> {
        let [t] = not_sp_or_pc([rt])?;
        Ok(Self::new(t.number(), address))
    }

    /// The register forms: `m IN {13,15}` UNPREDICTABLE. `n` 15 is the literal form, whose pattern fixes fewer bits
    /// than this one, so this decoding gives it: the literal's `imm12`, subtracted, is the second halfword's low
    /// twelve bits, `0b000000:imm2:Rm`.
    fn register(rn: u32, (imm2, rm): (u32, u32)) -> Decoded<Address> {
        let Some(n) = RegNotPc::new(rn) else {
            return Ok(Address::literal(0, imm2 << 4 | rm));
        };
        let [m] = not_sp_or_pc([rm])?;
        Ok(Address::reg(n, m, imm2))
    }

    /// The access, then the base's writeback, then the transfer register: with writeback into it, the loaded value
    /// stays [100230 r1p0-08 §C.11 p.126]. A load of the pc is `LoadWritePC`, its address tested where the core
    /// doesn't execute an unaligned one.
    fn emit(self, x: &mut Emitter, width: Width, extend: Extend) {
        let a = self.address.emit(x);
        let data = x.load(width, extend, Align::Any, a);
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
            ..Effects::default()
        }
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
    fn narrow(rt: u32, address: Address) -> Decoded<Self> {
        let [t] = not_sp_or_pc([rt])?;
        Ok(Self::new(t, address))
    }

    /// The register forms: `n` 15 UNDEFINED, `m IN {13,15}` UNPREDICTABLE [DDI0553 rB.z §C2.4.225 p.914].
    fn register(rn: u32, (imm2, rm): (u32, u32)) -> Decoded<Address> {
        let n = base(rn)?;
        let [m] = not_sp_or_pc([rm])?;
        Ok(Address::reg(n, m, imm2))
    }

    /// The access, then the base's writeback: with writeback of the stored register, its initial value is stored
    /// [100230 r1p0-08 §C.11 p.127].
    fn emit(self, x: &mut Emitter, width: Width) {
        let a = self.address.emit(x);
        let value = x.reg(self.t.into());
        x.store(width, Align::Any, a, value);
        if let Some((n, value)) = self.address.offset_address(x) {
            x.write(n, value);
        }
    }

    fn effects(self) -> Effects {
        Effects {
            memory: true,
            case: self.case,
            ..Effects::default()
        }
    }
}

/// The 32-bit immediate forms with `P`, `U`, `W` of LDR, LDRB, LDRH, LDRSB, LDRSH, STR, STRB, STRH: P and W 0
/// UNDEFINED; P, U 1 and W 0 the unprivileged form (SEE LDRT and the others [DDI0553 rB.z §C2.4.78 p.667]), whose
/// pattern fixes more bits and decodes it first.
fn indexed(rn: u32, imm8: u32, (p, u, w): (u32, u32, u32)) -> Decoded<Address> {
    let n = base(rn)?;
    if w == 0 && p == 0 {
        return Err(Decode::Undefined);
    }
    Ok(Address::imm(n, imm8, (p, u, w)))
}

/// The `T3` form of a narrow load (`P`, `U`, `W`): `Rt` 15 with P 1 and U, W 0 is a memory hint; `Rt` 15 with W 1
/// UNPREDICTABLE [DDI0553 rB.z §C2.4.81 p.676], which [`Load::narrow`] rejects.
fn narrow_indexed(rt: u32, rn: u32, imm8: u32, puw: (u32, u32, u32)) -> Decoded<Load> {
    Load::narrow(rt, indexed(rn, imm8, puw)?)
}

/// LDR (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrImm(Load);

/// LDR (immediate) [DDI0553 rB.z §C2.4.78 p.667]
#[instruction(isa = Armv8m)]
impl LdrImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W32, Extend::Zero);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b01101, imm5[5], Rn[3], Rt[3])]
    fn t1(imm5: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::offset(low(Rn), imm5 << 2))))
    }

    #[encoding(0b10011, Rt[3], imm8[8])]
    fn t2(Rt: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::offset(SP, imm8 << 2))))
    }

    #[encoding(0b111110001101, Rn[4], Rt[4], imm12[12])]
    fn t3(Rn: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::offset(base(Rn)?, imm12))))
    }

    /// POP of one register is its form of SP plus 4, post-indexed.
    #[encoding(0b111110000101, Rn[4], Rt[4], 0b1, P[1], U[1], W[1], imm8[8])]
    fn t4(Rn: u32, Rt: u32, P: u32, U: u32, W: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, indexed(Rn, imm8, (P, U, W))?)))
    }
}

/// LDR (literal).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrLit(Load);

/// LDR (literal) [DDI0553 rB.z §C2.4.79 p.671]
#[instruction(isa = Armv8m)]
impl LdrLit {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W32, Extend::Zero);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b01001, Rt[3], imm8[8])]
    fn t1(Rt: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::literal(1, imm8 << 2))))
    }

    #[encoding(0b11111000, U[1], 0b1011111, Rt[4], imm12[12])]
    fn t2(U: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::literal(U, imm12))))
    }
}

/// LDR (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrReg(Load);

/// LDR (register) [DDI0553 rB.z §C2.4.80 p.673]
#[instruction(isa = Armv8m)]
impl LdrReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W32, Extend::Zero);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b0101100, Rm[3], Rn[3], Rt[3])]
    fn t1(Rm: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::reg(low(Rn), low(Rm), 0))))
    }

    #[encoding(0b111110000101, Rn[4], Rt[4], 0b000000, imm2[2], Rm[4])]
    fn t2(Rn: u32, Rt: u32, imm2: u32, Rm: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Load::register(Rn, (imm2, Rm))?)))
    }
}

/// LDRB (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrbImm(Load);

/// LDRB (immediate) [DDI0553 rB.z §C2.4.81 p.675]
#[instruction(isa = Armv8m)]
impl LdrbImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W8, Extend::Zero);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b01111, imm5[5], Rn[3], Rt[3])]
    fn t1(imm5: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::offset(low(Rn), imm5))))
    }

    #[encoding(0b111110001001, Rn[4], Rt[4], imm12[12])]
    fn t2(Rn: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Load::narrow(Rt, Address::offset(base(Rn)?, imm12)).map(Self)
    }

    #[encoding(0b111110000001, Rn[4], Rt[4], 0b1, P[1], U[1], W[1], imm8[8])]
    fn t3(Rn: u32, Rt: u32, P: u32, U: u32, W: u32, imm8: u32) -> Decoded<Self> {
        narrow_indexed(Rt, Rn, imm8, (P, U, W)).map(Self)
    }
}

/// LDRB (literal).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrbLit(Load);

/// LDRB (literal) [DDI0553 rB.z §C2.4.82 p.678]
#[instruction(isa = Armv8m)]
impl LdrbLit {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W8, Extend::Zero);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b11111000, U[1], 0b0011111, Rt[4], imm12[12])]
    fn t1(U: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Load::narrow(Rt, Address::literal(U, imm12)).map(Self)
    }
}

/// LDRB (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrbReg(Load);

/// LDRB (register) [DDI0553 rB.z §C2.4.83 p.680]
#[instruction(isa = Armv8m)]
impl LdrbReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W8, Extend::Zero);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b0101110, Rm[3], Rn[3], Rt[3])]
    fn t1(Rm: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::reg(low(Rn), low(Rm), 0))))
    }

    #[encoding(0b111110000001, Rn[4], Rt[4], 0b000000, imm2[2], Rm[4])]
    fn t2(Rn: u32, Rt: u32, imm2: u32, Rm: u32) -> Decoded<Self> {
        Load::narrow(Rt, Load::register(Rn, (imm2, Rm))?).map(Self)
    }
}

/// LDRH (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrhImm(Load);

/// LDRH (immediate) [DDI0553 rB.z §C2.4.90 p.690]
#[instruction(isa = Armv8m)]
impl LdrhImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W16, Extend::Zero);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b10001, imm5[5], Rn[3], Rt[3])]
    fn t1(imm5: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::offset(low(Rn), imm5 << 1))))
    }

    #[encoding(0b111110001011, Rn[4], Rt[4], imm12[12])]
    fn t2(Rn: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Load::narrow(Rt, Address::offset(base(Rn)?, imm12)).map(Self)
    }

    #[encoding(0b111110000011, Rn[4], Rt[4], 0b1, P[1], U[1], W[1], imm8[8])]
    fn t3(Rn: u32, Rt: u32, P: u32, U: u32, W: u32, imm8: u32) -> Decoded<Self> {
        narrow_indexed(Rt, Rn, imm8, (P, U, W)).map(Self)
    }
}

/// LDRH (literal).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrhLit(Load);

/// LDRH (literal) [DDI0553 rB.z §C2.4.91 p.693]
#[instruction(isa = Armv8m)]
impl LdrhLit {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W16, Extend::Zero);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b11111000, U[1], 0b0111111, Rt[4], imm12[12])]
    fn t1(U: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Load::narrow(Rt, Address::literal(U, imm12)).map(Self)
    }
}

/// LDRH (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrhReg(Load);

/// LDRH (register) [DDI0553 rB.z §C2.4.92 p.695]
#[instruction(isa = Armv8m)]
impl LdrhReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W16, Extend::Zero);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b0101101, Rm[3], Rn[3], Rt[3])]
    fn t1(Rm: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::reg(low(Rn), low(Rm), 0))))
    }

    #[encoding(0b111110000011, Rn[4], Rt[4], 0b000000, imm2[2], Rm[4])]
    fn t2(Rn: u32, Rt: u32, imm2: u32, Rm: u32) -> Decoded<Self> {
        Load::narrow(Rt, Load::register(Rn, (imm2, Rm))?).map(Self)
    }
}

/// LDRSB (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrsbImm(Load);

/// LDRSB (immediate) [DDI0553 rB.z §C2.4.94 p.698]
#[instruction(isa = Armv8m)]
impl LdrsbImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W8, Extend::Sign);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b111110011001, Rn[4], Rt[4], imm12[12])]
    fn t1(Rn: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Load::narrow(Rt, Address::offset(base(Rn)?, imm12)).map(Self)
    }

    #[encoding(0b111110010001, Rn[4], Rt[4], 0b1, P[1], U[1], W[1], imm8[8])]
    fn t2(Rn: u32, Rt: u32, P: u32, U: u32, W: u32, imm8: u32) -> Decoded<Self> {
        narrow_indexed(Rt, Rn, imm8, (P, U, W)).map(Self)
    }
}

/// LDRSB (literal).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrsbLit(Load);

/// LDRSB (literal) [DDI0553 rB.z §C2.4.95 p.700]
#[instruction(isa = Armv8m)]
impl LdrsbLit {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W8, Extend::Sign);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b11111001, U[1], 0b0011111, Rt[4], imm12[12])]
    fn t1(U: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Load::narrow(Rt, Address::literal(U, imm12)).map(Self)
    }
}

/// LDRSB (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrsbReg(Load);

/// LDRSB (register) [DDI0553 rB.z §C2.4.96 p.702]
#[instruction(isa = Armv8m)]
impl LdrsbReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W8, Extend::Sign);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b0101011, Rm[3], Rn[3], Rt[3])]
    fn t1(Rm: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::reg(low(Rn), low(Rm), 0))))
    }

    #[encoding(0b111110010001, Rn[4], Rt[4], 0b000000, imm2[2], Rm[4])]
    fn t2(Rn: u32, Rt: u32, imm2: u32, Rm: u32) -> Decoded<Self> {
        Load::narrow(Rt, Load::register(Rn, (imm2, Rm))?).map(Self)
    }
}

/// LDRSH (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrshImm(Load);

/// LDRSH (immediate) [DDI0553 rB.z §C2.4.98 p.705]
#[instruction(isa = Armv8m)]
impl LdrshImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W16, Extend::Sign);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b111110011011, Rn[4], Rt[4], imm12[12])]
    fn t1(Rn: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Load::narrow(Rt, Address::offset(base(Rn)?, imm12)).map(Self)
    }

    #[encoding(0b111110010011, Rn[4], Rt[4], 0b1, P[1], U[1], W[1], imm8[8])]
    fn t2(Rn: u32, Rt: u32, P: u32, U: u32, W: u32, imm8: u32) -> Decoded<Self> {
        narrow_indexed(Rt, Rn, imm8, (P, U, W)).map(Self)
    }
}

/// LDRSH (literal).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrshLit(Load);

/// LDRSH (literal) [DDI0553 rB.z §C2.4.99 p.707]
#[instruction(isa = Armv8m)]
impl LdrshLit {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W16, Extend::Sign);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b11111001, U[1], 0b0111111, Rt[4], imm12[12])]
    fn t1(U: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Load::narrow(Rt, Address::literal(U, imm12)).map(Self)
    }
}

/// LDRSH (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrshReg(Load);

/// LDRSH (register) [DDI0553 rB.z §C2.4.100 p.709]
#[instruction(isa = Armv8m)]
impl LdrshReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W16, Extend::Sign);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    #[encoding(0b0101111, Rm[3], Rn[3], Rt[3])]
    fn t1(Rm: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Load::new(Rt, Address::reg(low(Rn), low(Rm), 0))))
    }

    #[encoding(0b111110010011, Rn[4], Rt[4], 0b000000, imm2[2], Rm[4])]
    fn t2(Rn: u32, Rt: u32, imm2: u32, Rm: u32) -> Decoded<Self> {
        Load::narrow(Rt, Load::register(Rn, (imm2, Rm))?).map(Self)
    }
}

/// STR (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrImm(Store);

/// STR (immediate) [DDI0553 rB.z §C2.4.224 p.911]
#[instruction(isa = Armv8m)]
impl StrImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W32);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b01100, imm5[5], Rn[3], Rt[3])]
    fn t1(imm5: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Store::new(
            low(Rt),
            Address::offset(low(Rn), imm5 << 2),
        )))
    }

    #[encoding(0b10010, Rt[3], imm8[8])]
    fn t2(Rt: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self(Store::new(low(Rt), Address::offset(SP, imm8 << 2))))
    }

    #[encoding(0b111110001100, Rn[4], Rt[4], imm12[12])]
    fn t3(Rn: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        let n = base(Rn)?;
        Ok(Self(Store::new(not_pc(Rt)?, Address::offset(n, imm12))))
    }

    /// PUSH of one register is its form of SP minus 4, pre-indexed with writeback.
    #[encoding(0b111110000100, Rn[4], Rt[4], 0b1, P[1], U[1], W[1], imm8[8])]
    fn t4(Rn: u32, Rt: u32, P: u32, U: u32, W: u32, imm8: u32) -> Decoded<Self> {
        let address = indexed(Rn, imm8, (P, U, W))?;
        Ok(Self(Store::new(not_pc(Rt)?, address)))
    }
}

/// STR (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrReg(Store);

/// STR (register) [DDI0553 rB.z §C2.4.225 p.914]
#[instruction(isa = Armv8m)]
impl StrReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W32);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b0101000, Rm[3], Rn[3], Rt[3])]
    fn t1(Rm: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Store::new(low(Rt), Address::reg(low(Rn), low(Rm), 0))))
    }

    #[encoding(0b111110000100, Rn[4], Rt[4], 0b000000, imm2[2], Rm[4])]
    fn t2(Rn: u32, Rt: u32, imm2: u32, Rm: u32) -> Decoded<Self> {
        let address = Store::register(Rn, (imm2, Rm))?;
        Ok(Self(Store::new(not_pc(Rt)?, address)))
    }
}

/// STRB (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrbImm(Store);

/// STRB (immediate) [DDI0553 rB.z §C2.4.226 p.916]
#[instruction(isa = Armv8m)]
impl StrbImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W8);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b01110, imm5[5], Rn[3], Rt[3])]
    fn t1(imm5: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Store::new(low(Rt), Address::offset(low(Rn), imm5))))
    }

    #[encoding(0b111110001000, Rn[4], Rt[4], imm12[12])]
    fn t2(Rn: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Store::narrow(Rt, Address::offset(base(Rn)?, imm12)).map(Self)
    }

    #[encoding(0b111110000000, Rn[4], Rt[4], 0b1, P[1], U[1], W[1], imm8[8])]
    fn t3(Rn: u32, Rt: u32, P: u32, U: u32, W: u32, imm8: u32) -> Decoded<Self> {
        Store::narrow(Rt, indexed(Rn, imm8, (P, U, W))?).map(Self)
    }
}

/// STRB (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrbReg(Store);

/// STRB (register) [DDI0553 rB.z §C2.4.227 p.919]
#[instruction(isa = Armv8m)]
impl StrbReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W8);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b0101010, Rm[3], Rn[3], Rt[3])]
    fn t1(Rm: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Store::new(low(Rt), Address::reg(low(Rn), low(Rm), 0))))
    }

    #[encoding(0b111110000000, Rn[4], Rt[4], 0b000000, imm2[2], Rm[4])]
    fn t2(Rn: u32, Rt: u32, imm2: u32, Rm: u32) -> Decoded<Self> {
        Store::narrow(Rt, Store::register(Rn, (imm2, Rm))?).map(Self)
    }
}

/// STRH (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrhImm(Store);

/// STRH (immediate) [DDI0553 rB.z §C2.4.233 p.930]
#[instruction(isa = Armv8m)]
impl StrhImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W16);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b10000, imm5[5], Rn[3], Rt[3])]
    fn t1(imm5: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Store::new(
            low(Rt),
            Address::offset(low(Rn), imm5 << 1),
        )))
    }

    #[encoding(0b111110001010, Rn[4], Rt[4], imm12[12])]
    fn t2(Rn: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Store::narrow(Rt, Address::offset(base(Rn)?, imm12)).map(Self)
    }

    #[encoding(0b111110000010, Rn[4], Rt[4], 0b1, P[1], U[1], W[1], imm8[8])]
    fn t3(Rn: u32, Rt: u32, P: u32, U: u32, W: u32, imm8: u32) -> Decoded<Self> {
        Store::narrow(Rt, indexed(Rn, imm8, (P, U, W))?).map(Self)
    }
}

/// STRH (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrhReg(Store);

/// STRH (register) [DDI0553 rB.z §C2.4.234 p.933]
#[instruction(isa = Armv8m)]
impl StrhReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.emit(x, Width::W16);
    }

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[encoding(0b0101001, Rm[3], Rn[3], Rt[3])]
    fn t1(Rm: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self(Store::new(low(Rt), Address::reg(low(Rn), low(Rm), 0))))
    }

    #[encoding(0b111110000010, Rn[4], Rt[4], 0b000000, imm2[2], Rm[4])]
    fn t2(Rn: u32, Rt: u32, imm2: u32, Rm: u32) -> Decoded<Self> {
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
    fn new(rt: u32, rt2: u32, load: bool, indexed: Option<Indexed>) -> Decoded<Self> {
        if load && rt == rt2 {
            return Err(Decode::Unpredictable);
        }
        let [t, t2] = not_sp_or_pc([rt, rt2])?;
        let case = indexed.and_then(|i| i.case(rt).or(i.case(rt2)));
        Ok(Self { t, t2, case })
    }

    /// LDRD from `first`, the address of the first word: both words staged, then the writeback of `indexed`, if
    /// any, then the two registers: a loaded base takes the loaded value [100230 r1p0-08 §C.11 p.126].
    fn load(self, x: &mut Emitter, first: Base, indexed: Option<Indexed>) {
        let stage = x.load_multiple(first, 2);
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
        for (k, t) in [(0, self.t), (4, self.t2)] {
            let a = indexed.emit(x);
            if k != 0 {
                x.lea(a, a, k);
            }
            let value = x.reg(t.into());
            x.store(Width::W32, Align::Natural, a, value);
        }
        if let Some((n, value)) = indexed.offset_address(x) {
            x.write(n, value);
        }
    }

    fn effects(self) -> Effects {
        Effects {
            memory: true,
            case: self.case,
            ..Effects::default()
        }
    }
}

/// The immediate forms of LDRD and STRD, of `P`, `U`, `W` and `imm8` times 4 on `Rn`: P and W 0 are other
/// instructions' patterns [DDI0553 rB.z §C2.4.85 p.683, SEE "Related encodings"], UNDEFINED until they are described,
/// before `Rn` 15 is UNPREDICTABLE [DDI0553 rB.z §C2.4.229 p.922] (LDRD's `Rn` 15 is its literal form, the more
/// specific pattern).
fn dual_indexed(rn: u32, imm8: u32, (p, u, w): (u32, u32, u32)) -> Decoded<Indexed> {
    if p == 0 && w == 0 {
        return Err(Decode::Undefined);
    }
    Ok(Indexed::new(not_pc(rn)?, imm8 << 2, (p, u, w)))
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

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::LoadDual
    }

    /// Rn 15 is LDRD (literal), the more specific pattern.
    #[encoding(0b1110100, P[1], U[1], 0b1, W[1], 0b1, Rn[4], Rt[4], Rt2[4], imm8[8])]
    fn t1(P: u32, U: u32, W: u32, Rn: u32, Rt: u32, Rt2: u32, imm8: u32) -> Decoded<Self> {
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
        self.0.load(x, Base::Address(first), None);
    }

    fn effects(&self) -> Effects {
        Effects {
            unaligned: Some(Unpredictable::UnalignedLdrdLiteral),
            ..self.0.effects()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::LoadDual
    }

    /// W 1 is UNPREDICTABLE.
    #[encoding(0b1110100, P[1], U[1], 0b1, W[1], 0b1, 0b1111, Rt[4], Rt2[4], imm8[8])]
    fn t1(P: u32, U: u32, W: u32, Rt: u32, Rt2: u32, imm8: u32) -> Decoded<Self> {
        if P == 0 && W == 0 {
            return Err(Decode::Undefined);
        }
        if W == 1 {
            return Err(Decode::Unpredictable);
        }
        Dual::new(Rt, Rt2, true, None).map(|dual| Self(dual, signed(imm8 << 2, U == 1)))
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

    fn effects(&self) -> Effects {
        self.0.effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::StoreDual
    }

    #[encoding(0b1110100, P[1], U[1], 0b1, W[1], 0b0, Rn[4], Rt[4], Rt2[4], imm8[8])]
    fn t1(P: u32, U: u32, W: u32, Rn: u32, Rt: u32, Rt2: u32, imm8: u32) -> Decoded<Self> {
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
    fn wide(rn: u32, registers: u32, wback: bool) -> Decoded<Self> {
        let base_in_list = wback && registers >> rn & 1 == 1;
        let (registers, count) = list(registers);
        Ok(Self {
            n: not_pc(rn)?,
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
        let registers = self.registers;
        let set_pc = registers >> 15 & 1 == 1;
        let n = self.n.number();
        let stage = x.load_multiple(Base::Reg(self.n, self.start(before)), self.count);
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
            x.store(Width::W32, Align::Natural, a, value);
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
            ..Effects::default()
        }
    }

    fn store_effects(self) -> Effects {
        Effects {
            memory: self.count > 0,
            case: self.case,
            ..Effects::default()
        }
    }

    fn count(self) -> u8 {
        u8::try_from(self.count).unwrap_or(u8::MAX)
    }
}

/// LDM, LDMIA, LDMFD.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ldm(Multiple);

/// LDM, LDMIA, LDMFD [DDI0553 rB.z §C2.4.76 p.659]
#[instruction(isa = Armv8m)]
impl Ldm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.load(x, false);
    }

    fn effects(&self) -> Effects {
        self.0.load_effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::LoadMultiple(self.0.count())
    }

    #[encoding(0b11001, Rn[3], register_list[8])]
    fn t1(Rn: u32, register_list: u32) -> Decoded<Self> {
        let (registers, count) = list(register_list);
        Ok(Self(Multiple {
            n: low(Rn),
            registers,
            count,
            wback: register_list >> Rn & 1 == 0,
            case: (register_list == 0).then_some(Unpredictable::EmptyList),
        }))
    }

    /// A list that names both the pc and the LR, or the SP (bit 13, a (0) bit), is UNPREDICTABLE with no instance:
    /// an encoding the decoding rejects; the M33 raises UNDEFINSTR for the SP in a list [100230 r1p0-08 §C.4 p.122].
    #[encoding(0b1110100010, W[1], 0b1, Rn[4], P[1], M[1], z[1], register_list[13])]
    fn t2(W: u32, Rn: u32, P: u32, M: u32, z: u32, register_list: u32) -> Decoded<Self> {
        if z == 1 || (P == 1 && M == 1) {
            return Err(Decode::Unpredictable);
        }
        Multiple::wide(Rn, P << 15 | M << 14 | register_list, W == 1).map(Self)
    }

    /// POP (registers).
    #[encoding(0b1011110, P[1], register_list[8])]
    fn t3(P: u32, register_list: u32) -> Decoded<Self> {
        let (registers, count) = list(P << 15 | register_list);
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

/// LDMDB, LDMEA [DDI0553 rB.z §C2.4.77 p.664]
#[instruction(isa = Armv8m)]
impl Ldmdb {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.load(x, true);
    }

    fn effects(&self) -> Effects {
        self.0.load_effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::LoadMultiple(self.0.count())
    }

    /// A list that names both the pc and the LR, or the SP (bit 13, a (0) bit), is UNPREDICTABLE with no instance:
    /// an encoding the decoding rejects; the M33 raises UNDEFINSTR for the SP in a list [100230 r1p0-08 §C.4 p.122].
    #[encoding(0b1110100100, W[1], 0b1, Rn[4], P[1], M[1], z[1], register_list[13])]
    fn t1(W: u32, Rn: u32, P: u32, M: u32, z: u32, register_list: u32) -> Decoded<Self> {
        if z == 1 || (P == 1 && M == 1) {
            return Err(Decode::Unpredictable);
        }
        Multiple::wide(Rn, P << 15 | M << 14 | register_list, W == 1).map(Self)
    }
}

/// STM, STMIA, STMEA.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stm(Multiple);

/// STM, STMIA, STMEA [DDI0553 rB.z §C2.4.222 p.905]
#[instruction(isa = Armv8m)]
impl Stm {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.store(x, false);
    }

    fn effects(&self) -> Effects {
        self.0.store_effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::StoreMultiple(self.0.count())
    }

    /// A listed base other than the lowest stores an UNKNOWN value: the M33 stores the initial one
    /// [100230 r1p0-08 §C.4 p.122], the case of a listed base.
    #[encoding(0b11000, Rn[3], register_list[8])]
    fn t1(Rn: u32, register_list: u32) -> Decoded<Self> {
        let (registers, count) = list(register_list);
        let lowest = register_list.trailing_zeros() == Rn;
        let base_in_list = register_list >> Rn & 1 == 1 && !lowest;
        let case = if register_list == 0 {
            Some(Unpredictable::EmptyList)
        } else {
            base_in_list.then_some(Unpredictable::BaseInList)
        };
        Ok(Self(Multiple {
            n: low(Rn),
            registers,
            count,
            wback: true,
            case,
        }))
    }

    /// A list that names the pc or the SP (bits 15 and 13, (0) bits) is UNPREDICTABLE with no instance: an encoding
    /// the decoding rejects; the M33 raises UNDEFINSTR for either [100230 r1p0-08 §C.4 p.122].
    #[encoding(0b1110100010, W[1], 0b0, Rn[4], z1[1], M[1], z2[1], register_list[13])]
    fn t2(W: u32, Rn: u32, z1: u32, M: u32, z2: u32, register_list: u32) -> Decoded<Self> {
        if z1 == 1 || z2 == 1 {
            return Err(Decode::Unpredictable);
        }
        Multiple::wide(Rn, M << 14 | register_list, W == 1).map(Self)
    }
}

/// STMDB, STMFD.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stmdb(Multiple);

/// STMDB, STMFD [DDI0553 rB.z §C2.4.223 p.908]
#[instruction(isa = Armv8m)]
impl Stmdb {
    fn emit(&self, x: &mut Emitter<'_>) {
        self.0.store(x, true);
    }

    fn effects(&self) -> Effects {
        self.0.store_effects()
    }

    fn cost(&self) -> CostClass {
        CostClass::StoreMultiple(self.0.count())
    }

    /// A list that names the pc or the SP (bits 15 and 13, (0) bits) is UNPREDICTABLE with no instance: an encoding
    /// the decoding rejects; the M33 raises UNDEFINSTR for either [100230 r1p0-08 §C.4 p.122].
    #[encoding(0b1110100100, W[1], 0b0, Rn[4], z1[1], M[1], z2[1], register_list[13])]
    fn t1(W: u32, Rn: u32, z1: u32, M: u32, z2: u32, register_list: u32) -> Decoded<Self> {
        if z1 == 1 || z2 == 1 {
            return Err(Decode::Unpredictable);
        }
        Multiple::wide(Rn, M << 14 | register_list, W == 1).map(Self)
    }

    /// PUSH (registers).
    #[encoding(0b1011010, M[1], register_list[8])]
    fn t2(M: u32, register_list: u32) -> Decoded<Self> {
        let (registers, count) = list(M << 14 | register_list);
        Ok(Self(Multiple {
            n: SP,
            registers,
            count,
            wback: true,
            case: (count == 0).then_some(Unpredictable::EmptyList),
        }))
    }
}

/// The unprivileged load of `rt` from `[Rn, #imm8]`: `t IN {13,15}` UNPREDICTABLE [DDI0553 rB.z §C2.4.102 p.712].
/// `n` 15 is the literal form of the same width (SEE), which this pattern fixes more bits of: its `imm12`,
/// subtracted, is `0b1110:imm8`, decoded as the literal form does, of a word (`narrow` false) or narrower.
fn unprivileged_load(rt: u32, rn: u32, imm8: u32, narrow: bool) -> Decoded<Load> {
    let Some(n) = RegNotPc::new(rn) else {
        let literal = Address::literal(0, 0xE00 | imm8);
        return if narrow {
            Load::narrow(rt, literal)
        } else {
            Ok(Load::new(rt, literal))
        };
    };
    let [t] = not_sp_or_pc([rt])?;
    Ok(Load::new(t.number(), Address::offset(n, imm8)))
}

/// The unprivileged store of `rt` at `[Rn, #imm8]`: `n` 15 UNDEFINED, `t IN {13,15}` UNPREDICTABLE [DDI0553 rB.z
/// §C2.4.236 p.936].
fn unprivileged_store(rt: u32, rn: u32, imm8: u32) -> Decoded<Store> {
    Store::narrow(rt, Address::offset(base(rn)?, imm8))
}

/// The unprivileged loads: each struct, its title, its encoding's first halfword, its width, its extension, and whether it is narrower than a word.
macro_rules! unprivileged_loads {
    ($($ty:ident, $doc:tt, $hw1:tt, $width:ident, $extend:ident, $narrow:tt;)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty(Load);

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                fn emit(&self, x: &mut Emitter<'_>) {
                    self.0.emit(x, Width::$width, Extend::$extend);
                }

                fn effects(&self) -> Effects {
                    self.0.effects()
                }

                fn cost(&self) -> CostClass {
                    CostClass::Load
                }

                #[encoding($hw1, Rn[4], Rt[4], 0b1110, imm8[8])]
                fn t1(Rn: u32, Rt: u32, imm8: u32) -> Decoded<Self> {
                    unprivileged_load(Rt, Rn, imm8, $narrow).map(Self)
                }
            }
        )*
    };
}

unprivileged_loads! {
    Ldrt, "LDRT [DDI0553 rB.z §C2.4.102 p.712]", 0b111110000101, W32, Zero, false;
    Ldrbt, "LDRBT [DDI0553 rB.z §C2.4.84 p.682]", 0b111110000001, W8, Zero, true;
    Ldrht, "LDRHT [DDI0553 rB.z §C2.4.93 p.697]", 0b111110000011, W16, Zero, true;
    Ldrsbt, "LDRSBT [DDI0553 rB.z §C2.4.97 p.704]", 0b111110010001, W8, Sign, true;
    Ldrsht, "LDRSHT [DDI0553 rB.z §C2.4.101 p.711]", 0b111110010011, W16, Sign, true;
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
                    self.0.emit(x, Width::$width);
                }

                fn effects(&self) -> Effects {
                    self.0.effects()
                }

                fn cost(&self) -> CostClass {
                    CostClass::Store
                }

                #[encoding($hw1, Rn[4], Rt[4], 0b1110, imm8[8])]
                fn t1(Rn: u32, Rt: u32, imm8: u32) -> Decoded<Self> {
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

/// A memory hint's registers: none is accessed. With `Rn` 15 a register or negative immediate form's pattern
/// fixes more bits than the literal form's, which `Rn` 15 is [DDI0553 rB.z §C2.4.141 p.790]: a NOP as well, but with `W`
/// 1, the literal form's bit 21, a (0), set: UNPREDICTABLE ([`pld_literal`]). Else an index `m IN {13,15}` is
/// UNPREDICTABLE.
fn hint(w: u32, rn: u32, rm: Option<u32>) -> Decoded<()> {
    match rm {
        _ if rn == 15 => pld_literal(w),
        Some(m) => not_sp_or_pc([m]).map(|_| ()),
        None => Ok(()),
    }
}

/// PLD (literal) with its bit 21 (`W` of PLDW's encodings), a (0) of its diagram [DDI0553 rB.z §C2.4.139 p.787]: a PLDW
/// with `Rn` 15 is "SEE "PLD (literal)"" [§C2.4.140 p.788, §C2.4.141 p.790], and a (0) that is 1 is UNPREDICTABLE [§C1.4.1
/// p.467 RJMVZ].
fn pld_literal(bit_21: u32) -> Decoded<()> {
    if bit_21 == 1 {
        Err(Decode::Unpredictable)
    } else {
        Ok(())
    }
}

/// The memory hints, NOPs with no cache to preload: each struct, its title, and its encodings.
macro_rules! memory_hints {
    ($($ty:ident, $doc:tt, { $($encoding:tt)* };)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty;

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                /// Nothing but its cycles.
                fn emit(&self, x: &mut Emitter<'_>) {
                    let _ = x;
                }

                fn effects(&self) -> Effects {
                    Effects::default()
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
        #[encoding(0b11111000, U[1], 0b0, z[1], 0b11111, 0b1111, imm12[12])]
        fn t1(U: u32, z: u32, imm12: u32) -> Decoded<Self> {
            let _ = (U, imm12);
            pld_literal(z).map(|()| Self)
        }
    };
    PldImm, "PLD, PLDW (immediate) [DDI0553 rB.z §C2.4.140 p.788]", {
        /// Rn 15 is the literal form, the more specific pattern.
        #[encoding(0b1111100010, W[1], 0b1, Rn[4], 0b1111, imm12[12])]
        fn t1(W: u32, Rn: u32, imm12: u32) -> Decoded<Self> {
            let _ = (W, Rn, imm12);
            Ok(Self)
        }

        #[encoding(0b1111100000, W[1], 0b1, Rn[4], 0b1111, 0b1100, imm8[8])]
        fn t2(W: u32, Rn: u32, imm8: u32) -> Decoded<Self> {
            let _ = imm8;
            hint(W, Rn, None).map(|()| Self)
        }
    };
    PldReg, "PLD, PLDW (register) [DDI0553 rB.z §C2.4.141 p.790]", {
        #[encoding(0b1111100000, W[1], 0b1, Rn[4], 0b1111, 0b000000, shift[2], Rm[4])]
        fn t1(W: u32, Rn: u32, shift: u32, Rm: u32) -> Decoded<Self> {
            let _ = shift;
            hint(W, Rn, Some(Rm)).map(|()| Self)
        }
    };
    PliImm, "PLI (immediate, literal) [DDI0553 rB.z §C2.4.142 p.791]", {
        /// Rn 15 is the literal form T3, the more specific pattern.
        #[encoding(0b111110011001, Rn[4], 0b1111, imm12[12])]
        fn t1(Rn: u32, imm12: u32) -> Decoded<Self> {
            let _ = (Rn, imm12);
            Ok(Self)
        }

        #[encoding(0b111110010001, Rn[4], 0b1111, 0b1100, imm8[8])]
        fn t2(Rn: u32, imm8: u32) -> Decoded<Self> {
            let _ = imm8;
            hint(0, Rn, None).map(|()| Self)
        }

        #[encoding(0b11111001, U[1], 0b0011111, 0b1111, imm12[12])]
        fn t3(U: u32, imm12: u32) -> Decoded<Self> {
            let _ = (U, imm12);
            Ok(Self)
        }
    };
    PliReg, "PLI (register) [DDI0553 rB.z §C2.4.143 p.793]", {
        #[encoding(0b111110010001, Rn[4], 0b1111, 0b000000, imm2[2], Rm[4])]
        fn t1(Rn: u32, imm2: u32, Rm: u32) -> Decoded<Self> {
            let _ = imm2;
            hint(0, Rn, Some(Rm)).map(|()| Self)
        }
    };
    ReservedHint, "Reserved hint [DDI0553 rB.z §C2.2.9.4 p.486, §C2.3.4.1 p.511, §C2.3.7.8 p.520]", {
        /// A 16-bit hint other than NOP, YIELD, WFE, WFI, SEV, whose patterns are more specific, and IT's of mask 0
        /// [DDI0553 rB.z §C2.2.9.4 p.486].
        #[encoding(0b10111111, hint[4], 0b0000)]
        fn t1(hint: u32) -> Decoded<Self> {
            let _ = hint;
            Ok(Self)
        }

        /// A 32-bit hint other than NOP, YIELD, WFE, WFI, SEV, CSDB; also those of the absent PACBTI and RAS
        /// extensions and DBG, which behave as NOP here [DDI0553 rB.z §C2.3.4.1 p.511].
        #[encoding(0b111100111010, z1[4], 0b10, z2[1], 0b0, z3[1], 0b000, hint[8])]
        fn t2(z1: u32, z2: u32, z3: u32, hint: u32) -> Decoded<Self> {
            let _ = (z1, z2, z3, hint);
            Ok(Self)
        }

        /// LDRSH (register)'s shape with Rt 15 [DDI0553 rB.z §C2.3.7.8 p.520].
        #[encoding(0b111110010011, Rn[4], 0b1111, 0b000000, imm2[2], Rm[4])]
        fn register(Rn: u32, imm2: u32, Rm: u32) -> Decoded<Self> {
            let _ = (Rn, imm2, Rm);
            Ok(Self)
        }

        /// LDRSH (immediate) T2's negative offset with Rt 15 [DDI0553 rB.z §C2.3.7.10 p.520].
        #[encoding(0b111110010011, Rn[4], 0b1111, 0b1100, imm8[8])]
        fn negative(Rn: u32, imm8: u32) -> Decoded<Self> {
            let _ = (Rn, imm8);
            Ok(Self)
        }

        /// LDRSH (immediate) T1 with Rt 15 [DDI0553 rB.z §C2.3.7.13 p.521].
        #[encoding(0b111110011011, Rn[4], 0b1111, imm12[12])]
        fn positive(Rn: u32, imm12: u32) -> Decoded<Self> {
            let _ = (Rn, imm12);
            Ok(Self)
        }

        /// LDRSH (literal) with Rt 15 [DDI0553 rB.z §C2.3.7.14 p.522].
        #[encoding(0b11111001, U[1], 0b0111111, 0b1111, imm12[12])]
        fn literal(U: u32, imm12: u32) -> Decoded<Self> {
            let _ = (U, imm12);
            Ok(Self)
        }
    };
}
