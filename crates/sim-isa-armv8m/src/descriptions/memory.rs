//! Loads and stores: LDR (immediate) with the alias POP (one register), STR (immediate) with PUSH (one register),
//! LDM with POP (registers), and STMDB with PUSH (registers). `MemU[]` is a load or store of any alignment,
//! `MemA[]` one of natural alignment. The stack limit checks (`RSPCheck`, `ViolatesSPLim`) aren't described: the
//! limits are stored, not checked. A SEE of LDR (literal) decodes as UNDEFINED until that class is described.

use sim::desc::{Bits, Bool, Decode, Decoded, RegNotPc, Word, encoding, instruction};
use sim::memory::{Align, Width};

use super::helpers::{SP, destination, low, not_pc};
use crate::Armv8m;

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
}

/// LDR (immediate) [DDI0553 rB.z §C2.4.78 p.667]
#[instruction(isa = Armv8m)]
impl LdrImm {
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
        if W == 1 && Rn == Rt {
            return Err(Decode::Unpredictable);
        }
        Ok(Self::new(Rt, n, imm8, (P, U, W)))
    }
}

impl LdrImm {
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
}

/// STR (immediate) [DDI0553 rB.z §C2.4.224 p.911]
#[instruction(isa = Armv8m)]
impl StrImm {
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
        if W == 1 && Rn == Rt {
            return Err(Decode::Unpredictable);
        }
        Ok(Self::new((not_pc(Rt)?, n), imm8, (P, U, W)))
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
        }
    }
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
}

/// LDM, LDMIA, LDMFD [DDI0553 rB.z §C2.4.76 p.659]
#[instruction(isa = Armv8m)]
impl Ldm {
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
        if register_list == 0 {
            return Err(Decode::Unpredictable);
        }
        let (registers, count) = list(register_list);
        let wback = Bool::new(register_list >> Rn & 1 == 0);
        Ok(Self {
            n: low(Bits::new(Rn)),
            registers,
            count,
            wback,
        })
    }

    #[encoding(0b1110100010, W[1], 0b1, Rn[4], P[1], M[1], z[1], register_list[13])]
    fn t2(W: u32, Rn: u32, P: u32, M: u32, z: u32, register_list: u32) -> Decoded<Self> {
        let _ = z;
        let registers = P << 15 | M << 14 | register_list;
        if registers.count_ones() < 2 || (P == 1 && M == 1) || (W == 1 && registers >> Rn & 1 == 1)
        {
            return Err(Decode::Unpredictable);
        }
        let (registers, count) = list(registers);
        Ok(Self {
            n: not_pc(Rn)?,
            registers,
            count,
            wback: Bool::new(W == 1),
        })
    }

    /// POP (registers).
    #[encoding(0b1011110, P[1], register_list[8])]
    fn t3(P: u32, register_list: u32) -> Decoded<Self> {
        let registers = P << 15 | register_list;
        if registers == 0 {
            return Err(Decode::Unpredictable);
        }
        let (registers, count) = list(registers);
        Ok(Self {
            n: SP,
            registers,
            count,
            wback: Bool::new(true),
        })
    }
}

/// STMDB, STMFD.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stmdb {
    n: RegNotPc,
    registers: Word,
    count: Word,
    wback: Bool,
}

/// STMDB, STMFD [DDI0553 rB.z §C2.4.223 p.908]
#[instruction(isa = Armv8m)]
impl Stmdb {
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

    #[encoding(0b1110100100, W[1], 0b0, Rn[4], z1[1], M[1], z2[1], register_list[13])]
    fn t1(W: u32, Rn: u32, z1: u32, M: u32, z2: u32, register_list: u32) -> Decoded<Self> {
        let _ = (z1, z2);
        let registers = M << 14 | register_list;
        if registers.count_ones() < 2 || (W == 1 && registers >> Rn & 1 == 1) {
            return Err(Decode::Unpredictable);
        }
        let (registers, count) = list(registers);
        Ok(Self {
            n: not_pc(Rn)?,
            registers,
            count,
            wback: Bool::new(W == 1),
        })
    }

    /// PUSH (registers).
    #[encoding(0b1011010, M[1], register_list[8])]
    fn t2(M: u32, register_list: u32) -> Decoded<Self> {
        let registers = M << 14 | register_list;
        if registers == 0 {
            return Err(Decode::Unpredictable);
        }
        let (registers, count) = list(registers);
        Ok(Self {
            n: SP,
            registers,
            count,
            wback: Bool::new(true),
        })
    }
}
