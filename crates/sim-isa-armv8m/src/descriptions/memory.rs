//! Loads and stores: LDR (immediate) with the alias POP (one register), STR (immediate) with PUSH (one register),
//! LDM with POP (registers), and STMDB with PUSH (registers). `MemU[]` is a load or store of any alignment,
//! `MemA[]` one of natural alignment. The stack limit checks (`RSPCheck`, `ViolatesSPLim`) aren't described: the
//! limits are stored, not checked. A SEE of LDR (literal) decodes as UNDEFINED until that class is described.

use sim::desc::{Bits, Bool, Decode, Decoded, Reg, RegNotPc, Word, encoding, instruction, x86};
use sim::memory::{Align, Width};

use super::helpers::{SP, destination, low, not_pc};
use crate::translate::{Effects, Emitter, Interworking, Rd};
use crate::{Armv8m, CostClass, Unpredictable};

/// A base register where 15 is UNDEFINED: in LDR (immediate) T3 and T4 a SEE of LDR (literal), in STR (immediate)
/// T3 and T4 UNDEFINED.
fn base(n: u32) -> Decoded<RegNotPc> {
    RegNotPc::new(n).ok_or(Decode::Undefined)
}

/// LDR (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LdrImm {
    t: RegNotPc,
    to_pc: Bool,
    n: RegNotPc,
    imm32: Word,
    index: Bool,
    add: Bool,
    wback: Bool,
    /// The UNPREDICTABLE case of the encoding, which the core model resolves.
    case: Option<Unpredictable>,
}

/// LDR (immediate) [DDI0553 rB.z §C2.4.78 p.667]
#[instruction(isa = Armv8m)]
impl LdrImm {
    /// The load, then the offset address again from the base, which no register write has changed: the scratch
    /// registers don't outlive an access.
    fn emit(&self, x: &mut Emitter) {
        let to_pc = self.to_pc.get();
        let address = address(x, self.n, self.offset(), self.index.get());
        let data = x.load(Align::Any, address);
        let base = x.reg(self.n.into());
        let offset_addr = x.scratch();
        x86!(x; lea Rd(offset_addr.id()), [Rq(base.id()) + self.offset()]);
        if to_pc {
            x.unless_aligned_pc_load(if self.index.get() { offset_addr } else { base });
        }
        if self.wback.get() {
            x.write(self.n, offset_addr);
        }
        if to_pc {
            x.branch_indirect(data, Interworking::Bx);
        } else {
            x.write(self.t, data);
        }
    }

    fn effects(&self) -> Effects {
        Effects {
            memory: true,
            case: self.case,
            writes_pc: self.to_pc.get(),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Load
    }

    /// T3's and T4's decode-time IT-block check of a load of the pc reads ITSTATE: it is here.
    #[ir]
    fn operation(&self, isa: &Armv8m) {
        if self.to_pc && isa.in_it_block() && !isa.last_in_it_block() {
            unpredictable();
        }
        let offset_addr = if self.add {
            isa.state.r[self.n] + self.imm32
        } else {
            isa.state.r[self.n] - self.imm32
        };
        let address = if self.index {
            offset_addr
        } else {
            isa.state.r[self.n]
        };
        let data = load(address, Width::W32, Align::Any);
        if self.to_pc {
            if (address & 0b11) == 0 {
                isa.load_write_pc(data, self.n, offset_addr, self.wback);
            } else {
                unpredictable();
            }
        } else {
            if self.wback {
                isa.state.r[self.n] = offset_addr;
            }
            isa.state.r[self.t] = data;
        }
    }

    #[encoding(0b01101, imm5[5], Rn[3], Rt[3])]
    fn t1(imm5: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self::new(Rt, low(Bits::new(Rn)), imm5 << 2, (1, 1, 0)))
    }

    #[encoding(0b10011, Rt[3], imm8[8])]
    fn t2(Rt: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self::new(Rt, SP, imm8 << 2, (1, 1, 0)))
    }

    #[encoding(0b111110001101, Rn[4], Rt[4], imm12[12])]
    fn t3(Rn: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        Ok(Self::new(Rt, base(Rn)?, imm12, (1, 1, 0)))
    }

    /// The pre-indexed, upward form without writeback is a SEE of LDRT, which decodes as this offset form until it is described.
    #[encoding(0b111110000101, Rn[4], Rt[4], 0b1, P[1], U[1], W[1], imm8[8])]
    fn t4(Rn: u32, Rt: u32, P: u32, U: u32, W: u32, imm8: u32) -> Decoded<Self> {
        let n = base(Rn)?;
        if P == 0 && W == 0 {
            return Err(Decode::Undefined);
        }
        Ok(Self {
            case: (W == 1 && Rn == Rt).then_some(Unpredictable::BaseIsTransfer),
            ..Self::new(Rt, n, imm8, (P, U, W))
        })
    }
}

impl LdrImm {
    /// The offset from the base, `imm32` added or subtracted, as a displacement.
    const fn offset(&self) -> i32 {
        signed(self.imm32.get(), self.add.get())
    }

    /// The instance of `t`, base `n`, `imm32`, and the bits of `index`, `add`, and `wback`.
    fn new(rt: u32, base: RegNotPc, imm32: u32, (index, add, wback): (u32, u32, u32)) -> Self {
        let (t, to_pc) = destination(rt);
        Self {
            t,
            to_pc,
            n: base,
            imm32: Word::new(imm32),
            index: Bool::new(index == 1),
            add: Bool::new(add == 1),
            wback: Bool::new(wback == 1),
            case: None,
        }
    }
}

/// STR (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrImm {
    t: RegNotPc,
    n: RegNotPc,
    imm32: Word,
    index: Bool,
    add: Bool,
    wback: Bool,
    /// The UNPREDICTABLE case of the encoding, which the core model resolves.
    case: Option<Unpredictable>,
}

/// STR (immediate) [DDI0553 rB.z §C2.4.224 p.911]
#[instruction(isa = Armv8m)]
impl StrImm {
    fn emit(&self, x: &mut Emitter) {
        let offset = signed(self.imm32.get(), self.add.get());
        let address = address(x, self.n, offset, self.index.get());
        let value = x.reg(self.t.into());
        x.store(Align::Any, address, value);
        if self.wback.get() {
            let base = x.reg(self.n.into());
            let offset_addr = x.scratch();
            x86!(x; lea Rd(offset_addr.id()), [Rq(base.id()) + offset]);
            x.write(self.n, offset_addr);
        }
    }

    fn effects(&self) -> Effects {
        Effects {
            memory: true,
            case: self.case,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Store
    }

    #[ir]
    fn operation(&self, isa: &Armv8m) {
        let offset_addr = if self.add {
            isa.state.r[self.n] + self.imm32
        } else {
            isa.state.r[self.n] - self.imm32
        };
        let address = if self.index {
            offset_addr
        } else {
            isa.state.r[self.n]
        };
        store(address, isa.state.r[self.t], Width::W32, Align::Any);
        if self.wback {
            isa.state.r[self.n] = offset_addr;
        }
    }

    #[encoding(0b01100, imm5[5], Rn[3], Rt[3])]
    fn t1(imm5: u32, Rn: u32, Rt: u32) -> Decoded<Self> {
        Ok(Self::new(
            (low(Bits::new(Rt)), low(Bits::new(Rn))),
            imm5 << 2,
            (1, 1, 0),
        ))
    }

    #[encoding(0b10010, Rt[3], imm8[8])]
    fn t2(Rt: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self::new((low(Bits::new(Rt)), SP), imm8 << 2, (1, 1, 0)))
    }

    #[encoding(0b111110001100, Rn[4], Rt[4], imm12[12])]
    fn t3(Rn: u32, Rt: u32, imm12: u32) -> Decoded<Self> {
        let n = base(Rn)?;
        Ok(Self::new((not_pc(Rt)?, n), imm12, (1, 1, 0)))
    }

    /// The pre-indexed, upward form without writeback is a SEE of STRT, which decodes as this offset form until it is described.
    #[encoding(0b111110000100, Rn[4], Rt[4], 0b1, P[1], U[1], W[1], imm8[8])]
    fn t4(Rn: u32, Rt: u32, P: u32, U: u32, W: u32, imm8: u32) -> Decoded<Self> {
        let n = base(Rn)?;
        if P == 0 && W == 0 {
            return Err(Decode::Undefined);
        }
        Ok(Self {
            case: (W == 1 && Rn == Rt).then_some(Unpredictable::BaseIsTransfer),
            ..Self::new((not_pc(Rt)?, n), imm8, (P, U, W))
        })
    }
}

impl StrImm {
    /// The instance of `t` and base `n`, `imm32`, and the bits of `index`, `add`, and `wback`.
    fn new((t, n): (RegNotPc, RegNotPc), imm32: u32, (index, add, wback): (u32, u32, u32)) -> Self {
        Self {
            t,
            n,
            imm32: Word::new(imm32),
            index: Bool::new(index == 1),
            add: Bool::new(add == 1),
            wback: Bool::new(wback == 1),
            case: None,
        }
    }
}

/// `imm32` added (`add`) or subtracted, as a displacement.
const fn signed(imm32: u32, add: bool) -> i32 {
    if add {
        imm32.cast_signed()
    } else {
        imm32.wrapping_neg().cast_signed()
    }
}

/// The address of an access: base `n` plus `offset` if `index`, else the base.
fn address(x: &mut Emitter, n: RegNotPc, offset: i32, index: bool) -> Rd {
    let base = x.reg(n.into());
    let a = x.scratch();
    if index {
        x86!(x; lea Rd(a.id()), [Rq(base.id()) + offset]);
    } else {
        x86!(x; mov Rd(a.id()), Rd(base.id()));
    }
    x.free(base);
    a
}

/// The registers of a list and their count.
fn list(registers: u32) -> (Word, Word) {
    (Word::new(registers), Word::new(registers.count_ones()))
}

/// LDM, LDMIA, LDMFD.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ldm {
    n: RegNotPc,
    registers: Word,
    count: Word,
    wback: Bool,
    /// The UNPREDICTABLE case of the encoding, which the core model resolves.
    case: Option<Unpredictable>,
}

/// LDM, LDMIA, LDMFD [DDI0553 rB.z §C2.4.76 p.659]
#[instruction(isa = Armv8m)]
impl Ldm {
    /// Every word staged before the first register write; the base's own word, if listed, is its new value.
    fn emit(&self, x: &mut Emitter) {
        let registers = self.registers.get();
        let set_pc = registers >> 15 & 1 == 1;
        let n = self.n.number();
        x.load_multiple(self.n, self.count.get());
        let mut k = 0;
        for r in (0..15)
            .filter_map(RegNotPc::new)
            .filter(|r| registers >> r.number() & 1 == 1)
        {
            if r.number() != n {
                let v = x.staged(k);
                x.write(r, v);
                x.free(v);
            }
            k += 1;
        }
        let new_base = if registers >> n & 1 == 1 {
            let slot = (registers & ((1 << n) - 1)).count_ones();
            Some(x.staged(slot))
        } else if self.wback.get() {
            let (base, s) = (x.reg(self.n.into()), x.scratch());
            x86!(x; lea Rd(s.id()), [Rq(base.id()) + (4 * self.count.get()).cast_signed()]);
            Some(s)
        } else {
            None
        };
        let pc = set_pc.then(|| x.staged(k));
        x.unstage();
        if let Some(v) = new_base {
            x.write(self.n, v);
        }
        if let Some(pc) = pc {
            x.branch_indirect(pc, Interworking::Bx);
        }
    }

    fn effects(&self) -> Effects {
        Effects {
            memory: true,
            case: self.case,
            writes_pc: self.registers.get() >> 15 & 1 == 1,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::LoadMultiple(u8::try_from(self.count.get()).unwrap_or(u8::MAX))
    }

    /// `BitCount(registers)` is decoded: `count`. T2's and T3's decode-time IT-block check of a load of the pc reads
    /// ITSTATE: it is here.
    #[ir]
    fn operation(&self, isa: &Armv8m) {
        let set_pc = ((self.registers >> 15) & 1) == 1;
        if set_pc && isa.in_it_block() && !isa.last_in_it_block() {
            unpredictable();
        }
        let mut address = isa.state.r[self.n];
        let mut new_base = 0;
        for i in 0..15 {
            if ((self.registers >> i) & 1) == 1 {
                if word(self.n) != i {
                    isa.state.r[i] = load(address, Width::W32, Align::Natural);
                } else {
                    new_base = load(address, Width::W32, Align::Natural);
                }
                address = address + 4;
            }
        }
        let mut new_pc = 0;
        if set_pc {
            new_pc = load(address, Width::W32, Align::Natural);
        }
        let mut wback = self.wback;
        if ((self.registers >> word(self.n)) & 1) == 1 {
            wback = true;
        } else {
            new_base = isa.state.r[self.n] + 4 * self.count;
        }
        if set_pc {
            isa.load_write_pc(new_pc, self.n, new_base, wback);
        } else if wback {
            isa.state.r[self.n] = new_base;
        }
    }

    #[encoding(0b11001, Rn[3], register_list[8])]
    fn t1(Rn: u32, register_list: u32) -> Decoded<Self> {
        let (registers, count) = list(register_list);
        let wback = Bool::new(register_list >> Rn & 1 == 0);
        Ok(Self {
            n: low(Bits::new(Rn)),
            registers,
            count,
            wback,
            case: (register_list == 0).then_some(Unpredictable::EmptyList),
        })
    }

    /// A list that names both the pc and the LR, or no register, is UNPREDICTABLE with no instance: an
    /// encoding the decoding rejects.
    #[encoding(0b1110100010, W[1], 0b1, Rn[4], P[1], M[1], z[1], register_list[13])]
    fn t2(W: u32, Rn: u32, P: u32, M: u32, z: u32, register_list: u32) -> Decoded<Self> {
        let _ = z;
        let registers = P << 15 | M << 14 | register_list;
        if (P == 1 && M == 1) || registers == 0 {
            return Err(Decode::Unpredictable);
        }
        let base_in_list = W == 1 && registers >> Rn & 1 == 1;
        let (registers, count) = list(registers);
        Ok(Self {
            n: not_pc(Rn)?,
            registers,
            count,
            wback: Bool::new(W == 1),
            case: one_register(count.get()).or(base_in_list.then_some(Unpredictable::BaseInList)),
        })
    }

    /// POP (registers).
    #[encoding(0b1011110, P[1], register_list[8])]
    fn t3(P: u32, register_list: u32) -> Decoded<Self> {
        let registers = P << 15 | register_list;
        let (registers, count) = list(registers);
        Ok(Self {
            n: SP,
            registers,
            count,
            wback: Bool::new(true),
            case: (count.get() == 0).then_some(Unpredictable::EmptyList),
        })
    }
}

/// The case of a 32-bit list of `count` registers, one or more: UNPREDICTABLE of one.
const fn one_register(count: u32) -> Option<Unpredictable> {
    if count == 1 {
        Some(Unpredictable::OneRegister)
    } else {
        None
    }
}

/// STMDB, STMFD.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stmdb {
    n: RegNotPc,
    registers: Word,
    count: Word,
    wback: Bool,
    /// The UNPREDICTABLE case of the encoding, which the core model resolves.
    case: Option<Unpredictable>,
}

/// STMDB, STMFD [DDI0553 rB.z §C2.4.223 p.908]
#[instruction(isa = Armv8m)]
impl Stmdb {
    /// Each store addressed from the base again, which no store changes; a fault keeps the stores before it.
    fn emit(&self, x: &mut Emitter) {
        let registers = self.registers.get();
        let below = (4 * self.count.get()).wrapping_neg().cast_signed();
        let mut offset = below;
        for r in (0..15)
            .map(Reg::new)
            .filter(|r| registers >> r.number() & 1 == 1)
        {
            let (base, a) = (x.reg(self.n.into()), x.scratch());
            x86!(x; lea Rd(a.id()), [Rq(base.id()) + offset]);
            x.free(base);
            let value = x.reg(r);
            x.store(Align::Natural, a, value);
            offset += 4;
        }
        if self.wback.get() {
            let (base, s) = (x.reg(self.n.into()), x.scratch());
            x86!(x; lea Rd(s.id()), [Rq(base.id()) + below]);
            x.write(self.n, s);
        }
    }

    fn effects(&self) -> Effects {
        Effects {
            memory: self.count.get() > 0,
            case: self.case,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::StoreMultiple(u8::try_from(self.count.get()).unwrap_or(u8::MAX))
    }

    #[ir]
    fn operation(&self, isa: &Armv8m) {
        let mut address = isa.state.r[self.n] - 4 * self.count;
        for i in 0..15 {
            if ((self.registers >> i) & 1) == 1 {
                store(address, isa.state.r[i], Width::W32, Align::Natural);
                address = address + 4;
            }
        }
        if self.wback {
            isa.state.r[self.n] = isa.state.r[self.n] - 4 * self.count;
        }
    }

    /// A list of no register is UNPREDICTABLE with no instance: an encoding the decoding rejects.
    #[encoding(0b1110100100, W[1], 0b0, Rn[4], z1[1], M[1], z2[1], register_list[13])]
    fn t1(W: u32, Rn: u32, z1: u32, M: u32, z2: u32, register_list: u32) -> Decoded<Self> {
        let _ = (z1, z2);
        let registers = M << 14 | register_list;
        if registers == 0 {
            return Err(Decode::Unpredictable);
        }
        let base_in_list = W == 1 && registers >> Rn & 1 == 1;
        let (registers, count) = list(registers);
        Ok(Self {
            n: not_pc(Rn)?,
            registers,
            count,
            wback: Bool::new(W == 1),
            case: one_register(count.get()).or(base_in_list.then_some(Unpredictable::BaseInList)),
        })
    }

    /// PUSH (registers).
    #[encoding(0b1011010, M[1], register_list[8])]
    fn t2(M: u32, register_list: u32) -> Decoded<Self> {
        let registers = M << 14 | register_list;
        let (registers, count) = list(registers);
        Ok(Self {
            n: SP,
            registers,
            count,
            wback: Bool::new(true),
            case: (count.get() == 0).then_some(Unpredictable::EmptyList),
        })
    }
}
