//! Branches and IT: B, BL, BX, and IT. Their decode-time IT-block checks read ITSTATE: they are in the
//! operations. Without the Security Extension the PE is never Secure, so BXNS is UNDEFINED, and BTI isn't described.

use sim::desc::{Decode, Decoded, Reg, encoding, instruction, x86};

use super::helpers::{LR, sign_extend};
use crate::facts::{Facts, PcRelative};
use crate::fields::{BranchOffset, Cond, FirstCond, Flag, Imm, ItMask, Register, ShouldBe, Target};
use crate::it;
use crate::translate::{Effects, Emitter, Flags, Interworking, cond_reads};
use crate::{Armv8m, CostClass, Unpredictable};

/// The offset of a 32-bit B or BL: the sign bit, then two bits that are J1 and J2 inverted unless the sign is set,
/// then the two immediates and a 0, sign-extended from 25 bits.
const fn long_offset(s: Flag, imm10: Imm<10>, (j1, j2): (Flag, Flag), imm11: Imm<11>) -> u32 {
    let s = s.value();
    let i1 = !(j1.value() ^ s) & 1;
    let i2 = !(j2.value() ^ s) & 1;
    sign_extend(
        s << 24 | i1 << 23 | i2 << 22 | imm10.value() << 12 | imm11.value() << 1,
        25,
    )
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
            x.if_condition(it::Cond::new(self.cond), |x| x.branch(target));
        }
    }

    fn effects(&self) -> Effects {
        let reads = if self.current {
            Flags::NONE
        } else {
            cond_reads(it::Cond::new(self.cond))
        };
        Effects {
            reads,
            writes_pc: true,
            in_it_block: (!self.current).then_some(Unpredictable::ConditionalBranchInItBlock),
            ..Effects::default()
        }
    }

    fn facts(&self) -> Facts {
        Facts {
            pc_relative: Some(PcRelative::Branch),
            ..Facts::reading_flags(self.effects().reads)
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Branch
    }

    /// A `cond` of 14 is UDF's pattern, 15 SVC's [DDI0553 rB.z §C2.4.19 p.565, SEE UDF and SVC]: UNDEFINED until
    /// they are described.
    #[encoding(0b1101, cond: Cond[4], imm8: BranchOffset<8>[8])]
    fn t1(cond: Cond, imm8: BranchOffset<8>) -> Decoded<Self> {
        if cond.value() >= 0b1110 {
            return Err(Decode::Undefined);
        }
        Ok(Self {
            cond: cond.value(),
            current: false,
            imm32: imm8.offset(),
        })
    }

    #[encoding(0b11100, imm11: BranchOffset<11>[11])]
    fn t2(imm11: BranchOffset<11>) -> Decoded<Self> {
        Ok(Self {
            cond: 0b1110,
            current: true,
            imm32: imm11.offset(),
        })
    }

    /// A `cond` of 14 or 15 is another instruction's pattern [DDI0553 rB.z §C2.4.19 p.565, SEE "Related
    /// encodings"]: UNDEFINED until those are described.
    #[encoding(0b11110, S: Flag[1], cond: Cond[4], imm6: Imm<6>[6], 0b10, J1: Flag[1], 0b0, J2: Flag[1], imm11: Imm<11>[11])]
    fn t3(S: Flag, cond: Cond, imm6: Imm<6>, J1: Flag, J2: Flag, imm11: Imm<11>) -> Decoded<Self> {
        if cond.value() >= 0b1110 {
            return Err(Decode::Undefined);
        }
        let imm = S.value() << 20
            | J2.value() << 19
            | J1.value() << 18
            | imm6.value() << 12
            | imm11.value() << 1;
        Ok(Self {
            cond: cond.value(),
            current: false,
            imm32: sign_extend(imm, 21),
        })
    }

    #[encoding(0b11110, S: Flag[1], imm10: Imm<10>[10], 0b10, J1: Flag[1], 0b1, J2: Flag[1], imm11: Imm<11>[11])]
    fn t4(S: Flag, imm10: Imm<10>, J1: Flag, J2: Flag, imm11: Imm<11>) -> Decoded<Self> {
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

    fn facts(&self) -> Facts {
        Facts {
            pc_relative: Some(PcRelative::Branch),
            ..Facts::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Branch
    }

    #[encoding(0b11110, S: Flag[1], imm10: Imm<10>[10], 0b11, J1: Flag[1], 0b1, J2: Flag[1], imm11: Imm<11>[11])]
    fn t1(S: Flag, imm10: Imm<10>, J1: Flag, J2: Flag, imm11: Imm<11>) -> Decoded<Self> {
        Ok(Self {
            imm32: long_offset(S, imm10, (J1, J2), imm11),
        })
    }
}

/// BX, BXNS.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bx {
    m: Reg,
}

/// BX, BXNS [DDI0553 rB.z §C2.4.29 p.584]
#[instruction(isa = Armv8m)]
impl Bx {
    fn emit(&self, x: &mut Emitter<'_>) {
        let m = x.reg(self.m);
        x.branch_indirect(m, Interworking::Bx);
    }

    fn effects(&self) -> Effects {
        Effects {
            writes_pc: true,
            case: matches!(self.m.number(), 13 | 15).then_some(Unpredictable::BranchSpPc),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Branch
    }

    /// `m IN {13,15}` UNPREDICTABLE [DDI0553 rB.z §C2.4.29 p.584], the case [`Unpredictable::BranchSpPc`]: the
    /// Cortex-M33 branches to SP, and to the pc's address plus 4 [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`,
    /// tests/vectors/results/bx-bxns.txt].
    #[encoding(0b010001110, Rm: Target[4], NS: Flag[1], z: ShouldBe<0b00>[2])]
    fn t1(Rm: Target, NS: Flag, z: ShouldBe<0b00>) -> Decoded<Self> {
        let _ = z;
        if NS.is_set() {
            return Err(Decode::Undefined);
        }
        Ok(Self { m: Rm.reg() })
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

    /// Whether its condition is one DDI0553 reserves: `firstcond` 1111, or AL with a `mask` of other than one bit
    /// [DDI0553 rB.z §C2.4.66 p.644].
    const fn reserved(self) -> bool {
        self.firstcond == 0b1111 || (self.firstcond == 0b1110 && self.mask.count_ones() != 1)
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
            case: self
                .reserved()
                .then_some(Unpredictable::ReservedItCondition),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::It
    }

    /// A `mask` of 0 is the hints' pattern [DDI0553 rB.z §C2.4.66 p.644, SEE "Related encodings"]: UNDEFINED until
    /// they are described. `firstcond` 1111, or AL with a `mask` of other than one bit, is the case
    /// [`Unpredictable::ReservedItCondition`], which sets ITSTATE all the same, 1111 tested as AL.
    #[encoding(0b10111111, firstcond: FirstCond[4], mask: ItMask[4])]
    fn t1(firstcond: FirstCond, mask: ItMask) -> Decoded<Self> {
        let (firstcond, mask) = (firstcond.value(), mask.value());
        if mask == 0 {
            return Err(Decode::Undefined);
        }
        Ok(Self { firstcond, mask })
    }
}
