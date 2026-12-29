//! `TakeReset` [DDI0553 rB.z §E2.1.402 p.2080-2081], leaving Debug state, and the exception a fault of the chip
//! raises.

use sim::memory::{Code, Width};
use sim::{AccessKind, Fault, FaultKind};

use crate::Armv8m;
use crate::fpu::FpState;
use crate::interrupts::Interrupts;
use crate::state::{Armv8mState, Exception, ExecutionState, HARD_FAULT};

/// The exception number of Reset, the vector table's entry of the reset vector [DDI0553 rB.z §B3.9 p.80].
const RESET: u32 = 1;
/// VTOR.TBLOFF, bits 31:7: `Vector[]` uses only these [DDI0553 rB.z §E2.1.426 p.2091 line 7].
pub(crate) const TBLOFF: u32 = !0x7F;
/// The pc of a locked-up PE [DDI0553 rB.z §B3.33 p.146 RMBTM].
pub(crate) const LOCKUP_PC: u32 = 0xEFFF_FFFE;

impl Armv8m {
    /// `TakeReset()` without the Security Extension on its own state: the state after a warm reset, the vector table
    /// at `vtor`, read from `code` by its fetch, which widens no range: on a bus, the bytes at an address; halting debug,
    /// `DHCSR.C_DEBUGEN`, as `halting_debug` gives it, the debugger's, which a warm reset doesn't change [DDI0553 rB.z
    /// §D1.2.39 p.1537].
    ///
    /// R0 to R12, PSP, and the APSR flags are UNKNOWN after reset [DDI0553 rB.z §E2.1.402 p.2081 lines 36-37, 62]
    /// [DDI0553 rB.z §D1.2.4 p.1463]: the simulator's choice is 0. LR is all ones and ITSTATE 0 (lines 13-15); the
    /// run state neither halted nor locked up (lines 23-24); the monitor open and the event register clear (lines
    /// 33-34); the stack limits 0 (lines 40-42); CONTROL, the masks, and IPSR 0, as `ResetRegs` leaves them; no
    /// exception raised, none active or pending, every line low, the fault status registers, the priorities, and the
    /// fault enables 0; the implemented bits of a priority, the count of interrupts, and the FPU the core's, the FPU's
    /// registers at their reset values, S0 to S31 and FPSCR, UNKNOWN too, 0; VTOR `vtor`'s TBLOFF. `SP_main` is vector
    /// word 0 with bits 1:0 clear [DDI0553 rB.z §E2.1.12 p.1931]; the pc is word 1 with bit 0 clear, and EPSR.T is its
    /// bit 0 (lines 49-64).
    ///
    /// A vector read that faults leaves the PE locked up, its pc 0xEFFFFFFE (lines 51-53) [DDI0553 rB.z §B3.33 p.146];
    /// `HardFault` becomes active [DDI0553 rB.z §B3.33 p.148].
    pub fn reset(&mut self, code: &dyn Code, vtor: u32, halting_debug: bool) {
        let state = &mut self.state;
        *state = Armv8mState {
            lr: u32::MAX,
            execution_state: ExecutionState::Running.into(),
            exception: Exception::None.into(),
            halting_debug: u32::from(halting_debug),
            vtor: vtor & TBLOFF,
            priority_mask: self.basepri_mask * 0x0101_0101,
            interrupts: Interrupts::new(self.interrupts),
            fp: FpState::new(state.fp.fpu()),
            ..Armv8mState::ZERO
        };
        let table = vtor & TBLOFF;
        let sp = code.fetch(table, Width::W32);
        let start = code.fetch(table.wrapping_add(4 * RESET), Width::W32);
        if let (Ok(sp), Ok(start)) = (sp, start) {
            state.sp = sp & !3;
            state.t = start & 1;
            state.pc = start & !1;
        } else {
            state.execution_state = ExecutionState::Lockup.into();
            state.pc = LOCKUP_PC;
            state.active = 1 << HARD_FAULT;
        }
    }

    /// Leaves Debug state, as a debugger that has set the return address and cleared `DHCSR.C_HALT` does
    /// [DDI0553 rB.z §B13.6 p.341 RBFGT, RGGMJ]: the core runs on from `return_address`, its bit 0 ignored, EPSR.T as
    /// it was (RXCCB).
    pub fn resume(&mut self, return_address: u32) {
        self.state.pc = return_address & !1;
        self.state.execution_state = ExecutionState::Running.into();
    }

    seam_or_crate! {
        /// The exception a fault of the chip raises: UNALIGNED for an unaligned access [DDI0553 rB.z §D1.2.270
        /// p.1898]; for a fetch from an execute-never address of the default memory map, which the translator's fetch
        /// refuses, a `MemManage` fault, IACCVIOL, which the permission check raises before any bus access [DDI0553
        /// rB.z §E2.1.102 p.1961 lines 13-29] [§E2.1.48 p.1942 lines 8, 26] [§B8.1 p.265 RFQSD]; for a bus fault, an
        /// access no target holds or one a target refuses, a `BusFault`, IBUSERR on a fetch, PRECISERR on a data access
        /// [DDI0553 rB.z §D1.2.7 p.1469]. A fetch where a target has no bytes to read ahead, or a read callback, is a
        /// bus fault: IBUSERR.
        ///
        /// The crate's, which `Translate::fault` writes into the state; public behind the `testing` seam, for the
        /// tests.
        #[must_use]
        const fn exception_for(fault: Fault) -> Exception {
            match (fault.kind, fault.access) {
                (FaultKind::ExecuteNever, _) => Exception::InstructionAccessViolation,
                (FaultKind::Unaligned, _) => Exception::Unaligned,
                (FaultKind::Bus, AccessKind::Fetch) => Exception::InstructionBusError,
                (FaultKind::Bus, AccessKind::Read | AccessKind::Write) => Exception::PreciseBusError,
            }
        }
    }
}
