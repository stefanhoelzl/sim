//! `TakeReset` [DDI0553 rB.z §E2.1.402 p.2080-2081], and the exception a fault of the address space raises.

use sim::CoreState;
use sim::memory::{AccessKind, Code, Fault, FaultKind, Width};

use crate::Armv8m;
use crate::slots::{Armv8mSlot as S, Exception, ExecutionState};

/// The exception number of Reset, the vector table's entry of the reset vector [DDI0553 rB.z §B3.9 p.80].
const RESET: u32 = 1;
/// VTOR.TBLOFF, bits 31:7: `Vector[]` uses only these [DDI0553 rB.z §E2.1.426 p.2091 line 7].
const TBLOFF: u32 = !0x7F;
/// The pc of a locked-up PE [DDI0553 rB.z §B3.33 p.146 RMBTM].
const LOCKUP_PC: u32 = 0xEFFF_FFFE;

impl Armv8m {
    /// `TakeReset()` without the Security Extension: the state after a warm reset, the vector table at `vtor`,
    /// read from `code`.
    ///
    /// R0 to R12, PSP, and the APSR flags are UNKNOWN after reset [DDI0553 rB.z §E2.1.402 p.2081 lines 36-37, 62]
    /// [DDI0553 rB.z §D1.2.4 p.1463]: the simulator's choice is 0. LR is all ones and ITSTATE 0 (lines 13-15); the
    /// run state neither halted nor locked up (lines 23-24); the monitor open and the event register clear (lines
    /// 33-34); the stack limits 0 (lines 40-42); CONTROL, the masks, and IPSR 0, as `ResetRegs` leaves them; no
    /// exception raised. `SP_main` is vector word 0 with bits 1:0 clear [DDI0553 rB.z §E2.1.12 p.1931]; the pc is word
    /// 1 with bit 0 clear, and EPSR.T is its bit 0 (lines 49-64). Halting debug, `DHCSR.C_DEBUGEN`, stays: a warm reset
    /// leaves it [DDI0553 rB.z §D1.2.39 p.1537].
    ///
    /// A vector read that faults leaves the PE locked up, its pc 0xEFFFFFFE (lines 51-53) [DDI0553 rB.z §B3.33 p.146];
    /// `HardFault` becomes active, which no slot records until the exception model.
    pub fn reset(state: &mut CoreState<S>, code: &impl Code, vtor: u32) {
        for slot in S::ALL {
            if slot != S::HaltingDebug {
                state[slot] = 0;
            }
        }
        state[S::Lr] = u32::MAX;
        state[S::ExecutionState] = ExecutionState::Running.into();
        state[S::Exception] = Exception::None.into();
        let table = vtor & TBLOFF;
        let sp = code.fetch(table, Width::W32);
        let start = code.fetch(table.wrapping_add(4 * RESET), Width::W32);
        if let (Ok(sp), Ok(start)) = (sp, start) {
            state[S::Sp] = sp & !3;
            state[S::T] = start & 1;
            state.set_pc(start & !1);
        } else {
            state[S::ExecutionState] = ExecutionState::Lockup.into();
            state.set_pc(LOCKUP_PC);
        }
    }

    /// The exception a fault of the address space raises: UNALIGNED for an unaligned access
    /// [DDI0553 rB.z §D1.2.270 p.1898]; for a fetch from an execute-never address of the default memory map a
    /// `MemManage` fault, IACCVIOL, which the permission check raises before any bus access [DDI0553 rB.z §E2.1.102
    /// p.1961 lines 13-29] [§E2.1.48 p.1942 lines 8, 26] [§B8.1 p.265 RFQSD]; for an access outside every region a
    /// `BusFault`, IBUSERR on a fetch, PRECISERR on a data access [DDI0553 rB.z §D1.2.7 p.1469]. A write of a
    /// read-only region and a fetch from a read-write one are this milestone's limits of plain memory, no guest
    /// exception: `None`.
    #[must_use]
    pub const fn exception_for(fault: Fault) -> Option<Exception> {
        match (fault.kind, fault.access) {
            (_, AccessKind::Fetch) if execute_never(fault.addr) => {
                Some(Exception::InstructionAccessViolation)
            }
            (FaultKind::Unaligned, _) => Some(Exception::Unaligned),
            (FaultKind::Unmapped, AccessKind::Fetch) => Some(Exception::InstructionBusError),
            (FaultKind::Unmapped, AccessKind::Read | AccessKind::Write) => {
                Some(Exception::PreciseBusError)
            }
            (FaultKind::ReadOnly | FaultKind::NotExecutable, _) => None,
        }
    }
}

/// Whether `addr` is execute-never in the default memory map: `DefaultPermissions` sets XN for address bits 31:29
/// 0b010 (Peripheral), 0b101 and 0b110 (Device), and 0b111 (System) [DDI0553 rB.z §E2.1.102 p.1961 lines 13-29]
/// [§B8.1 p.265 RFQSD]. Without an MPU, the default map is the only one.
const fn execute_never(addr: u32) -> bool {
    matches!(addr >> 29, 0b010 | 0b101 | 0b110 | 0b111)
}
