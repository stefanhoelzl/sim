//! Data processing: ADD (immediate), ADD (SP plus immediate), ADD (register), CMN (immediate), CMP (immediate),
//! MOV (immediate), MOV (register) with the aliases LSL, LSR, ASR (immediate), and MUL. The operations follow
//! DDI0553 rB.z's text; the condition test is the step's. `HaveMainExt()` holds; a SEE whose target is described
//! is its more specific pattern. `RSPCheck` writes the register: the stack limits are stored, not checked.

use sim::desc::{Bits, Bool, Decode, Decoded, Reg, RegNotPc, Word, encoding, instruction};

use super::helpers::{
    SP, decode_imm_shift, destination, low, not_pc, t32_expand_imm, t32_expand_imm_c,
};
use super::{Carry, SRType, SetFlags};
use crate::Armv8m;

/// Whether an encoding with an S bit sets the flags: always if S is 1, else never.
const fn setflags(s: u32) -> SetFlags {
    if s == 1 {
        SetFlags::Always
    } else {
        SetFlags::Never
    }
}

/// ADD (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AddImm {
    d: RegNotPc,
    n: Reg,
    setflags: SetFlags,
    imm32: Word,
}

/// ADD (immediate) [DDI0553 rB.z §C2.4.5 p.537]
#[instruction(isa = Armv8m)]
impl AddImm {
    #[ir]
    fn operation(&self, isa: &Armv8m) {
        let (result, carry, overflow) = isa.add_with_carry(isa.r(self.n), self.imm32, false);
        isa.state.r[self.d] = result;
        if isa.applies(self.setflags) {
            isa.state.apsr_n = (result >> 31) == 1;
            isa.state.apsr_z = result == 0;
            isa.state.apsr_c = carry;
            isa.state.apsr_v = overflow;
        }
    }

    #[encoding(0b0001110, imm3[3], Rn[3], Rd[3])]
    fn t1(imm3: u32, Rn: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Bits::new(Rd)),
            n: Reg::new(Rn),
            setflags: SetFlags::OutsideItBlock,
            imm32: Word::new(imm3),
        })
    }

    #[encoding(0b00110, Rdn[3], imm8[8])]
    fn t2(Rdn: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Bits::new(Rdn)),
            n: Reg::new(Rdn),
            setflags: SetFlags::OutsideItBlock,
            imm32: Word::new(imm8),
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
            imm32: Word::new(imm32),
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
            imm32: Word::new(i << 11 | imm3 << 8 | imm8),
        })
    }
}

/// ADD (SP plus immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AddSpImm {
    d: RegNotPc,
    setflags: SetFlags,
    imm32: Word,
}

/// ADD (SP plus immediate) [DDI0553 rB.z §C2.4.3 p.532]
#[instruction(isa = Armv8m)]
impl AddSpImm {
    #[ir]
    fn operation(&self, isa: &Armv8m) {
        let (result, carry, overflow) = isa.add_with_carry(isa.state.r[13], self.imm32, false);
        isa.state.r[self.d] = result;
        if isa.applies(self.setflags) {
            isa.state.apsr_n = (result >> 31) == 1;
            isa.state.apsr_z = result == 0;
            isa.state.apsr_c = carry;
            isa.state.apsr_v = overflow;
        }
    }

    #[encoding(0b10101, Rd[3], imm8[8])]
    fn t1(Rd: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Bits::new(Rd)),
            setflags: SetFlags::Never,
            imm32: Word::new(imm8 << 2),
        })
    }

    #[encoding(0b101100000, imm7[7])]
    fn t2(imm7: u32) -> Decoded<Self> {
        Ok(Self {
            d: SP,
            setflags: SetFlags::Never,
            imm32: Word::new(imm7 << 2),
        })
    }

    #[encoding(0b11110, i[1], 0b0, 0b1000, S[1], 0b1101, 0b0, imm3[3], Rd[4], imm8[8])]
    fn t3(i: u32, S: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        let imm32 = t32_expand_imm(i << 11 | imm3 << 8 | imm8).ok_or(Decode::Unpredictable)?;
        Ok(Self {
            d: not_pc(Rd)?,
            setflags: setflags(S),
            imm32: Word::new(imm32),
        })
    }

    #[encoding(0b11110, i[1], 0b1, 0b0000, 0b0, 0b1101, 0b0, imm3[3], Rd[4], imm8[8])]
    fn t4(i: u32, imm3: u32, Rd: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self {
            d: not_pc(Rd)?,
            setflags: SetFlags::Never,
            imm32: Word::new(i << 11 | imm3 << 8 | imm8),
        })
    }
}

/// CMN (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CmnImm {
    n: RegNotPc,
    imm32: Word,
}

/// CMN (immediate) [DDI0553 rB.z §C2.4.38 p.597]
#[instruction(isa = Armv8m)]
impl CmnImm {
    #[ir]
    fn operation(&self, isa: &Armv8m) {
        let (result, carry, overflow) = isa.add_with_carry(isa.state.r[self.n], self.imm32, false);
        isa.state.apsr_n = (result >> 31) == 1;
        isa.state.apsr_z = result == 0;
        isa.state.apsr_c = carry;
        isa.state.apsr_v = overflow;
    }

    #[encoding(0b11110, i[1], 0b0, 0b1000, 0b1, Rn[4], 0b0, imm3[3], 0b1111, imm8[8])]
    fn t1(i: u32, Rn: u32, imm3: u32, imm8: u32) -> Decoded<Self> {
        let imm32 = t32_expand_imm(i << 11 | imm3 << 8 | imm8).ok_or(Decode::Unpredictable)?;
        Ok(Self {
            n: not_pc(Rn)?,
            imm32: Word::new(imm32),
        })
    }
}

/// CMP (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CmpImm {
    n: RegNotPc,
    imm32: Word,
}

/// CMP (immediate) [DDI0553 rB.z §C2.4.40 p.600]
#[instruction(isa = Armv8m)]
impl CmpImm {
    #[ir]
    fn operation(&self, isa: &Armv8m) {
        let (result, carry, overflow) = isa.add_with_carry(isa.state.r[self.n], !self.imm32, true);
        isa.state.apsr_n = (result >> 31) == 1;
        isa.state.apsr_z = result == 0;
        isa.state.apsr_c = carry;
        isa.state.apsr_v = overflow;
    }

    #[encoding(0b00101, Rn[3], imm8[8])]
    fn t1(Rn: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self {
            n: low(Bits::new(Rn)),
            imm32: Word::new(imm8),
        })
    }

    #[encoding(0b11110, i[1], 0b0, 0b1101, 0b1, Rn[4], 0b0, imm3[3], 0b1111, imm8[8])]
    fn t2(i: u32, Rn: u32, imm3: u32, imm8: u32) -> Decoded<Self> {
        let imm32 = t32_expand_imm(i << 11 | imm3 << 8 | imm8).ok_or(Decode::Unpredictable)?;
        Ok(Self {
            n: not_pc(Rn)?,
            imm32: Word::new(imm32),
        })
    }
}

/// ADD (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AddReg {
    d: RegNotPc,
    to_pc: Bool,
    n: Reg,
    m: Reg,
    setflags: SetFlags,
    shift_t: SRType,
    shift_n: Word,
}

/// ADD (register) [DDI0553 rB.z §C2.4.7 p.542]
#[instruction(isa = Armv8m)]
impl AddReg {
    /// T2's decode-time check, UNPREDICTABLE for a destination of the pc in an IT block but as its last
    /// instruction, reads ITSTATE: it is here.
    #[ir]
    fn operation(&self, isa: &Armv8m) {
        if self.to_pc && isa.in_it_block() && !isa.last_in_it_block() {
            unpredictable();
        }
        let shifted = isa.shift(isa.r(self.m), self.shift_t, self.shift_n, isa.state.apsr_c);
        let (result, carry, overflow) = isa.add_with_carry(isa.r(self.n), shifted, false);
        if self.to_pc {
            isa.branch_to(result);
        } else {
            isa.state.r[self.d] = result;
            if isa.applies(self.setflags) {
                isa.state.apsr_n = (result >> 31) == 1;
                isa.state.apsr_z = result == 0;
                isa.state.apsr_c = carry;
                isa.state.apsr_v = overflow;
            }
        }
    }

    #[encoding(0b0001100, Rm[3], Rn[3], Rd[3])]
    fn t1(Rm: u32, Rn: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Bits::new(Rd)),
            to_pc: Bool::new(false),
            n: Reg::new(Rn),
            m: Reg::new(Rm),
            setflags: SetFlags::OutsideItBlock,
            shift_t: SRType::Lsl,
            shift_n: Word::new(0),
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
            shift_n: Word::new(0),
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
            to_pc: Bool::new(false),
            n: Reg::new(Rn),
            m: Reg::new(Rm),
            setflags: setflags(S),
            shift_t,
            shift_n: Word::new(shift_n),
        })
    }
}

/// MOV (immediate).
#[derive(Clone, Copy, Debug)]
pub(crate) struct MovImm {
    d: RegNotPc,
    setflags: SetFlags,
    imm32: Word,
    carry: Carry,
}

/// MOV (immediate) [DDI0553 rB.z §C2.4.119 p.741]
#[instruction(isa = Armv8m)]
impl MovImm {
    /// `T32ExpandImm_C(.., APSR.C)` in decoding reads APSR.C: the decoded [`Carry`] names it.
    #[ir]
    fn operation(&self, isa: &Armv8m) {
        let carry = isa.carry_of(self.carry);
        let result = self.imm32;
        isa.state.r[self.d] = result;
        if isa.applies(self.setflags) {
            isa.state.apsr_n = (result >> 31) == 1;
            isa.state.apsr_z = result == 0;
            isa.state.apsr_c = carry;
        }
    }

    #[encoding(0b00100, Rd[3], imm8[8])]
    fn t1(Rd: u32, imm8: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Bits::new(Rd)),
            setflags: SetFlags::OutsideItBlock,
            imm32: Word::new(imm8),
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
            imm32: Word::new(imm32),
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
            imm32: Word::new(imm4 << 12 | i << 11 | imm3 << 8 | imm8),
            carry: Carry::Unchanged,
        })
    }
}

/// MOV (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct MovReg {
    d: RegNotPc,
    to_pc: Bool,
    m: Reg,
    setflags: SetFlags,
    shift_t: SRType,
    shift_n: Word,
    unshifted_t2: Bool,
}

/// MOV (register) [DDI0553 rB.z §C2.4.120 p.743]
#[instruction(isa = Armv8m)]
impl MovReg {
    /// T1's and T2's decode-time IT-block checks read ITSTATE: they are here. T2 without a shift, `unshifted_t2`,
    /// is UNPREDICTABLE in an IT block.
    #[ir]
    fn operation(&self, isa: &Armv8m) {
        if self.to_pc && isa.in_it_block() && !isa.last_in_it_block() {
            unpredictable();
        }
        if self.unshifted_t2 && isa.in_it_block() {
            unpredictable();
        }
        let (result, carry) =
            isa.shift_c(isa.r(self.m), self.shift_t, self.shift_n, isa.state.apsr_c);
        if self.to_pc {
            isa.branch_to(result);
        } else {
            isa.state.r[self.d] = result;
            if isa.applies(self.setflags) {
                isa.state.apsr_n = (result >> 31) == 1;
                isa.state.apsr_z = result == 0;
                isa.state.apsr_c = carry;
            }
        }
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
            shift_n: Word::new(0),
            unshifted_t2: Bool::new(false),
        })
    }

    /// The aliases LSL, LSR, ASR (immediate); an `op` of 3 is another instruction's pattern.
    #[encoding(0b000, op[2], imm5[5], Rm[3], Rd[3])]
    fn t2(op: u32, imm5: u32, Rm: u32, Rd: u32) -> Decoded<Self> {
        let (shift_t, shift_n) = decode_imm_shift(op, imm5);
        Ok(Self {
            d: low(Bits::new(Rd)),
            to_pc: Bool::new(false),
            m: Reg::new(Rm),
            setflags: SetFlags::OutsideItBlock,
            shift_t,
            shift_n: Word::new(shift_n),
            unshifted_t2: Bool::new(op == 0 && imm5 == 0),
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
            to_pc: Bool::new(false),
            m: Reg::new(Rm),
            setflags: setflags(S),
            shift_t,
            shift_n: Word::new(shift_n),
            unshifted_t2: Bool::new(false),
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
    /// `SInt(R[n]) * SInt(R[m])`, `[31:0]`: the pseudocode's comment says `UInt` gives the same, a word product.
    #[ir]
    fn operation(&self, isa: &Armv8m) {
        let result = isa.state.r[self.n] * isa.state.r[self.m];
        isa.state.r[self.d] = result;
        if isa.applies(self.setflags) {
            isa.state.apsr_n = (result >> 31) == 1;
            isa.state.apsr_z = result == 0;
        }
    }

    #[encoding(0b0100001101, Rn[3], Rdm[3])]
    fn t1(Rn: u32, Rdm: u32) -> Decoded<Self> {
        Ok(Self {
            d: low(Bits::new(Rdm)),
            n: low(Bits::new(Rn)),
            m: low(Bits::new(Rdm)),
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
