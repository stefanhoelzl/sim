//! The exception model's rare decisions, which the exception and return blocks leave to Rust through
//! `Translate::rare` (specs/planned/exceptions/synchronous-exceptions.md, "The engine"): whether an exception escalates
//! to `HardFault` or locks the core up, transcribed from the pseudocode with its function names
//! (specs/architecture/testing.md, "Decisions"). Without the Security Extension, the NVIC, and the SCB's registers: no
//! exception is Secure, PRIGROUP is 0, and `DEMCR.MON_EN` is 0.
//!
//! ```text
//!  exception block ──► the cause in exception ──► take: CreateException, HandleException ──► pending, or Lockup
//!  return block ─────► EXC_RETURN in kind ──────► return_fault: INVPC ─────────────────────► pending, or Lockup
//! ```

use crate::Armv8mState;
use crate::reset::LOCKUP_PC;
use crate::state::{
    BUS_FAULT, DEBUG_MONITOR, Exception, ExecutionState, HARD_FAULT, MEM_MANAGE, StatusRegister,
    USAGE_FAULT,
};

/// The `kind` of [`rare`] the exception block passes: take the exception of the cause in the state.
pub(crate) const TAKE: u32 = 0;

/// The prefix of an `EXC_RETURN` value, bits 31:24 0xFF [DDI0553 rB.z §D1.2.96 p.1628], which `IsReturn` tests in Handler
/// mode [DDI0553 rB.z §E2.1.263 p.2033]: an address at or above it is the return block's, and a [`rare`] `kind` with it
/// the value of a return that faulted.
pub(crate) const EXC_RETURN_PREFIX: u32 = 0xFF00_0000;

/// `HighestPri()`, the priority of no exception [DDI0553 rB.z §E2.1.215 p.2016].
const HIGHEST_PRI: i32 = 256;

/// HFSR.DEBUGEVT and HFSR.FORCED [DDI0553 rB.z §D1.2.123 p.1671].
const DEBUGEVT: u32 = 1 << 31;
const FORCED: u32 = 1 << 30;

/// CFSR.BFARVALID: BFSR bit 7 [DDI0553 rB.z §D1.2.7 p.1467].
const BFARVALID: u32 = 1 << 15;

/// CONTROL.SPSEL and `EXC_RETURN.Mode` [DDI0553 rB.z §D1.2.96 p.1629].
const SPSEL: u32 = 1 << 1;
const MODE: u32 = 1 << 3;

/// The size of a basic frame [DDI0553 rB.z §E2.1.62 p.1947 line 11].
const FRAME: u32 = 0x20;

/// The rare path of the exception block (`kind` [`TAKE`]) and of the return block (`kind` an `EXC_RETURN` value).
pub(crate) fn rare(state: &mut Armv8mState, kind: u32) {
    if kind & EXC_RETURN_PREFIX == EXC_RETURN_PREFIX {
        return_fault(state, kind);
    } else {
        take(state);
    }
}

/// What `CreateException` decides [DDI0553 rB.z §E2.1.78 p.1949]: the exception taken, the one asked for, and whether
/// the core locks up. Synchronous, never Secure.
#[derive(Clone, Copy, Debug)]
struct ExcInfo {
    fault: u32,
    orig_fault: u32,
    lockup: bool,
}

/// The exception of the cause the state holds: its syndrome bit, which the raising instruction records, then
/// `CreateException` and `HandleException` [DDI0553 rB.z §E2.1.195 p.2011].
fn take(state: &mut Armv8mState) {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-words (only the ISA writes the field, with an Exception)"
    )]
    let cause = Exception::try_from(state.exception).expect("an Exception");
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: cause-raised (the exception block runs only while a cause is raised)"
    )]
    let number = cause.number().expect("a raised cause");
    record(state, cause);
    let info = create_exception(state, number);
    handle_exception(state, info);
}

/// Records the syndrome bit of `cause` in CFSR, and BFARVALID with PRECISERR; HFSR.DEBUGEVT is
/// `HandleException`'s.
fn record(state: &mut Armv8mState, cause: Exception) {
    let Some(syndrome) = cause.syndrome() else {
        return;
    };
    let shift = match syndrome.register {
        StatusRegister::Mmfsr => 0,
        StatusRegister::Bfsr => 8,
        StatusRegister::Ufsr => 16,
        StatusRegister::Hfsr => return,
    };
    state.cfsr |= 1 << (shift + u32::from(syndrome.bit));
    if cause == Exception::PreciseBusError {
        state.cfsr |= BFARVALID;
    }
}

/// `CreateException(exception)` of a synchronous exception without the Security Extension [DDI0553 rB.z §E2.1.78
/// p.1949-1950].
fn create_exception(state: &Armv8mState, exception: u32) -> ExcInfo {
    let mut escalate_to_hf = exception_details(state, exception);
    let mut info = ExcInfo {
        fault: exception,
        orig_fault: exception,
        lockup: false,
    };
    if escalate_to_hf && info.fault != HARD_FAULT {
        info.fault = HARD_FAULT;
        escalate_to_hf = exception_details(state, HARD_FAULT);
    }
    if escalate_to_hf && info.fault == HARD_FAULT {
        info.lockup = true;
    }
    info
}

/// `ExceptionDetails(exception, FALSE, TRUE)` [DDI0553 rB.z §E2.1.117 p.1969-1970]: whether a synchronous exception
/// escalates to `HardFault`: each one this core takes can escalate; `HardFault` and `SVCall` can always pend, the faults
/// where SHCSR enables them, and `DebugMonitor` never: `DEMCR.MON_EN` is 0.
fn exception_details(state: &Armv8mState, exception: u32) -> bool {
    let enabled = |bit: u32| state.shcsr & 1 << bit != 0;
    let can_pend = match exception {
        MEM_MANAGE => enabled(16),
        BUS_FAULT => enabled(17),
        USAGE_FAULT => enabled(18),
        DEBUG_MONITOR => false,
        _ => true,
    };
    exception_priority(state, exception) >= execution_priority(state) || !can_pend
}

/// `ExceptionPriority(n, FALSE, TRUE)` [DDI0553 rB.z §E2.1.120 p.1971-1972] of an exception this core takes or holds
/// active, `HardFault` or a system handler 4 to 15: `HardFault`'s fixed -1, a system handler's from SHPR1 to SHPR3,
/// without its subpriority bit for PRIGROUP 0. No NMI is raised, and Reset is never active.
fn exception_priority(state: &Armv8mState, n: u32) -> i32 {
    if n == HARD_FAULT {
        return -1;
    }
    let byte = n - 4;
    let result = i32::from(state.shpr[(byte / 4) as usize].to_le_bytes()[(byte % 4) as usize]);
    result - result % 2
}

/// `RawExecutionPriority()` [DDI0553 rB.z §E2.1.340 p.2063-2064]: the highest priority of the active exceptions.
fn raw_execution_priority(state: &Armv8mState) -> i32 {
    (2..32)
        .filter(|&n| state.active & 1 << n != 0)
        .map(|n| exception_priority(state, n))
        .fold(HIGHEST_PRI, i32::min)
}

/// `ExecutionPriority()` without the Security Extension [DDI0553 rB.z §E2.1.128 p.1978-1979]: the raw priority, boosted
/// by BASEPRI without its subpriority bit, by PRIMASK to 0, and by FAULTMASK to -1.
fn execution_priority(state: &Armv8mState) -> i32 {
    let mut boosted = HIGHEST_PRI;
    let basepri = i32::from(state.basepri.to_le_bytes()[0]);
    if basepri != 0 {
        boosted = basepri - basepri % 2;
    }
    if state.primask & 1 == 1 {
        boosted = 0;
    }
    if state.faultmask & 1 == 1 {
        boosted = -1;
    }
    boosted.min(raw_execution_priority(state))
}

/// `HandleException(excInfo)` [DDI0553 rB.z §E2.1.195 p.2011]: lockup, or the escalation's syndrome and the exception
/// pending. No synchronous cause asks for `HardFault` itself, so a `HardFault` taken is an escalation: the pseudocode's
/// test that the original fault isn't `HardFault` always holds.
fn handle_exception(state: &mut Armv8mState, info: ExcInfo) {
    if info.lockup {
        lockup(state);
        return;
    }
    if info.fault == HARD_FAULT {
        state.hfsr |= if info.orig_fault == DEBUG_MONITOR {
            DEBUGEVT
        } else {
            FORCED
        };
    }
    state.pending |= 1 << info.fault;
}

/// `Lockup()` [DDI0553 rB.z §E2.1.274 p.2035]: the core locked up at 0xEFFFFFFE, no exception left to take.
fn lockup(state: &mut Armv8mState) {
    state.execution_state = ExecutionState::Lockup.into();
    state.pc = LOCKUP_PC;
    state.exception = Exception::None.into();
}

/// The INVPC of an exception return to `exc_return` from an exception that isn't active [DDI0553 rB.z §E2.1.420
/// p.2089-2090], or whose frame's IPSR doesn't match its mode [DDI0553 rB.z §E2.1.330 p.2057 lines 64-71], after the
/// return block deactivated it and set CONTROL.SPSEL: `CreateException(UsageFault)`, then `HandleExceptionTransitions`'
/// handling of a fault while returning [DDI0553 rB.z §E2.1.196 p.2011-2012 lines 17-67]: the core locks up with the
/// frame consumed and IPSR by the return's mode, R0 to R12, LR, and the xPSR UNKNOWN, which keep their values; else
/// FORCED where it escalated, and the exception pending, which the exception block takes without a frame.
fn return_fault(state: &mut Armv8mState, exc_return: u32) {
    record(state, Exception::InvPc);
    let info = create_exception(state, USAGE_FAULT);
    if !info.lockup {
        // The original fault is `UsageFault`: FORCED where it escalated.
        if info.fault == HARD_FAULT {
            state.hfsr |= FORCED;
        }
        state.pending |= 1 << info.fault;
        return;
    }
    let thread = exc_return & MODE != 0;
    // ConsumeExcStackFrame(excReturn, '0') [DDI0553 rB.z §E2.1.62 p.1947]: the frame's stack, the process stack for
    // Thread mode with CONTROL.SPSEL 1; in Handler mode the state's `sp` is the main stack.
    if thread && state.control & SPSEL != 0 {
        state.other_sp = state.other_sp.wrapping_add(FRAME);
        state.ipsr = 0;
        core::mem::swap(&mut state.sp, &mut state.other_sp);
    } else {
        state.sp = state.sp.wrapping_add(FRAME);
        state.ipsr = if thread { 0 } else { HARD_FAULT };
    }
    lockup(state);
}
