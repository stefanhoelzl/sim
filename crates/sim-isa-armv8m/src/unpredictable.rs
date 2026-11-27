//! The UNPREDICTABLE cases of the described instructions, which the core model resolves: each case names where
//! DDI0553 rB.z makes an instruction UNPREDICTABLE, and a table from case to [`Resolution`] says what the
//! implementation does. The translator reads the table when it writes an instruction.

/// An UNPREDICTABLE case of the described instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unpredictable {
    /// An encoding the decoding rejects: R13 or R15 where they are UNPREDICTABLE [DDI0553 rB.z §C1.4.3 p.468]
    /// [DDI0553 rB.z §C1.4.4 p.469], a modified immediate that is UNPREDICTABLE [DDI0553 rB.z §C1.5 p.473], an IT of
    /// firstcond 1111 or AL with more than one mask bit [DDI0553 rB.z §C2.4.66 p.644], an LDM of the pc and the LR
    /// [DDI0553 rB.z §C2.4.76 p.660], a 32-bit load or store multiple of no register [DDI0553 rB.z §C2.4.76 p.660]
    /// [DDI0553 rB.z §C2.4.223 p.908]. It has no instance to execute.
    Encoding,
    /// A 16-bit load or store multiple of no register [DDI0553 rB.z §C2.4.76 p.660] [DDI0553 rB.z §C2.4.223 p.908].
    EmptyList,
    /// A 32-bit load or store multiple of one register [DDI0553 rB.z §C2.4.76 p.660] [DDI0553 rB.z §C2.4.223
    /// p.908].
    OneRegister,
    /// A load or store multiple with writeback of a base it also transfers [DDI0553 rB.z §C2.4.76 p.660]
    /// [DDI0553 rB.z §C2.4.223 p.908].
    BaseInList,
    /// A load or store with writeback of a base that is its transfer register [DDI0553 rB.z §C2.4.78 p.668]
    /// [DDI0553 rB.z §C2.4.224 p.912].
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
    /// MOV (register) T2 without a shift in an IT block [DDI0553 rB.z §C2.4.120 p.743].
    UnshiftedMovInItBlock,
    /// A load of the pc from an address that isn't a multiple of 4 [DDI0553 rB.z §C2.4.78 p.668].
    UnalignedPcLoad,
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
