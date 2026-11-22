//! The neutral IR identifiers this front-end defines (crates/sim-ir/README.md "Concepts"): guest state registers,
//! traps, helpers and wait kinds. The core model (`sim-cortex-m`) executes the typed traps and helpers; the
//! machine maps ids to them through [`crate::Thumb`] (core-machine.md "Concepts").

use sim_ir::{HelperId, RegId, TrapId, Ty, WaitKind};

use crate::fp::FpOp;

/// A general-purpose register `r0`..`r15`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Gpr(u8);

impl Gpr {
    /// `r13`, the active stack pointer.
    pub const SP: Self = Self(13);
    /// `r14`, the link register.
    pub const LR: Self = Self(14);
    /// `r15`, the program counter.
    pub const PC: Self = Self(15);

    /// The register with number `n & 15` (decoder fields are 3 or 4 bits wide).
    pub(crate) const fn new(n: u32) -> Self {
        Self((n & 15) as u8)
    }

    /// The register number 0..=15.
    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }
}

/// A single-precision FP register `s0`..`s31`; `D[n]` is `S[2n+1]:S[2n]` [100230 r1p0-08 §6.2.1 p.50].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SReg(u8);

impl SReg {
    /// The register with number `n & 31` (decoder fields are 5 bits wide).
    pub(crate) const fn new(n: u32) -> Self {
        Self((n & 31) as u8)
    }

    /// The register number 0..=31.
    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }
}

/// A JIT-visible guest state field read or written by translated blocks.
///
/// The core model provides one state slot per variant, at the variant's [`StateReg::id`]
/// (`CortexMRegisters` and its `CoreModel::LAYOUT`, core-machine.md), wide enough for [`StateReg::ty`]. Flags
/// are separate fields (crates/sim-isa-thumb/README.md "Decisions"), N and Z in the encoding of [`crate::flags`]; the xPSR is assembled
/// by the core model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StateReg {
    /// `r0`..`r15`. `r13` is the active stack pointer (MSP or PSP, selected by the core model); its bits 1:0
    /// are always written as 0. `r15` is written only with the target of an indirect branch that is
    /// conditional (inside an IT block), because the IR has no phi: the target is stored inside the
    /// conditional region and read after it. Blocks never read `r15` as the current PC.
    Gpr(Gpr),
    /// APSR.N as a word (`I32`): bit 31 is N; flag-setting instructions write their result
    /// ([`crate::flags`]).
    N,
    /// APSR.Z as a word (`I32`): Z is set when the word is 0; flag-setting instructions write their result
    /// ([`crate::flags`]).
    Z,
    /// APSR.C (`I1`).
    C,
    /// APSR.V (`I1`).
    V,
    /// APSR.Q, sticky saturation (`I1`).
    Q,
    /// APSR.GE\[3:0\] in bits 3:0 (`I8`).
    Ge,
    /// EPSR.IT (ITSTATE, `I8`): written whenever an instruction changes it, so that a fault inside an IT block
    /// sees the state of the faulting instruction. Blocks never read it: the state at block entry is a
    /// translation input (`InstructionSet::Entry`).
    ItState,
    /// The local exclusive monitor (`I1`, 1 = Exclusive Access state): set by `LDREX`, tested and cleared by
    /// `STREX`, cleared by `CLREX`; the core clears it on exception entry and return. The reservation granule
    /// is the whole address space, so no address is kept [100230 r1p0-08 §2.5 p.26].
    ExclValid,
    /// `S0`..`S31` (`I32`, bit patterns: blocks hold no float values).
    S(SReg),
    /// `FPSCR` (`I32`); VMSR writes only the implemented bits ([`crate::fp::FPSCR_BITS`]).
    Fpscr,
    /// `fp_ready` (`I8`, read-only for blocks): 1 only when no FP instruction needs [`Helper::FpCheck`] work
    /// (CP10 permits the current privilege, `FPCCR.LSPACT` = 0, and `CONTROL.FPCA` = 1 or `FPCCR.ASPEN` = 0).
    /// The core clears it on every change that matters; only `FpCheck` sets it
    /// (specs/architecture/fp-and-stack-limit.md "Concepts", "First FP instruction of a block").
    FpReady,
    /// The stack limit of the active stack pointer (`I32`, read-only for blocks): `MSPLIM` or `PSPLIM` by
    /// `CONTROL.SPSEL` and the mode. The core keeps it in step with every change of the limits and of the
    /// selected stack; blocks read it only where the translation `Config` has `stack_limits` set
    /// (specs/architecture/fp-and-stack-limit.md "Stack limits").
    Splim,
}

impl StateReg {
    /// Number of state fields; their ids are dense in `0..COUNT`.
    pub const COUNT: usize = 59;

    /// Every state field, in id order.
    pub const ALL: [Self; Self::COUNT] = Self::all();

    #[expect(clippy::cast_possible_truncation, reason = "register numbers below 32")]
    const fn all() -> [Self; Self::COUNT] {
        let mut all = [Self::N; Self::COUNT];
        let mut i = 0;
        while i < 16 {
            all[i] = Self::Gpr(Gpr(i as u8));
            i += 1;
        }
        let flags = [
            Self::N,
            Self::Z,
            Self::C,
            Self::V,
            Self::Q,
            Self::Ge,
            Self::ItState,
            Self::ExclValid,
        ];
        let mut f = 0;
        while f < flags.len() {
            all[16 + f] = flags[f];
            f += 1;
        }
        let mut s = 0;
        while s < 32 {
            all[24 + s] = Self::S(SReg(s as u8));
            s += 1;
        }
        all[56] = Self::Fpscr;
        all[57] = Self::FpReady;
        all[58] = Self::Splim;
        all
    }

    /// The field's IR id: `r0`..`r15` are 0..=15, then N Z C V Q GE ITSTATE `ExclValid` are 16..=23, `S0`..`S31`
    /// 24..=55, `FPSCR` 56, `fp_ready` 57 and `splim` 58.
    #[must_use]
    pub const fn id(self) -> RegId {
        RegId(match self {
            Self::Gpr(r) => r.0 as u16,
            Self::N => 16,
            Self::Z => 17,
            Self::C => 18,
            Self::V => 19,
            Self::Q => 20,
            Self::Ge => 21,
            Self::ItState => 22,
            Self::ExclValid => 23,
            Self::S(s) => 24 + s.0 as u16,
            Self::Fpscr => 56,
            Self::FpReady => 57,
            Self::Splim => 58,
        })
    }

    /// The field's IR type.
    #[must_use]
    pub const fn ty(self) -> Ty {
        match self {
            Self::Gpr(_) | Self::N | Self::Z | Self::S(_) | Self::Fpscr | Self::Splim => Ty::I32,
            Self::C | Self::V | Self::Q | Self::ExclValid => Ty::I1,
            Self::Ge | Self::ItState | Self::FpReady => Ty::I8,
        }
    }
}

/// Instruction length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Width {
    /// A 16-bit instruction.
    Narrow,
    /// A 32-bit instruction.
    Wide,
}

impl Width {
    /// Length in bytes.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Narrow => 2,
            Self::Wide => 4,
        }
    }
}

/// A `UsageFault` cause raised by translated code or by the core (the UFSR bit the core sets)
/// [DDI0553 rB.z §D1.2.270 p.1897-1899].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UsageFault {
    /// Execution with `EPSR.T` = 0 (INVSTATE).
    InvState,
    /// An invalid `EXC_RETURN` integrity check (INVPC; raised by the core).
    InvPc,
    /// A coprocessor (FP) instruction while access is disabled (NOCP).
    NoCp,
    /// A stack-limit violation (STKOF).
    StackOverflow,
    /// An unaligned access that traps (UNALIGNED).
    Unaligned,
    /// An integer division by zero with `CCR.DIV_0_TRP` set (DIVBYZERO).
    DivByZero,
}

impl UsageFault {
    /// Every cause, in id order.
    const ALL: [Self; 6] = [
        Self::InvState,
        Self::InvPc,
        Self::NoCp,
        Self::StackOverflow,
        Self::Unaligned,
        Self::DivByZero,
    ];
}

/// Synchronous events reported with `Terminator::Trap` (or with [`Helper::Trap`] where the trap is
/// conditional). The JIT reports a trap at the PC of the trapping instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trap {
    /// UNDEFINSTR `UsageFault`: `UDF`, unallocated and UNPREDICTABLE encodings (the Cortex-M33 raises UNDEFINSTR
    /// for them, crates/sim-cortex-m/spec/ref/instruction-set.md §3), instructions not allowed at their IT position, and FP
    /// encodings this core does not execute (F64 and F16 data processing, Armv8.1-M FP). ITSTATE is not
    /// advanced.
    Undefined,
    /// `SVC`: ITSTATE is already advanced; the return address is the trapping PC + 2.
    Svc,
    /// `BKPT #imm` (semihosting uses `0xAB`); ITSTATE is not advanced.
    Bkpt(u8),
    /// Another `UsageFault` cause (alignment, division by zero, `EPSR.T` = 0, a disabled coprocessor).
    Usage(UsageFault),
    /// The instruction was terminated by an exception that lazy FP preservation pended ([`Helper::FpCheck`],
    /// `TakePreserveFPException` with `termInst`); no effect of its own, the return address is the instruction
    /// (specs/architecture/fp-and-stack-limit.md "First FP instruction of a block").
    Abandoned,
}

impl Trap {
    /// The trap's id: `Undefined` 0, `Svc` 1, `Bkpt(n)` 0x100 + n, `Usage(cause)` 0x200 + the cause's index,
    /// `Abandoned` 0x300.
    #[must_use]
    pub fn id(self) -> TrapId {
        TrapId(match self {
            Self::Undefined => 0,
            Self::Svc => 1,
            Self::Bkpt(n) => 0x100 | u16::from(n),
            Self::Usage(cause) => 0x200 | cause as u16,
            Self::Abandoned => 0x300,
        })
    }

    /// The trap with `id`.
    #[must_use]
    pub fn from_id(id: TrapId) -> Option<Self> {
        match id.0 {
            0 => Some(Self::Undefined),
            1 => Some(Self::Svc),
            0x300 => Some(Self::Abandoned),
            n @ 0x100..=0x1FF => u8::try_from(n & 0xFF).ok().map(Self::Bkpt),
            n => UsageFault::ALL
                .get(usize::from(n.checked_sub(0x200)?))
                .copied()
                .map(Self::Usage),
        }
    }

    /// The exception the trap raises, named as in the L1 vector files (`tests/vectors/README.md`).
    ///
    /// Public because the names are consumed outside this crate, which only integration-test and harness
    /// crates can do (`sim-harness` `tests/l1_jit.rs` compares them with the oracle's exception names;
    /// this crate's `tests/thumb/vectors.rs`); no other path exists: a `pub(crate)` or `cfg(test)` item is
    /// invisible to both, and a name table in the harness would duplicate the mapping.
    #[must_use]
    pub fn kind(self) -> &'static str {
        match self {
            Self::Undefined => "undef_instr",
            Self::Svc => "svc",
            Self::Bkpt(_) => "bkpt",
            Self::Usage(UsageFault::InvState) => "inv_state",
            Self::Usage(UsageFault::InvPc) => "inv_pc",
            Self::Usage(UsageFault::NoCp) => "no_cp",
            Self::Usage(UsageFault::StackOverflow) => "stack_overflow",
            Self::Usage(UsageFault::Unaligned) => "unaligned",
            Self::Usage(UsageFault::DivByZero) => "div_by_zero",
            Self::Abandoned => "abandoned",
        }
    }

    /// The trap with `id`, an id this front-end produced.
    ///
    /// # Panics
    /// If `id` is not a trap id of this front-end (translated blocks carry only ids it produced).
    pub(crate) fn of_own_id(id: TrapId) -> Self {
        match Self::from_id(id) {
            Some(trap) => trap,
            // invariant-not-enforced: thumb-own-ids
            None => panic!("trap id {} was not produced by the Thumb front-end", id.0),
        }
    }

    /// The trap a [`Helper::Trap`] call raises: its argument is the trap's id.
    ///
    /// # Panics
    /// If the argument is not a trap id of this front-end.
    #[must_use]
    pub fn of_helper_call(arg: u64) -> Self {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: helper-arity (the front-end calls `Helper::Trap` with a 16-bit trap \
                      id, the argument its variant lists)"
        )]
        let id = u16::try_from(arg).expect("a trap id the helper's layout lists");
        Self::of_own_id(TrapId(id))
    }
}

/// Helper calls into the core model (`Op::Helper`). Arguments are `I32` unless stated otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Helper {
    /// `MRS`: args `[SYSm]`, returns the special register value (`I32`). The APSR flags are read from the
    /// state fields.
    ReadSpecial,
    /// `MSR`: args `[SYSm | mask << 8, value]`. May write any state (flags, `r13` on a stack switch). The
    /// block ends after the instruction.
    WriteSpecial,
    /// `CPS`: args `[bits]`, bit 0 = disable (`CPSID`), bit 1 = PRIMASK, bit 2 = FAULTMASK. The block ends
    /// after the instruction.
    ChangeProcessorState,
    /// `SEV`: sets the event register and signals the event to the system.
    SendEvent,
    /// Interworking branch (`BX`, `BLX`, `POP`/`LDM`/`LDR` into the PC) to an address with bit 0 clear that
    /// is not an `EXC_RETURN` candidate (bits 31:24 != 0xFF): args `[target]`. The core clears EPSR.T, so the
    /// instruction at the target raises INVSTATE. The block continues with `Indirect(target)`.
    ArmStateBranch,
    /// A trap raised on a condition evaluated at run time (inside an IT block, a misaligned address, a zero
    /// divisor), where `Terminator::Trap` cannot be used: args `[TrapId]`; raises the trap at the instruction's
    /// PC like the terminator would.
    Trap,
    /// `CheckDecodeFaults` and `ExecuteFPCheck` of the first FP instruction of a block while `fp_ready` = 0
    /// (specs/architecture/fp-and-stack-limit.md "First FP instruction of a block"): args `[kind]` ([`FpCheckKind::arg`]). Raises NOCP if CP10
    /// denies the current privilege; for [`FpCheckKind::Execute`] then runs a pending lazy preservation
    /// (`PreserveFPState`; [`Trap::Abandoned`] if a fault it pended preempts) and creates a new FP context
    /// (`CONTROL.FPCA`, FPSCR := FPDSCR); sets `fp_ready` when the state allows it. Writes state.
    FpCheck,
    /// `ViolatesSPLim` of an SP write whose value is below the active limit (`Splim`; specs/architecture/
    /// fp-and-stack-limit.md "Stack limits"): args `[value]`. Raises STKOF ([`UsageFault::StackOverflow`]) unless the
    /// limit is ignored at negative priority (`CCR.STKOFHFNMIGN`), in which case it returns. Writes no state.
    StackCheck,
    /// A pure soft-float operation ([`FpOp`]): args `[operands.., fpscr]`, returns `result | new_fpscr << 32`
    /// (`I64`). Writes no state, never traps.
    Fp(FpOp),
}

/// What an FP instruction asks of [`Helper::FpCheck`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FpCheckKind {
    /// A valid FP instruction: the CP check, then `ExecuteFPCheck`.
    Execute,
    /// An encoding in the CP10/CP11 space that is then UNDEFINED: the CP check only (NOCP before UNDEFINED,
    /// `CheckDecodeFaults` [DDI0553 rB.z §E2.1.46 p.1941]).
    CpOnly,
}

impl FpCheckKind {
    /// The helper argument: `Execute` 0, `CpOnly` 1.
    #[must_use]
    pub const fn arg(self) -> u64 {
        match self {
            Self::Execute => 0,
            Self::CpOnly => 1,
        }
    }

    /// The kind of a helper argument (any value other than 1 is `Execute`).
    #[must_use]
    pub const fn of_arg(arg: u64) -> Self {
        if arg == 1 {
            Self::CpOnly
        } else {
            Self::Execute
        }
    }
}

impl Helper {
    /// The id of `FpCheck`.
    const FP_CHECK: u16 = 6;
    /// The id of `StackCheck`.
    const STACK_CHECK: u16 = 7;
    /// The id of the first pure FP helper ([`FpOp::ALL`] order).
    const FP_FIRST: u16 = 8;
    /// Number of helper ids (dense in `0..COUNT`).
    const COUNT: usize = Self::FP_FIRST as usize + FpOp::ALL.len();

    /// The helper's id: 0..=5 in declaration order, `FpCheck` 6, `StackCheck` 7, the pure FP helpers from 8 in
    /// [`FpOp::ALL`] order.
    #[must_use]
    pub fn id(self) -> HelperId {
        HelperId(match self {
            Self::ReadSpecial => 0,
            Self::WriteSpecial => 1,
            Self::ChangeProcessorState => 2,
            Self::SendEvent => 3,
            Self::ArmStateBranch => 4,
            Self::Trap => 5,
            Self::FpCheck => Self::FP_CHECK,
            Self::StackCheck => Self::STACK_CHECK,
            Self::Fp(op) => (Self::FP_FIRST..)
                .zip(FpOp::ALL)
                .find(|(_, o)| *o == op)
                .map_or(u16::MAX, |(i, _)| i),
        })
    }

    /// The helper with `id`.
    #[must_use]
    pub fn from_id(id: HelperId) -> Option<Self> {
        match id.0 {
            0 => Some(Self::ReadSpecial),
            1 => Some(Self::WriteSpecial),
            2 => Some(Self::ChangeProcessorState),
            3 => Some(Self::SendEvent),
            4 => Some(Self::ArmStateBranch),
            5 => Some(Self::Trap),
            Self::FP_CHECK => Some(Self::FpCheck),
            Self::STACK_CHECK => Some(Self::StackCheck),
            // Wrapping, so the mapping stays total if an id below `FP_FIRST` is ever left without an arm: it
            // wraps past the end of `FpOp::ALL` and finds nothing (no panic, no unreachable branch).
            n => FpOp::ALL
                .get(usize::from(n.wrapping_sub(Self::FP_FIRST)))
                .map(|op| Self::Fp(*op)),
        }
    }

    /// Whether a call of the helper with `id` and arguments `args` may make work due in the core (an exception,
    /// a wakeup, a debug event) or for the machine, so the block ends after it (core-machine.md "The core boundary",
    /// "Block end"). Per id ([`WORK_DUE`]): no for `MRS` (it only reads) and `Trap` (its trap ends the run by itself);
    /// for `CPS` only `CPSIE` (unmasking can make a pending exception preempt), not `CPSID` (masking never makes
    /// anything due; `args[0]` bit 0, the disable bit, is the instruction's immediate); yes for `MSR` (to `PRIMASK`,
    /// `BASEPRI`, `FAULTMASK` it can unmask with a register value unknown at translation), `SEV` (an event to the
    /// system) and the branch to Arm state (`EPSR.T` changes the translation configuration); no for `FpCheck` (a fault
    /// it pends without preempting becomes due only by a change that ends the block itself, fp-and-stack-limit.md
    /// "First FP instruction of a block"), `StackCheck` (its trap ends the run by itself, like `Trap`) and the pure FP
    /// helpers. Unknown ids may.
    #[must_use]
    pub(crate) fn may_make_work_due(id: HelperId, args: &[u64]) -> bool {
        match WORK_DUE.get(id.0 as usize) {
            Some(WorkDue::Never) => false,
            Some(WorkDue::UnlessDisabling) => args.first().is_none_or(|bits| bits & 1 == 0),
            Some(WorkDue::Always) | None => true,
        }
    }

    /// Whether the helper may write [`StateReg`] fields (all others leave them unchanged).
    pub(crate) const fn writes_state(self) -> bool {
        matches!(self, Self::WriteSpecial | Self::FpCheck)
    }
}

/// Whether a helper call may make work due ([`Helper::may_make_work_due`]).
#[derive(Clone, Copy)]
enum WorkDue {
    Never,
    /// Unless the call disables (`CPSID`: bit 0 of its first argument).
    UnlessDisabling,
    Always,
}

/// [`WorkDue`] per helper id: `MRS`, `MSR`, `CPS`, `SEV`, the branch to Arm state, `Trap`, `FpCheck`,
/// `StackCheck`, then every pure FP helper.
const WORK_DUE: [WorkDue; Helper::COUNT] = {
    let mut table = [WorkDue::Never; Helper::COUNT];
    table[1] = WorkDue::Always;
    table[2] = WorkDue::UnlessDisabling;
    table[3] = WorkDue::Always;
    table[4] = WorkDue::Always;
    table
};

/// Wait instructions reported with `Terminator::Wait` (at the PC of the instruction).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wait {
    /// `WFI`; execution resumes after the instruction (`width` bytes on).
    Interrupt(Width),
    /// `WFE`; execution resumes after the instruction (`width` bytes on).
    Event(Width),
}

impl Wait {
    /// The wait's id: bit 0 = event, bit 1 = 32-bit instruction.
    #[must_use]
    pub fn id(self) -> WaitKind {
        let (event, width) = match self {
            Self::Interrupt(w) => (0, w),
            Self::Event(w) => (1, w),
        };
        WaitKind(event | u16::from(width == Width::Wide) << 1)
    }

    /// The wait with `id`, an id this front-end produced.
    ///
    /// # Panics
    /// If `id` is not a wait id of this front-end (translated blocks carry only ids it produced).
    #[must_use]
    pub fn of_own_id(id: WaitKind) -> Self {
        match Self::from_id(id) {
            Some(wait) => wait,
            // invariant-not-enforced: thumb-own-ids
            None => panic!("wait id {} was not produced by the Thumb front-end", id.0),
        }
    }

    /// The wait with `id`.
    #[must_use]
    pub const fn from_id(id: WaitKind) -> Option<Self> {
        let width = if id.0 & 2 == 0 {
            Width::Narrow
        } else {
            Width::Wide
        };
        match id.0 {
            0 | 2 => Some(Self::Interrupt(width)),
            1 | 3 => Some(Self::Event(width)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_static_state_register_list_matches_its_construction() {
        assert_eq!(StateReg::all(), StateReg::ALL);
    }

    #[test]
    fn the_stack_limit_is_the_last_state_register_and_a_word() {
        assert_eq!(StateReg::ALL[StateReg::COUNT - 1], StateReg::Splim);
        assert_eq!(
            (StateReg::Splim.id(), StateReg::Splim.ty()),
            (RegId(58), Ty::I32)
        );
    }

    #[test]
    fn from_id_is_total_over_all_u16_ids_and_exact_on_the_dense_range() {
        for raw in 0..=u16::MAX {
            let helper = Helper::from_id(HelperId(raw));
            if usize::from(raw) < Helper::COUNT {
                assert_eq!(helper.map(Helper::id), Some(HelperId(raw)), "id {raw}");
            } else {
                assert_eq!(helper, None, "id {raw}");
            }
        }
    }

    #[test]
    fn the_stack_check_has_id_7_between_the_fp_check_and_the_pure_fp_helpers() {
        assert_eq!(Helper::StackCheck.id(), HelperId(7));
        assert_eq!(Helper::from_id(HelperId(7)), Some(Helper::StackCheck));
        assert!(!Helper::StackCheck.writes_state());
        assert!(!Helper::may_make_work_due(HelperId(7), &[0x2000_0000]));
    }

    #[test]
    fn trap_kinds_are_distinct() {
        let mut kinds: Vec<&str> = UsageFault::ALL
            .into_iter()
            .map(|cause| Trap::Usage(cause).kind())
            .chain(
                [
                    Trap::Undefined,
                    Trap::Svc,
                    Trap::Bkpt(0xAB),
                    Trap::Abandoned,
                ]
                .map(Trap::kind),
            )
            .collect();
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(kinds.len(), 10);
    }
}
