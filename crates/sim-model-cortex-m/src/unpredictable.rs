//! What the Cortex-M33 does where the architecture leaves a described instruction UNPREDICTABLE: the table the
//! translator reads when it writes an instruction (`Armv8m::with_unpredictable`).

use sim_isa_armv8m::{Resolution, Unpredictable};

/// The Cortex-M33's resolution of each UNPREDICTABLE case.
#[must_use]
pub const fn m33(case: Unpredictable) -> Resolution {
    match case {
        // R13 or R15 where they are UNPREDICTABLE raise UNDEFINSTR [100230 r1p0-08 §C.2 p.121, §C.3 p.121], as does
        // R13 in a register list and R15 in a store list [100230 r1p0-08 §C.4 p.122]; the TRM names no other encoding,
        // which raises as an UNDEFINED one does. It names no unshifted MOV (register) T2 in an IT block either, which
        // raises alike, nor a CSDB, SSBB, or PSSBB in an IT block [100230 r1p0-08 §C.7 p.123-124]. A long multiply of one
        // register for both halves raises UNDEFINSTR [100230 r1p0-08 §C.11 p.127].
        Unpredictable::Encoding
        | Unpredictable::UnshiftedMovInItBlock
        | Unpredictable::BarrierInItBlock
        | Unpredictable::SameRdLoRdHi => Resolution::UndefinedAfterCondition,
        // A list of no register, 16-bit or 32-bit, is a NOP [100230 r1p0-08 §C.4 p.122].
        Unpredictable::EmptyList => Resolution::Nop,
        // A list of one register loads it; a loaded base takes the loaded value; a stored base is stored with its
        // initial value [100230 r1p0-08 §C.4 p.122], also in a single load or store [100230 r1p0-08 §C.11
        // p.126-127], LDRD and STRD included. The TRM names no load of the pc from an unaligned address, which loads
        // it. Nor does it name an LDRD (literal) at an address that isn't a multiple of 4 [DDI0553 rB.z §C2.4.86
        // p.686], which loads as described, as the ISA vectors of Unicorn and QEMU do;
        // the real M33's behavior is on specs/hardware/capture-queue.md. Nor does it name MSR writing GE without the
        // DSP extension, which the M33 of the U585 has, so the case can't arise on it: executed, GE untouched and the
        // rest of the mask written (the mask treated as UNKNOWN, a CONSTRAINED UNPREDICTABLE behavior [DDI0553 rB.z
        // §C2.4.126 p.760]).
        Unpredictable::OneRegister
        | Unpredictable::BaseInList
        | Unpredictable::BaseIsTransfer
        | Unpredictable::UnalignedPcLoad
        | Unpredictable::UnalignedLdrdLiteral
        | Unpredictable::GeWithoutDsp => Resolution::Execute,
        // A pc write but as the last instruction of an IT block, a conditional branch, a compare and branch, an IT,
        // and a CPS in an IT block raise UNDEFINSTR unconditionally [100230 r1p0-08 §C.7 p.123-124].
        Unpredictable::PcWriteInItBlock
        | Unpredictable::ConditionalBranchInItBlock
        | Unpredictable::CompareBranchInItBlock
        | Unpredictable::CpsInItBlock
        | Unpredictable::NestedIt => Resolution::UndefinedFirst,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases the instructions the benchmarks need add, as 100230 r1p0-08 Appendix C states them.
    #[test]
    fn the_m33_resolves_the_cases_of_the_benchmarks_instructions_as_its_trm_says() {
        // CBZ and CBNZ in an IT block: UNDEFINSTR unconditionally [100230 r1p0-08 §C.7 p.123].
        assert_eq!(
            m33(Unpredictable::CompareBranchInItBlock),
            Resolution::UndefinedFirst
        );
        // RdHi = RdLo of a long multiply: UNDEFINSTR [100230 r1p0-08 §C.11 p.127], after the condition test as the
        // other UNDEFINSTR of an encoding.
        assert_eq!(
            m33(Unpredictable::SameRdLoRdHi),
            Resolution::UndefinedAfterCondition
        );
        // LDRD (literal) at an address that isn't a multiple of 4, which the TRM doesn't name: executed, as the ISA
        // vectors do.
        assert_eq!(
            m33(Unpredictable::UnalignedLdrdLiteral),
            Resolution::Execute
        );
    }

    /// CPS in an IT block, which the feature of the rest of the instructions adds: UNDEFINSTR unconditionally
    /// [100230 r1p0-08 §C.7 p.124].
    #[test]
    fn the_m33_raises_cps_in_an_it_block_whatever_its_condition() {
        assert_eq!(m33(Unpredictable::CpsInItBlock), Resolution::UndefinedFirst);
    }

    /// MSR writing GE without the DSP extension, which the TRM doesn't name and the M33 of the U585 can't meet:
    /// executed, GE left [DDI0553 rB.z §C2.4.126 p.760, p.762].
    #[test]
    fn the_m33_executes_msr_writing_ge_without_the_dsp_extension() {
        assert_eq!(m33(Unpredictable::GeWithoutDsp), Resolution::Execute);
    }
}
