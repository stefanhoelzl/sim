//! Branches and IT: B, BL, BX, and IT. Their decode-time IT-block checks read ITSTATE: they are in the
//! operations. Without the Security Extension the PE is never Secure, so BXNS is UNDEFINED, and BTI isn't described.

use sim::desc::{Decode, Decoded, RegNotPc, encoding, instruction, x86};

use super::helpers::{LR, not_pc, sign_extend};
use crate::it::Cond;
use crate::translate::{Effects, Emitter, Flags, Interworking, cond_reads};
use crate::{Armv8m, CostClass, Unpredictable};

/// The offset of a 32-bit B or BL: the sign bit, then two bits that are J1 and J2 inverted unless the sign is set,
/// then the two immediates and a 0, sign-extended from 25 bits.
const fn long_offset(s: u32, imm10: u32, (j1, j2): (u32, u32), imm11: u32) -> u32 {
    let i1 = !(j1 ^ s) & 1;
    let i2 = !(j2 ^ s) & 1;
    sign_extend(s << 24 | i1 << 23 | i2 << 22 | imm10 << 12 | imm11 << 1, 25)
}

/// B.
#[derive(Clone, Copy, Debug)]
pub(crate) struct B {
    cond: u32,
    current: bool,
    imm32: u32,
}

/// B [DDI0553 rB.z §C2.4.19 p.565]
#[instruction(isa = Armv8m)]
impl B {
    /// T2 and T4 in an IT block branch under its condition, which the block code tests before.
    fn emit(&self, x: &mut Emitter<'_>) {
        let current = self.current;
        let target = x.pc().wrapping_add(4).wrapping_add(self.imm32);
        if current {
            x.branch(target);
        } else {
            x.if_condition(Cond::new(self.cond), |x| x.branch(target));
        }
    }

    fn effects(&self) -> Effects {
        let reads = if self.current {
            Flags::NONE
        } else {
            cond_reads(Cond::new(self.cond))
        };
        Effects {
            reads,
            writes_pc: true,
            in_it_block: (!self.current).then_some(Unpredictable::ConditionalBranchInItBlock),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Branch
    }

    /// A `cond` of 14 is UDF's pattern, 15 SVC's [DDI0553 rB.z §C2.4.19 p.565, SEE UDF and SVC]: UNDEFINED until
    /// they are described.
    #[encoding(0b1101, cond[4], imm8[8])]
    fn t1(cond: u32, imm8: u32) -> Decoded<Self> {
        if cond >= 0b1110 {
            return Err(Decode::Undefined);
        }
        Ok(Self {
            cond,
            current: false,
            imm32: sign_extend(imm8 << 1, 9),
        })
    }

    #[encoding(0b11100, imm11[11])]
    fn t2(imm11: u32) -> Decoded<Self> {
        Ok(Self {
            cond: 0b1110,
            current: true,
            imm32: sign_extend(imm11 << 1, 12),
        })
    }

    /// A `cond` of 14 or 15 is another instruction's pattern [DDI0553 rB.z §C2.4.19 p.565, SEE "Related
    /// encodings"]: UNDEFINED until those are described.
    #[encoding(0b11110, S[1], cond[4], imm6[6], 0b10, J1[1], 0b0, J2[1], imm11[11])]
    fn t3(S: u32, cond: u32, imm6: u32, J1: u32, J2: u32, imm11: u32) -> Decoded<Self> {
        if cond >= 0b1110 {
            return Err(Decode::Undefined);
        }
        let imm = S << 20 | J2 << 19 | J1 << 18 | imm6 << 12 | imm11 << 1;
        Ok(Self {
            cond,
            current: false,
            imm32: sign_extend(imm, 21),
        })
    }

    #[encoding(0b11110, S[1], imm10[10], 0b10, J1[1], 0b1, J2[1], imm11[11])]
    fn t4(S: u32, imm10: u32, J1: u32, J2: u32, imm11: u32) -> Decoded<Self> {
        Ok(Self {
            cond: 0b1110,
            current: true,
            imm32: long_offset(S, imm10, (J1, J2), imm11),
        })
    }
}

/// BL.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bl {
    imm32: u32,
}

/// BL [DDI0553 rB.z §C2.4.26 p.580]
#[instruction(isa = Armv8m)]
impl Bl {
    fn emit(&self, x: &mut Emitter<'_>) {
        let next = x.pc().wrapping_add(4);
        let lr = x.target(LR);
        x86!(x; mov Rd(lr.id()), (next | 1).cast_signed());
        x.write(LR, lr);
        x.branch(next.wrapping_add(self.imm32));
    }

    fn effects(&self) -> Effects {
        Effects {
            writes_pc: true,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Branch
    }

    #[encoding(0b11110, S[1], imm10[10], 0b11, J1[1], 0b1, J2[1], imm11[11])]
    fn t1(S: u32, imm10: u32, J1: u32, J2: u32, imm11: u32) -> Decoded<Self> {
        Ok(Self {
            imm32: long_offset(S, imm10, (J1, J2), imm11),
        })
    }
}

/// BX, BXNS.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bx {
    m: RegNotPc,
}

/// BX, BXNS [DDI0553 rB.z §C2.4.29 p.584]
#[instruction(isa = Armv8m)]
impl Bx {
    fn emit(&self, x: &mut Emitter<'_>) {
        let m = x.reg(self.m.into());
        x.branch_indirect(m, Interworking::Bx);
    }

    fn effects(&self) -> Effects {
        Effects {
            writes_pc: true,
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Branch
    }

    #[encoding(0b010001110, Rm[4], NS[1], z[2])]
    fn t1(Rm: u32, NS: u32, z: u32) -> Decoded<Self> {
        let _ = z;
        if NS == 1 {
            return Err(Decode::Undefined);
        }
        if Rm == 13 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self { m: not_pc(Rm)? })
    }
}

/// IT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct It {
    firstcond: u32,
    mask: u32,
}

impl It {
    /// ITSTATE after IT: `firstcond:mask` [DDI0553 rB.z §C2.4.66 p.645].
    const fn itstate(self) -> u8 {
        (self.firstcond << 4 | self.mask).to_le_bytes()[0]
    }
}

/// IT [DDI0553 rB.z §C2.4.66 p.644]
#[instruction(isa = Armv8m)]
impl It {
    fn emit(&self, x: &mut Emitter<'_>) {
        x.set_itstate(self.itstate());
    }

    fn effects(&self) -> Effects {
        Effects {
            sets_itstate: Some(self.itstate()),
            in_it_block: Some(Unpredictable::NestedIt),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::It
    }

    /// A `mask` of 0 is the hints' pattern [DDI0553 rB.z §C2.4.66 p.644, SEE "Related encodings"]: UNDEFINED until
    /// they are described.
    #[encoding(0b10111111, firstcond[4], mask[4])]
    fn t1(firstcond: u32, mask: u32) -> Decoded<Self> {
        if mask == 0 {
            return Err(Decode::Undefined);
        }
        if firstcond == 0b1111 || (firstcond == 0b1110 && mask.count_ones() != 1) {
            return Err(Decode::Unpredictable);
        }
        Ok(Self { firstcond, mask })
    }
}
