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
    /// An unprivileged form (LDRT and the others), which only its name tells apart.
    pub(crate) unprivileged: bool,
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
    /// An acquire-release form (`LDAEX*`, `STLEX*`), which only its name tells apart.
    pub(crate) ordered: bool,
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
    /// vectors the descriptions run. It goes with the decoder. NOP and UDF share their `Instr` with other
    /// instructions: the caller tells them by their words.
    pub(crate) fn described(self) -> Option<&'static str> {
        Some(match self {
            Self::Dp(dp) => dp.described(),
            Self::Load { access, addr, .. } => load_name(access, addr),
            Self::Store { access, addr, .. } => store_name(access, addr),
            Self::Adr { .. } => "ADR",
            Self::Movt { .. } => "MOVT",
            Self::Mul { .. } => "MUL",
            Self::MulAcc(MulAcc { sub: false, .. }) => "MLA",
            Self::MulAcc(MulAcc { sub: true, .. }) => "MLS",
            Self::MulLong(MulLong { op, .. }) => long_name(op),
            Self::DspMul(m) => m.described(),
            Self::Usad8 { ra: None, .. } => "USAD8",
            Self::Usad8 { ra: Some(_), .. } => "USADA8",
            Self::Sat(Sat { signed: true, .. }) => "SSAT",
            Self::Sat(Sat { signed: false, .. }) => "USAT",
            Self::Sat16 { signed: true, .. } => "SSAT16",
            Self::Sat16 { signed: false, .. } => "USAT16",
            Self::QArith(q) => q_name(q),
            Self::Parallel(p) => p.described(),
            Self::Sel { .. } => "SEL",
            Self::Pkh(_) => "PKHBT, PKHTB",
            Self::Div { signed: true, .. } => "SDIV",
            Self::Div { signed: false, .. } => "UDIV",
            Self::Bits { op, .. } => bits_name(op),
            Self::Extend(e) => e.described(),
            Self::BitInsert { rn: Some(_), .. } => "BFI",
            Self::BitInsert { rn: None, .. } => "BFC",
            Self::BitExtract(BitExtract { signed: true, .. }) => "SBFX",
            Self::BitExtract(BitExtract { signed: false, .. }) => "UBFX",
            Self::LoadDual { addr, .. } if addr.rn == Reg::PC => "LDRD (literal)",
            Self::LoadDual { .. } => "LDRD (immediate)",
            Self::StoreDual { .. } => "STRD (immediate)",
            Self::LoadMultiple(Multiple { before: false, .. }) => "LDM, LDMIA, LDMFD",
            Self::LoadMultiple(Multiple { before: true, .. }) => "LDMDB, LDMEA",
            Self::StoreMultiple(Multiple { before: true, .. }) => "STMDB, STMFD",
            Self::StoreMultiple(Multiple { before: false, .. }) => "STM, STMIA, STMEA",
            Self::TableBranch { .. } => "TBB, TBH",
            Self::B { .. } => "B",
            Self::Bl { .. } => "BL",
            Self::Bx { .. } => "BX, BXNS",
            Self::Blx { .. } => "BLX, BLXNS",
            Self::Cbz { .. } => "CBNZ, CBZ",
            Self::It { .. } => "IT",
            _ => return self.synchronization_or_system(),
        })
    }

    /// The name of a synchronization or system instruction; NOP, the other hints, and the barriers by their words.
    fn synchronization_or_system(self) -> Option<&'static str> {
        Some(match self {
            Self::LoadExclusive(x) => exclusive_name(
                x,
                ["LDREXB", "LDREXH", "LDREX"],
                ["LDAEXB", "LDAEXH", "LDAEX"],
            ),
            Self::StoreExclusive(x) => exclusive_name(
                x,
                ["STREXB", "STREXH", "STREX"],
                ["STLEXB", "STLEXH", "STLEX"],
            ),
            Self::LoadAcquire { width, .. } => ["LDAB", "LDAH", "LDA"][width_index(width)],
            Self::StoreRelease { width, .. } => ["STLB", "STLH", "STL"][width_index(width)],
            Self::Clrex => "CLREX",
            Self::Mrs { .. } => "MRS",
            Self::Msr { .. } => "MSR (register)",
            Self::Cps { .. } => "CPS",
            Self::Hint(Hint::Sev) => "SEV",
            Self::Hint(Hint::Wfe) => "WFE",
            Self::Hint(Hint::Wfi) => "WFI",
            Self::Svc => "SVC",
            Self::NoCp => "NOCP",
            _ => return None,
        })
    }
}

/// The name of a single load of `access` at `addr`.
fn load_name(access: Access, addr: Address) -> &'static str {
    if access.unprivileged {
        let i = width_index(access.width);
        return if access.signed {
            ["LDRSBT", "LDRSHT", "LDRT"][i]
        } else {
            ["LDRBT", "LDRHT", "LDRT"][i]
        };
    }
    let names = match (access.width, access.signed) {
        (Width::W32, _) => ["LDR (literal)", "LDR (register)", "LDR (immediate)"],
        (Width::W8, false) => ["LDRB (literal)", "LDRB (register)", "LDRB (immediate)"],
        (Width::W16, false) => ["LDRH (literal)", "LDRH (register)", "LDRH (immediate)"],
        (Width::W8, true) => ["LDRSB (literal)", "LDRSB (register)", "LDRSB (immediate)"],
        (Width::W16, true) => ["LDRSH (literal)", "LDRSH (register)", "LDRSH (immediate)"],
    };
    match addr.offset {
        _ if addr.rn == Reg::PC => names[0],
        Offset::Reg { .. } => names[1],
        Offset::Imm(_) => names[2],
    }
}

/// The name of a single store of `access` at `addr`.
fn store_name(access: Access, addr: Address) -> &'static str {
    if access.unprivileged {
        return ["STRBT", "STRHT", "STRT"][width_index(access.width)];
    }
    let names = match access.width {
        Width::W32 => ["STR (register)", "STR (immediate)"],
        Width::W8 => ["STRB (register)", "STRB (immediate)"],
        Width::W16 => ["STRH (register)", "STRH (immediate)"],
    };
    match addr.offset {
        Offset::Reg { .. } => names[0],
        Offset::Imm(_) => names[1],
    }
}

/// The index of `width` among a byte, a halfword, and a word.
const fn width_index(width: Width) -> usize {
    match width {
        Width::W8 => 0,
        Width::W16 => 1,
        Width::W32 => 2,
    }
}

/// The name of an exclusive access: one of `plain` by its width, or of `ordered` for the acquire-release forms.
const fn exclusive_name(
    x: Exclusive,
    plain: [&'static str; 3],
    ordered: [&'static str; 3],
) -> &'static str {
    let names = if x.ordered { ordered } else { plain };
    names[width_index(x.width)]
}

/// The name of a long multiply.
const fn long_name(op: LongMulOp) -> &'static str {
    match op {
        LongMulOp::Smull => "SMULL",
        LongMulOp::Umull => "UMULL",
        LongMulOp::Smlal => "SMLAL",
        LongMulOp::Umlal => "UMLAL",
        LongMulOp::Umaal => "UMAAL",
        LongMulOp::SmlalHalves { .. } => "SMLALBB, SMLALBT, SMLALTB, SMLALTT",
        LongMulOp::SmlalDual { sub: false, .. } => "SMLALD, SMLALDX",
        LongMulOp::SmlalDual { sub: true, .. } => "SMLSLD, SMLSLDX",
    }
}

/// The name of QADD, QSUB, QDADD, or QDSUB.
const fn q_name(q: QArith) -> &'static str {
    match (q.sub, q.double) {
        (false, false) => "QADD",
        (true, false) => "QSUB",
        (false, true) => "QDADD",
        (true, true) => "QDSUB",
    }
}

impl DspMul {
    /// The name of a DSP multiply with a 32-bit result.
    const fn described(self) -> &'static str {
        let acc = self.ra.is_some();
        match self.op {
            DspMulOp::Halves { .. } if acc => "SMLABB, SMLABT, SMLATB, SMLATT",
            DspMulOp::Halves { .. } => "SMULBB, SMULBT, SMULTB, SMULTT",
            DspMulOp::Word { .. } if acc => "SMLAWB, SMLAWT",
            DspMulOp::Word { .. } => "SMULWB, SMULWT",
            DspMulOp::Dual { sub: false, .. } if acc => "SMLAD, SMLADX",
            DspMulOp::Dual { sub: false, .. } => "SMUAD, SMUADX",
            DspMulOp::Dual { sub: true, .. } if acc => "SMLSD, SMLSDX",
            DspMulOp::Dual { sub: true, .. } => "SMUSD, SMUSDX",
            DspMulOp::MostSignificant { sub: true, .. } => "SMMLS, SMMLSR",
            DspMulOp::MostSignificant { .. } if acc => "SMMLA, SMMLAR",
            DspMulOp::MostSignificant { .. } => "SMMUL, SMMULR",
        }
    }
}

impl Parallel {
    /// The name of a parallel add or subtract: its prefix and its lanes.
    const fn described(self) -> &'static str {
        const NAMES: [[&str; 6]; 6] = [
            ["SADD8", "SADD16", "SSUB8", "SSUB16", "SASX", "SSAX"],
            ["QADD8", "QADD16", "QSUB8", "QSUB16", "QASX", "QSAX"],
            ["SHADD8", "SHADD16", "SHSUB8", "SHSUB16", "SHASX", "SHSAX"],
            ["UADD8", "UADD16", "USUB8", "USUB16", "UASX", "USAX"],
            ["UQADD8", "UQADD16", "UQSUB8", "UQSUB16", "UQASX", "UQSAX"],
            ["UHADD8", "UHADD16", "UHSUB8", "UHSUB16", "UHASX", "UHSAX"],
        ];
        let prefix = match (self.signed, self.kind) {
            (true, ParallelKind::Modular) => 0,
            (true, ParallelKind::Saturating) => 1,
            (true, ParallelKind::Halving) => 2,
            (false, ParallelKind::Modular) => 3,
            (false, ParallelKind::Saturating) => 4,
            (false, ParallelKind::Halving) => 5,
        };
        let lanes = match self.op {
            ParallelOp::Add8 => 0,
            ParallelOp::Add16 => 1,
            ParallelOp::Sub8 => 2,
            ParallelOp::Sub16 => 3,
            ParallelOp::Asx => 4,
            ParallelOp::Sax => 5,
        };
        NAMES[prefix][lanes]
    }
}

/// The name of a bit or byte operation.
const fn bits_name(op: BitsOp) -> &'static str {
    match op {
        BitsOp::Clz => "CLZ",
        BitsOp::Rbit => "RBIT",
        BitsOp::Rev => "REV",
        BitsOp::Rev16 => "REV16",
        BitsOp::Revsh => "REVSH",
    }
}

impl Extend {
    /// The name of an extend.
    fn described(self) -> &'static str {
        if self.from == ExtendFrom::DualByte {
            return match (self.signed, self.rn.is_some()) {
                (false, false) => "UXTB16",
                (true, false) => "SXTB16",
                (false, true) => "UXTAB16",
                (true, true) => "SXTAB16",
            };
        }
        match (
            self.signed,
            self.from == ExtendFrom::Half,
            self.rn.is_some(),
        ) {
            (false, false, false) => "UXTB",
            (false, true, false) => "UXTH",
            (true, false, false) => "SXTB",
            (true, true, false) => "SXTH",
            (false, false, true) => "UXTAB",
            (false, true, true) => "UXTAH",
            (true, false, true) => "SXTAB",
            (true, true, true) => "SXTAH",
        }
    }
}

impl DataProc {
    /// The DDI0553 name of the data processing instruction.
    fn described(self) -> &'static str {
        let sp = self.rn == Reg::SP;
        match (self.op, self.op2) {
            (DpOp::Add, Operand::Imm { .. }) if sp => "ADD (SP plus immediate)",
            (DpOp::Add, Operand::Reg(rm, _)) if sp || rm == Reg::SP => "ADD (SP plus register)",
            (DpOp::Sub, Operand::Imm { .. }) if sp => "SUB (SP minus immediate)",
            (DpOp::Sub, Operand::Reg(..)) if sp => "SUB (SP minus register)",
            // The decoder gives the form to MOV alone, as Thumb has it [DDI0553 rB.z §C2.4.121 p.747].
            (_, Operand::RegShifted { .. }) => "MOV, MOVS (register-shifted register)",
            (op, Operand::Imm { .. }) => immediate_name(op),
            (op, Operand::Reg(..)) => register_name(op),
        }
    }
}

/// The name of a data processing instruction of an immediate.
const fn immediate_name(op: DpOp) -> &'static str {
    match op {
        DpOp::Add => "ADD (immediate)",
        DpOp::And => "AND (immediate)",
        DpOp::Bic => "BIC (immediate)",
        DpOp::Orr => "ORR (immediate)",
        DpOp::Orn => "ORN (immediate)",
        DpOp::Eor => "EOR (immediate)",
        DpOp::Mov => "MOV (immediate)",
        DpOp::Mvn => "MVN (immediate)",
        DpOp::Tst => "TST (immediate)",
        DpOp::Teq => "TEQ (immediate)",
        DpOp::Adc => "ADC (immediate)",
        DpOp::Sub => "SUB (immediate)",
        DpOp::Sbc => "SBC (immediate)",
        DpOp::Rsb => "RSB (immediate)",
        DpOp::Cmp => "CMP (immediate)",
        DpOp::Cmn => "CMN (immediate)",
    }
}

/// The name of a data processing instruction of a register shifted by an immediate.
const fn register_name(op: DpOp) -> &'static str {
    match op {
        DpOp::Add => "ADD (register)",
        DpOp::And => "AND (register)",
        DpOp::Bic => "BIC (register)",
        DpOp::Orr => "ORR (register)",
        DpOp::Orn => "ORN (register)",
        DpOp::Eor => "EOR (register)",
        DpOp::Mov => "MOV (register)",
        DpOp::Mvn => "MVN (register)",
        DpOp::Tst => "TST (register)",
        DpOp::Teq => "TEQ (register)",
        DpOp::Adc => "ADC (register)",
        DpOp::Sub => "SUB (register)",
        DpOp::Sbc => "SBC (register)",
        DpOp::Rsb => "RSB (register)",
        DpOp::Cmp => "CMP (register)",
        DpOp::Cmn => "CMN (register)",
    }
}
