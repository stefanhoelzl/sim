//! The exception model's decisions in Rust: the rare ones that the exception and return blocks leave to it through
//! `Translate::rare` (specs/planned/exceptions/synchronous-exceptions.md, "The engine"; derived-exceptions.md), and
//! what is due where the engine asks `Translate::execution` (specs/architecture/interrupts.md, "Taking an asynchronous
//! exception"): whether an exception escalates to `HardFault` or locks the core up, what a fault of an entry or a
//! return takes, and which pending exception is due, transcribed from the pseudocode with its function names
//! (specs/architecture/testing.md, "Decisions"). Without the Security Extension, AIRCR, and DEMCR: no exception is
//! Secure, PRIGROUP is 0, `DEMCR.MON_EN` is 0, and no NMI is raised. The registers of these words that are built are
//! the crate's `scs` module's, and the interrupts' bits its `interrupts` module's.
//!
//! ```text
//!  exception block ──► TAKE: a derived fault ──► DerivedLateArrival ──────────────────► the target, or Lockup
//!                            a cause ─────────► CreateException, HandleException ───► due: the entry, or Lockup
//!  return block ─────► EXC_RETURN in kind: INVPC, UNSTKERR, or none ► pending, Lockup ► due: the tail chain, or none
//!  the engine asks ──► due: no fault, cause, or return to go on with ───────────────► due: the entry, or none
//! ```
//!
//! What it decides to take it writes into the state's `exception`, the exception's number with
//! [`TAKING`] or [`TAKING_NO_FRAME`], which the exception block
//! takes: the target explicitly, the pending bits the record of what waits.

use crate::Armv8mState;
use crate::interrupts::FIRST;
use crate::reset::LOCKUP_PC;
use crate::state::{
    BUS_FAULT, DEBUG_MONITOR, Exception, ExecutionState, HARD_FAULT, MEM_MANAGE, StatusRegister,
    TAKING, TAKING_NO_FRAME, USAGE_FAULT,
};

/// The `kind` of [`rare`] the exception block passes: take the exception being taken, or a derived one.
pub(crate) const TAKE: u32 = 0;

/// The prefix of an `EXC_RETURN` value, bits 31:24 0xFF [DDI0553 rB.z §D1.2.96 p.1628], which `IsReturn` tests in Handler
/// mode [DDI0553 rB.z §E2.1.263 p.2033]: an address at or above it is the return block's, and a [`rare`] `kind` with it
/// the value of a return.
pub(crate) const EXC_RETURN_PREFIX: u32 = 0xFF00_0000;

/// `HighestPri()`, the priority of no exception [DDI0553 rB.z §E2.1.215 p.2016].
const HIGHEST_PRI: i32 = 256;

/// HFSR.DEBUGEVT and HFSR.FORCED [DDI0553 rB.z §D1.2.123 p.1671].
const DEBUGEVT: u32 = 1 << 31;
const FORCED: u32 = 1 << 30;

/// CFSR.BFARVALID: BFSR bit 7 [DDI0553 rB.z §D1.2.7 p.1467].
pub(crate) const BFARVALID: u32 = 1 << 15;

/// CONTROL.SPSEL [DDI0553 rB.z §D1.2.29 p.1517]; `EXC_RETURN.SPSEL` and `EXC_RETURN.Mode` [DDI0553 rB.z §D1.2.96 p.1629].
const SPSEL: u32 = 1 << 1;
const RETURN_SPSEL: u32 = 1 << 2;
const MODE: u32 = 1 << 3;

/// The size of a basic frame [DDI0553 rB.z §E2.1.62 p.1947 line 11].
pub(crate) const FRAME: u32 = 0x20;

/// The rare path of the exception block (`kind` [`TAKE`]) and of the return block (`kind` an `EXC_RETURN` value).
pub(crate) fn rare(state: &mut Armv8mState, kind: u32) {
    if kind & EXC_RETURN_PREFIX == EXC_RETURN_PREFIX {
        returned(state, kind);
    } else {
        take(state);
    }
}

/// What a running core takes next, where the engine asks: the pc at an instruction boundary, the state whole. The
/// exception due there ([`pending_exception_details`]) is entered before the next instruction, its return address the pc
/// [DDI0553 rB.z §B3.18 p.105]. A decision in the word `exception` is made again, an entry's or a tail chain's as it was,
/// with its return address, its frame, and LR: its entry hasn't begun, since the exception block leaves between its
/// decision and its handler only with a fault in `derived` or locked up. It stays where no exception is due.
///
/// Three states go on in their own block, which decides over what pends: a fault in `derived`, a cause in `exception`,
/// and a return, the pc an `EXC_RETURN` value in Handler mode; in Thread mode such a pc is an address.
pub(crate) fn due(state: &mut Armv8mState) {
    let none = u32::from(Exception::None);
    // #[gamma::skip(logical.or_remove_left, reason = "a shortcut: with nothing pending no exception is due below, and the word stays")]
    // #[gamma::skip(literal.int_increment, reason = "a shortcut: with nothing pending no exception is due below, and the word stays")]
    if state.pending == 0 || state.derived != none {
        return;
    }
    let decided = state.exception & (TAKING | TAKING_NO_FRAME);
    let returning = state.ipsr != 0 && state.pc >= EXC_RETURN_PREFIX;
    if decided != 0 {
        // #[gamma::skip(call_result.default, reason = "the result isn't used")]
        enter(state, decided);
    } else if state.exception == none && !returning && enter(state, TAKING) {
        state.ret = state.pc;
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

/// The exception block's decision: a derived exception's (`DerivedLateArrival`); else the cause the state holds, its
/// syndrome bit, which the raising instruction records, then `CreateException` and `HandleException` [DDI0553 rB.z
/// §E2.1.195 p.2011], and the entry of the exception due, which is the one pended [§E2.1.196 p.2012 lines 69-92].
fn take(state: &mut Armv8mState) {
    if state.derived != u32::from(Exception::None) {
        derived_late_arrival(state);
        return;
    }
    let cause = cause_in(state.exception);
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: cause-raised (the exception block runs only while a cause is raised)"
    )]
    let number = cause.number().expect("a raised cause");
    record(state, cause);
    let info = create_exception(state, number);
    if info.lockup {
        lockup(state);
        return;
    }
    pend(state, info);
    enter(state, TAKING);
}

/// The [`Exception`] of a state word.
fn cause_in(word: u32) -> Exception {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-words (only the architecture writes the field, with an Exception)"
    )]
    Exception::try_from(word).expect("an Exception")
}

/// The pending and enabled exception of the highest priority, its priority first: the lowest group priority, then
/// subpriority, then number [DDI0553 rB.z §B3.13 p.95] (`ComparePriorities` [§E2.1.53 p.1943]).
pub(crate) fn highest_pending(state: &Armv8mState) -> Option<(i32, u32)> {
    // #[gamma::skip(literal.int_increment, reason = "the number of no exception, which the filter below drops with its priority")]
    let mut highest = (HIGHEST_PRI, 0);
    state.each_takeable(|n| highest = highest.min((exception_priority(state, n, false), n)));
    // #[gamma::skip(relational.lt_to_le, reason = "with nothing pending the priority is HighestPri, which preempts nothing, and the number 0, as in ICSR's VECTPENDING")]
    Some(highest).filter(|&(priority, _)| priority < HIGHEST_PRI)
}

/// `PendingExceptionDetails()` [DDI0553 rB.z §E2.1.324 p.2053-2054], which the pseudocode declares only: the pending
/// exception of the highest priority, if its group priority is above the execution priority [§B3.13 p.93].
pub(crate) fn pending_exception_details(state: &Armv8mState) -> Option<u32> {
    preempting(state, state.primask)
}

/// As [`pending_exception_details`], PRIMASK taken as `primask`.
fn preempting(state: &Armv8mState, primask: u32) -> Option<u32> {
    highest_pending(state)
        .filter(|&(priority, _)| group_priority(priority) < execution_priority(state, primask))
        .map(|(_, n)| n)
}

/// Whether a sleeping PE wakes, where the engine asks: by WFI, once a pending exception would preempt with PRIMASK 0
/// [DDI0553 rB.z §B2.1 p.64, RHRMJ]; by WFE, once one is due under every mask as it is [§B2.1 p.63, RNNDK]. The event
/// register isn't asked: only the entry that follows sets a sleeping PE's [§B2.1 p.63, RBPBR].
pub(crate) fn wakes(state: &Armv8mState) -> bool {
    let primask = if state.wfe == 0 { 0 } else { state.primask };
    // #[gamma::skip(logical.and_remove_left, reason = "a shortcut: with nothing pending no exception preempts")]
    // #[gamma::skip(literal.int_increment, reason = "a shortcut: with nothing pending no exception preempts")]
    state.pending != 0 && preempting(state, primask).is_some()
}

/// The exception due, if any, into the state's `exception` with `taking`; whether one is.
fn enter(state: &mut Armv8mState, taking: u32) -> bool {
    let due = pending_exception_details(state);
    if let Some(n) = due {
        state.exception = taking | n;
    }
    due.is_some()
}

/// Records the syndrome bit of `cause` in CFSR or HFSR, and BFARVALID with PRECISERR; HFSR.DEBUGEVT is
/// `HandleException`'s.
fn record(state: &mut Armv8mState, cause: Exception) {
    let Some(syndrome) = cause.syndrome() else {
        return;
    };
    let shift = match syndrome.register {
        StatusRegister::Mmfsr => 0,
        StatusRegister::Bfsr => 8,
        StatusRegister::Ufsr => 16,
        StatusRegister::Hfsr if cause == Exception::DebugEvent => return,
        StatusRegister::Hfsr => {
            state.hfsr |= 1 << syndrome.bit;
            return;
        }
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
    let execution = execution_priority(state, state.primask);
    // #[gamma::skip(literal.bool_flip, reason = "the execution priority has no subpriority bit, so a priority is at or above it with its own bit and without")]
    exception_priority(state, exception, true) >= execution || !can_pend
}

/// `ExceptionPriority(n, FALSE, group_pri)` [DDI0553 rB.z §E2.1.120 p.1971-1972] of an exception this core takes or holds
/// active: `HardFault`'s fixed -1, a system handler's, 4 to 15, from SHPR1 to SHPR3, and an interrupt's, from 16 on,
/// from `NVIC_IPRn`, without its subpriority bit for PRIGROUP 0 where `group_pri`. No NMI is raised, and Reset is never
/// active.
fn exception_priority(state: &Armv8mState, n: u32, group_pri: bool) -> i32 {
    if n == HARD_FAULT {
        return -1;
    }
    let (word, byte) = if let Some(interrupt) = n.checked_sub(FIRST) {
        (state.interrupts.priorities(interrupt / 4), interrupt % 4)
    } else {
        (state.shpr[((n - 4) / 4) as usize], n % 4)
    };
    let result = (word >> (8 * byte) & 0xFF).cast_signed();
    if group_pri {
        group_priority(result)
    } else {
        result
    }
}

/// The priority without its subpriority bit for PRIGROUP 0 [DDI0553 rB.z §E2.1.120 p.1972]: a fixed one, below 0, has
/// none.
const fn group_priority(priority: i32) -> i32 {
    if priority < 0 {
        priority
    } else {
        priority & !1
    }
}

/// `RawExecutionPriority()` [DDI0553 rB.z §E2.1.340 p.2063-2064]: the highest priority of the active exceptions.
fn raw_execution_priority(state: &Armv8mState) -> i32 {
    let mut highest = HIGHEST_PRI;
    state.each_active(|n| highest = highest.min(exception_priority(state, n, true)));
    highest
}

/// `ExecutionPriority()` without the Security Extension [DDI0553 rB.z §E2.1.128 p.1978-1979]: the raw priority, boosted
/// by BASEPRI without its subpriority bit, by PRIMASK, `primask`, to 0, and by FAULTMASK to -1.
fn execution_priority(state: &Armv8mState, primask: u32) -> i32 {
    let mut boosted = HIGHEST_PRI;
    let basepri = i32::from(state.basepri.to_le_bytes()[0]);
    if basepri != 0 {
        boosted = group_priority(basepri);
    }
    if primask & 1 == 1 {
        boosted = 0;
    }
    if state.faultmask & 1 == 1 {
        boosted = -1;
    }
    boosted.min(raw_execution_priority(state))
}

/// `HandleException(excInfo)` without its lockup [DDI0553 rB.z §E2.1.195 p.2011], and the same of a fault while
/// returning [§E2.1.196 p.2012 lines 61-67] and of a derived exception [§E2.1.103 p.1962 lines 55-59]: the escalation's
/// syndrome, HFSR.DEBUGEVT for `DebugMonitor`, else FORCED, and the exception pending.
fn pend(state: &mut Armv8mState, info: ExcInfo) {
    if info.fault == HARD_FAULT && info.orig_fault != HARD_FAULT {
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

/// `DerivedLateArrival` [DDI0553 rB.z §E2.1.103 p.1962-1963] of the fault in `derived` on the entry of the exception the
/// state's `exception` names, the original: a store of its frame (STKERR), its frame below the limit (STKOF), or its
/// vector's load (VECTTBL), which is terminal. After a fault of the frame, `ExceptionTaken`'s `EXC_RETURN` [§E2.1.122
/// p.1973 lines 29-36], which `PushStack` gives [§E2.1.335 p.2062 lines 98-102], goes into LR: the stores stopped before
/// the block wrote it. The derived exception is taken where it beats the original, else the original; where it can't
/// and the derived one is terminal or locks up, the core enters the original with faults ignored and locks up. Then the
/// target is taken without a frame (`IgnoreFaults_STACK`); a fault of its vector arrives here again (lines 65-69).
fn derived_late_arrival(state: &mut Armv8mState) {
    let derived = cause_in(state.derived);
    state.derived = Exception::None.into();
    record(state, derived);
    if derived != Exception::VectorTable {
        state.lr = partial_exc_return(state);
    }
    let original = state.exception & 0x1FF;
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-words (only `Translate::fault` writes `derived`, with a fault's cause)"
    )]
    let info = create_exception(state, derived.number().expect("a fault's cause"));
    let derived_first = (exception_priority(state, info.fault, false), info.fault);
    let beats = derived_first < (exception_priority(state, original, false), original);
    if !beats && (derived == Exception::VectorTable || info.lockup) {
        activate_exception(state, original);
        lockup(state);
        return;
    }
    let target = if beats { info.fault } else { original };
    pend(state, info);
    state.exception = TAKING_NO_FRAME | target;
}

/// The `EXC_RETURN` of an entry from the state: 0xFFFFFFB8 from Thread mode, 0xFFFFFFB0 from Handler mode, SPSEL
/// CONTROL.SPSEL [DDI0553 rB.z §E2.1.335 p.2062 lines 98-102, §E2.1.122 p.1973 lines 29-36].
fn partial_exc_return(state: &Armv8mState) -> u32 {
    let mode = if state.ipsr == 0 { MODE } else { 0 };
    0xFFFF_FFB0 | mode | (state.control & SPSEL) << 1
}

/// `ExceptionTaken(n, .., IgnoreFaults_ALL, ..)` without its vector, which faulted or isn't read [DDI0553 rB.z §E2.1.122
/// p.1974 lines 80-86]: `ActivateException` [§E2.1.16 p.1932-1933], IPSR, ITSTATE 0, CONTROL.SPSEL 0, the main stack
/// active, `n` active and no longer pending; the local monitor open and the event register set. EPSR.T, of the vector,
/// is UNKNOWN: it keeps its value.
fn activate_exception(state: &mut Armv8mState, n: u32) {
    if state.ipsr == 0 && state.control & SPSEL != 0 {
        core::mem::swap(&mut state.sp, &mut state.other_sp);
    }
    state.ipsr = n;
    state.itstate = 0;
    state.control &= !SPSEL;
    state.activate(n);
    state.exclusive = 0;
    state.event = 1;
}

/// The end of `HandleExceptionTransitions` after the return block's `ExceptionReturn` to `exc_return` [DDI0553 rB.z
/// §E2.1.196 p.2011-2012 lines 17-92], with the returning exception deactivated and CONTROL.SPSEL set: the sample of
/// the line of the interrupt it leaves, whose number IPSR still holds, the same in a second run of the return's block;
/// a fault of the return, INVPC [§E2.1.420 p.2089-2090] [§E2.1.330 p.2057 lines 64-71] in `exception` or UNSTKERR in
/// `derived`, pends or locks up as `return_fault` says; then the exception due, if any, is tail-chained with the frame
/// left on the stack [§E2.1.400 p.2079]: `EXC_RETURN` with PREFIX ones and `FType` 1 into LR, SPSEL CONTROL.SPSEL and
/// ES 0 as `ExceptionTaken` writes them [§E2.1.122 p.1973 lines 29-36], its return address the value. UNSTKERR left the
/// frame's stack active, the process stack for a return to it: the main one is active again, as in Handler mode.
fn returned(state: &mut Armv8mState, exc_return: u32) {
    state.sample_line(state.ipsr);
    let fault = if state.derived == u32::from(Exception::None) {
        cause_in(state.exception)
    } else {
        if exc_return & (MODE | RETURN_SPSEL) == MODE | RETURN_SPSEL {
            core::mem::swap(&mut state.sp, &mut state.other_sp);
        }
        cause_in(state.derived)
    };
    state.derived = Exception::None.into();
    if fault != Exception::None && return_fault(state, exc_return, fault) {
        return;
    }
    if enter(state, TAKING_NO_FRAME) {
        state.ret = exc_return;
        state.lr = (exc_return & !0b101) | 0xFF00_0010 | (state.control & SPSEL) << 1;
    }
}

/// The fault `fault` of a return to `exc_return`, INVPC or UNSTKERR: its syndrome, `CreateException` [§E2.1.78
/// p.1949-1950], then `HandleExceptionTransitions`' handling of a fault while returning [DDI0553 rB.z §E2.1.196
/// p.2011-2012 lines 17-67]: the core locks up with the frame consumed and IPSR by the return's mode, R0 to R12, LR, and
/// the xPSR UNKNOWN, which keep their values; else the exception pends. Whether it locked up.
fn return_fault(state: &mut Armv8mState, exc_return: u32, fault: Exception) -> bool {
    record(state, fault);
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-words (a return's fault is INVPC or UNSTKERR, each with a number)"
    )]
    let info = create_exception(state, fault.number().expect("a fault's number"));
    if !info.lockup {
        pend(state, info);
        return false;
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
    true
}
