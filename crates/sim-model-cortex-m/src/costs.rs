//! The cycles of each cost class: the Cortex-M4's instruction timings, every row `approx:m4`.
//!
//! They hold at zero wait states, until hardware captures replace them (specs/hardware/cortex-m33/ref/timing-notes.md
//! section 4). No M33 table is published; the M4 TRM is 100166 r0p1-04, §3.3.1 Table 3-1 (p.3-30 to 3-34) and §3.3.2
//! Table 3-2 (p.3-35 on).
//!
//! A row `x+P` is the class `x`: a taken branch and every write of the pc charge [`CostClass::Refill`] on top.
//! Where the table gives a range or no row, the stated choice is legacy's
//! (4aadb1006:legacy/crates/sim-isa-thumb/src/costs.rs:1-10, 106-137): P = 2 (1 to 3, p.3-30), divide 7 (2 to 12, p.3-31),
//! barriers 1 (1+B with B = 0, p.3-34; ISB too), MRS, MSR, and CPS 2 (1 or 2, p.3-34), SVC, BKPT, and the
//! instructions that raise UNDEFINSTR, NOCP, or INVSTATE 1 (no cycles given, p.3-34). WFI and WFE take 1+W; the core
//! stops when it sleeps, so W is outside the instruction.
//!
//! # Invariants not enforced by types
//! - **`m4-refill-fits`** (`CortexM::new`): the table's refill, P = 2 cycles, fits one charge of a block's exit, at
//!   most 2^23 - 1 cycles (`sim::BlockCycles::MAX`), so `Armv8m::new` never answers `RefillTooLarge` for [`m4`]. No
//!   type carries it: `Armv8m::new` takes any cost function, and the bound is the block's charge, not the table's.
//!   Exit: `CortexM::new` would panic for every core. Tests: `the_refill_is_the_stated_choice_of_2`, and every test
//!   that builds a core.

use core::num::NonZeroU64;

use sim::time::Cycles1;
use sim_arch_armv8m::CostClass;

/// The pipeline refill P: the stated choice in 1 to 3 (p.3-30).
const P: u64 = 2;

/// The cycles of `class` on the Cortex-M4 (`approx:m4`).
#[must_use]
#[expect(
    clippy::match_same_arms,
    reason = "a cost table: rows with equal cycles keep their own row of the M4 table"
)]
pub fn m4(class: CostClass) -> Cycles1 {
    let cycles = match class {
        // MOV, ADD, logic, shifts, CLZ, extends, bit fields, REV (p.3-30 to 3-34); the DSP rows (Table 3-2).
        CostClass::Alu => 1,
        // MUL, MLA, MLS, SMULL, UMULL, SMLAL, UMLAL (p.3-31); SMULxy, SMLAxy, SMLALD, UMAAL (Table 3-2).
        CostClass::Multiply | CostClass::MultiplyAccumulate | CostClass::MultiplyLong => 1,
        // SDIV, UDIV: 2 to 12 (p.3-31), the stated 7.
        CostClass::Divide => 7,
        // LDR, STR and their variants, LDREX, STREX: 2 (p.3-32, 3-33).
        CostClass::Load
        | CostClass::Store
        | CostClass::LoadExclusive
        | CostClass::StoreExclusive => 2,
        // LDRD, STRD: 1+N, N = 2 (p.3-32, 3-33).
        CostClass::LoadDual | CostClass::StoreDual => 3,
        // LDM, POP, STM, PUSH: 1+N (p.3-32, 3-33).
        CostClass::LoadMultiple(n) | CostClass::StoreMultiple(n) => 1 + u64::from(n),
        // B<cc> not taken, CBZ, CBNZ not taken: 1; taken 1+P (p.3-33).
        CostClass::Branch => 1,
        // TBB, TBH: 2+P (p.3-33).
        CostClass::TableBranch => 2,
        // IT: 1; NOP, SEV: 1 (p.3-34).
        CostClass::It | CostClass::Hint => 1,
        // MRS, MSR, CPSID, CPSIE: 1 or 2 (p.3-34), the stated 2.
        CostClass::System => 2,
        // DMB, DSB, ISB: 1+B, the stated B = 0; CLREX 1 (p.3-33, 3-34).
        CostClass::Barrier => 1,
        // WFI, WFE: 1+W (p.3-34), W outside the instruction.
        CostClass::Wait => 1,
        // SVC, BKPT: "-" (p.3-34), the stated 1.
        CostClass::Exception => 1,
        // An exception's entry, its frame stacked, at most 12; its return 10, without an FP frame (p.3-48), until a
        // capture gives the M33's (specs/hardware/capture-queue.md).
        CostClass::ExceptionEntry => 12,
        CostClass::ExceptionReturn => 10,
        // The same where they store or load an FP context: 17 more, a cycle a word (p.3-48). The M4 table has no row for
        // an entry that reserves the words, a return that loads none, or an entry with a fault, which take the basic
        // frame's, nor for the lazy save, an FP store of 17 words below: estimates.
        CostClass::ExceptionEntryFp => 29,
        CostClass::ExceptionReturnFp => 27,
        CostClass::Refill => P,
        // The FP rows [100166 r0p1-04 §7.2.3 p.7-67]: VMOV of an immediate, of a register, and of half a doubleword
        // register, VABS, VNEG, VMRS, VMSR: 1. VSEL, which the M4 doesn't have, as VMOV (`approx:m4`).
        CostClass::FpMove => 1,
        // VADD, VSUB, VMUL, VNMUL, VCMP, VCMPE, and VCVT: 1, and the instructions that the M4 doesn't have, VCVTA,
        // VCVTM, VCVTN, VCVTP, the VRINT ones, VMAXNM, and VMINNM, as VCVT (`approx:m4`).
        CostClass::FpArithmetic => 1,
        // VMLA, VMLS, VNMLA, VNMLS, VFMA, VFMS, VFNMA, VFNMS: 3.
        CostClass::FpMultiplyAccumulate => 3,
        // VDIV, VSQRT: 14.
        CostClass::FpDivide => 14,
        // VMOV of a core register and a single, and of two core registers: 2.
        CostClass::FpTransfer => 2,
        // VLDM, VPOP, VSTM, VPUSH: 1+N words; VLDR, VSTR: 2 of a single, 3 of a double.
        CostClass::FpLoadMultiple(n) | CostClass::FpStoreMultiple(n) => 1 + u64::from(n),
    };
    // Every row is at least 1 cycle: 1 + (cycles - 1).
    Cycles1::from(NonZeroU64::MIN.saturating_add(cycles - 1))
}
