//! Instruction cost classes and the cycle table per core (crates/sim-isa-thumb/README.md "Cost classes").
//!
//! The front-end looks the cycles of every instruction up when it translates and writes them into the IR
//! (`InstrStart`). No M33 cycle table is published (crates/sim-cortex-m/spec/ref/timing-notes.md §1); the interim values are the
//! Cortex-M4 instruction timings, every entry `approx:m4` [100166 r0p1-04 §3.3.1 Table 3-1 p.3-30 to 3-34]
//! (timing-notes.md §4, step 1), at zero wait states. Where the M4 table gives a range, the simulator picks:
//! pipeline refill `P` = 2 (stated range 1-3), barrier `B` = 0 (the stated minimum for DMB/DSB), divide 7
//! (stated range 2-12), `MRS`/`MSR`/`CPS` 2 ("1 or 2"), a taken branch always (`1 + P`); `SVC`, `BKPT` and
//! UNDEFINED have no entry (exception entry is not costed): 1. FP instructions take the M4 FPU timings
//! [100166 r0p1-04 §7.2.3 p.67-68] (fp-and-stack-limit.md "Performance"): data processing, moves and `VMRS`/`VMSR` 1,
//! `VDIV` 14, `VLDR`/`VSTR` like `LDR`/`LDRD` (2, .64 3), `VLDM`/`VSTM` like `LDM` per word (`1 + n`).

/// Instruction cost classes (`InstrStart`, crates/sim-ir/README.md "Decisions").
///
/// They follow the rows of the Cortex-M4 TRM
/// instruction timing table so that the core's cost table can be filled with `approx:m4` entries
/// (crates/sim-cortex-m/spec/ref/timing-notes.md §4). The cycle values per core are in a [`CostTable`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CostClass {
    /// Data processing, moves, shifts, compares, extends, bit-field, saturation, SIMD and packing.
    Alu,
    /// A data-processing instruction that writes the PC (`MOV pc`, `ADD pc`).
    AluPc,
    /// `MUL`, `SMULxy`, `SMUAD` and other single 32-bit products.
    Multiply,
    /// Multiply-accumulate with a 32-bit result (`MLA`, `MLS`, `SMLAxy`, `SMMLA`, `USADA8`, ...).
    MultiplyAccumulate,
    /// Products with a 64-bit result (`SMULL`, `UMLAL`, `SMLALD`, `UMAAL`, ...).
    MultiplyLong,
    /// `SDIV`, `UDIV`.
    Divide,
    /// A single load (`LDR`, `LDRB`, `LDRSH`, `LDRT`, `LDA`, ..., `VLDR.32`).
    Load,
    /// A single load into the PC (`LDR pc`).
    LoadPc,
    /// `LDRD`, `VLDR.64`.
    LoadDual,
    /// A single store (`VSTR.32` included).
    Store,
    /// `STRD`, `VSTR.64`.
    StoreDual,
    /// `LDM`/`POP` of `n` registers, `n` in 1..=16 (`n` = 0 for an empty list), or `VLDM`/`VPOP` of `n` words
    /// (1..=32): the M4 cost `1 + n` is the same for both [100166 r0p1-04 §7.2.3 p.67-68].
    LoadMultiple(u8),
    /// `STM`/`PUSH` of `n` registers, `n` in 0..=16, or `VSTM`/`VPUSH` of `n` words (1..=32).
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
    /// `NOP`, `YIELD`, `SEV`, memory hints (`PLD`, `PLI`).
    Hint,
    /// `WFI`, `WFE`.
    Wait,
    /// `SVC`, `BKPT`, `UDF` and every instruction that raises UNDEFINSTR or NOCP.
    Exception,
    /// FP moves, `VMRS`/`VMSR`, `VABS`/`VNEG`, `VADD`/`VSUB`/`VMUL`/`VNMUL` (1 cycle, [100166 r0p1-04 §7.2.3
    /// Table 7-1 p.68]), `VCMP`, and `VCVT` between float and integer, fixed point or half precision
    /// (`VCVT.F32`, "between integer, fixed-point, half-precision and float", 1 cycle, [100166 r0p1-04 §7.2.3
    /// Table 7-1 p.67]), which covers `VCVTB`/`VCVTT`. `VSEL`, `VMAXNM`/`VMINNM`, `VRINT*` and `VCVTA/N/P/M` are
    /// Armv8 additions that the M4 TRM does not list: their 1 cycle is an assumption (`approx:m4`);
    /// no source has an M33 count for them (source gap, `crates/sim-cortex-m/spec/ref/timing-notes.md` §1).
    FpData,
    /// `VDIV`, `VSQRT` (14 cycles, [100166 r0p1-04 §7.2.3 Table 7-1 p.68]).
    FpDivide,
    /// The multiply-accumulate families `VMLA`/`VMLS`/`VNMLA`/`VNMLS` and `VFMA`/`VFMS`/`VFNMA`/`VFNMS`
    /// (3 cycles, [100166 r0p1-04 §7.2.3 Table 7-1 p.68]).
    FpMac,
}

/// The cycles per instruction cost class of one core.
///
/// ```
/// use sim_isa_thumb::costs::{CORTEX_M33, CostClass};
/// assert_eq!(CORTEX_M33.cycles(CostClass::Branch), 3);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct CostTable {
    cycles: fn(CostClass) -> u16,
}

impl CostTable {
    /// The table that gives `cycles(class)` cycles for `class`.
    #[must_use]
    pub const fn new(cycles: fn(CostClass) -> u16) -> Self {
        Self { cycles }
    }

    /// The cycles of an instruction of `class`.
    #[must_use]
    pub fn cycles(&self, class: CostClass) -> u16 {
        (self.cycles)(class)
    }
}

/// Pipeline refill cycles `P` (simulator choice in the M4 range 1-3).
const P: u16 = 2;

/// The Cortex-M4 cycles of `class` (`approx:m4`).
#[expect(
    clippy::match_same_arms,
    reason = "a cost table: rows with equal cycles keep their own derivation and citation"
)]
const fn m4(class: CostClass) -> u16 {
    match class {
        CostClass::Alu
        | CostClass::Multiply
        | CostClass::MultiplyAccumulate
        | CostClass::MultiplyLong
        | CostClass::It
        | CostClass::Barrier
        | CostClass::Hint
        | CostClass::Wait
        | CostClass::Exception
        | CostClass::FpData => 1,
        CostClass::AluPc | CostClass::Branch => 1 + P,
        CostClass::Divide => 7,
        CostClass::FpDivide => 14,
        CostClass::Load
        | CostClass::Store
        | CostClass::LoadExclusive
        | CostClass::StoreExclusive
        | CostClass::System => 2,
        CostClass::LoadPc | CostClass::TableBranch => 2 + P,
        CostClass::LoadDual | CostClass::StoreDual => 1 + 2,
        // VMLA/VMLS/VNMLA/VNMLS and VFMA/VFMS/VFNMA/VFNMS [100166 r0p1-04 §7.2.3 Table 7-1 p.68].
        CostClass::FpMac => 3,
        CostClass::LoadMultiple(n) | CostClass::StoreMultiple(n) => 1 + n as u16,
    }
}

/// The Cortex-M33 as configured in the STM32U585 (interim `approx:m4` values).
pub const CORTEX_M33: CostTable = CostTable::new(m4);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_gives_the_m4_rows() {
        use CostClass::*;
        let rows = [
            (Alu, 1),
            (AluPc, 3),
            (Multiply, 1),
            (MultiplyAccumulate, 1),
            (MultiplyLong, 1),
            (Divide, 7),
            (Load, 2),
            (LoadPc, 4),
            (LoadDual, 3),
            (Store, 2),
            (StoreDual, 3),
            (LoadExclusive, 2),
            (StoreExclusive, 2),
            (Branch, 3),
            (TableBranch, 4),
            (It, 1),
            (System, 2),
            (Barrier, 1),
            (Hint, 1),
            (Wait, 1),
            (Exception, 1),
            (FpData, 1),
            (FpDivide, 14),
            (FpMac, 3),
            (LoadMultiple(4), 5),
            (StoreMultiple(32), 33),
        ];
        for (class, cycles) in rows {
            assert_eq!(CORTEX_M33.cycles(class), cycles, "{class:?}");
        }
        // A table built at run time gives what its function gives (`CORTEX_M33` is built by the compiler).
        let table = CostTable::new(|class| u16::from(class == Alu));
        assert_eq!((table.cycles(Alu), table.cycles(Load)), (1, 0));
    }
}
