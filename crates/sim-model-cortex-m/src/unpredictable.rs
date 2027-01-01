//! What the Cortex-M33 does where Armv8-M leaves a described instruction UNPREDICTABLE: the table the
//! translator reads when it writes an instruction (`Armv8m::with_unpredictable`).

use sim_arch_armv8m::{Resolution, Unpredictable};

/// The Cortex-M33's resolution of each UNPREDICTABLE case.
#[must_use]
pub const fn m33(case: Unpredictable) -> Resolution {
    match case {
        // R13 or R15 where they are UNPREDICTABLE raise UNDEFINSTR [100230 r1p0-08 §C.2 p.121, §C.3 p.121], as does
        // R13 in a register list and R15 in a store list [100230 r1p0-08 §C.4 p.122]; the TRM names no other encoding,
        // which raises as an UNDEFINED one does. A long multiply of one register for both halves raises UNDEFINSTR
        // [100230 r1p0-08 §C.11 p.127].
        Unpredictable::Encoding | Unpredictable::SameRdLoRdHi => {
            Resolution::UndefinedAfterCondition
        }
        // A list of no register, 16-bit or 32-bit, is a NOP [100230 r1p0-08 §C.4 p.122]. A CPS of no mask is a NOP, one
        // of the behaviors DDI0553 permits [DDI0553 rB.z §C2.4.43 p.606]; so is a BFI or BFC of `msb` below `lsb`, its
        // register unchanged [DDI0553 rB.z §C2.4.21 p.571, §C2.4.22 p.573] (BOARD, below).
        Unpredictable::EmptyList | Unpredictable::CpsNoMask | Unpredictable::ReversedBitfield => {
            Resolution::Nop
        }
        // The board executes these (BOARD: [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, tests/vectors/results/ of the
        // rows of hw-oracle feature 4, each case re-measured with halting steps alone, hw-oracle feature 4's
        // verification]), as DDI0553 permits each, the TRM silent but where named: an unshifted MOV (register) T2, CSDB,
        // SSBB, and PSSBB in an IT block [DDI0553 rB.z §C2.4.120 p.743, §C2.4.44 p.608, §C1.3.8 p.465 RLLDK]; MRS of a
        // register the PE hasn't, read as zero, and MSR to one, which writes nothing [DDI0553 rB.z §C2.4.125 p.757-758,
        // §C2.4.126 p.764]; MSR of `mask` 00, or another than 10, which writes another register whatever its mask and the
        // APSR the fields it selects (msr-register.txt T1 unpredictable-mask-0, -mask-0-SYSm-0, -SYSm-8-mask-3)
        // [DDI0553 rB.z §C2.4.126 p.760]; IT of `firstcond` 1111 or AL with a mask of other than one bit, which sets
        // ITSTATE [DDI0553 rB.z §C2.4.66 p.644]; SBFX and UBFX past bit 31, the field cut there, REV, RBIT, and CLZ of
        // the second halfword's `Rm`, which their UNKNOWN result permits [DDI0553 rB.z §C2.4.176 p.839, §C2.4.159
        // p.811]; CMP (register) T2 of two low registers [DDI0553 rB.z §C2.4.41 p.602]; LDM and LDMDB of the pc and
        // the LR [DDI0553 rB.z §C2.4.76 p.661]; a store-exclusive whose status is its base or transfer register
        // [DDI0553 rB.z §C2.4.230 p.924]; and the preloads of the pc. BX and BLX of SP and BX of the pc branch, and
        // REV's `Rm` of 13 or 15 reads the second halfword's, against the TRM's general rule [100230 r1p0-08 §C.2
        // p.121, §C.3 p.121], which the board doesn't follow there.
        //
        // A list of one register loads it; a loaded base takes the loaded value; a stored base is stored with its
        // initial value [100230 r1p0-08 §C.4 p.122], also in a single load or store [100230 r1p0-08 §C.11
        // p.126-127], LDRD and STRD included. The TRM names no load of the pc from an unaligned address, which loads
        // it. Nor does it name an LDRD (literal) at an address that isn't a multiple of 4 [DDI0553 rB.z §C2.4.86
        // p.686], which loads as described;
        // the real M33's behavior is on specs/hardware/capture-queue.md. Nor does it name MSR writing GE without the
        // DSP extension, which the M33 of the U585 has, so the case can't arise on it: executed, GE untouched and the
        // rest of the mask written (the mask treated as UNKNOWN, a CONSTRAINED UNPREDICTABLE behavior [DDI0553 rB.z
        // §C2.4.126 p.760]). The FP
        // instructions without a condition, VSEL among them, execute as conditional in an IT block [100230 r1p0-08 §C.7
        // p.123-124]. A VCVT of 16 bits of fixed point with a negative count of fraction bits, which the TRM doesn't
        // name, converts them with 32 less `imm4:i` fraction bits on the board, for each of the 15 counts in each of the
        // four forms (specs/planned/floating-point/spikes/fp-vectors.md at c819a1fab, "The differences").
        Unpredictable::OneRegister
        | Unpredictable::BaseInList
        | Unpredictable::BaseIsTransfer
        | Unpredictable::UnalignedPcLoad
        | Unpredictable::UnalignedLdrdLiteral
        | Unpredictable::GeWithoutDsp
        | Unpredictable::UnshiftedMovInItBlock
        | Unpredictable::BarrierInItBlock
        | Unpredictable::ReservedSpecialRegister
        | Unpredictable::MsrMask
        | Unpredictable::ReservedItCondition
        | Unpredictable::WideBitfield
        | Unpredictable::SecondRm
        | Unpredictable::LowCompare
        | Unpredictable::BranchSpPc
        | Unpredictable::LoadPcAndLr
        | Unpredictable::StatusOverlap
        | Unpredictable::Preload
        | Unpredictable::UnconditionalFpInItBlock
        | Unpredictable::NegativeFractionBits => Resolution::Execute,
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
