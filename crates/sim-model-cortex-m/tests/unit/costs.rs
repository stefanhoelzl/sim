//! The cost table, `costs::m4`: each row against the Cortex-M4 TRM [100166 r0p1-04 §3.3.1 Table 3-1 p.3-30 to
//! 3-34] [§3.3.2 Table 3-2 p.3-35 to 3-37], and each stated choice where the table gives a range or no row
//! (`sim_model_cortex_m::costs`). A taken branch and a write of the pc charge `Refill`, P, on top of their
//! class, so a row `x+P` is the class `x`.

use sim::time::CycleAt;
use sim_arch_armv8m::CostClass as C;
use sim_model_cortex_m::costs::m4;

use crate::{BKPT, at, core};

fn cycles(class: C) -> u64 {
    m4(class).get()
}

/// The rows of Table 3-1 and 3-2 with one value.
#[test]
fn the_classes_with_one_value_in_the_table_take_it() {
    let rows = [
        // MOV, ADD, ADC, SUB, CMP, AND, shifts, CLZ, extends, bit fields, REV: 1 (p.3-30 to 3-34); the DSP
        // additions, saturations, packing, SEL, USAD8: 1 (Table 3-2 p.3-35 to 3-37).
        (C::Alu, 1),
        // MUL 1 (p.3-31); SMULxy, SMUAD, SMMUL 1 (Table 3-2 p.3-35).
        (C::Multiply, 1),
        // MLA, MLS 1 (p.3-31); SMLAxy, SMLAD, SMMLA, USADA8 1 (Table 3-2 p.3-35, 3-36).
        (C::MultiplyAccumulate, 1),
        // SMULL, UMULL, SMLAL, UMLAL 1 (p.3-31); SMLALD, UMAAL 1 (Table 3-2 p.3-35).
        (C::MultiplyLong, 1),
        // LDR, LDRH, LDRB, LDRSH, LDRT, LDR literal: 2; LDR PC: 2+P (p.3-32).
        (C::Load, 2),
        // LDRD: 1+N with N = 2 (p.3-32).
        (C::LoadDual, 3),
        // STR, STRH, STRB, STRT: 2 (p.3-33).
        (C::Store, 2),
        // STRD: 1+N with N = 2 (p.3-33).
        (C::StoreDual, 3),
        // LDREX, LDREXH, LDREXB: 2 (p.3-33).
        (C::LoadExclusive, 2),
        // STREX, STREXH, STREXB: 2 (p.3-33).
        (C::StoreExclusive, 2),
        // B<cc> not taken, CBZ not taken: 1; taken, B, BL, BX, BLX: 1+P (p.3-33).
        (C::Branch, 1),
        // TBB, TBH: 2+P (p.3-33).
        (C::TableBranch, 2),
        // IT: 1 (p.3-34).
        (C::It, 1),
        // NOP, SEV: 1 (p.3-34); PLD, PLI have no row and share the class.
        (C::Hint, 1),
    ];
    for (class, expected) in rows {
        assert_eq!(cycles(class), expected, "{class:?}");
    }
}

/// LDM, POP: 1+N; STM, PUSH: 1+N, N the registers in the list (p.3-32, 3-33); LDM with the pc 1+N+P, the P charged
/// as `Refill`.
#[test]
fn a_multiple_load_or_store_takes_one_cycle_more_than_its_registers() {
    for n in 0..=16 {
        assert_eq!(cycles(C::LoadMultiple(n)), 1 + u64::from(n), "LDM of {n}");
        assert_eq!(cycles(C::StoreMultiple(n)), 1 + u64::from(n), "STM of {n}");
    }
}

/// The FP rows [100166 r0p1-04 §7.2.3 p.7-67]: VMOV of an immediate or an S register, VABS, VNEG, VMRS, VMSR, and VMOV
/// of half a D register 1; VMOV of a core register and an S register, or of two core registers 2; VLDM and VSTM of N
/// words 1+N, VLDR and VSTR of one 2, of a D register 3. VADD, VMUL, VCMP, and VCVT 1; VMLA and VFMA
/// 3; VDIV and VSQRT 14.
#[test]
fn the_fp_classes_take_their_rows() {
    assert_eq!((cycles(C::FpMove), cycles(C::FpTransfer)), (1, 2));
    let arithmetic = [C::FpArithmetic, C::FpMultiplyAccumulate, C::FpDivide];
    assert_eq!(arithmetic.map(cycles), [1, 3, 14]);
    for n in 0..=32 {
        assert_eq!(
            cycles(C::FpLoadMultiple(n)),
            1 + u64::from(n),
            "VLDM of {n}"
        );
        assert_eq!(
            cycles(C::FpStoreMultiple(n)),
            1 + u64::from(n),
            "VSTM of {n}"
        );
    }
}

/// An exception's entry takes 12 cycles and its return 10, and 17 more each where they store or load the FP context
/// (p.3-48).
#[test]
fn an_entry_and_a_return_with_an_fp_context_take_17_more() {
    let basic = (cycles(C::ExceptionEntry), cycles(C::ExceptionReturn));
    let fp = (cycles(C::ExceptionEntryFp), cycles(C::ExceptionReturnFp));
    assert_eq!((basic, fp), ((12, 10), (12 + 17, 10 + 17)));
}

/// P "ranges from 1 to 3" (p.3-30); the stated choice is 2, legacy's (4aadb1006:legacy/crates/sim-isa-thumb/src/costs.rs:7).
#[test]
fn the_refill_is_the_stated_choice_of_2() {
    assert_eq!(cycles(C::Refill), 2);
}

/// SDIV, UDIV: "2 to 12", by the operands (p.3-31); the stated choice is 7.
#[test]
fn a_divide_is_the_stated_choice_of_7() {
    assert_eq!(cycles(C::Divide), 7);
}

/// MRS, MSR, CPSID, CPSIE: "1 or 2" (p.3-34); the stated choice is 2.
#[test]
fn a_system_instruction_is_the_stated_choice_of_2() {
    assert_eq!(cycles(C::System), 2);
}

/// DMB, DSB: 1+B with B at least 0; ISB: 1+B with B at least a refill (p.3-30, 3-34). The stated choice is B = 0 for
/// all three, legacy's for barriers (`approx:m4`; ISB stays in feature 2's `Barrier`, the lead's answer). CLREX: 1
/// (p.3-33).
#[test]
fn a_barrier_is_the_stated_choice_of_1() {
    assert_eq!(cycles(C::Barrier), 1);
}

/// An ISB runs in its class's 1 cycle, with no refill: `isb` 1, `bkpt` 1, the halt at cycle 2's edge.
#[test]
fn an_isb_runs_in_one_cycle() {
    let mut core = core(&[0xF3BF, 0x8F6F, BKPT]); // isb
    core.run_until(at(100));
    assert_eq!(core.cycles(), CycleAt::new(2));
}

/// SVC, BKPT: "-" (p.3-34), no row for UDF and the instructions that raise UNDEFINSTR, NOCP, or INVSTATE; the stated
/// choice is 1.
#[test]
fn an_exception_instruction_is_the_stated_choice_of_1() {
    assert_eq!(cycles(C::Exception), 1);
}

/// WFI, WFE: 1+W, W the cycles waiting for an event (p.3-34); the core stops when it sleeps, so the instruction
/// costs 1.
#[test]
fn a_wait_costs_1_before_the_core_sleeps() {
    assert_eq!(cycles(C::Wait), 1);
}
