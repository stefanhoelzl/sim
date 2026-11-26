//! Decoded instructions: one variant per family, with the encodings' differences resolved (immediates expanded,
//! shifts decoded, the flag setting and the IT rules applied by the decoder).

use sim::memory::Width;

use crate::it::Cond;

/// A general-purpose register, r0 to r15.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reg(u8);

impl Reg {
    pub(crate) const SP: Self = Self(13);
    pub(crate) const PC: Self = Self(15);

    /// The register numbered by the low 4 bits of `n`.
    pub(crate) const fn new(n: u32) -> Self {
        Self((n & 15) as u8)
    }

    pub(crate) const fn index(self) -> u8 {
        self.0
    }

    /// The bit of the register in a register list.
    pub(crate) const fn bit(self) -> u16 {
        1 << self.0
    }
}

/// An immediate shift after `DecodeImmShift` [DDI0553 rB.z §E2.1.97 p.1959]: amounts 1 to 32, but `Lsl(0)`, no shift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shift {
    Lsl(u8),
    Lsr(u8),
    Asr(u8),
    Ror(u8),
    Rrx,
}

impl Shift {
    pub(crate) const NONE: Self = Self::Lsl(0);
}

/// The kinds of a shift by a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShiftKind {
    Lsl,
    Lsr,
    Asr,
    Ror,
}

/// The second operand of data processing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operand {
    /// An immediate; `carry` is the carry out of `T32ExpandImm_C`, `None` where it leaves APSR.C.
    Imm { value: u32, carry: Option<bool> },
    /// A register with an immediate shift.
    Reg(Reg, Shift),
    /// A register shifted by the low byte of another one.
    RegShifted { rm: Reg, kind: ShiftKind, rs: Reg },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DpOp {
    And,
    Bic,
    Orr,
    Orn,
    Eor,
    Mov,
    Mvn,
    Tst,
    Teq,
    Add,
    Adc,
    Sub,
    Sbc,
    Rsb,
    Cmp,
    Cmn,
}

/// Data processing; `rd` is unused by the tests, `rn` by MOV and MVN.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DataProc {
    pub(crate) op: DpOp,
    pub(crate) flags: bool,
    pub(crate) rd: Reg,
    pub(crate) rn: Reg,
    pub(crate) op2: Operand,
}

/// What `SXT*` and `UXT*` extend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExtendFrom {
    Byte,
    Half,
    /// Bytes 0 and 2 into the two halfwords (`*XTB16`).
    DualByte,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BitsOp {
    Clz,
    Rbit,
    Rev,
    Rev16,
    Revsh,
}

/// The lanes of a parallel add or subtract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParallelOp {
    Add8,
    Add16,
    Sub8,
    Sub16,
    /// The high halves added, the low ones subtracted.
    Asx,
    /// The high halves subtracted, the low ones added.
    Sax,
}

/// How a parallel add or subtract treats its lanes' results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParallelKind {
    /// Modulo, setting APSR.GE.
    Modular,
    Saturating,
    Halving,
}

/// DSP multiplies with a 32-bit result; a `bool` selects the top halfword.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DspMulOp {
    /// `SMULxy`, `SMLAxy`.
    Halves { n: bool, m: bool },
    /// `SMULWy`, `SMLAWy`.
    Word { m: bool },
    /// `SMUAD`, `SMLAD`, `SMUSD`, `SMLSD`; `exchange` swaps Rm's halves.
    Dual { sub: bool, exchange: bool },
    /// `SMMUL`, `SMMLA`, `SMMLS`: the top word of the 64-bit result.
    MostSignificant { sub: bool, round: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LongMulOp {
    Smull,
    Umull,
    Smlal,
    Umlal,
    Umaal,
    /// `SMLALxy`.
    SmlalHalves {
        n: bool,
        m: bool,
    },
    /// `SMLALD`, `SMLSLD`.
    SmlalDual {
        sub: bool,
        exchange: bool,
    },
}

/// The offset of a single load or store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Offset {
    Imm(i32),
    /// `Rm, LSL #shift`, added.
    Reg {
        rm: Reg,
        shift: u8,
    },
}

/// `[rn, offset]`, `[rn, offset]!`, or `[rn], offset`; `rn` PC is the literal base `Align(PC, 4)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Address {
    pub(crate) rn: Reg,
    pub(crate) offset: Offset,
    /// Pre-indexed, else post-indexed.
    pub(crate) index: bool,
    pub(crate) wback: bool,
}

impl Address {
    pub(crate) const fn offset(rn: Reg, offset: i32) -> Self {
        Self {
            rn,
            offset: Offset::Imm(offset),
            index: true,
            wback: false,
        }
    }
}

/// The access of a single load or store; the unprivileged forms access as the others without an MPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Access {
    pub(crate) width: Width,
    pub(crate) signed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hint {
    /// `NOP`, `YIELD`, `CSDB`, the reserved hints, `PLD`, `PLI`.
    Nop,
    Sev,
    Wfi,
    Wfe,
}

/// A special register of `MRS` and `MSR` [DDI0553 rB.z §C2.4.125 p.755].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Special {
    /// A view of the xPSR: `SYSm` 0 to 3 and 5 to 7.
    Xpsr(u8),
    Msp,
    Psp,
    Msplim,
    Psplim,
    Primask,
    Basepri,
    BasepriMax,
    Faultmask,
    Control,
}

/// `MLA`, `MLS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MulAcc {
    pub(crate) sub: bool,
    pub(crate) rd: Reg,
    pub(crate) rn: Reg,
    pub(crate) rm: Reg,
    pub(crate) ra: Reg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MulLong {
    pub(crate) op: LongMulOp,
    pub(crate) lo: Reg,
    pub(crate) hi: Reg,
    pub(crate) rn: Reg,
    pub(crate) rm: Reg,
}

/// A DSP multiply; `ra` is the accumulator of the accumulating forms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DspMul {
    pub(crate) op: DspMulOp,
    pub(crate) rd: Reg,
    pub(crate) rn: Reg,
    pub(crate) rm: Reg,
    pub(crate) ra: Option<Reg>,
}

/// `SXT*`, `UXT*`; `rn` is the addend of the `*XTA*` forms; `rot` is 0, 8, 16, or 24.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Extend {
    pub(crate) signed: bool,
    pub(crate) from: ExtendFrom,
    pub(crate) rd: Reg,
    pub(crate) rn: Option<Reg>,
    pub(crate) rm: Reg,
    pub(crate) rot: u8,
}

/// `SBFX`, `UBFX`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BitExtract {
    pub(crate) signed: bool,
    pub(crate) rd: Reg,
    pub(crate) rn: Reg,
    pub(crate) lsb: u8,
    pub(crate) width: u8,
}

/// `SSAT` (`bits` 1 to 32), `USAT` (0 to 31), with an `LSL` or `ASR` shift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sat {
    pub(crate) signed: bool,
    pub(crate) rd: Reg,
    pub(crate) rn: Reg,
    pub(crate) bits: u8,
    pub(crate) shift: Shift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Parallel {
    pub(crate) signed: bool,
    pub(crate) kind: ParallelKind,
    pub(crate) op: ParallelOp,
    pub(crate) rd: Reg,
    pub(crate) rn: Reg,
    pub(crate) rm: Reg,
}

/// `PKHBT` (`top` false: the bottom of Rn, the top of `Rm LSL`), `PKHTB` (`Rm ASR`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pkh {
    pub(crate) top: bool,
    pub(crate) rd: Reg,
    pub(crate) rn: Reg,
    pub(crate) rm: Reg,
    pub(crate) shift: Shift,
}

/// `LDM`, `LDMDB`, `POP`, `STM`, `STMDB`, `PUSH`; `regs` bit n is rn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Multiple {
    pub(crate) rn: Reg,
    pub(crate) regs: u16,
    pub(crate) wback: bool,
    /// Decrement before, else increment after.
    pub(crate) before: bool,
}

/// `LDREX*`, `LDAEX*`, `STREX*`, `STLEX*`; `rd` receives a store's status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exclusive {
    pub(crate) width: Width,
    pub(crate) rd: Reg,
    pub(crate) rt: Reg,
    pub(crate) rn: Reg,
    pub(crate) imm: u32,
}

/// QADD, QSUB, QDADD, QDSUB `rd, rm, rn`: `double` doubles Rn first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct QArith {
    pub(crate) sub: bool,
    pub(crate) double: bool,
    pub(crate) rd: Reg,
    pub(crate) rm: Reg,
    pub(crate) rn: Reg,
}

/// A decoded instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Instr {
    Dp(DataProc),
    /// `ADR`: `rd = Align(PC, 4) + offset`.
    Adr {
        rd: Reg,
        offset: i32,
    },
    Movt {
        rd: Reg,
        imm: u16,
    },
    Mul {
        flags: bool,
        rd: Reg,
        rn: Reg,
        rm: Reg,
    },
    MulAcc(MulAcc),
    MulLong(MulLong),
    DspMul(DspMul),
    /// `USAD8`, `USADA8`.
    Usad8 {
        rd: Reg,
        rn: Reg,
        rm: Reg,
        ra: Option<Reg>,
    },
    Div {
        signed: bool,
        rd: Reg,
        rn: Reg,
        rm: Reg,
    },
    Bits {
        op: BitsOp,
        rd: Reg,
        rm: Reg,
    },
    Extend(Extend),
    /// `BFI` (`rn` some), `BFC`.
    BitInsert {
        rd: Reg,
        rn: Option<Reg>,
        lsb: u8,
        width: u8,
    },
    BitExtract(BitExtract),
    Sat(Sat),
    /// `SSAT16` (`bits` 1 to 16), `USAT16` (0 to 15).
    Sat16 {
        signed: bool,
        rd: Reg,
        rn: Reg,
        bits: u8,
    },
    QArith(QArith),
    Parallel(Parallel),
    Sel {
        rd: Reg,
        rn: Reg,
        rm: Reg,
    },
    Pkh(Pkh),
    Load {
        access: Access,
        rt: Reg,
        addr: Address,
    },
    Store {
        access: Access,
        rt: Reg,
        addr: Address,
    },
    LoadDual {
        rt: Reg,
        rt2: Reg,
        addr: Address,
    },
    StoreDual {
        rt: Reg,
        rt2: Reg,
        addr: Address,
    },
    LoadMultiple(Multiple),
    StoreMultiple(Multiple),
    LoadExclusive(Exclusive),
    StoreExclusive(Exclusive),
    /// `LDA*`.
    LoadAcquire {
        width: Width,
        rt: Reg,
        rn: Reg,
    },
    /// `STL*`.
    StoreRelease {
        width: Width,
        rt: Reg,
        rn: Reg,
    },
    Clrex,
    /// `TBB`, `TBH` (`half`).
    TableBranch {
        half: bool,
        rn: Reg,
        rm: Reg,
    },
    /// `B`; `cond` is the encoding's (T1, T3), else AL.
    B {
        cond: Cond,
        offset: i32,
    },
    Bl {
        offset: i32,
    },
    Bx {
        rm: Reg,
    },
    Blx {
        rm: Reg,
    },
    /// `CBZ`, `CBNZ` (`nonzero`).
    Cbz {
        nonzero: bool,
        rn: Reg,
        offset: u32,
    },
    /// `IT`; `state` is firstcond:mask.
    It {
        state: u8,
    },
    Mrs {
        rd: Reg,
        reg: Special,
    },
    /// `MSR`; `mask` bit 1 writes NZCVQ, bit 0 GE.
    Msr {
        rn: Reg,
        reg: Special,
        mask: u8,
    },
    /// `CPSID` (`disable`), `CPSIE`; `i` PRIMASK, `f` FAULTMASK.
    Cps {
        disable: bool,
        i: bool,
        f: bool,
    },
    Hint(Hint),
    /// `DMB`, `DSB`, `ISB`, `SSBB`, `PSSBB`: nothing to do on one in-order core.
    Barrier,
    Svc,
    Bkpt,
    /// `UDF`, the unallocated and the UNPREDICTABLE encodings.
    Undefined,
    /// UNDEFINSTR whatever the condition: the M33's choice for instructions misplaced in an IT block
    /// [100230 r1p0-08 §C.7 p.123-124].
    UndefinedInIt,
    /// A coprocessor instruction: no coprocessor is present.
    NoCp,
}

impl Instr {
    /// The DDI0553 name of the instruction, if `crate::descriptions` describes it: the L1 runner's choice of the
    /// vectors the descriptions run. It goes with the decoder.
    pub(crate) fn described(self) -> Option<&'static str> {
        let word = Access {
            width: Width::W32,
            signed: false,
        };
        Some(match self {
            Self::Dp(dp) => return dp.described(),
            Self::Mul { .. } => "MUL",
            Self::Load { access, addr, .. }
                if access == word
                    && addr.rn != Reg::PC
                    && matches!(addr.offset, Offset::Imm(_)) =>
            {
                "LDR (immediate)"
            }
            Self::Store { access, addr, .. }
                if access == word && matches!(addr.offset, Offset::Imm(_)) =>
            {
                "STR (immediate)"
            }
            Self::LoadMultiple(Multiple { before: false, .. }) => "LDM, LDMIA, LDMFD",
            Self::StoreMultiple(Multiple { before: true, .. }) => "STMDB, STMFD",
            Self::B { .. } => "B",
            Self::Bl { .. } => "BL",
            Self::Bx { .. } => "BX, BXNS",
            Self::It { .. } => "IT",
            _ => return None,
        })
    }
}

impl DataProc {
    /// The DDI0553 name of the data processing instruction, if described.
    fn described(self) -> Option<&'static str> {
        Some(match (self.op, self.op2) {
            (DpOp::Add, Operand::Imm { .. }) if self.rn == Reg::SP => "ADD (SP plus immediate)",
            (DpOp::Add, Operand::Imm { .. }) => "ADD (immediate)",
            (DpOp::Add, Operand::Reg(rm, _)) if self.rn != Reg::SP && rm != Reg::SP => {
                "ADD (register)"
            }
            (DpOp::Cmn, Operand::Imm { .. }) => "CMN (immediate)",
            (DpOp::Cmp, Operand::Imm { .. }) => "CMP (immediate)",
            (DpOp::Mov, Operand::Imm { .. }) => "MOV (immediate)",
            (DpOp::Mov, Operand::Reg(..)) => "MOV (register)",
            _ => return None,
        })
    }
}
