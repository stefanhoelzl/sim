//! Branches beside feature 1's B, BL, BX, and IT: BLX (register), CBZ and CBNZ, TBB and TBH; and the hints and
//! others: NOP, BKPT, UDF. Without the Security Extension the PE is never Secure, so BLXNS is UNDEFINED.

use sim::Align;
use sim::desc::{Decode, Decoded, Reg, RegNotPc, encoding, instruction, x86};
use sim::memory::Width;

use super::helpers::LR;
use crate::facts::{self, Access, Facts, PcRelative, Transfer};
use crate::fields::{Base, Flag, Imm, Index, Register, ShouldBe, Src, Target};
use crate::translate::{Effects, Emitter, Extend, Interworking, Mark, Offset};
use crate::{Armv8m, CostClass, Exception, Unpredictable};

/// BLX, BLXNS.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Blx {
    m: RegNotPc,
}

/// BLX, BLXNS [DDI0553 rB.z §C2.4.27 p.581]
#[instruction(isa = Armv8m)]
impl Blx {
    /// The target copied before LR takes the next instruction's address with bit 0 set; then `BranchCall`, whose bit 0
    /// is EPSR.T and which never returns from an exception: an `EXC_RETURN` value is an address [DDI0553 rB.z §C2.4.27
    /// p.582 line 34] [DDI0553 rB.z §E2.1.33 p.1937].
    fn emit(&self, x: &mut Emitter<'_>) {
        let m = x.reg(self.m.into());
        let target = x.owned(m);
        let next = x.pc().wrapping_add(2) | 1;
        let lr = x.target(LR);
        x86!(x; mov Rd(lr.id()), next.cast_signed());
        x.write(LR, lr);
        x.branch_indirect(target, Interworking::Call);
    }

    fn effects(&self) -> Effects {
        Effects {
            writes_pc: true,
            case: (self.m.number() == 13).then_some(Unpredictable::BranchSpPc),
            ..Effects::default()
        }
    }

    fn facts(&self) -> Facts {
        Facts {
            pc_relative: Some(PcRelative::Link),
            ..Facts::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Branch
    }

    /// `m IN {13,15}` UNPREDICTABLE [DDI0553 rB.z §C2.4.27 p.581]: the pc raises UNDEFINSTR [100230 r1p0-08 §C.7
    /// p.123], SP is the case [`Unpredictable::BranchSpPc`], to which the Cortex-M33 branches [NUCLEO-U575ZI-Q,
    /// `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/blx-blxns.txt].
    #[encoding(0b010001111, Rm: Target[4], NS: Flag[1], z: ShouldBe<0b00>[2])]
    fn t1(Rm: Target, NS: Flag, z: ShouldBe<0b00>) -> Decoded<Self> {
        let _ = z;
        if NS.is_set() {
            return Err(Decode::Undefined);
        }
        Ok(Self { m: Rm.not_pc()? })
    }
}

/// CBNZ, CBZ.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cbz {
    n: RegNotPc,
    imm32: u32,
    nonzero: bool,
}

/// CBNZ, CBZ [DDI0553 rB.z §C2.4.31 p.588]
#[instruction(isa = Armv8m)]
impl Cbz {
    /// A branch where the register is zero (CBZ) or isn't (CBNZ), else the next instruction: a direct exit each.
    fn emit(&self, x: &mut Emitter<'_>) {
        let target = x.pc().wrapping_add(4).wrapping_add(self.imm32);
        let n = x.reg(self.n.into());
        x.if_zero(n, !self.nonzero, |x| x.branch(target));
    }

    fn effects(&self) -> Effects {
        Effects {
            writes_pc: true,
            in_it_block: Some(Unpredictable::CompareBranchInItBlock),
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

    #[encoding(0b1011, op: Flag[1], 0b0, imm6: Imm<6>[1], 0b1, imm6[5], Rn: Src<3>[3])]
    fn t1(op: Flag, imm6: Imm<6>, Rn: Src<3>) -> Decoded<Self> {
        Ok(Self {
            n: Rn.reg(),
            imm32: imm6.value() << 1,
            nonzero: op.is_set(),
        })
    }
}

/// TBB, TBH.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tbb {
    n: Reg,
    m: RegNotPc,
    halfwords: bool,
}

/// The alignment of a table's entry, `MemU[]`: none.
const TABLE: Align = Align::Any;

impl Tbb {
    /// The width of an entry, a byte or (TBH) a halfword, and the shift of the index that addresses it: what `emit`
    /// and `facts` read.
    const fn entry(self) -> (Width, u8) {
        if self.halfwords {
            (Width::W16, 1)
        } else {
            (Width::W8, 0)
        }
    }
}

/// TBB, TBH [DDI0553 rB.z §C2.4.249 p.957]
#[instruction(isa = Armv8m)]
impl Tbb {
    /// The table's entry at `R[n] + R[m]` (a byte) or `R[n] + 2 * R[m]` (a halfword), zero-extended, then
    /// `BranchWritePC(PC + 2 * entry)`, PC the instruction's address plus 4.
    fn emit(&self, x: &mut Emitter<'_>) {
        let (base, index) = (x.reg(self.n), x.reg(self.m.into()));
        let (width, shift) = self.entry();
        let a = x.address(base, Offset::Index(index, shift));
        let entry = x.load(width, Extend::Zero, TABLE, a);
        let pc = x.pc().wrapping_add(4).cast_signed();
        x86!(x; lea Rd(entry.id()), [Rq(entry.id()) * 2 + pc]);
        x.branch_indirect(entry, Interworking::Table);
    }

    fn effects(&self) -> Effects {
        Effects {
            memory: true,
            writes_pc: true,
            ..Effects::default()
        }
    }

    /// The load of the entry, from the pc where `Rn` names it, and the branch by it.
    fn facts(&self) -> Facts {
        let (width, shift) = self.entry();
        let n = self.n.number();
        let access = Access {
            transfer: Transfer::load(width),
            exclusive: false,
            align: TABLE,
            base: RegNotPc::new(n).map_or(facts::Base::Pc, |_| facts::Base::Register(n)),
            offset: facts::Offset::Index {
                register: self.m.number(),
                shift: u32::from(shift),
            },
            writeback: false,
            post: false,
        };
        Facts {
            pc_relative: Some(PcRelative::Branch),
            ..Facts::accessing(access)
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::TableBranch
    }

    /// `n` 13 and `m IN {13,15}` are UNPREDICTABLE.
    #[encoding(0b111010001101, Rn: Base<4>[4], z: ShouldBe<0b1111_0000>[8], 0b000, H: Flag[1], Rm: Index<4>[4])]
    fn t1(Rn: Base<4>, z: ShouldBe<0b1111_0000>, H: Flag, Rm: Index<4>) -> Decoded<Self> {
        let _ = z;
        if Rn.number() == 13 {
            return Err(Decode::Unpredictable);
        }
        Ok(Self {
            n: Rn.reg(),
            m: Rm.not_sp_or_pc()?,
            halfwords: H.is_set(),
        })
    }
}

/// NOP.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Nop;

/// NOP [DDI0553 rB.z §C2.4.130 p.770]
#[instruction(isa = Armv8m)]
impl Nop {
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

    #[encoding(0b1011111100000000)]
    fn t1() -> Decoded<Self> {
        Ok(Self)
    }

    #[encoding(0b111100111010, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0>[1], 0b000, 0b00000000)]
    fn t2(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0>) -> Decoded<Self> {
        let _ = (z1, z3);
        z2.fixed(1)?;
        Ok(Self)
    }
}

/// BKPT.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bkpt;

/// BKPT [DDI0553 rB.z §C2.4.25 p.579]
#[instruction(isa = Armv8m)]
impl Bkpt {
    /// The run ends at the BKPT, for the core model to halt or raise `DebugMonitor` or `HardFault`.
    fn emit(&self, x: &mut Emitter<'_>) {
        x.breakpoint();
    }

    /// Unconditional, inside an IT block too, and the block's end.
    fn effects(&self) -> Effects {
        Effects {
            mark: Some(Mark::Unconditional),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Exception
    }

    #[encoding(0b10111110, imm8: Imm<8>[8])]
    fn t1(imm8: Imm<8>) -> Decoded<Self> {
        let _ = imm8;
        Ok(Self)
    }
}

/// UDF.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Udf;

/// UDF [DDI0553 rB.z §C2.4.259 p.971]
#[instruction(isa = Armv8m)]
impl Udf {
    /// UNDEFINSTR where its condition passes.
    fn emit(&self, x: &mut Emitter<'_>) {
        x.raise(Exception::UndefInstr);
    }

    /// The block's end: where it raises, it leaves the block, the flags before it in their words.
    fn effects(&self) -> Effects {
        Effects {
            mark: Some(Mark::EndsBlock),
            ..Effects::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::Exception
    }

    #[encoding(0b11011110, imm8: Imm<8>[8])]
    fn t1(imm8: Imm<8>) -> Decoded<Self> {
        let _ = imm8;
        Ok(Self)
    }

    #[encoding(0b111101111111, imm4: Imm<4>[4], 0b1010, imm12: Imm<12>[12])]
    fn t2(imm4: Imm<4>, imm12: Imm<12>) -> Decoded<Self> {
        let _ = (imm4, imm12);
        Ok(Self)
    }
}
