//! The shared functions the sixteen instructions use, one per DDI0553 rB.z §E2.1 function with logic beyond one op:
//! decode-side `const fn`s on numbers, and operation-side `#[ir]` methods of the ISA, inlined into their callers.

use sim::desc::{Bits, Bool, Decode, Decoded, Reg, RegNotPc, Word, ir};

use super::{Carry, SRType, SetFlags};
use crate::Armv8m;

/// `T32ExpandImm_C` without its `carry_in` [DDI0553 rB.z §E2.1.399 p.2078]: the constant and its carry; `None` for
/// the UNPREDICTABLE constants.
pub(crate) const fn t32_expand_imm_c(imm12: u32) -> Option<(u32, Carry)> {
    let byte = imm12 & 0xFF;
    if imm12 >> 10 == 0 {
        let imm32 = match (imm12 >> 8) & 0b11 {
            0b00 => return Some((byte, Carry::Unchanged)),
            0b01 => byte << 16 | byte,
            0b10 => byte << 24 | byte << 8,
            _ => byte << 24 | byte << 16 | byte << 8 | byte,
        };
        if byte == 0 {
            None
        } else {
            Some((imm32, Carry::Unchanged))
        }
    } else {
        let imm32 = (0x80 | (imm12 & 0x7F)).rotate_right(imm12 >> 7);
        let carry = if imm32 >> 31 == 1 {
            Carry::Set
        } else {
            Carry::Clear
        };
        Some((imm32, carry))
    }
}

/// `T32ExpandImm` [DDI0553 rB.z §E2.1.398 p.2078]; `None` for the UNPREDICTABLE constants.
pub(crate) const fn t32_expand_imm(imm12: u32) -> Option<u32> {
    match t32_expand_imm_c(imm12) {
        Some((imm32, _)) => Some(imm32),
        None => None,
    }
}

/// `DecodeImmShift` [DDI0553 rB.z §E2.1.97 p.1959].
pub(crate) const fn decode_imm_shift(sr_type: u32, imm5: u32) -> (SRType, u32) {
    let amount = if imm5 == 0 { 32 } else { imm5 };
    match sr_type & 0b11 {
        0b00 => (SRType::Lsl, imm5),
        0b01 => (SRType::Lsr, amount),
        0b10 => (SRType::Asr, amount),
        _ if imm5 == 0 => (SRType::Rrx, 1),
        _ => (SRType::Ror, imm5),
    }
}

/// `SignExtend(x, 32)` of a `bits`-bit `x`, 1 to 32 bits [DDI0553 rB.z §E2.1.382 p.2074].
pub(crate) const fn sign_extend(x: u32, bits: u32) -> u32 {
    let shift = 32 - bits;
    ((x << shift).cast_signed() >> shift).cast_unsigned()
}

/// A register that decoding excludes from being the pc: UNPREDICTABLE if it is.
pub(crate) fn not_pc(n: u32) -> Decoded<RegNotPc> {
    RegNotPc::new(n).ok_or(Decode::Unpredictable)
}

/// The register of a field of three bits, R0 to R7: never the pc.
pub(crate) fn low(n: Bits<3>) -> RegNotPc {
    RegNotPc::new(n.get()).unwrap_or_default()
}

/// The stack pointer, R13.
pub(crate) const SP: RegNotPc = match RegNotPc::new(13) {
    Some(sp) => sp,
    None => panic!("13 isn't the pc"),
};

/// The link register, R14.
pub(crate) const LR: RegNotPc = match RegNotPc::new(14) {
    Some(lr) => lr,
    None => panic!("14 isn't the pc"),
};

/// A destination register that may be the pc: the register, 0 for the pc, and whether it is the pc. An operation
/// writes the register only where it isn't the pc.
pub(crate) fn destination(n: u32) -> (RegNotPc, Bool) {
    RegNotPc::new(n).map_or((RegNotPc::default(), Bool::new(true)), |d| {
        (d, Bool::new(false))
    })
}

impl Armv8m {
    /// `R[n]` read [DDI0553 rB.z §E2.1.337 p.2063]: R15 reads `this_instr_addr` plus 4 [DDI0553 rB.z §B3.3
    /// p.72].
    #[ir]
    pub(crate) fn r(&self, n: Reg) -> Word {
        if n == 15 {
            self.state.this_instr_addr + 4
        } else {
            self.state.r[n]
        }
    }

    /// `InITBlock()` [DDI0553 rB.z §E2.1.224 p.2017].
    #[ir]
    pub(crate) fn in_it_block(&self) -> Bool {
        (self.state.itstate & 0b1111) != 0
    }

    /// `LastInITBlock()` [DDI0553 rB.z §E2.1.271 p.2034].
    #[ir]
    pub(crate) fn last_in_it_block(&self) -> Bool {
        (self.state.itstate & 0b1111) == 0b1000
    }

    /// `CurrentCond()` but for B T1 and T3 [DDI0553 rB.z §C1.3.2 p.462]: ITSTATE\[7:4\] in an IT block, else AL.
    #[ir]
    pub(crate) fn current_cond(&self) -> Bits<4> {
        if self.in_it_block() {
            bits::<4>(word(self.state.itstate) >> 4)
        } else {
            0b1110
        }
    }

    /// `ConditionHolds(cond)` [DDI0553 rB.z §E2.1.56 p.1945], without `allowNV`.
    #[ir]
    pub(crate) fn condition_holds(&self, cond: Bits<4>) -> Bool {
        let n = self.state.apsr_n;
        let z = self.state.apsr_z;
        let c = self.state.apsr_c;
        let v = self.state.apsr_v;
        let base = cond >> 1;
        let result = if base == 0 {
            z
        } else if base == 1 {
            c
        } else if base == 2 {
            n
        } else if base == 3 {
            v
        } else if base == 4 {
            c && !z
        } else if base == 5 {
            n == v
        } else if base == 6 {
            n == v && !z
        } else {
            true
        };
        if (cond & 1) == 1 && cond != 0b1111 {
            !result
        } else {
            result
        }
    }

    /// `ConditionPassed()` [DDI0553 rB.z §E2.1.57 p.1946]: outside an IT block first, where the condition is AL.
    #[ir]
    pub(crate) fn condition_passed(&self) -> Bool {
        if self.in_it_block() {
            self.condition_holds(self.current_cond())
        } else {
            true
        }
    }

    /// `ITAdvance(itState)` [DDI0553 rB.z §E2.1.268 p.2034].
    #[ir]
    pub(crate) fn it_advance(&self, it: Bits<8>) -> Bits<8> {
        if (it & 0b1111) == 0b1000 {
            0
        } else if (it & 0b1111) != 0 {
            (it & 0b1110_0000) | ((it << 1) & 0b1_1111)
        } else {
            it
        }
    }

    /// The write of ITSTATE [DDI0553 rB.z §E2.1.269 p.2034]: `value` becomes the next instruction's ITSTATE.
    #[ir]
    pub(crate) fn set_itstate(&self, value: Bits<8>) {
        self.state.next_instr_itstate = value;
        self.state.it_state_changed = true;
    }

    /// `AddWithCarry(x, y, carry_in)` [DDI0553 rB.z §E2.1.20 p.1933]. The pseudocode compares unbounded integers;
    /// on 32-bit words the carry is the wrap of the sum and the overflow the rule of the signs.
    #[ir]
    pub(crate) fn add_with_carry(&self, x: Word, y: Word, carry_in: Bool) -> (Word, Bool, Bool) {
        let result = x + y + word(carry_in);
        let carry_out = if carry_in { result <= x } else { result < x };
        let overflow = (((x ^ result) & (y ^ result)) >> 31) == 1;
        (result, carry_out, overflow)
    }

    /// `LSL_C(x, shift)` [DDI0553 rB.z §E2.1.282 p.2037], `shift` 1 to 32.
    #[ir]
    pub(crate) fn lsl_c(&self, x: Word, shift: Word) -> (Word, Bool) {
        (x << shift, ((x >> (32 - shift)) & 1) == 1)
    }

    /// `LSR_C(x, shift)` [DDI0553 rB.z §E2.1.284 p.2038], `shift` 1 to 32.
    #[ir]
    pub(crate) fn lsr_c(&self, x: Word, shift: Word) -> (Word, Bool) {
        (x >> shift, ((x >> (shift - 1)) & 1) == 1)
    }

    /// `ASR_C(x, shift)` [DDI0553 rB.z §E2.1.26 p.1935], `shift` 1 to 32.
    #[ir]
    pub(crate) fn asr_c(&self, x: Word, shift: Word) -> (Word, Bool) {
        (asr(x, shift), ((asr(x, shift - 1)) & 1) == 1)
    }

    /// `ROR_C(x, shift)` [DDI0553 rB.z §E2.1.349 p.2066], `shift` 1 to 32.
    #[ir]
    pub(crate) fn ror_c(&self, x: Word, shift: Word) -> (Word, Bool) {
        let m = shift & 31;
        let result = (x >> m) | (x << (32 - m));
        (result, (result >> 31) == 1)
    }

    /// `RRX_C(x, carry_in)` [DDI0553 rB.z §E2.1.355 p.2067].
    #[ir]
    pub(crate) fn rrx_c(&self, x: Word, carry_in: Bool) -> (Word, Bool) {
        ((word(carry_in) << 31) | (x >> 1), (x & 1) == 1)
    }

    /// `Shift_C(value, srtype, amount, carry_in)` [DDI0553 rB.z §E2.1.379 p.2073]: the `case` as an `if` chain.
    #[ir]
    pub(crate) fn shift_c(
        &self,
        value: Word,
        sr_type: SRType,
        amount: Word,
        carry_in: Bool,
    ) -> (Word, Bool) {
        if amount == 0 {
            (value, carry_in)
        } else if sr_type == SRType::Lsl {
            self.lsl_c(value, amount)
        } else if sr_type == SRType::Lsr {
            self.lsr_c(value, amount)
        } else if sr_type == SRType::Asr {
            self.asr_c(value, amount)
        } else if sr_type == SRType::Ror {
            self.ror_c(value, amount)
        } else {
            self.rrx_c(value, carry_in)
        }
    }

    /// `Shift(value, srtype, amount, carry_in)` [DDI0553 rB.z §E2.1.378 p.2073].
    #[ir]
    pub(crate) fn shift(&self, value: Word, sr_type: SRType, amount: Word, carry_in: Bool) -> Word {
        let (result, _) = self.shift_c(value, sr_type, amount, carry_in);
        result
    }

    /// The carry an immediate's [`Carry`] names: APSR.C, or the decoded one.
    #[ir]
    pub(crate) fn carry_of(&self, carry: Carry) -> Bool {
        if carry == Carry::Unchanged {
            self.state.apsr_c
        } else {
            carry == Carry::Set
        }
    }

    /// Whether an instruction sets the flags: its [`SetFlags`], `!InITBlock()` evaluated here.
    #[ir]
    pub(crate) fn applies(&self, setflags: SetFlags) -> Bool {
        setflags == SetFlags::Always
            || (setflags == SetFlags::OutsideItBlock && !self.in_it_block())
    }

    /// `BranchTo(address)` [DDI0553 rB.z §E2.1.35 p.1938]: R15, the next instruction, is the address with bit 0
    /// cleared.
    #[ir]
    pub(crate) fn branch_to(&self, address: Word) {
        self.state.r[15] = address & 0xFFFF_FFFE;
    }

    /// `BranchCall(address)` without the Security Extension [DDI0553 rB.z §E2.1.33 p.1937]: EPSR.T from bit 0.
    #[ir]
    pub(crate) fn branch_call(&self, address: Word) {
        self.state.epsr_t = (address & 1) == 1;
        self.branch_to(address);
    }

    /// `BranchReturn(address)`'s normal case [DDI0553 rB.z §E2.1.34 p.1937]: `FNC_RETURN` and `EXC_RETURN` aren't
    /// described.
    #[ir]
    pub(crate) fn branch_return(&self, address: Word) {
        self.branch_call(address);
    }

    /// `LoadWritePC(address, baseReg, baseRegVal, baseRegUpdate)` without the stack limit and BTI
    /// [DDI0553 rB.z §E2.1.272 p.2034].
    #[ir]
    pub(crate) fn load_write_pc(
        &self,
        address: Word,
        base: RegNotPc,
        base_value: Word,
        base_update: Bool,
    ) {
        if base_update {
            self.state.r[base] = base_value;
        }
        self.branch_return(address);
    }
}
