//! The architectural state, a field per register, and the values of the fields that hold a kind.

/// The state's struct, its fields this crate's: public only behind the cargo feature `testing`, the seam of the tests
/// until the debug interface (specs/planned/exceptions/run-interface.md, "Public API"), which only `[dev-dependencies]`
/// enable. The seam also gives it `Debug` of every field and `Default`, the state of zeros; outside it, `Debug` shows
/// none of its fields, and the ISA's reset builds it.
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
/// The architectural state of an Armv8-M PE without the Security Extension and the FPU [DDI0553 rB.z §B3.3 p.71].
///
/// One word per register, which the translated code reads and writes in place. A flag holds 0 or 1. The ISA value
/// holds it; no other crate reads or writes its fields.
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
    /// CONTROL: nPRIV (bit 0) and SPSEL (bit 1).
    control: u32,
    /// MSPLIM, bits 2:0 zero. Stored, not checked.
    msplim: u32,
    /// PSPLIM, bits 2:0 zero. Stored, not checked.
    psplim: u32,
    /// The local exclusive monitor: 0 open, 1 exclusive. The M33's granule is the whole memory, so the monitor
    /// tags no address [100230 r1p0-08 §C.9 p.125].
    exclusive: u32,
    /// The event register of WFE and SEV [DDI0553 rB.z §B2.1.1 p.63].
    event: u32,
    /// An [`ExecutionState`].
    execution_state: u32,
    /// The [`Exception`] the last instruction raised, 0 for none.
    exception: u32,
    /// `DHCSR.C_DEBUGEN`, 1 if halting debug is enabled: BKPT halts only then [DDI0553 rB.z §B13.4.4 p.334]. The
    /// debugger's, which `Armv8m::reset` takes; a warm reset doesn't change it [DDI0553 rB.z §D1.2.39 p.1537].
    halting_debug: u32,
    /// The pc: between runs, the next instruction, or the faulting one. Not R15, whose read gives the
    /// instruction's address plus 4 [DDI0553 rB.z §B3.3 p.72].
    pc: u32,
    /// The return address of the exception being taken, which its frame holds: the raising instruction's, or the next
    /// one's for SVC [DDI0553 rB.z §B3.18 p.105].
    ret: u32,
    /// The active exceptions, bit `n` for exception number `n`: `HardFault`, `MemManage`, `BusFault`, `UsageFault`, and
    /// `SVCall` [DDI0553 rB.z §B3.13 p.93].
    active: u32,
    /// The pending exceptions, bit `n` for exception number `n`, as `active`.
    pending: u32,
    /// CFSR: MMFSR \[7:0\], BFSR \[15:8\], UFSR \[31:16\] [DDI0553 rB.z §D1.2.11 p.1477].
    cfsr: u32,
    /// HFSR: DEBUGEVT (bit 31) and FORCED (bit 30) [DDI0553 rB.z §D1.2.123 p.1671].
    hfsr: u32,
    /// BFAR: the address of a precise data bus fault, valid where BFSR.BFARVALID is set [DDI0553 rB.z §D1.2.6 p.1466].
    bfar: u32,
    /// SHPR1 to SHPR3: the priority of exception `n`, 4 to 15, in byte `n - 4`, reset 0 [DDI0553 rB.z §D1.2.234
    /// p.1844].
    shpr: [u32; 3],
    /// SHCSR's enables, reset 0: MEMFAULTENA (bit 16), BUSFAULTENA (17), and USGFAULTENA (18) [DDI0553 rB.z §D1.2.233
    /// p.1836].
    shcsr: u32,
    /// VTOR: TBLOFF, bits 31:7, its reset value the core's [DDI0553 rB.z §D1.2.272 p.1902].
    vtor: u32,
}
}

impl Armv8mState {
    /// The state of zeros, from which the ISA's reset builds its own.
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
        msplim: 0,
        psplim: 0,
        exclusive: 0,
        event: 0,
        execution_state: 0,
        exception: 0,
        halting_debug: 0,
        pc: 0,
        ret: 0,
        active: 0,
        pending: 0,
        cfsr: 0,
        hfsr: 0,
        bfar: 0,
        shpr: [0; 3],
        shcsr: 0,
        vtor: 0,
    };
}

/// Opaque: no field, which no crate outside the ISA's reads.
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
    /// Locked up: a vector read at reset faulted [DDI0553 rB.z §E2.1.402 p.2081 lines 51-53], or a `HardFault` that must
    /// escalate [DDI0553 rB.z §E2.1.78 p.1950 lines 43-44].
    Lockup,
    /// Stopped by a fault of the frame's stores or loads or of the vector's load, which a derived exception takes later
    /// (specs/planned/exceptions/synchronous-exceptions.md, "Out").
    Derived,
}

impl From<ExecutionState> for u32 {
    fn from(state: ExecutionState) -> Self {
        state as Self
    }
}

impl TryFrom<u32> for ExecutionState {
    type Error = InvalidStateValue;

    fn try_from(word: u32) -> Result<Self, InvalidStateValue> {
        [
            Self::Running,
            Self::Sleeping,
            Self::Halted,
            Self::Lockup,
            Self::Derived,
        ]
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
    /// Locked up: a vector read at reset faulted, or a `HardFault` that must escalate.
    Lockup,
    /// A fault of the frame's stores or loads or of the vector's load, until derived exceptions.
    Derived,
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
}
}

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

impl Exception {
    const ALL: [Self; 12] = [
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
            | Self::InvPc => USAGE_FAULT,
            Self::InstructionBusError | Self::PreciseBusError => BUS_FAULT,
            Self::InstructionAccessViolation => MEM_MANAGE,
            Self::DebugEvent => DEBUG_MONITOR,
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
            Self::Unaligned => (StatusRegister::Ufsr, 8),
            Self::DivByZero => (StatusRegister::Ufsr, 9),
            Self::InstructionBusError => (StatusRegister::Bfsr, 0),
            Self::PreciseBusError => (StatusRegister::Bfsr, 1),
            Self::InstructionAccessViolation => (StatusRegister::Mmfsr, 0),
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
