//! The cost classes of the instructions. The core that builds the architecture's value gives each class its cycles
//! (`Armv8m::new`); the classes follow the rows of the Cortex-M4 instruction timing table.
//!
//! A conditional instruction that fails its condition costs its class: the M4 table states only that a
//! conditional branch not taken completes in one cycle [100166 r0p1-04 §3.3.1 Table 3-1 p.3-33], the class of a
//! branch without the refill. For the other instructions the class is an assumption (`approx:m4`).

use sim::BlockCycles;
use sim::time::Cycles1;

/// The cost class of an instruction: its static cost. A taken branch and every write of the pc add the cycles of
/// [`CostClass::Refill`] on top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CostClass {
    /// Data processing, moves, shifts, compares, extends, bit fields, saturation, SIMD, and packing.
    Alu,
    /// `MUL`, `SMULxy`, `SMUAD`, and the other single 32-bit products.
    Multiply,
    /// Multiply-accumulate with a 32-bit result (`MLA`, `MLS`, `SMLAxy`, `SMMLA`, `USADA8`, ...).
    MultiplyAccumulate,
    /// Products with a 64-bit result (`SMULL`, `UMLAL`, `SMLALD`, `UMAAL`, ...).
    MultiplyLong,
    /// `SDIV`, `UDIV`.
    Divide,
    /// A single load (`LDR`, `LDRB`, `LDRSH`, `LDRT`, `LDA`, ...).
    Load,
    /// `LDRD`.
    LoadDual,
    /// A single store.
    Store,
    /// `STRD`.
    StoreDual,
    /// `LDM`, `LDMDB`, `POP` of `n` registers, `n` in 0..=16.
    LoadMultiple(u8),
    /// `STM`, `STMDB`, `PUSH` of `n` registers, `n` in 0..=16.
    StoreMultiple(u8),
    /// `LDREX`, `LDAEX` (all sizes).
    LoadExclusive,
    /// `STREX`, `STLEX` (all sizes).
    StoreExclusive,
    /// `B`, `BL`, `BX`, `BLX`, `CBZ`, `CBNZ`.
    Branch,
    /// `TBB`, `TBH`.
    TableBranch,
    /// `IT`.
    It,
    /// `MRS`, `MSR`, `CPS`.
    System,
    /// `DMB`, `DSB`, `ISB`, `CLREX`.
    Barrier,
    /// `NOP`, `YIELD`, `SEV`, the memory hints (`PLD`, `PLI`).
    Hint,
    /// `WFI`, `WFE`.
    Wait,
    /// `VMOV` of an immediate, between S registers, or of a word of a D register; `VABS`, `VNEG`, `VSEL`, `VMRS`,
    /// `VMSR`.
    FpMove,
    /// `VADD`, `VSUB`, `VMUL`, `VNMUL`, `VCMP`, `VCMPE`, the conversions, `VRINTx`, `VMAXNM`, `VMINNM`.
    FpArithmetic,
    /// The multiply-accumulates, `VMLA`, `VFMA`, and the others, rounded once or twice.
    FpMultiplyAccumulate,
    /// `VDIV`, `VSQRT`.
    FpDivide,
    /// `VMOV` between a core register and an S register, or between two core registers and two S registers or a D
    /// register.
    FpTransfer,
    /// `VLDM`, `VPOP`, `VLDR` of `n` words, `n` in 0..=32.
    FpLoadMultiple(u8),
    /// `VSTM`, `VPUSH`, `VSTR` of `n` words, `n` in 0..=32; the lazy save of the FP context, 17 words.
    FpStoreMultiple(u8),
    /// `SVC`, `BKPT`, `UDF`, and every instruction that raises UNDEFINSTR, NOCP, or INVSTATE.
    Exception,
    /// Taking an exception: its frame stacked, its vector read, and the jump to its handler, the exception block's.
    /// Also where the frame reserves the FP context's words, which the lazy save stores, and where a word of it faults.
    ExceptionEntry,
    /// [`CostClass::ExceptionEntry`] with S0 to S15 and FPSCR stored in the frame, FPCCR.LSPEN 0.
    ExceptionEntryFp,
    /// Returning from an exception: its frame unstacked and the jump back, the return block's. Also where the registers
    /// still hold the FP context of the frame.
    ExceptionReturn,
    /// [`CostClass::ExceptionReturn`] with S0 to S15 and FPSCR loaded from the frame.
    ExceptionReturnFp,
    /// The pipeline refill after a taken branch or a write of the pc, charged on top of the instruction's class.
    Refill,
}

/// The classes without a register count, in table order: the table's one statement of their order.
const FIXED: [CostClass; 29] = [
    CostClass::Alu,
    CostClass::Multiply,
    CostClass::MultiplyAccumulate,
    CostClass::MultiplyLong,
    CostClass::Divide,
    CostClass::Load,
    CostClass::LoadDual,
    CostClass::Store,
    CostClass::StoreDual,
    CostClass::LoadExclusive,
    CostClass::StoreExclusive,
    CostClass::Branch,
    CostClass::TableBranch,
    CostClass::It,
    CostClass::System,
    CostClass::Barrier,
    CostClass::Hint,
    CostClass::Wait,
    CostClass::FpMove,
    CostClass::FpArithmetic,
    CostClass::FpMultiplyAccumulate,
    CostClass::FpDivide,
    CostClass::FpTransfer,
    CostClass::Exception,
    CostClass::ExceptionEntry,
    CostClass::ExceptionEntryFp,
    CostClass::ExceptionReturn,
    CostClass::ExceptionReturnFp,
    CostClass::Refill,
];
/// The most registers of a load or store multiple: the bits of a register list.
const MAX_REGISTERS: u8 = 16;
/// The number of register counts, 0 to 16.
const COUNTS: usize = MAX_REGISTERS as usize + 1;
/// The most words of an FP load or store multiple, S0 to S31, and the number of their counts, 0 to 32.
const MAX_WORDS: u8 = 32;
const WORD_COUNTS: usize = MAX_WORDS as usize + 1;

/// The refill's cycles don't fit one charge of a block, at most 2^23 - 1 (`sim::BlockCycles::MAX`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a refill of {0} cycles is more than one charge of a block holds (2^23 - 1)")]
pub struct RefillTooLarge(pub u64);

/// The cycles of every class, tabulated once from the core's cost function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Costs {
    table: Vec<Cycles1>,
    /// The refill as the amount of a charge.
    refill: u32,
}

impl Costs {
    pub(crate) fn new(cost: impl Fn(CostClass) -> Cycles1) -> Result<Self, RefillTooLarge> {
        let loads = (0..=MAX_REGISTERS).map(CostClass::LoadMultiple);
        let stores = (0..=MAX_REGISTERS).map(CostClass::StoreMultiple);
        let fp_loads = (0..=MAX_WORDS).map(CostClass::FpLoadMultiple);
        // #[gamma::skip(expr.increment, reason = "an entry more at the table's end, which no instruction's class names")]
        let fp_stores = (0..=MAX_WORDS).map(CostClass::FpStoreMultiple);
        let table: Vec<Cycles1> = FIXED
            .into_iter()
            .chain(loads)
            .chain(stores)
            .chain(fp_loads)
            .chain(fp_stores)
            .map(cost)
            .collect();
        let refill = table[index(CostClass::Refill)].get();
        Ok(Self {
            refill: u32::try_from(refill)
                .ok()
                .filter(|&cycles| BlockCycles::new(cycles).get() == cycles)
                .ok_or(RefillTooLarge(refill))?,
            table,
        })
    }

    /// The cycles of `class`.
    pub(crate) fn of(&self, class: CostClass) -> Cycles1 {
        self.table[index(class)]
    }

    /// The refill as the amount of a charge.
    pub(crate) const fn refill(&self) -> u32 {
        self.refill
    }
}

/// The index of `class` in the table: its position in `FIXED`, then the register counts of loads, then of stores, then
/// the word counts of FP loads, then of FP stores.
fn index(class: CostClass) -> usize {
    match class {
        CostClass::LoadMultiple(n) => FIXED.len() + usize::from(n),
        CostClass::StoreMultiple(n) => FIXED.len() + COUNTS + usize::from(n),
        CostClass::FpLoadMultiple(n) => FIXED.len() + 2 * COUNTS + usize::from(n),
        CostClass::FpStoreMultiple(n) => FIXED.len() + 2 * COUNTS + WORD_COUNTS + usize::from(n),
        fixed => FIXED.iter().take_while(|&&c| c != fixed).count(),
    }
}
