//! The architectural state as the slots of a `CoreState`, and the values of the slots that hold a kind.

use sim::Slot;

/// The state words of an Armv8-M PE without the Security Extension and the FPU [DDI0553 rB.z §B3.3 p.71]. The pc
/// is beside the words (`CoreState::pc`). A flag slot holds 0 or 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Armv8mSlot {
    /// R0.
    R0,
    /// R1.
    R1,
    /// R2.
    R2,
    /// R3.
    R3,
    /// R4.
    R4,
    /// R5.
    R5,
    /// R6.
    R6,
    /// R7.
    R7,
    /// R8.
    R8,
    /// R9.
    R9,
    /// R10.
    R10,
    /// R11.
    R11,
    /// R12.
    R12,
    /// The active stack pointer, R13: the main stack in Handler mode or with CONTROL.SPSEL 0, else the process
    /// stack [DDI0553 rB.z §B3.8 p.78].
    Sp,
    /// The inactive stack pointer.
    OtherSp,
    /// The link register, R14.
    Lr,
    /// APSR.N.
    N,
    /// APSR.Z.
    Z,
    /// APSR.C.
    C,
    /// APSR.V.
    V,
    /// APSR.Q, sticky.
    Q,
    /// APSR.GE, bits 3:0.
    Ge,
    /// ITSTATE, bits 7:0: IT\[7:5\] the base condition, IT\[4:0\] the block's length and the conditions' low bits
    /// [DDI0553 rB.z §C1.3.5 p.463].
    ItState,
    /// EPSR.T: 0 makes every instruction raise INVSTATE [DDI0553 rB.z §B3.5.2 p.75].
    T,
    /// IPSR: the number of the active exception, 0 in Thread mode.
    Ipsr,
    /// PRIMASK.PM.
    Primask,
    /// BASEPRI, bits 7:0, its implemented bits only.
    Basepri,
    /// FAULTMASK.FM.
    Faultmask,
    /// CONTROL: nPRIV (bit 0) and SPSEL (bit 1).
    Control,
    /// MSPLIM, bits 2:0 zero. Stored, not checked.
    Msplim,
    /// PSPLIM, bits 2:0 zero. Stored, not checked.
    Psplim,
    /// The local exclusive monitor: 0 open, 1 exclusive. The M33's granule is the whole memory, so the monitor
    /// tags no address [100230 r1p0-08 §C.9 p.125].
    Exclusive,
    /// The event register of WFE and SEV [DDI0553 rB.z §B2.1.1 p.63].
    Event,
    /// An [`ExecutionState`].
    ExecutionState,
    /// The [`Exception`] the last instruction raised, 0 for none.
    Exception,
    /// `DHCSR.C_DEBUGEN`, 1 if halting debug is enabled: BKPT halts only then [DDI0553 rB.z §B13.4.4 p.334]. The core
    /// sets it after reset; a warm reset leaves it [DDI0553 rB.z §D1.2.39 p.1537].
    HaltingDebug,
}

impl Armv8mSlot {
    /// Every slot, in index order.
    pub(crate) const ALL: [Self; Self::COUNT] = [
        Self::R0,
        Self::R1,
        Self::R2,
        Self::R3,
        Self::R4,
        Self::R5,
        Self::R6,
        Self::R7,
        Self::R8,
        Self::R9,
        Self::R10,
        Self::R11,
        Self::R12,
        Self::Sp,
        Self::OtherSp,
        Self::Lr,
        Self::N,
        Self::Z,
        Self::C,
        Self::V,
        Self::Q,
        Self::Ge,
        Self::ItState,
        Self::T,
        Self::Ipsr,
        Self::Primask,
        Self::Basepri,
        Self::Faultmask,
        Self::Control,
        Self::Msplim,
        Self::Psplim,
        Self::Exclusive,
        Self::Event,
        Self::ExecutionState,
        Self::Exception,
        Self::HaltingDebug,
    ];
}

impl Slot for Armv8mSlot {
    const COUNT: usize = Self::HaltingDebug as usize + 1;

    fn index(self) -> usize {
        self as usize
    }
}

/// A slot word that names no value of the slot's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:#x} is no value of the slot")]
pub struct InvalidSlotValue(pub u32);

/// What the PE does, the value of [`Armv8mSlot::ExecutionState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExecutionState {
    /// Executing instructions.
    Running,
    /// In a low-power state after WFI, or WFE with the event register clear [DDI0553 rB.z §B2.1 p.63].
    Sleeping,
    /// Halted in Debug state, by BKPT with halting debug enabled.
    Halted,
    /// Locked up: a vector read at reset faulted [DDI0553 rB.z §E2.1.402 p.2081 lines 51-53].
    Lockup,
}

impl From<ExecutionState> for u32 {
    fn from(state: ExecutionState) -> Self {
        state as Self
    }
}

impl TryFrom<u32> for ExecutionState {
    type Error = InvalidSlotValue;

    fn try_from(word: u32) -> Result<Self, InvalidSlotValue> {
        [Self::Running, Self::Sleeping, Self::Halted, Self::Lockup]
            .into_iter()
            .find(|&state| u32::from(state) == word)
            .ok_or(InvalidSlotValue(word))
    }
}

/// The exception an instruction or a fault raises, the value of [`Armv8mSlot::Exception`].
///
/// Its kind, with the exception number [DDI0553 rB.z §B3.9 p.80] and the syndrome bit that records it. Kept as raised, before any
/// escalation, which is the exception model's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Exception {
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
    /// `HardFault`, `HFSR.DEBUGEVT`: a BKPT that can neither halt nor raise `DebugMonitor` escalates
    /// [DDI0553 rB.z §B13.4.1 p.322 RDVCR].
    DebugEvent,
}

/// A fault status register.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusRegister {
    /// UFSR [DDI0553 rB.z §D1.2.270 p.1897].
    Ufsr,
    /// BFSR [DDI0553 rB.z §D1.2.7 p.1467].
    Bfsr,
    /// MMFSR [DDI0553 rB.z §D1.2.167 p.1740].
    Mmfsr,
    /// HFSR [DDI0553 rB.z §D1.2.123 p.1671].
    Hfsr,
}

/// The bit of a fault status register that records an exception.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Syndrome {
    /// The register.
    pub register: StatusRegister,
    /// The bit of the register.
    pub bit: u8,
}

/// The exception numbers [DDI0553 rB.z §B3.9 p.80].
const HARD_FAULT: u32 = 3;
const MEM_MANAGE: u32 = 4;
const BUS_FAULT: u32 = 5;
const USAGE_FAULT: u32 = 6;
const SV_CALL: u32 = 11;

impl Exception {
    const ALL: [Self; 11] = [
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
    ];

    /// The exception number, `None` for none.
    #[must_use]
    pub const fn number(self) -> Option<u32> {
        Some(match self {
            Self::None => return None,
            Self::Svc => SV_CALL,
            Self::UndefInstr | Self::NoCp | Self::InvState | Self::Unaligned | Self::DivByZero => {
                USAGE_FAULT
            }
            Self::InstructionBusError | Self::PreciseBusError => BUS_FAULT,
            Self::InstructionAccessViolation => MEM_MANAGE,
            Self::DebugEvent => HARD_FAULT,
        })
    }

    /// The syndrome bit, `None` for none and `SVCall`, which has none: UFSR [DDI0553 rB.z §D1.2.270 p.1897-1899],
    /// BFSR [DDI0553 rB.z §D1.2.7 p.1469], MMFSR [DDI0553 rB.z §D1.2.167 p.1741], HFSR [DDI0553 rB.z §D1.2.123
    /// p.1671].
    #[must_use]
    pub const fn syndrome(self) -> Option<Syndrome> {
        let (register, bit) = match self {
            Self::None | Self::Svc => return None,
            Self::UndefInstr => (StatusRegister::Ufsr, 0),
            Self::InvState => (StatusRegister::Ufsr, 1),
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

impl From<Exception> for u32 {
    fn from(exception: Exception) -> Self {
        exception as Self
    }
}

impl TryFrom<u32> for Exception {
    type Error = InvalidSlotValue;

    fn try_from(word: u32) -> Result<Self, InvalidSlotValue> {
        Self::ALL
            .into_iter()
            .find(|&exception| u32::from(exception) == word)
            .ok_or(InvalidSlotValue(word))
    }
}
