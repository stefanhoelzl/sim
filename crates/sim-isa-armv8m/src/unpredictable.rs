//! The UNPREDICTABLE cases of the described instructions, which the core model resolves: each case names where
//! DDI0553 rB.z makes an instruction UNPREDICTABLE, and a table from case to [`Resolution`] says what the
//! implementation does. The translator reads the table when it writes an instruction.

/// An UNPREDICTABLE case of the described instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unpredictable {
    /// An encoding the decoding rejects: R13 or R15 where they are UNPREDICTABLE [DDI0553 rB.z §C1.4.3 p.468]
    /// [DDI0553 rB.z §C1.4.4 p.469], a modified immediate that is UNPREDICTABLE [DDI0553 rB.z §C1.5 p.473], an IT of
    /// firstcond 1111 or AL with more than one mask bit [DDI0553 rB.z §C2.4.66 p.644], an LDM of the pc and the LR
    /// [DDI0553 rB.z §C2.4.76 p.660], a 32-bit load or store multiple that lists the SP, or a store multiple that
    /// lists the pc, in their (0) bits [DDI0553 rB.z §C2.4.76 p.660] [DDI0553 rB.z §C2.4.222 p.905]. It has no
    /// instance to execute.
    Encoding,
    /// A load or store multiple of no register [DDI0553 rB.z §C2.4.76 p.660] [DDI0553 rB.z §C2.4.223 p.908]
    /// [DDI0553 rB.z §C2.4.222 p.905].
    EmptyList,
    /// A 32-bit load or store multiple of one register [DDI0553 rB.z §C2.4.76 p.660] [DDI0553 rB.z §C2.4.223
    /// p.908] [DDI0553 rB.z §C2.4.77 p.664] [DDI0553 rB.z §C2.4.222 p.905].
    OneRegister,
    /// A load or store multiple with writeback of a base it also transfers [DDI0553 rB.z §C2.4.76 p.660]
    /// [DDI0553 rB.z §C2.4.223 p.908] [DDI0553 rB.z §C2.4.77 p.664] [DDI0553 rB.z §C2.4.222 p.905], also the 16-bit
    /// STM of a listed base other than the lowest, which stores an UNKNOWN value [DDI0553 rB.z §C2.4.222 p.905].
    BaseInList,
    /// A load or store with writeback of a base that is its transfer register, or one of its two [DDI0553 rB.z
    /// §C2.4.78 p.668] [DDI0553 rB.z §C2.4.224 p.912] [DDI0553 rB.z §C2.4.81 p.675] [DDI0553 rB.z §C2.4.90 p.690]
    /// [DDI0553 rB.z §C2.4.94 p.698] [DDI0553 rB.z §C2.4.98 p.705] [DDI0553 rB.z §C2.4.226 p.916] [DDI0553 rB.z
    /// §C2.4.233 p.930] [DDI0553 rB.z §C2.4.85 p.683] [DDI0553 rB.z §C2.4.229 p.922].
    BaseIsTransfer,
    /// A write of the pc in an IT block but as its last instruction: ADD and MOV (register), LDR, LDM, B (T2, T4),
    /// BL, BX [DDI0553 rB.z §C2.4.7 p.542] [DDI0553 rB.z §C2.4.120 p.743] [DDI0553 rB.z §C2.4.78 p.667]
    /// [DDI0553 rB.z §C2.4.76 p.659] [DDI0553 rB.z §C2.4.19 p.565] [DDI0553 rB.z §C2.4.26 p.580]
    /// [DDI0553 rB.z §C2.4.29 p.584].
    PcWriteInItBlock,
    /// B T1 or T3, which carry their own condition, in an IT block [DDI0553 rB.z §C2.4.19 p.565].
    ConditionalBranchInItBlock,
    /// IT in an IT block [DDI0553 rB.z §C2.4.66 p.644].
    NestedIt,
    /// CBZ or CBNZ in an IT block [DDI0553 rB.z §C2.4.31 p.588].
    CompareBranchInItBlock,
    /// CPS in an IT block [DDI0553 rB.z §C2.4.43 p.606].
    CpsInItBlock,
    /// CSDB, SSBB, or PSSBB in an IT block [DDI0553 rB.z §C2.4.44 p.608] [DDI0553 rB.z §C2.4.212 p.890]
    /// [DDI0553 rB.z §C2.4.146 p.797].
    BarrierInItBlock,
    /// A long multiply whose `RdHi` is its `RdLo` [DDI0553 rB.z §C2.4.269 p.983] [DDI0553 rB.z §C2.4.268 p.981]
    /// [DDI0553 rB.z §C2.4.200 p.877] [DDI0553 rB.z §C2.4.189 p.856].
    SameRdLoRdHi,
    /// MOV (register) T2 without a shift in an IT block [DDI0553 rB.z §C2.4.120 p.743].
    UnshiftedMovInItBlock,
    /// A load of the pc from an address that isn't a multiple of 4 [DDI0553 rB.z §C2.4.78 p.668].
    UnalignedPcLoad,
    /// LDRD (literal) at an address that isn't a multiple of 4, `PC[1:0]` not 0 [DDI0553 rB.z §C2.4.86 p.686]:
    /// known when the instruction is translated.
    UnalignedLdrdLiteral,
    /// MSR of the APSR writing GE (`mask` bit 0) without the DSP extension [DDI0553 rB.z §C2.4.126 p.762]: known when
    /// the instruction is translated.
    GeWithoutDsp,
}

/// What an implementation does in an UNPREDICTABLE case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Resolution {
    /// UNDEFINSTR whatever the condition.
    UndefinedFirst,
    /// UNDEFINSTR where the condition passes, else a NOP.
    UndefinedAfterCondition,
    /// A NOP: the instruction does nothing but take its cycles.
    Nop,
    /// The instruction as the ISA describes it; a case without an instance (`Encoding`) raises UNDEFINSTR after the
    /// condition test instead.
    Execute,
}

/// What an implementation does in each UNPREDICTABLE case.
pub type Resolutions = fn(Unpredictable) -> Resolution;

/// The resolutions until a core model gives its own: UNDEFINSTR after the condition test in every case, which the
/// architecture allows for each: an UNPREDICTABLE instruction may be UNDEFINED [DDI0553 rB.z Glossary,
/// UNPREDICTABLE, p.2148].
pub(crate) const fn undefined(_: Unpredictable) -> Resolution {
    Resolution::UndefinedAfterCondition
}
