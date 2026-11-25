//! The cost class of each instruction (the rows of the Cortex-M4 table, legacy/crates/sim-isa-thumb/src/costs.rs).

use crate::costs::CostClass;
use crate::instr::{DspMul, Hint, Instr, Multiple};

/// The static cost class of `instr`.
pub(crate) fn class(instr: Instr) -> CostClass {
    match instr {
        Instr::Mul { .. }
        | Instr::DspMul(DspMul { ra: None, .. })
        | Instr::Usad8 { ra: None, .. } => CostClass::Multiply,
        Instr::MulAcc(_) | Instr::DspMul(_) | Instr::Usad8 { .. } => CostClass::MultiplyAccumulate,
        Instr::MulLong(_) => CostClass::MultiplyLong,
        Instr::Div { .. } => CostClass::Divide,
        Instr::Load { .. } | Instr::LoadAcquire { .. } => CostClass::Load,
        Instr::Store { .. } | Instr::StoreRelease { .. } => CostClass::Store,
        Instr::LoadDual { .. } => CostClass::LoadDual,
        Instr::StoreDual { .. } => CostClass::StoreDual,
        Instr::LoadMultiple(m) => CostClass::LoadMultiple(count(m)),
        Instr::StoreMultiple(m) => CostClass::StoreMultiple(count(m)),
        Instr::LoadExclusive(_) => CostClass::LoadExclusive,
        Instr::StoreExclusive(_) => CostClass::StoreExclusive,
        Instr::TableBranch { .. } => CostClass::TableBranch,
        Instr::B { .. }
        | Instr::Bl { .. }
        | Instr::Bx { .. }
        | Instr::Blx { .. }
        | Instr::Cbz { .. } => CostClass::Branch,
        Instr::It { .. } => CostClass::It,
        Instr::Mrs { .. } | Instr::Msr { .. } | Instr::Cps { .. } => CostClass::System,
        Instr::Barrier | Instr::Clrex => CostClass::Barrier,
        Instr::Hint(Hint::Wfi | Hint::Wfe) => CostClass::Wait,
        Instr::Hint(Hint::Nop | Hint::Sev) => CostClass::Hint,
        Instr::Svc | Instr::Bkpt | Instr::Undefined | Instr::UndefinedInIt | Instr::NoCp => {
            CostClass::Exception
        }
        Instr::Dp(_)
        | Instr::Adr { .. }
        | Instr::Movt { .. }
        | Instr::Bits { .. }
        | Instr::Extend(_)
        | Instr::BitInsert { .. }
        | Instr::BitExtract(_)
        | Instr::Sat(_)
        | Instr::Sat16 { .. }
        | Instr::QArith(_)
        | Instr::Parallel(_)
        | Instr::Sel { .. }
        | Instr::Pkh(_) => CostClass::Alu,
    }
}

/// The number of registers of a list: at most 16.
fn count(m: Multiple) -> u8 {
    u8::try_from(m.regs.count_ones()).unwrap_or(u8::MAX)
}
