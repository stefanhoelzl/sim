//! Data processing: ADD (immediate), ADD (SP plus immediate), ADD (register), CMN (immediate), CMP (immediate),
//! MOV (immediate), MOV (register) with the aliases LSL, LSR, ASR (immediate), and MUL. The operations follow
//! DDI0553 rB.z's text; the condition test is the step's. `HaveMainExt()` holds; a SEE whose target is described
//! is its more specific pattern. `RSPCheck` of SP checks its stack's limit before the write, and raises STKOF below it.

use sim::__private::enc::Alu;
use sim::desc::{Decode, Decoded, Reg, RegNotPc, encoding, instruction, x86};

use super::alu::{LogicOp, Second, logic, sp_write};
use super::emit::{Operand, add, product, rrx_reads, sets_flags, shifted, writes};
use super::helpers::SP;
use super::{Carry, SRType, SetFlags};
use crate::facts::{Facts, State};
use crate::fields::{
    Destination, Dst, DstPc, Imm, ModImm, Register, SBit, ShiftAmount, ShiftType, ShouldBe, Src,
    SrcDst, SrcDstPc,
};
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
            stack_limit: self.d.number() == 13,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0001110, imm3: Imm<3>[3], Rn: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(imm3: Imm<3>, Rn: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self {
            d: Rd.reg(),
            n: Rn.reg().into(),
            setflags: SetFlags::OutsideItBlock,
            imm32: imm3.value(),
        })
    }

    #[encoding(0b00110, Rdn: SrcDst<3>[3], imm8: Imm<8>[8])]
    fn t2(Rdn: SrcDst<3>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self {
            d: Rdn.reg(),
            n: Rdn.reg().into(),
            setflags: SetFlags::OutsideItBlock,
            imm32: imm8.value(),
        })
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b1000, S: SBit[1], Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t3(imm12: ModImm, S: SBit, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        let imm32 = imm12.expand().ok_or(Decode::Unpredictable)?;
        if Rd.number() == 13 || Rn.number() == 15 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: Rd.not_pc()?,
            n: Rn.reg(),
            setflags: S.setflags(),
            imm32,
        })
    }

    #[encoding(0b11110, imm12: Imm<12>[1], 0b1, 0b0000, 0b0, Rn: Src<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t4(imm12: Imm<12>, Rn: Src<4>, Rd: Dst<4>) -> Decoded<Self> {
        if Rd.number() == 13 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: Rd.not_pc()?,
            n: Rn.reg(),
            setflags: SetFlags::Never,
            imm32: imm12.value(),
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
            stack_limit: self.d.number() == 13,
            ..Effects::default()
        }
    }

    /// SP, which the encodings name in no field, and a write of SP.
    fn facts(&self) -> Facts {
        Facts {
            sp_write: sp_write(self.d, Second::constant(self.imm32)),
            ..Facts::reading(State::SPSEL)
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b10101, Rd: Dst<3>[3], imm8: Imm<8>[8])]
    fn t1(Rd: Dst<3>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self {
            d: Rd.reg(),
            setflags: SetFlags::Never,
            imm32: imm8.value() << 2,
        })
    }

    #[encoding(0b101100000, imm7: Imm<7>[7])]
    fn t2(imm7: Imm<7>) -> Decoded<Self> {
        Ok(Self {
            d: SP,
            setflags: SetFlags::Never,
            imm32: imm7.value() << 2,
        })
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b1000, S: SBit[1], 0b1101, 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t3(imm12: ModImm, S: SBit, Rd: Dst<4>) -> Decoded<Self> {
        let imm32 = imm12.expand().ok_or(Decode::Unpredictable)?;
        Ok(Self {
            d: Rd.not_pc()?,
            setflags: S.setflags(),
            imm32,
        })
    }

    #[encoding(0b11110, imm12: Imm<12>[1], 0b1, 0b0000, 0b0, 0b1101, 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t4(imm12: Imm<12>, Rd: Dst<4>) -> Decoded<Self> {
        Ok(Self {
            d: Rd.not_pc()?,
            setflags: SetFlags::Never,
            imm32: imm12.value(),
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

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b1000, 0b1, Rn: Src<4>[4], 0b0, imm12[3], 0b1111, imm12[8])]
    fn t1(imm12: ModImm, Rn: Src<4>) -> Decoded<Self> {
        let imm32 = imm12.expand().ok_or(Decode::Unpredictable)?;
        Ok(Self {
            n: Rn.not_pc()?,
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
        x.set_flags(FlagKind::Sub, |f| f.op_imm(Alu::Cmp, n, imm));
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

    #[encoding(0b00101, Rn: Src<3>[3], imm8: Imm<8>[8])]
    fn t1(Rn: Src<3>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self {
            n: Rn.reg(),
            imm32: imm8.value(),
        })
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b1101, 0b1, Rn: Src<4>[4], 0b0, imm12[3], 0b1111, imm12[8])]
    fn t2(imm12: ModImm, Rn: Src<4>) -> Decoded<Self> {
        let imm32 = imm12.expand().ok_or(Decode::Unpredictable)?;
        Ok(Self {
            n: Rn.not_pc()?,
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
            stack_limit: !to_pc && self.d.number() == 13,
            ..Effects::default()
        }
    }

    fn facts(&self) -> Facts {
        Facts::reading_flags(self.effects().reads)
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b0001100, Rm: Src<3>[3], Rn: Src<3>[3], Rd: Dst<3>[3])]
    fn t1(Rm: Src<3>, Rn: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        Ok(Self {
            d: Rd.reg(),
            to_pc: false,
            n: Rn.reg().into(),
            m: Rm.reg().into(),
            setflags: SetFlags::OutsideItBlock,
            shift_t: SRType::Lsl,
            shift_n: 0,
        })
    }

    #[encoding(0b01000100, Rdn: SrcDstPc[1], Rm: Src<4>[4], Rdn[3])]
    fn t2(Rdn: SrcDstPc, Rm: Src<4>) -> Decoded<Self> {
        if Rdn.number() == 15 && Rm.number() == 15 {
            return Err(Decode::Unpredictable);
        }
        let (d, to_pc) = Rdn.destination();
        Ok(Self {
            d,
            to_pc,
            n: Rdn.reg(),
            m: Rm.reg(),
            setflags: SetFlags::Never,
            shift_t: SRType::Lsl,
            shift_n: 0,
        })
    }

    #[encoding(0b11101011000, S: SBit[1], Rn: Src<4>[4], z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t3(
        S: SBit,
        Rn: Src<4>,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        Rd: Dst<4>,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let (shift_t, shift_n) = sr_type.decode(imm5);
        if Rd.number() == 13 || Rn.number() == 15 || Rm.sp_or_pc() {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: Rd.not_pc()?,
            to_pc: false,
            n: Rn.reg(),
            m: Rm.reg(),
            setflags: S.setflags(),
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

    #[encoding(0b00100, Rd: Dst<3>[3], imm8: Imm<8>[8])]
    fn t1(Rd: Dst<3>, imm8: Imm<8>) -> Decoded<Self> {
        Ok(Self {
            d: Rd.reg(),
            setflags: SetFlags::OutsideItBlock,
            imm32: imm8.value(),
            carry: Carry::Unchanged,
        })
    }

    #[encoding(0b11110, imm12: ModImm[1], 0b0, 0b0010, S: SBit[1], 0b1111, 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t2(imm12: ModImm, S: SBit, Rd: Dst<4>) -> Decoded<Self> {
        let (imm32, carry) = imm12.expand_c().ok_or(Decode::Unpredictable)?;
        if Rd.number() == 13 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: Rd.not_pc()?,
            setflags: S.setflags(),
            imm32,
            carry,
        })
    }

    /// The carry is UNKNOWN, but this encoding never sets the flags, so no carry is written.
    #[encoding(0b11110, imm12: Imm<12>[1], 0b10, 0b0100, imm4: Imm<4>[4], 0b0, imm12[3], Rd: Dst<4>[4], imm12[8])]
    fn t3(imm12: Imm<12>, imm4: Imm<4>, Rd: Dst<4>) -> Decoded<Self> {
        if Rd.number() == 13 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: Rd.not_pc()?,
            setflags: SetFlags::Never,
            imm32: imm4.value() << 12 | imm12.value(),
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
            stack_limit: !to_pc && self.d.number() == 13,
            in_it_block: self
                .unshifted_t2
                .then_some(Unpredictable::UnshiftedMovInItBlock),
            ..Effects::default()
        }
    }

    /// The flags it reads, and a write of SP.
    fn facts(&self) -> Facts {
        let (m, t, n) = (self.m, self.shift_t, self.shift_n);
        let sp_write = sp_write(self.d, Second::Reg { m, t, n });
        Facts {
            sp_write,
            ..Facts::reading_flags(self.effects().reads)
        }
        .with_stack()
    }

    fn cost(&self) -> CostClass {
        CostClass::Alu
    }

    #[encoding(0b01000110, Rd: DstPc[1], Rm: Src<4>[4], Rd[3])]
    fn t1(Rd: DstPc, Rm: Src<4>) -> Decoded<Self> {
        let (d, to_pc) = Rd.destination();
        Ok(Self {
            d,
            to_pc,
            m: Rm.reg(),
            setflags: SetFlags::Never,
            shift_t: SRType::Lsl,
            shift_n: 0,
            unshifted_t2: false,
        })
    }

    /// The aliases LSL, LSR, ASR (immediate); an `op` of 3 is another instruction's pattern [DDI0553 rB.z §C2.4.120
    /// p.743, SEE "Related encodings"]: UNDEFINED until those are described.
    #[encoding(0b000, op: ShiftType[2], imm5: ShiftAmount[5], Rm: Src<3>[3], Rd: Dst<3>[3])]
    fn t2(op: ShiftType, imm5: ShiftAmount, Rm: Src<3>, Rd: Dst<3>) -> Decoded<Self> {
        if op.value() == 0b11 {
            return Err(Decode::Undefined);
        }
        let (shift_t, shift_n) = op.decode(imm5);
        Ok(Self {
            d: Rd.reg(),
            to_pc: false,
            m: Rm.reg().into(),
            setflags: SetFlags::OutsideItBlock,
            shift_t,
            shift_n,
            unshifted_t2: op.value() == 0 && imm5.value() == 0,
        })
    }

    #[encoding(0b11101010010, S: SBit[1], 0b1111, z: ShouldBe<0>[1], imm5: ShiftAmount[3], Rd: Dst<4>[4], imm5[2], sr_type: ShiftType[2], Rm: Src<4>[4])]
    fn t3(
        S: SBit,
        z: ShouldBe<0>,
        imm5: ShiftAmount,
        Rd: Dst<4>,
        sr_type: ShiftType,
        Rm: Src<4>,
    ) -> Decoded<Self> {
        z.fixed(1)?;
        let (shift_t, shift_n) = sr_type.decode(imm5);
        let unshifted =
            S.setflags() == SetFlags::Never && imm5.value() == 0 && sr_type.value() == 0;
        let unpredictable = if unshifted {
            Rm.number() == 15 || (Rd.number() == 13 && Rm.number() == 13)
        } else {
            Rd.number() == 13 || Rm.sp_or_pc()
        };
        if unpredictable {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: Rd.not_pc()?,
            to_pc: false,
            m: Rm.reg(),
            setflags: S.setflags(),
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
    /// The low word; `test` sets N and Z of it.
    fn emit(&self, x: &mut Emitter<'_>) {
        let t = x.target(self.d);
        product(x, t, self.n, self.m);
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

    #[encoding(0b0100001101, Rn: Src<3>[3], Rdm: SrcDst<3>[3])]
    fn t1(Rn: Src<3>, Rdm: SrcDst<3>) -> Decoded<Self> {
        Ok(Self {
            d: Rdm.reg(),
            n: Rn.reg(),
            m: Rdm.reg(),
            setflags: SetFlags::OutsideItBlock,
        })
    }

    #[encoding(0b111110110000, Rn: Src<4>[4], 0b1111, Rd: Dst<4>[4], 0b0000, Rm: Src<4>[4])]
    fn t2(Rn: Src<4>, Rd: Dst<4>, Rm: Src<4>) -> Decoded<Self> {
        if Rd.number() == 13 || Rn.number() == 13 || Rm.number() == 13 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            d: Rd.not_pc()?,
            n: Rn.not_pc()?,
            m: Rm.not_pc()?,
            setflags: SetFlags::Never,
        })
    }
}
