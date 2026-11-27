//! What the Cortex-M33 does where the architecture leaves a described instruction UNPREDICTABLE: the table the
//! translator reads when it writes an instruction (`Armv8m::with_unpredictable`).

use sim_isa_armv8m::{Resolution, Unpredictable};

/// The Cortex-M33's resolution of each UNPREDICTABLE case.
#[must_use]
pub const fn m33(case: Unpredictable) -> Resolution {
    match case {
        // R13 or R15 where they are UNPREDICTABLE raise UNDEFINSTR [100230 r1p0-08 §C.2 p.121, §C.3 p.121], as does
        // R13 in a register list [100230 r1p0-08 §C.4 p.122]; the TRM names no other encoding, which raises as an
        // UNDEFINED one does. It names no unshifted MOV (register) T2 in an IT block either, which raises alike. (The
        // TRM skips a 32-bit list of none [100230 r1p0-08 §C.4 p.122]; the decoding rejects it, an `Encoding`.)
        Unpredictable::Encoding | Unpredictable::UnshiftedMovInItBlock => {
            Resolution::UndefinedAfterCondition
        }
        // A list of no register is a NOP [100230 r1p0-08 §C.4 p.122].
        Unpredictable::EmptyList => Resolution::Nop,
        // A list of one register loads it; a loaded base takes the loaded value; a stored base is stored with its
        // initial value [100230 r1p0-08 §C.4 p.122], also in a single load or store [100230 r1p0-08 §C.11
        // p.126-127]. The TRM names no load of the pc from an unaligned address, which loads it.
        Unpredictable::OneRegister
        | Unpredictable::BaseInList
        | Unpredictable::BaseIsTransfer
        | Unpredictable::UnalignedPcLoad => Resolution::Execute,
        // A pc write but as the last instruction of an IT block, a conditional branch, and an IT in an IT block
        // raise UNDEFINSTR unconditionally [100230 r1p0-08 §C.7 p.123-124].
        Unpredictable::PcWriteInItBlock
        | Unpredictable::ConditionalBranchInItBlock
        | Unpredictable::NestedIt => Resolution::UndefinedFirst,
    }
}
