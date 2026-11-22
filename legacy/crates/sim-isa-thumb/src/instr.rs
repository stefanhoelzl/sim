//! Decoded instructions: one variant per operation family, with all encoding differences resolved (immediates
//! expanded, shifts decoded, flag setting and IT rules applied by the decoder).

use sim_types::Size;

use crate::fp::FpOp;
use crate::ids::{Gpr, SReg, Width};
use crate::it::Cond;

/// An immediate shift after `DecodeImmShift` (DDI0553 rB.z §E2.1.97 p.1959); amounts are 1..=32 except
/// `Lsl(0)` (no shift, carry unchanged).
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

/// The shift kinds of register-controlled shifts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShiftKind {
    Lsl,
    Lsr,
    Asr,
    Ror,
}

/// The flexible second operand of data-processing instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operand {
    /// An immediate; `carry` is the shifter carry out of `ThumbExpandImm_C` (`None`: carry unchanged).
    Imm { value: u32, carry: Option<bool> },
    /// A register with an immediate shift.
    Reg(Gpr, Shift),
    /// A register shifted by the low byte of another register (`MOV` register-shifted register).
    RegShifted { rm: Gpr, kind: ShiftKind, rs: Gpr },
}

/// Data-processing operations.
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

/// `SXT*`/`UXT*` source widths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExtendFrom {
    Byte,
    Half,
    /// Two bytes (bits 7:0 and 23:16) into two halfwords (`*XTB16`).
    DualByte,
}

/// One-register bit operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BitsOp {
    Clz,
    Rbit,
    Rev,
    Rev16,
    Revsh,
}

/// `QADD`, `QSUB`, `QDADD`, `QDSUB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct QOp {
    pub(crate) sub: bool,
    pub(crate) double: bool,
}

/// Parallel add/subtract lane operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParallelOp {
    Add8,
    Add16,
    Sub8,
    Sub16,
    /// Add high halves, subtract low halves (`ASX`).
    Asx,
    /// Subtract high halves, add low halves (`SAX`).
    Sax,
}

/// Parallel add/subtract result treatment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParallelKind {
    /// Modular, sets GE (`S`/`U` prefix).
    Modular,
    /// Saturating (`Q`/`UQ`).
    Saturating,
    /// Halving (`SH`/`UH`).
    Halving,
}

/// Selects the top (`true`) or bottom halfword of an operand.
pub(crate) type Half = bool;

/// DSP multiplies with a 32-bit result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DspMulOp {
    /// `SMULxy`/`SMLAxy` (16 x 16).
    Halves { n: Half, m: Half },
    /// `SMULWy`/`SMLAWy` (32 x 16, top 32 of 48 bits).
    Word { m: Half },
    /// `SMUAD`/`SMLAD` (`sub` = false) and `SMUSD`/`SMLSD` (`sub` = true); `exchange` swaps Rm's halves.
    Dual { sub: bool, exchange: bool },
    /// `SMMUL`/`SMMLA` (`sub` = false), `SMMLS` (`sub` = true): top 32 bits of the 64-bit result.
    MostSignificant { sub: bool, round: bool },
}

/// 64-bit-result multiplies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LongMulOp {
    Smull,
    Umull,
    Smlal,
    Umlal,
    Umaal,
    /// `SMLALxy`.
    SmlalHalves {
        n: Half,
        m: Half,
    },
    /// `SMLALD` (`sub` = false), `SMLSLD` (`sub` = true).
    SmlalDual {
        sub: bool,
        exchange: bool,
    },
}

/// Offset of a single load/store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Offset {
    /// Signed immediate.
    Imm(i32),
    /// `Rm, LSL #shift`, added.
    Reg { rm: Gpr, shift: u8 },
}

/// Addressing of a single load/store: `[rn, offset]`, `[rn, offset]!` or `[rn], offset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Address {
    /// Base register; `PC` means the literal base `Align(PC, 4)`.
    pub(crate) rn: Gpr,
    pub(crate) offset: Offset,
    /// Pre-indexed (`true`) or post-indexed.
    pub(crate) index: bool,
    pub(crate) wback: bool,
}

impl Address {
    pub(crate) const fn offset(rn: Gpr, offset: i32) -> Self {
        Self {
            rn,
            offset: Offset::Imm(offset),
            index: true,
            wback: false,
        }
    }
}

/// How a single load/store accesses memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Access {
    pub(crate) size: Size,
    /// Sign-extending load.
    pub(crate) signed: bool,
    /// Unprivileged (`LDRT`, `STRT`, ...).
    pub(crate) unpriv: bool,
}

/// Hint instructions without architectural effect in this model, plus `SEV`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hint {
    /// `NOP`, `YIELD`, `CSDB`, reserved hints, `PLD`, `PLI`.
    Nop,
    Sev,
    Wfi,
    Wfe,
}

/// Barriers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Barrier {
    /// `DMB`, `DSB`, `SSBB`, `PSSBB`: no effect in a single-core, in-order model.
    Data,
    /// `ISB`: ends the block (context synchronization).
    Instruction,
}

/// Data processing; `rd` is unused for `TST`/`TEQ`/`CMP`/`CMN`, `rn` for `MOV`/`MVN`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DataProc {
    pub(crate) op: DpOp,
    pub(crate) flags: bool,
    pub(crate) rd: Gpr,
    pub(crate) rn: Gpr,
    pub(crate) op2: Operand,
}

/// `MLA` (`sub` = false), `MLS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MulAcc {
    pub(crate) sub: bool,
    pub(crate) rd: Gpr,
    pub(crate) rn: Gpr,
    pub(crate) rm: Gpr,
    pub(crate) ra: Gpr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MulLong {
    pub(crate) op: LongMulOp,
    pub(crate) lo: Gpr,
    pub(crate) hi: Gpr,
    pub(crate) rn: Gpr,
    pub(crate) rm: Gpr,
}

/// DSP multiplies; `ra` is the accumulator of the accumulating forms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DspMul {
    pub(crate) op: DspMulOp,
    pub(crate) rd: Gpr,
    pub(crate) rn: Gpr,
    pub(crate) rm: Gpr,
    pub(crate) ra: Option<Gpr>,
}

/// `SXT*`/`UXT*`; `rn` is the addend of the `*XTA*` forms; `rot` is 0, 8, 16 or 24.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Extend {
    pub(crate) signed: bool,
    pub(crate) from: ExtendFrom,
    pub(crate) rd: Gpr,
    pub(crate) rn: Option<Gpr>,
    pub(crate) rm: Gpr,
    pub(crate) rot: u8,
}

/// `SBFX`, `UBFX`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BitExtract {
    pub(crate) signed: bool,
    pub(crate) rd: Gpr,
    pub(crate) rn: Gpr,
    pub(crate) lsb: u8,
    pub(crate) width: u8,
}

/// `SSAT` (`bits` 1..=32), `USAT` (`bits` 0..=31) with an immediate shift (`LSL` or `ASR`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sat {
    pub(crate) signed: bool,
    pub(crate) rd: Gpr,
    pub(crate) rn: Gpr,
    pub(crate) bits: u8,
    pub(crate) shift: Shift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Parallel {
    pub(crate) signed: bool,
    pub(crate) kind: ParallelKind,
    pub(crate) op: ParallelOp,
    pub(crate) rd: Gpr,
    pub(crate) rn: Gpr,
    pub(crate) rm: Gpr,
}

/// `PKHBT` (`top` = false: bottom of rn, top of `rm LSL shift`), `PKHTB` (`rm ASR shift`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pkh {
    pub(crate) top: bool,
    pub(crate) rd: Gpr,
    pub(crate) rn: Gpr,
    pub(crate) rm: Gpr,
    pub(crate) shift: Shift,
}

/// `STREX*`, `STLEX*`; `rd` receives the status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StoreExcl {
    pub(crate) size: Size,
    pub(crate) rd: Gpr,
    pub(crate) rt: Gpr,
    pub(crate) rn: Gpr,
    pub(crate) imm: u32,
}

/// A decoded instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Instr {
    /// Data processing; `rd` is unused for `TST`/`TEQ`/`CMP`/`CMN`, `rn` for `MOV`/`MVN`.
    Dp(DataProc),
    /// `ADR`: `rd = Align(PC, 4) + offset`.
    Adr {
        rd: Gpr,
        offset: i32,
    },
    /// `MOVT`.
    Movt {
        rd: Gpr,
        imm: u16,
    },
    Mul {
        flags: bool,
        rd: Gpr,
        rn: Gpr,
        rm: Gpr,
    },
    /// `MLA` (`sub` = false), `MLS`.
    MulAcc(MulAcc),
    MulLong(MulLong),
    /// DSP multiplies; `ra` is the accumulator of the accumulating forms.
    DspMul(DspMul),
    /// `USAD8` / `USADA8`.
    Usad8 {
        rd: Gpr,
        rn: Gpr,
        rm: Gpr,
        ra: Option<Gpr>,
    },
    Div {
        signed: bool,
        rd: Gpr,
        rn: Gpr,
        rm: Gpr,
    },
    Bits {
        op: BitsOp,
        rd: Gpr,
        rm: Gpr,
    },
    /// `SXT*`/`UXT*`; `rn` is the addend of the `*XTA*` forms; `rot` is 0, 8, 16 or 24.
    Extend(Extend),
    /// `BFI` (`rn` = Some) and `BFC`.
    BitInsert {
        rd: Gpr,
        rn: Option<Gpr>,
        lsb: u8,
        width: u8,
    },
    /// `SBFX`, `UBFX`.
    BitExtract(BitExtract),
    /// `SSAT` (`bits` 1..=32), `USAT` (`bits` 0..=31) with an immediate shift (`LSL` or `ASR`).
    Sat(Sat),
    /// `SSAT16` (`bits` 1..=16), `USAT16` (`bits` 0..=15).
    Sat16 {
        signed: bool,
        rd: Gpr,
        rn: Gpr,
        bits: u8,
    },
    /// `QADD`/`QSUB`/`QDADD`/`QDSUB rd, rm, rn`.
    QArith {
        op: QOp,
        rd: Gpr,
        rm: Gpr,
        rn: Gpr,
    },
    Parallel(Parallel),
    Sel {
        rd: Gpr,
        rn: Gpr,
        rm: Gpr,
    },
    /// `PKHBT` (`top` = false: bottom of rn, top of `rm LSL shift`), `PKHTB` (`rm ASR shift`).
    Pkh(Pkh),
    Load {
        access: Access,
        rt: Gpr,
        addr: Address,
    },
    Store {
        access: Access,
        rt: Gpr,
        addr: Address,
    },
    LoadDual {
        rt: Gpr,
        rt2: Gpr,
        addr: Address,
    },
    StoreDual {
        rt: Gpr,
        rt2: Gpr,
        addr: Address,
    },
    /// `LDM`/`LDMDB`/`POP`; `regs` bit n = rn.
    LoadMultiple {
        rn: Gpr,
        regs: u16,
        wback: bool,
        before: bool,
    },
    /// `STM`/`STMDB`/`PUSH`.
    StoreMultiple {
        rn: Gpr,
        regs: u16,
        wback: bool,
        before: bool,
    },
    /// `LDREX*`, `LDAEX*`.
    LoadExcl {
        size: Size,
        rt: Gpr,
        rn: Gpr,
        imm: u32,
    },
    /// `STREX*`, `STLEX*`; `rd` receives the status.
    StoreExcl(StoreExcl),
    /// `LDA*` (`store` = false), `STL*`.
    AcquireRelease {
        store: bool,
        size: Size,
        rt: Gpr,
        rn: Gpr,
    },
    Clrex,
    /// `TBB` (`half` = false), `TBH`.
    TableBranch {
        half: bool,
        rn: Gpr,
        rm: Gpr,
    },
    /// `B`; `cond` only for the encodings that carry one (T1, T3), IT conditions are applied separately.
    B {
        cond: Option<Cond>,
        offset: i32,
    },
    Bl {
        offset: i32,
    },
    Bx {
        rm: Gpr,
    },
    Blx {
        rm: Gpr,
    },
    /// `CBZ` (`nonzero` = false), `CBNZ`.
    Cbz {
        nonzero: bool,
        rn: Gpr,
        offset: u32,
    },
    /// `IT`; `state` = firstcond:mask.
    It {
        state: u8,
    },
    Mrs {
        rd: Gpr,
        sysm: u8,
    },
    Msr {
        rn: Gpr,
        sysm: u8,
        mask: u8,
    },
    /// `CPSID` (`disable`) / `CPSIE` with the PRIMASK (`i`) and FAULTMASK (`f`) selections.
    Cps {
        disable: bool,
        i: bool,
        f: bool,
    },
    Hint(Hint),
    Barrier(Barrier),
    Svc,
    Bkpt {
        imm: u8,
    },
    /// `UDF`, unallocated and UNPREDICTABLE encodings.
    Undefined,
    /// A floating-point (CP10/CP11) instruction.
    Fp(Fp),
    /// An instruction for a coprocessor other than CP10/CP11 (CP0-CP7, CDE, CP8-CP9, CP12-CP15): not present,
    /// so `CheckCPEnabled` always fails and the instruction raises NOCP (crates/sim-isa-thumb/README.md "Floating point", fp-and-stack-limit.md "Decisions";
    /// both oracles agree, specs/archive/reviews/2026-10-30-fp-p0-probes.md at 922dd838 finding 3).
    NoCp,
}

/// The single-precision FP registers moved, loaded or stored as a block: `count` words from `first` on (a
/// D register `Dn` is `S[2n]`, `S[2n+1]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SRegs {
    pub(crate) first: SReg,
    pub(crate) count: u8,
}

/// A floating-point instruction (CP10/CP11) [DDI0553 rB.z §C2.3.1 p.489-504].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fp {
    /// `VMOV Sn, Rt` / `VMOV Rt, Sn` (`to_core`), also the 32-bit scalar forms `VMOV Dd[x], Rt` /
    /// `VMOV Rt, Dn[x]` (`S[2n+x]`).
    MovCore { to_core: bool, rt: Gpr, sn: SReg },
    /// `VMOV Sm, Sm1, Rt, Rt2` / `VMOV Dm, Rt, Rt2` and back (`to_core`): `Rt` with `S[m]`, `Rt2` with
    /// `S[m+1]`.
    MovPair {
        to_core: bool,
        rt: Gpr,
        rt2: Gpr,
        sm: SReg,
    },
    /// `VMOV.F32 Sd, #imm` with the immediate expanded (`VFPExpandImm`).
    MovImm { sd: SReg, imm: u32 },
    /// `VMOV.F32`, `VABS.F32`, `VNEG.F32` (register): bit operations on the sign.
    Unary { op: FpUnary, sd: SReg, sm: SReg },
    /// `VMRS Rt, FPSCR`; `rt` = `None`: `VMRS APSR_nzcv, FPSCR`.
    Vmrs { rt: Option<Gpr> },
    /// `VMSR FPSCR, Rt`.
    Vmsr { rt: Gpr },
    /// `VLDR`/`VSTR` (`store`) of `regs.count` (1 or 2) words at `Rn` + `offset` (`Rn` = PC: `Align(PC, 4)`).
    Transfer {
        store: bool,
        regs: SRegs,
        rn: Gpr,
        offset: i32,
    },
    /// `VLDM`/`VSTM` (`store`), `VPUSH`/`VPOP`: increment after, or decrement before (`before`, always with
    /// writeback).
    Multiple {
        store: bool,
        regs: SRegs,
        rn: Gpr,
        wback: bool,
        before: bool,
    },
    /// A soft-float operation with two operands (`VADD`, `VSUB`, `VMUL`, `VNMUL`, `VDIV`, `VMAXNM`, `VMINNM`):
    /// `Sd = op(Sn, Sm)`.
    Binary {
        op: FpOp,
        sd: SReg,
        sn: SReg,
        sm: SReg,
    },
    /// A multiply-accumulate (`VMLA`-, `VFMA`-family): `Sd = op(Sd, Sn, Sm)`, `op` an `FpOp::MulAdd`.
    MulAdd {
        op: FpOp,
        sd: SReg,
        sn: SReg,
        sm: SReg,
    },
    /// `VSEL<cc>.F32 Sd, Sn, Sm`: `Sd = Sn` if the condition holds, else `Sm`.
    Select {
        cond: Cond,
        sd: SReg,
        sn: SReg,
        sm: SReg,
    },
    /// `VCMP{E}.F32 Sd, Sm` or `Sd, #0.0` (`sm` = `None`); `op` is an `FpOp::Compare`.
    Compare {
        op: FpOp,
        sd: SReg,
        sm: Option<SReg>,
    },
    /// A soft-float operation with one operand (`VSQRT`, `VCVT` between F32 and S32/U32): `Sd = op(Sm)`.
    Monadic { op: FpOp, sd: SReg, sm: SReg },
    /// `VCVT` between F32 and 16- or 32-bit fixed point: `Sd = op(Sd, fbits)`, `op` an `FpOp::ToFixed` or
    /// `FromFixed`.
    Fixed { op: FpOp, sd: SReg, fbits: u8 },
    /// `VCVTB`/`VCVTT` between F32 and F16: `op` is `FpOp::HalfToSingle` (the halfword of `Sm` selected by `top`
    /// becomes `Sd`) or `SingleToHalf` (`Sm` becomes that halfword of `Sd`, the other one is kept).
    Half {
        op: FpOp,
        top: bool,
        sd: SReg,
        sm: SReg,
    },
    /// An encoding of the CP10/CP11 space that this core does not execute: NOCP if CP10 is disabled, else
    /// UNDEFINED (`CheckDecodeFaults` order, [DDI0553 rB.z §E2.1.46 p.1941]).
    Undefined,
}

/// The sign operations of `VMOV`/`VABS`/`VNEG` (register) [DDI0553 rB.z §E2.1.141 p.1983]
/// [DDI0553 rB.z §E2.1.163 p.1991].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FpUnary {
    Mov,
    Abs,
    Neg,
}

/// A decoded instruction with its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Decoded {
    pub(crate) instr: Instr,
    pub(crate) width: Width,
}
