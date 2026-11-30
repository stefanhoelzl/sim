//! Data processing: ADD (immediate), ADD (SP plus immediate), ADD (register), CMN (immediate), CMP (immediate),
//! MOV (immediate), MOV (register) with the aliases LSL, LSR, ASR (immediate), and MUL. The operations follow
//! DDI0553 rB.z's text; the condition test is the step's. `HaveMainExt()` holds; a SEE whose target is described
//! is its more specific pattern. `RSPCheck` writes the register: the stack limits are stored, not checked.

use sim::desc::{Decode, Decoded, Reg, RegNotPc, encoding, instruction, x86};

use super::alu::{LogicOp, Second, logic};
use super::emit::{Operand, add, rrx_reads, sets_flags, shifted, writes};
use super::helpers::{
    SP, decode_imm_shift, destination, low, not_pc, setflags, t32_expand_imm, t32_expand_imm_c,
};
use super::{Carry, SRType, SetFlags};
use crate::translate::{
    Carry as FlagCarry, Effects, Emitter, FlagKind, Flags, Interworking, Writes,
};
use crate::{Armv8m, CostClass, Unpredictable};

/// ADD (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AddImm {
    d: RegNotPc,
    n: Reg,
    setflags: SetFlags,
    imm32: u32,
}

/// ADD (immediate) [DDI0553 rB.z §C2.4.5 p.537]
#[instruction(isa = Armv8m)]
impl AddImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        let n = x.reg(self.n);
        let flags = sets_flags(x, self.setflags);
        add(x, self.d, n, Operand::Imm(self.imm32), flags);
    }

    fn effects(&self) -> Effects {
        Effects {
            writes: writes(Flags::ALL, self.setflags),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0001110, imm3[3], Rn[3], Rd[3])]
    fn t1(imm3: u32, Rn: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Rd),
            n: Reg::new(Rn),
            setflags: SetFlags::OutsideItBlock,
            imm32: imm3,
        })
    }

    #[encoding(0b00110, Rdn[3], imm8[8])]
    fn t2(Rdn: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Rdn),
            n: Reg::new(Rdn),
            setflags: SetFlags::OutsideItBlock,
            imm32: imm8,
        })
    }

    #[encoding(0b11110, i[1], 0b0, 0b1000, S[1], Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t3(i: u32, S: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let imm32 = t32_expand_imm(i << 11 | imm3 << 8 | imm8).ok_or(Decode::Unpredictable)?;
        if Rd == 13 || Rn == 15 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: not_pc(Rd)?,
            n: Reg::new(Rn),
            setflags: setflags(S),
            imm32,
        })
    }

    #[encoding(0b11110, i[1], 0b1, 0b0000, 0b0, Rn[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t4(i: u32, Rn: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        if Rd == 13 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: not_pc(Rd)?,
            n: Reg::new(Rn),
            setflags: SetFlags::Never,
            imm32: i << 11 | imm3 << 8 | imm8,
        })
    }
}

/// ADD (SP plus immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AddSpImm {
    d: RegNotPc,
    setflags: SetFlags,
    imm32: u32,
}

/// ADD (SP plus immediate) [DDI0553 rB.z §C2.4.3 p.532]
#[instruction(isa = Armv8m)]
impl AddSpImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        let n = x.reg(Reg::new(13));
        let flags = sets_flags(x, self.setflags);
        add(x, self.d, n, Operand::Imm(self.imm32), flags);
    }

    fn effects(&self) -> Effects {
        Effects {
            writes: writes(Flags::ALL, self.setflags),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b10101, Rd[3], imm8[8])]
    fn t1(Rd: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Rd),
            setflags: SetFlags::Never,
            imm32: imm8 << 2,
        })
    }

    #[encoding(0b101100000, imm7[7])]
    fn t2(imm7: u32) -> Decoded<Self> {
        Ok(Self {
            d: SP,
            setflags: SetFlags::Never,
            imm32: imm7 << 2,
        })
    }

    #[encoding(0b11110, i[1], 0b0, 0b1000, S[1], 0b1101, 0b0, imm3[3], Rd[4], imm8[8])]
    fn t3(i: u32, S: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let imm32 = t32_expand_imm(i << 11 | imm3 << 8 | imm8).ok_or(Decode::Unpredictable)?;
        Ok(Self {
            d: not_pc(Rd)?,
            setflags: setflags(S),
            imm32,
        })
    }

    #[encoding(0b11110, i[1], 0b1, 0b0000, 0b0, 0b1101, 0b0, imm3[3], Rd[4], imm8[8])]
    fn t4(i: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self {
            d: not_pc(Rd)?,
            setflags: SetFlags::Never,
            imm32: i << 11 | imm3 << 8 | imm8,
        })
    }
}

/// CMN (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CmnImm {
    n: RegNotPc,
    imm32: u32,
}

/// CMN (immediate) [DDI0553 rB.z §C2.4.38 p.597]
#[instruction(isa = Armv8m)]
impl CmnImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        if x.flags_read() == Flags::NONE {
            return;
        }
        let n = x.reg(self.n.into());
        let s = x.scratch();
        let imm = self.imm32.cast_signed();
        x86!(x; mov Rd(s.id()), Rd(n.id()));
        x.set_flags(FlagKind::Add, |f| x86!(f; add Rd(s.id()), imm));
    }

    fn effects(&self) -> Effects {
        Effects {
            writes: (Flags::ALL, Writes::Always),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b11110, i[1], 0b0, 0b1000, 0b1, Rn[4], 0b0, imm3[3], 0b1111, imm8[8])]
    fn t1(i: u32, Rn: u32, imm3: u32, imm8: u32) -> Decoded<Self> {
        let imm32 = t32_expand_imm(i << 11 | imm3 << 8 | imm8).ok_or(Decode::Unpredictable)?;
        Ok(Self {
            n: not_pc(Rn)?,
            imm32,
        })
    }
}

/// CMP (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CmpImm {
    n: RegNotPc,
    imm32: u32,
}

/// CMP (immediate) [DDI0553 rB.z §C2.4.40 p.600]
#[instruction(isa = Armv8m)]
impl CmpImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        if x.flags_read() == Flags::NONE {
            return;
        }
        let n = x.reg(self.n.into());
        let imm = self.imm32.cast_signed();
        x.set_flags(FlagKind::Sub, |f| x86!(f; cmp Rd(n.id()), imm));
    }

    fn effects(&self) -> Effects {
        Effects {
            writes: (Flags::ALL, Writes::Always),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b00101, Rn[3], imm8[8])]
    fn t1(Rn: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self {
            n: low(Rn),
            imm32: imm8,
        })
    }

    #[encoding(0b11110, i[1], 0b0, 0b1101, 0b1, Rn[4], 0b0, imm3[3], 0b1111, imm8[8])]
    fn t2(i: u32, Rn: u32, imm3: u32, imm8: u32) -> Decoded<Self> {
        let imm32 = t32_expand_imm(i << 11 | imm3 << 8 | imm8).ok_or(Decode::Unpredictable)?;
        Ok(Self {
            n: not_pc(Rn)?,
            imm32,
        })
    }
}

/// ADD (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AddReg {
    d: RegNotPc,
    to_pc: bool,
    n: Reg,
    m: Reg,
    setflags: SetFlags,
    shift_t: SRType,
    shift_n: u32,
}

/// ADD (register) [DDI0553 rB.z §C2.4.7 p.542]
#[instruction(isa = Armv8m)]
impl AddReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        let m = shifted(x, self.m, self.shift_t, self.shift_n);
        let n = x.reg(self.n);
        if self.to_pc {
            let s = x.scratch();
            x86!(x; lea Rd(s.id()), [Rq(n.id()) + Rq(m.id())]);
            return x.branch_indirect(s, Interworking::No);
        }
        let flags = sets_flags(x, self.setflags);
        add(x, self.d, n, Operand::Reg(m), flags);
    }

    fn effects(&self) -> Effects {
        let to_pc = self.to_pc;
        let setflags = if to_pc {
            SetFlags::Never
        } else {
            self.setflags
        };
        Effects {
            reads: rrx_reads(self.shift_t),
            writes: writes(Flags::ALL, setflags),
            writes_pc: to_pc,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0001100, Rm[3], Rn[3], Rd[3])]
    fn t1(Rm: u32, Rn: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Rd),
            to_pc: false,
            n: Reg::new(Rn),
            m: Reg::new(Rm),
            setflags: SetFlags::OutsideItBlock,
            shift_t: SRType::Lsl,
            shift_n: 0,
        })
    }

    #[encoding(0b01000100, DN[1], Rm[4], Rdn[3])]
    fn t2(DN: u32, Rm: u32, Rdn: u32) -> Decoded<Self> {
        let n = DN << 3 | Rdn;
        if n == 15 && Rm == 15 {
            return Err(Decode::Unpredictable);
        }
        let (d, to_pc) = destination(n);
        Ok(Self {
            d,
            to_pc,
            n: Reg::new(n),
            m: Reg::new(Rm),
            setflags: SetFlags::Never,
            shift_t: SRType::Lsl,
            shift_n: 0,
        })
    }

    #[encoding(0b11101011000, S[1], Rn[4], z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
    fn t3(
        S: u32,
        Rn: u32,
        z: u32,
        imm3: u32,
        Rd: u32,
        imm2: u32,
        sr_type: u32,
        Rm: u32,
    ) -> Decoded<Self> {
        let _ = z;
        let (shift_t, shift_n) = decode_imm_shift(sr_type, imm3 << 2 | imm2);
        if Rd == 13 || Rn == 15 || Rm == 13 || Rm == 15 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: not_pc(Rd)?,
            to_pc: false,
            n: Reg::new(Rn),
            m: Reg::new(Rm),
            setflags: setflags(S),
            shift_t,
            shift_n,
        })
    }
}

/// MOV (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct MovImm {
    d: RegNotPc,
    setflags: SetFlags,
    imm32: u32,
    carry: Carry,
}

/// MOV (immediate) [DDI0553 rB.z §C2.4.119 p.741]
#[instruction(isa = Armv8m)]
impl MovImm {
    fn emit(&self, x: &mut Emitter<'_>) {
        let imm = self.imm32;
        let t = x.target(self.d);
        x86!(x; mov Rd(t.id()), imm.cast_signed());
        x.write(self.d, t);
        if sets_flags(x, self.setflags) {
            let c = match self.carry {
                Carry::Unchanged => None,
                Carry::Clear => Some(false),
                Carry::Set => Some(true),
            };
            x.set_constant_flags(imm >> 31 == 1, imm == 0, c);
        }
    }

    fn effects(&self) -> Effects {
        let c = if self.carry == Carry::Unchanged {
            Flags::NONE
        } else {
            Flags::C
        };
        Effects {
            writes: writes(Flags::N.or(Flags::Z).or(c), self.setflags),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b00100, Rd[3], imm8[8])]
    fn t1(Rd: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Rd),
            setflags: SetFlags::OutsideItBlock,
            imm32: imm8,
            carry: Carry::Unchanged,
        })
    }

    #[encoding(0b11110, i[1], 0b0, 0b0010, S[1], 0b1111, 0b0, imm3[3], Rd[4], imm8[8])]
    fn t2(i: u32, S: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let (imm32, carry) =
            t32_expand_imm_c(i << 11 | imm3 << 8 | imm8).ok_or(Decode::Unpredictable)?;
        if Rd == 13 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: not_pc(Rd)?,
            setflags: setflags(S),
            imm32,
            carry,
        })
    }

    /// The carry is UNKNOWN, but this encoding never sets the flags, so no carry is written.
    #[encoding(0b11110, i[1], 0b10, 0b0100, imm4[4], 0b0, imm3[3], Rd[4], imm8[8])]
    fn t3(i: u32, imm4: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        if Rd == 13 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: not_pc(Rd)?,
            setflags: SetFlags::Never,
            imm32: imm4 << 12 | i << 11 | imm3 << 8 | imm8,
            carry: Carry::Unchanged,
        })
    }
}

/// MOV (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct MovReg {
    d: RegNotPc,
    to_pc: bool,
    m: Reg,
    setflags: SetFlags,
    shift_t: SRType,
    shift_n: u32,
    unshifted_t2: bool,
}

/// MOV (register) [DDI0553 rB.z §C2.4.120 p.743]
#[instruction(isa = Armv8m)]
impl MovReg {
    fn emit(&self, x: &mut Emitter<'_>) {
        let to_pc = self.to_pc;
        let (t, n) = (self.shift_t, self.shift_n);
        if to_pc {
            let v = shifted(x, self.m, t, n);
            return x.branch_indirect(v, Interworking::No);
        }
        // The shifter's carry through `Carry::Stored`, as a logic instruction's.
        let second = Second::Reg { m: self.m, t, n };
        logic(x, LogicOp::Mov, (Some(self.d), None), second, self.setflags);
    }

    fn effects(&self) -> Effects {
        let to_pc = self.to_pc;
        let setflags = if to_pc {
            SetFlags::Never
        } else {
            self.setflags
        };
        let c = if self.shift_t == SRType::Lsl && self.shift_n == 0 {
            Flags::NONE
        } else {
            Flags::C
        };
        Effects {
            reads: rrx_reads(self.shift_t),
            writes: writes(Flags::N.or(Flags::Z).or(c), setflags),
            writes_pc: to_pc,
            in_it_block: self
                .unshifted_t2
                .then_some(Unpredictable::UnshiftedMovInItBlock),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b01000110, D[1], Rm[4], Rd[3])]
    fn t1(D: u32, Rm: u32, Rd: u32) -> Decoded<Self> {
        let (d, to_pc) = destination(D << 3 | Rd);
        Ok(Self {
            d,
            to_pc,
            m: Reg::new(Rm),
            setflags: SetFlags::Never,
            shift_t: SRType::Lsl,
            shift_n: 0,
            unshifted_t2: false,
        })
    }

    /// The aliases LSL, LSR, ASR (immediate); an `op` of 3 is another instruction's pattern [DDI0553 rB.z §C2.4.120
    /// p.743, SEE "Related encodings"]: UNDEFINED until those are described.
    #[encoding(0b000, op[2], imm5[5], Rm[3], Rd[3])]
    fn t2(op: u32, imm5: u32, Rm: u32, Rd: u32) -> Decoded<Self> {
        if op == 0b11 {
            return Err(Decode::Undefined);
        }
        let (shift_t, shift_n) = decode_imm_shift(op, imm5);
        Ok(Self {
            d: low(Rd),
            to_pc: false,
            m: Reg::new(Rm),
            setflags: SetFlags::OutsideItBlock,
            shift_t,
            shift_n,
            unshifted_t2: op == 0 && imm5 == 0,
        })
    }

    #[encoding(0b11101010010, S[1], 0b1111, z[1], imm3[3], Rd[4], imm2[2], sr_type[2], Rm[4])]
    fn t3(S: u32, z: u32, imm3: u32, Rd: u32, imm2: u32, sr_type: u32, Rm: u32) -> Decoded<Self> {
        let _ = z;
        let (shift_t, shift_n) = decode_imm_shift(sr_type, imm3 << 2 | imm2);
        let unpredictable = if S == 0 && (imm3 << 4 | imm2 << 2 | sr_type) == 0 {
            Rm == 15 || (Rd == 13 && Rm == 13)
        } else {
            Rd == 13 || Rm == 13 || Rm == 15
        };
        if unpredictable {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: not_pc(Rd)?,
            to_pc: false,
            m: Reg::new(Rm),
            setflags: setflags(S),
            shift_t,
            shift_n,
            unshifted_t2: false,
        })
    }
}

/// MUL.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mul {
    d: RegNotPc,
    n: RegNotPc,
    m: RegNotPc,
    setflags: SetFlags,
}

/// MUL [DDI0553 rB.z §C2.4.127 p.765]
#[instruction(isa = Armv8m)]
impl Mul {
    /// `mulx` takes R[n] in edx and leaves the flags alone; `test` sets N and Z of the product.
    fn emit(&self, x: &mut Emitter<'_>) {
        let dx = x.rdx();
        x.read_into(self.n.into(), dx);
        let m = x.reg(self.m.into());
        let t = x.target(self.d);
        x86!(x; mulx edx, Rd(t.id()), Rd(m.id()));
        if sets_flags(x, self.setflags) {
            let flags = FlagKind::Logic {
                carry: FlagCarry::Unchanged,
            };
            x.set_flags(flags, |f| x86!(f; test Rd(t.id()), Rd(t.id())));
        }
        x.write(self.d, t);
    }

    fn effects(&self) -> Effects {
        Effects {
            writes: writes(Flags::N.or(Flags::Z), self.setflags),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Multiply
    }

    #[encoding(0b0100001101, Rn[3], Rdm[3])]
    fn t1(Rn: u32, Rdm: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Rdm),
            n: low(Rn),
            m: low(Rdm),
            setflags: SetFlags::OutsideItBlock,
        })
    }

    #[encoding(0b111110110000, Rn[4], 0b1111, Rd[4], 0b0000, Rm[4])]
    fn t2(Rn: u32, Rd: u32, Rm: u32) -> Decoded<Self> {
        if Rd == 13 || Rn == 13 || Rm == 13 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: not_pc(Rd)?,
            n: not_pc(Rn)?,
            m: not_pc(Rm)?,
            setflags: SetFlags::Never,
        })
    }
}
