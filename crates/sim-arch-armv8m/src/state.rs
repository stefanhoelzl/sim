//! The architectural state, a field per register, and the values of the fields that hold a kind.

use crate::fpu::{FpState, Fpu};
use crate::interrupts::Interrupts;
use crate::systick::SysTick;

/// The state's struct, its fields this crate's: public only behind the cargo feature `testing`, the seam of the tests
/// until the debug interface (specs/planned/exceptions/run-interface.md, "Public API"), which only `[dev-dependencies]`
/// enable. The seam also gives it `Debug` of every field and `Default`, the state of zeros; outside it, `Debug` shows
/// none of its fields, and the architecture's reset builds it.
macro_rules! opaque_outside_the_crate {
    (
        $(#[$attr:meta])*
        pub struct $name:ident { $($(#[$field_attr:meta])* $field:ident: $ty:ty,)* }
    ) => {
        #[cfg(feature = "testing")]
        $(#[$attr])*
        #[derive(Debug, Default)]
        pub struct $name { $($(#[$field_attr])* pub $field: $ty,)* }

        #[cfg(not(feature = "testing"))]
        $(#[$attr])*
        pub struct $name { $($(#[$field_attr])* pub(crate) $field: $ty,)* }
    };
}

opaque_outside_the_crate! {
/// The architectural state of an Armv8-M PE without the Security Extension [DDI0553 rB.z §B3.3 p.71].
///
/// One word per register, which the translated code reads and writes in place. A flag holds 0 or 1. The architecture's
/// value holds it; no other crate reads or writes its fields.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Armv8mState {
    /// R0 to R12.
    r: [u32; 13],
    /// The active stack pointer, R13: the main stack in Handler mode or with CONTROL.SPSEL 0, else the process
    /// stack [DDI0553 rB.z §B3.8 p.78].
    sp: u32,
    /// The inactive stack pointer.
    other_sp: u32,
    /// The link register, R14.
    lr: u32,
    /// APSR.N, 0 or 1.
    n: u32,
    /// APSR.Z, 0 or 1.
    z: u32,
    /// APSR.C, 0 or 1.
    c: u32,
    /// APSR.V, 0 or 1.
    v: u32,
    /// APSR.Q, sticky, 0 or 1.
    q: u32,
    /// APSR.GE, bits 3:0.
    ge: u32,
    /// ITSTATE, bits 7:0: IT\[7:5\] the base condition, IT\[4:0\] the block's length and the conditions' low bits
    /// [DDI0553 rB.z §C1.3.5 p.463].
    itstate: u32,
    /// EPSR.T: 0 makes every instruction raise INVSTATE [DDI0553 rB.z §B3.5.2 p.75].
    t: u32,
    /// IPSR: the number of the active exception, 0 in Thread mode.
    ipsr: u32,
    /// PRIMASK.PM.
    primask: u32,
    /// BASEPRI, bits 7:0, its implemented bits only.
    basepri: u32,
    /// FAULTMASK.FM.
    faultmask: u32,
    /// CONTROL: nPRIV (bit 0), SPSEL (bit 1), and FPCA (bit 2), which only a core with an FPU sets.
    control: u32,
    /// MSPLIM and PSPLIM, and the larger of them.
    limits: StackLimits,
    /// The local exclusive monitor: 0 open, 1 exclusive. The M33's granule is the whole memory, so the monitor
    /// tags no address [100230 r1p0-08 §C.9 p.125].
    exclusive: u32,
    /// The event register of WFE and SEV [DDI0553 rB.z §B2.1.1 p.63].
    event: u32,
    /// An [`ExecutionState`].
    execution_state: u32,
    /// The exception being taken, 0 for none: the [`Exception`] an instruction or a fault raised, until the exception
    /// block decides what its entry takes; or the number of the exception decided, with [`TAKING`] or
    /// [`TAKING_NO_FRAME`], by that block, by a return for its tail chain, or where the engine asks what the core does;
    /// or [`SAVING`], while the lazy save of the FP context runs.
    exception: u32,
    /// The [`Exception`] of a fault of the exception being taken or returned from, 0 for none: of a store of its frame,
    /// STKOF of its frame, NOCP of its FP words, or of its vector's load, which the exception block takes as a derived
    /// exception [DDI0553 rB.z §E2.1.103 p.1962-1963]; of a load of a frame, which the return block takes [§E2.1.196
    /// p.2012]; or of the lazy save, which the save block takes [§E2.1.401 p.2079-2080].
    derived: u32,
    /// `DHCSR.C_DEBUGEN`, 1 if halting debug is enabled: BKPT halts only then [DDI0553 rB.z §B13.4.4 p.334]. The
    /// debugger's, which `Armv8m::reset` takes; a warm reset doesn't change it [DDI0553 rB.z §D1.2.39 p.1537].
    halting_debug: u32,
    /// The pc: between runs, the next instruction, or the faulting one. Not R15, whose read gives the
    /// instruction's address plus 4 [DDI0553 rB.z §B3.3 p.72].
    pc: u32,
    /// The return address of the exception being taken, which its frame holds: the raising instruction's, or the next
    /// one's for SVC and for an asynchronous exception [DDI0553 rB.z §B3.18 p.105].
    ret: u32,
    /// The active exceptions: bit `n`, 2 to 15, for the system exception with number `n`, `HardFault`, `MemManage`,
    /// `BusFault`, `UsageFault`, `SVCall`, `PendSV`, and `SysTick` [DDI0553 rB.z §B3.13 p.93]; in the high half, how
    /// many interrupts are active, whose bits are in `interrupts`. 0 where no exception is active.
    active: u32,
    /// The pending exceptions, as `active`; in the high half, how many interrupts are pending and enabled. 0 where no
    /// exception can be due: a disabled interrupt that pends never is [DDI0553 rB.z §B12.2 p.294, IBLWR].
    pending: u32,
    /// CFSR: MMFSR \[7:0\], BFSR \[15:8\], UFSR \[31:16\] [DDI0553 rB.z §D1.2.11 p.1477].
    cfsr: u32,
    /// HFSR: DEBUGEVT (bit 31) and FORCED (bit 30) [DDI0553 rB.z §D1.2.123 p.1671].
    hfsr: u32,
    /// BFAR: the address of a precise data bus fault, valid where BFSR.BFARVALID is set [DDI0553 rB.z §D1.2.6 p.1466];
    /// of the first one while the bit stays set, which is IMPLEMENTATION DEFINED [§B3.12 p.88, RTSCP] and the M33's choice
    /// (specs/hardware/cortex-m33/ref/system-registers.md, "SCB", MMFAR/BFAR).
    bfar: u32,
    /// SHPR1 to SHPR3: the priority of exception `n`, 4 to 15, in byte `n - 4`, reset 0 [DDI0553 rB.z §D1.2.234
    /// p.1844].
    shpr: [u32; 3],
    /// The implemented bits of a priority, in each byte: those that a store to SHPR1 to SHPR3 or to
    /// `NVIC_IPRn` keeps [DDI0553 rB.z §D1.2.234 p.1844, §D1.2.185 p.1769]. The core's configuration, which
    /// `Armv8m::reset` writes; 0 before it.
    priority_mask: u32,
    /// SHCSR's enables, reset 0: MEMFAULTENA (bit 16), BUSFAULTENA (17), and USGFAULTENA (18) [DDI0553 rB.z §D1.2.233
    /// p.1836].
    shcsr: u32,
    /// VTOR: TBLOFF, bits 31:7, its reset value the core's [DDI0553 rB.z §D1.2.272 p.1902].
    vtor: u32,
    /// The interrupts' bits, their priorities, and their count.
    interrupts: Interrupts,
    /// `SysTick`.
    systick: SysTick,
    /// Whether the PE that sleeps sleeps by WFE, 1, or by WFI, 0; of a PE that doesn't sleep, its last sleep's.
    wfe: u32,
    /// The FPU and its registers. The last field, so that a core without an FPU has every other where it was.
    fp: FpState,
}
}

impl Armv8mState {
    /// The state of zeros, from which the architecture's reset builds its own.
    pub(crate) const ZERO: Self = Self {
        r: [0; 13],
        sp: 0,
        other_sp: 0,
        lr: 0,
        n: 0,
        z: 0,
        c: 0,
        v: 0,
        q: 0,
        ge: 0,
        itstate: 0,
        t: 0,
        ipsr: 0,
        primask: 0,
        basepri: 0,
        faultmask: 0,
        control: 0,
        limits: StackLimits::ZERO,
        exclusive: 0,
        event: 0,
        execution_state: 0,
        exception: 0,
        derived: 0,
        halting_debug: 0,
        pc: 0,
        ret: 0,
        active: 0,
        pending: 0,
        cfsr: 0,
        hfsr: 0,
        bfar: 0,
        shpr: [0; 3],
        priority_mask: 0,
        shcsr: 0,
        vtor: 0,
        interrupts: Interrupts::new(0),
        systick: SysTick::OFF,
        wfe: 0,
        fp: FpState::new(Fpu::NONE),
    };
}

seam_or_crate! {
/// The stack limits, MSPLIM and PSPLIM, bits 2:0 zero [DDI0553 rB.z §D1.2.177 p.1757], which `ViolatesSPLim` compares
/// [§E2.1.432 p.2093], and the larger of them, which a write of SP compares first: at or above it, no limit is
/// violated, and only below it the code looks the active stack's limit up (`LookUpSPLim` [§E2.1.278 p.2036]).
///
/// Its fields are private: in Rust only its setters write a limit, each with the larger; in the generated code only
/// `Emitter::write_limit`, the code of MSR, which `field!` leaves the only one that names them (the invariant
/// `limit-larger`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "testing", derive(Default))]
struct StackLimits {
    msplim: u32,
    psplim: u32,
    larger: u32,
}
}

impl StackLimits {
    /// Both limits 0, their reset value [DDI0553 rB.z §E2.1.402 p.2081 lines 40-42].
    pub(crate) const ZERO: Self = Self {
        msplim: 0,
        psplim: 0,
        larger: 0,
    };

    /// The offsets in [`Armv8mState`] of MSPLIM, PSPLIM, and the larger: the generated code's, which only
    /// `translate::limit` reads (the invariant `limit-larger`).
    pub(crate) const MSPLIM_AT: usize = core::mem::offset_of!(Armv8mState, limits.msplim);
    pub(crate) const PSPLIM_AT: usize = core::mem::offset_of!(Armv8mState, limits.psplim);
    pub(crate) const LARGER_AT: usize = core::mem::offset_of!(Armv8mState, limits.larger);

    /// The limit of the process stack if `process`, else of the main one (`LookUpSPLim` [DDI0553 rB.z §E2.1.278
    /// p.2036]).
    pub(crate) const fn of(&self, process: bool) -> u32 {
        if process { self.psplim } else { self.msplim }
    }

    #[cfg(test)]
    /// MSPLIM's word, for the crate's unit tests, which set and compare the state word by word (`runs::Field`).
    pub(crate) const fn msplim_mut(&mut self) -> &mut u32 {
        &mut self.msplim
    }

    #[cfg(test)]
    /// PSPLIM's word, as [`StackLimits::msplim_mut`].
    pub(crate) const fn psplim_mut(&mut self) -> &mut u32 {
        &mut self.psplim
    }

    #[cfg(test)]
    /// The larger limit's word, as [`StackLimits::msplim_mut`].
    pub(crate) const fn larger_mut(&mut self) -> &mut u32 {
        &mut self.larger
    }

    #[cfg(feature = "testing")]
    /// MSPLIM.
    #[must_use]
    pub const fn msplim(self) -> u32 {
        self.msplim
    }

    #[cfg(feature = "testing")]
    /// PSPLIM.
    #[must_use]
    pub const fn psplim(self) -> u32 {
        self.psplim
    }

    #[cfg(feature = "testing")]
    /// The larger of MSPLIM and PSPLIM.
    #[must_use]
    pub const fn larger(self) -> u32 {
        self.larger
    }

    #[cfg(feature = "testing")]
    /// Sets MSPLIM to `limit` with bits 2:0 clear, and the larger.
    pub fn set_msplim(&mut self, limit: u32) {
        self.msplim = limit & !7;
        self.larger = self.msplim.max(self.psplim);
    }

    #[cfg(feature = "testing")]
    /// Sets PSPLIM to `limit` with bits 2:0 clear, and the larger.
    pub fn set_psplim(&mut self, limit: u32) {
        self.psplim = limit & !7;
        self.larger = self.msplim.max(self.psplim);
    }
}

/// Opaque: no field, which no crate outside the architecture's reads.
#[cfg(not(feature = "testing"))]
impl core::fmt::Debug for Armv8mState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Armv8mState").finish_non_exhaustive()
    }
}

/// A state word that names no value of its field's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:#x} is no value of the field")]
pub struct InvalidStateValue(pub u32);

/// What the PE does, the value of the state's field `execution_state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExecutionState {
    /// Executing instructions.
    Running,
    /// In a low-power state after WFI, or WFE with the event register clear [DDI0553 rB.z §B2.1 p.63].
    Sleeping,
    /// Halted in Debug state, by BKPT with halting debug enabled.
    Halted,
    /// Locked up: a vector read at reset faulted [DDI0553 rB.z §E2.1.402 p.2081 lines 51-53], a `HardFault` must escalate
    /// [DDI0553 rB.z §E2.1.78 p.1950 lines 43-44], a fault of an entry's vector can't beat the exception being entered
    /// [§E2.1.103 p.1962 lines 17-31], or a return's fault can't pend [§E2.1.196 p.2011-2012 lines 23-60].
    Lockup,
}

impl From<ExecutionState> for u32 {
    fn from(state: ExecutionState) -> Self {
        state as Self
    }
}

impl TryFrom<u32> for ExecutionState {
    type Error = InvalidStateValue;

    fn try_from(word: u32) -> Result<Self, InvalidStateValue> {
        [Self::Running, Self::Sleeping, Self::Halted, Self::Lockup]
            .into_iter()
            .find(|&state| u32::from(state) == word)
            .ok_or(InvalidStateValue(word))
    }
}

/// Why a core stops: `sim::Translate::Stop` of [`Armv8m`](crate::Armv8m).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stop {
    /// Halted in Debug state, by BKPT with halting debug enabled.
    Halted,
    /// Locked up: a vector read at reset faulted [DDI0553 rB.z §E2.1.402 p.2081 lines 51-53], a `HardFault` must escalate
    /// [DDI0553 rB.z §E2.1.78 p.1950 lines 43-44], a fault of an entry's vector can't beat the exception being entered
    /// [§E2.1.103 p.1962 lines 17-31], or a return's fault can't pend [§E2.1.196 p.2011-2012 lines 23-60].
    Lockup,
}

seam_or_crate! {
/// The exception an instruction or a fault raises, the value of the state's field `exception`, which the exception
/// block reads.
///
/// Its kind, with the exception it asks for [DDI0553 rB.z §B3.9 p.80] and the syndrome bit that records it, before any
/// escalation, which `CreateException` decides [DDI0553 rB.z §E2.1.78 p.1949].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Exception {
    /// None.
    None,
    /// `SVCall`, by SVC.
    Svc,
    /// `UsageFault`, `UFSR.UNDEFINSTR`: an undefined instruction.
    UndefInstr,
    /// `UsageFault`, `UFSR.NOCP`: an instruction of a coprocessor that is absent or disabled.
    NoCp,
    /// `UsageFault`, `UFSR.INVSTATE`: an instruction run with EPSR.T 0.
    InvState,
    /// `UsageFault`, `UFSR.UNALIGNED`: an unaligned access where alignment is required.
    Unaligned,
    /// `UsageFault`, `UFSR.DIVBYZERO`: a division by 0 with `CCR.DIV_0_TRP` set.
    DivByZero,
    /// `BusFault`, `BFSR.IBUSERR`: a bus error on an instruction fetch.
    InstructionBusError,
    /// `BusFault`, `BFSR.PRECISERR`: a precise bus error on a data access.
    PreciseBusError,
    /// `MemManage`, `MMFSR.IACCVIOL`: an instruction access violation.
    InstructionAccessViolation,
    /// `DebugMonitor`, by a BKPT that can't halt: it can't pend without `DEMCR.MON_EN`, so it escalates to `HardFault`,
    /// `HFSR.DEBUGEVT` [DDI0553 rB.z §B13.4.1 p.322 RDVCR] [DDI0553 rB.z §E2.1.195 p.2011 lines 11-12].
    DebugEvent,
    /// `UsageFault`, `UFSR.INVPC`: an exception return from an exception that isn't active, or whose frame's IPSR
    /// doesn't match the mode it returns to [DDI0553 rB.z §E2.1.420 p.2089 lines 43-48] [DDI0553 rB.z §E2.1.330 p.2057
    /// lines 64-71]; taken without a frame of its own, the returning one's still on the stack.
    InvPc,
    /// `UsageFault`, `UFSR.STKOF`: a write of SP below its stack's limit, by an instruction or by an entry's frame
    /// [DDI0553 rB.z §E2.1.12 p.1931 lines 23-39].
    StackOverflow,
    /// `BusFault`, `BFSR.STKERR`: a bus error on a store of an entry's frame [DDI0553 rB.z §E2.1.294 p.2041 lines
    /// 122-124].
    StackingError,
    /// `BusFault`, `BFSR.UNSTKERR`: a bus error on a load of a return's frame [DDI0553 rB.z §E2.1.294 p.2040 lines 45-47].
    UnstackingError,
    /// `HardFault`, `HFSR.VECTTBL`: a bus error on the load of an entry's vector, terminal [DDI0553 rB.z §E2.1.294 p.2040
    /// lines 42-44] [DDI0553 rB.z §E2.1.426 p.2091].
    VectorTable,
    /// `BusFault`, `BFSR.LSPERR`: a bus error on a store of the FP context's lazy save [DDI0553 rB.z §D1.2.7 p.1468]
    /// [DDI0553 rB.z §E2.1.331 p.2059].
    LazyStackingError,
}
}

/// The state's word `exception` once the exception model has decided what the exception block takes: [`TAKING`] or
/// [`TAKING_NO_FRAME`], with the exception's number, 9 bits [DDI0553 rB.z §B3.9 p.81], in the low half.
/// `TAKING_NO_FRAME` takes it without `PushStack`: a tail chain, whose frame is on the stack [DDI0553 rB.z §E2.1.400
/// p.2079], or a derived exception's, whose entry has stacked [DDI0553 rB.z §E2.1.103 p.1962 lines 61-64]. A cause, an
/// [`Exception`], is below both.
pub(crate) const TAKING: u32 = 1 << 16;
pub(crate) const TAKING_NO_FRAME: u32 = 1 << 17;
/// The state's word `exception` while the lazy save of the FP context runs (`PreserveFPState` [DDI0553 rB.z §E2.1.331
/// p.2058-2060]), the FP instruction that needs it at `ret`: the key of the save block. A fault of it is in `derived`.
pub(crate) const SAVING: u32 = 1 << 18;

seam_or_crate! {
/// A fault status register.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StatusRegister {
    /// UFSR [DDI0553 rB.z §D1.2.270 p.1897].
    Ufsr,
    /// BFSR [DDI0553 rB.z §D1.2.7 p.1467].
    Bfsr,
    /// MMFSR [DDI0553 rB.z §D1.2.167 p.1740].
    Mmfsr,
    /// HFSR [DDI0553 rB.z §D1.2.123 p.1671].
    Hfsr,
}
}

seam_or_crate! {
/// The bit of a fault status register that records an exception.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Syndrome {
    /// The register.
    pub register: StatusRegister,
    /// The bit of the register.
    pub bit: u8,
}
}

/// The exception numbers [DDI0553 rB.z §B3.9 p.80].
pub(crate) const HARD_FAULT: u32 = 3;
pub(crate) const MEM_MANAGE: u32 = 4;
pub(crate) const BUS_FAULT: u32 = 5;
pub(crate) const USAGE_FAULT: u32 = 6;
pub(crate) const SV_CALL: u32 = 11;
pub(crate) const DEBUG_MONITOR: u32 = 12;
pub(crate) const PEND_SV: u32 = 14;
pub(crate) const SYS_TICK: u32 = 15;

impl Exception {
    const ALL: [Self; 17] = [
        Self::None,
        Self::Svc,
        Self::UndefInstr,
        Self::NoCp,
        Self::InvState,
        Self::Unaligned,
        Self::DivByZero,
        Self::InstructionBusError,
        Self::PreciseBusError,
        Self::InstructionAccessViolation,
        Self::DebugEvent,
        Self::InvPc,
        Self::StackOverflow,
        Self::StackingError,
        Self::UnstackingError,
        Self::VectorTable,
        Self::LazyStackingError,
    ];

    seam_or_crate! {
    /// The number of the exception it asks for, `None` for none.
    #[must_use]
    const fn number(self) -> Option<u32> {
        Some(match self {
            Self::None => return None,
            Self::Svc => SV_CALL,
            Self::UndefInstr
            | Self::NoCp
            | Self::InvState
            | Self::Unaligned
            | Self::DivByZero
            | Self::InvPc
            | Self::StackOverflow => USAGE_FAULT,
            Self::InstructionBusError
            | Self::PreciseBusError
            | Self::StackingError
            | Self::UnstackingError
            | Self::LazyStackingError => BUS_FAULT,
            Self::InstructionAccessViolation => MEM_MANAGE,
            Self::DebugEvent => DEBUG_MONITOR,
            Self::VectorTable => HARD_FAULT,
        })
    }
    }

    seam_or_crate! {
    /// The syndrome bit, `None` for none and `SVCall`, which has none: UFSR [DDI0553 rB.z §D1.2.270 p.1897-1899],
    /// BFSR [DDI0553 rB.z §D1.2.7 p.1469], MMFSR [DDI0553 rB.z §D1.2.167 p.1741], HFSR [DDI0553 rB.z §D1.2.123
    /// p.1671].
    #[must_use]
    const fn syndrome(self) -> Option<Syndrome> {
        let (register, bit) = match self {
            Self::None | Self::Svc => return None,
            Self::UndefInstr => (StatusRegister::Ufsr, 0),
            Self::InvState => (StatusRegister::Ufsr, 1),
            Self::InvPc => (StatusRegister::Ufsr, 2),
            Self::NoCp => (StatusRegister::Ufsr, 3),
            Self::StackOverflow => (StatusRegister::Ufsr, 4),
            Self::Unaligned => (StatusRegister::Ufsr, 8),
            Self::DivByZero => (StatusRegister::Ufsr, 9),
            Self::InstructionBusError => (StatusRegister::Bfsr, 0),
            Self::PreciseBusError => (StatusRegister::Bfsr, 1),
            Self::UnstackingError => (StatusRegister::Bfsr, 3),
            Self::StackingError => (StatusRegister::Bfsr, 4),
            Self::LazyStackingError => (StatusRegister::Bfsr, 5),
            Self::InstructionAccessViolation => (StatusRegister::Mmfsr, 0),
            Self::VectorTable => (StatusRegister::Hfsr, 1),
            Self::DebugEvent => (StatusRegister::Hfsr, 31),
        };
        Some(Syndrome { register, bit })
    }
    }
}

impl From<Exception> for u32 {
    fn from(exception: Exception) -> Self {
        exception as Self
    }
}

impl TryFrom<u32> for Exception {
    type Error = InvalidStateValue;

    fn try_from(word: u32) -> Result<Self, InvalidStateValue> {
        Self::ALL
            .into_iter()
            .find(|&exception| u32::from(exception) == word)
            .ok_or(InvalidStateValue(word))
    }
}
