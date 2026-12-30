//! The UNPREDICTABLE cases of the described instructions, which the core model resolves: each case names where
//! DDI0553 rB.z makes an instruction UNPREDICTABLE, and a table from case to [`Resolution`] says what the
//! implementation does. The translator reads the table when it writes an instruction.

/// An UNPREDICTABLE case of the described instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unpredictable {
    /// An encoding the decoding rejects: R13 or R15 where they are UNPREDICTABLE [DDI0553 rB.z §C1.4.3 p.468]
    /// [DDI0553 rB.z §C1.4.4 p.469] but the cases of their own below, a modified immediate that is UNPREDICTABLE
    /// [DDI0553 rB.z §C1.5 p.473], a 32-bit load or store multiple that lists the SP, or a store multiple that lists the
    /// pc, in their (0) bits [DDI0553 rB.z §C2.4.76 p.660] [DDI0553 rB.z §C2.4.222 p.905]. It has no instance to execute.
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
    /// MRS or MSR of a `SYSm` the PE has no register of: a reserved value, an `_NS` register without the Security
    /// Extension, a key of the absent PACBTI extension [DDI0553 rB.z §C2.4.125 p.756-758] [DDI0553 rB.z §C2.4.126
    /// p.761, p.764]. Its instance reads zero and writes nothing.
    ReservedSpecialRegister,
    /// MSR of `mask` 00, or of a `mask` other than 10 to a register other than the APSR's views [DDI0553 rB.z §C2.4.126
    /// p.760]. Its instance writes as its `mask` says: the APSR the fields it selects (none of 00), another register
    /// whatever the mask.
    MsrMask,
    /// IT of `firstcond` 1111, or of 1110 (AL) with a `mask` of other than one bit set [DDI0553 rB.z §C2.4.66 p.644].
    /// Its instance sets ITSTATE to `firstcond:mask`.
    ReservedItCondition,
    /// CPS of `I` and `F` 0 [DDI0553 rB.z §C2.4.43 p.606].
    CpsNoMask,
    /// BFI or BFC with `msb` below `lsb` [DDI0553 rB.z §C2.4.21 p.571] [DDI0553 rB.z §C2.4.22 p.573].
    ReversedBitfield,
    /// SBFX or UBFX whose field ends above bit 31 [DDI0553 rB.z §C2.4.176 p.839] [DDI0553 rB.z §C2.4.258 p.969]. Its
    /// instance takes the field up to bit 31.
    WideBitfield,
    /// REV, REV16, REVSH, RBIT, or CLZ (32-bit) whose two `Rm` fields differ, or whose first is 13 or 15 [DDI0553 rB.z
    /// §C2.4.159 p.811] [DDI0553 rB.z §C2.4.160 p.812] [DDI0553 rB.z §C2.4.161 p.814] [DDI0553 rB.z §C2.4.162 p.816]
    /// [DDI0553 rB.z §C2.4.37 p.595]. Its instance reads the second halfword's `Rm`.
    SecondRm,
    /// CMP (register) T2 of two low registers [DDI0553 rB.z §C2.4.41 p.602]. Its instance compares them.
    LowCompare,
    /// BX of SP or the pc, or BLX of SP [DDI0553 rB.z §C2.4.29 p.584] [DDI0553 rB.z §C2.4.27 p.581]. Its instance
    /// branches to the register's value, the pc's its address plus 4.
    BranchSpPc,
    /// LDM T2 or LDMDB T1 of `P` and `M` 1, the pc and the LR both listed [DDI0553 rB.z §C2.4.76 p.660] [DDI0553 rB.z
    /// §C2.4.77 p.664]. Its instance loads them all.
    LoadPcAndLr,
    /// A store-exclusive whose status register is its base or its transfer register [DDI0553 rB.z §C2.4.230 p.924]
    /// [DDI0553 rB.z §C2.4.231 p.926] [DDI0553 rB.z §C2.4.232 p.928] [DDI0553 rB.z §C2.4.218 p.898] [DDI0553 rB.z
    /// §C2.4.219 p.900] [DDI0553 rB.z §C2.4.220 p.902]. Its instance stores the registers' values before the status
    /// is written.
    StatusOverlap,
    /// A preload of the pc with bit 21 set, the `(0)` of PLD (literal) [DDI0553 rB.z §C2.4.139 p.787], also as PLD
    /// (immediate) T2 or PLD (register) of `Rn` 15 [DDI0553 rB.z §C2.4.140 p.788] [DDI0553 rB.z §C2.4.141 p.790]; and a
    /// PLDW (register) of `Rm` 13 or 15 [DDI0553 rB.z §C2.4.141 p.790], which the Cortex-M33 executes, one of the
    /// choices DDI0553 permits [DDI0553 rB.z §C1.4.3 p.468 RWMVJ] (NUCLEO-U575ZI-Q: of `Rm` 13,
    /// tests/vectors/results/pld-pldw-register.txt T1 `unpredictable-Rm-sameRn`; of `Rm` 15, its T1
    /// `unpredictable-Rm-pc-preload`, `f83e f00f`). Its instance preloads nothing, as every preload here.
    Preload,
    /// An FP instruction that has no condition in an IT block: VSEL [DDI0553 rB.z §C2.4.471 p.1385], VMAXNM and VMINNM
    /// [§C2.4.370 p.1183] [§C2.4.375 p.1194], VCVTA, VCVTM, VCVTN, and VCVTP [§C2.4.331 p.1090] [§C2.4.333 p.1094]
    /// [§C2.4.334 p.1096] [§C2.4.335 p.1098], and VRINTA, VRINTM, VRINTN, and VRINTP [§C2.4.456 p.1356] [§C2.4.457
    /// p.1358] [§C2.4.458 p.1360] [§C2.4.459 p.1362]. Its instance is conditional.
    UnconditionalFpInItBlock,
    /// A VCVT between floating point and 16 bits of fixed point whose `imm4:i` is above 16, a negative count of fraction
    /// bits [DDI0553 rB.z §C2.4.324 p.1076]. Its instance converts 16 bits with 32 less `imm4:i` fraction bits.
    NegativeFractionBits,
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

/// The resolutions until a core model gives its own: UNDEFINSTR after the condition test in every case, which
/// Armv8-M allows for each: an UNPREDICTABLE instruction may be UNDEFINED [DDI0553 rB.z Glossary,
/// UNPREDICTABLE, p.2148].
pub(crate) const fn undefined(_: Unpredictable) -> Resolution {
    Resolution::UndefinedAfterCondition
}
