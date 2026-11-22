//! Halting debug and debug events (crates/sim-cortex-m/spec/ref/debug.md; the Debug Control Block registers are in
//! `dcb`). Transcribed from the pseudocode where it exists: `CanHaltOnEvent`, `CanPendMonitorOnEvent`,
//! `GenerateDebugEventResponse`, `SteppingDebug`, `VectorCatchDebug`, `Halt`, and the order of `TopLevel`.
//! Halting is allowed whenever `C_DEBUGEN` is set (U585 at RDP 0, u585-core-config.md §8).

use sim_types::CoreBus;

use super::dcb::HaltCause;
use super::exceptions::{ExcNum, Mode};
use super::{Model, Pe, Run};

/// A debug event flag of `DFSR` the core sets ([`Model::set_debug_status`]) [DDI0553 rB.z §D1.2.38
/// p.1529-1530]; `DWTTRAP` and `EXTERNAL` have no variant: the core models no DWT watchpoint match and no
/// external debug request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DebugStatus {
    /// `HALTED`: a halt request or a step.
    Halted,
    /// `BKPT`: a breakpoint.
    Bkpt,
    /// `VCATCH`: a vector catch.
    VCatch,
}

/// The fault status flags a vector catch reads ([`Model::catch_status`], `VectorCatchDebug()` [DDI0553 rB.z
/// §E2.1.427 p.2091-2092]), each group a set of `HFSR` or `CFSR` flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CatchStatus {
    /// `HFSR.FORCED`, `DEBUGEVT`.
    Escalated,
    /// `HFSR.VECTTBL`.
    VectorTable,
    /// `MMFSR.IACCVIOL`, `DACCVIOL`.
    MemAccess,
    /// `MMFSR.MUNSTKERR`, `MSTKERR`, `MLSPERR`.
    MemStacking,
    /// `BFSR.IBUSERR`, `PRECISERR`, `IMPRECISERR`.
    BusAccess,
    /// `BFSR.UNSTKERR`, `STKERR`, `LSPERR`.
    BusStacking,
    /// `UFSR.UNDEFINSTR`, `INVSTATE`, `INVPC`.
    State,
    /// `UFSR.UNALIGNED`, `DIVBYZERO`.
    Check,
    /// `UFSR.STKOF`.
    StackOverflow,
    /// `UFSR.NOCP`.
    NoCoprocessor,
}

/// A vector catch of `DEMCR` [DDI0553 rB.z §D1.2.37 p.1525-1528]: its enable is a field of `DEMCR`
/// ([`Model::vector_catch_enabled`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VectorCatch {
    /// `VC_CORERESET`: the reset.
    CoreReset,
    /// `VC_MMERR`: a `MemManage` exception.
    MemManage,
    /// `VC_NOCPERR`: a `UsageFault` for a coprocessor access.
    NoCoprocessor,
    /// `VC_CHKERR`: a `UsageFault` for a checking error.
    Check,
    /// `VC_STATERR`: a `UsageFault` for a state information error.
    State,
    /// `VC_BUSERR`: a `BusFault`.
    BusFault,
    /// `VC_INTERR`: a fault during exception entry or return.
    Interrupt,
    /// `VC_HARDERR`: a `HardFault`.
    HardFault,
}

/// Which fault status flags catch a fault exception (`VectorCatchDebug()` [DDI0553 rB.z §E2.1.427
/// p.2091-2092]): exception, `DEMCR` enable, status flags.
const CATCHES: [(ExcNum, VectorCatch, CatchStatus); 10] = [
    (
        ExcNum::HARD_FAULT,
        VectorCatch::HardFault,
        CatchStatus::Escalated,
    ),
    (
        ExcNum::HARD_FAULT,
        VectorCatch::Interrupt,
        CatchStatus::VectorTable,
    ),
    (
        ExcNum::MEM_MANAGE,
        VectorCatch::MemManage,
        CatchStatus::MemAccess,
    ),
    (
        ExcNum::MEM_MANAGE,
        VectorCatch::Interrupt,
        CatchStatus::MemStacking,
    ),
    (
        ExcNum::BUS_FAULT,
        VectorCatch::BusFault,
        CatchStatus::BusAccess,
    ),
    (
        ExcNum::BUS_FAULT,
        VectorCatch::Interrupt,
        CatchStatus::BusStacking,
    ),
    (ExcNum::USAGE_FAULT, VectorCatch::State, CatchStatus::State),
    (ExcNum::USAGE_FAULT, VectorCatch::Check, CatchStatus::Check),
    (
        ExcNum::USAGE_FAULT,
        VectorCatch::Interrupt,
        CatchStatus::StackOverflow,
    ),
    (
        ExcNum::USAGE_FAULT,
        VectorCatch::NoCoprocessor,
        CatchStatus::NoCoprocessor,
    ),
];

/// The `haltSteppingAllowed` and `monitorSteppingAllowed` flags of `TopLevel()`
/// [DDI0553 rB.z §E2.1.407 p.2082-2083].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SteppingAllowed {
    pub(crate) halt: bool,
    pub(crate) monitor: bool,
}

impl SteppingAllowed {
    /// Both kinds of step: an exception was taken in this exit, so a step request is processed at once.
    pub(crate) const ALL: Self = Self {
        halt: true,
        monitor: true,
    };
}

impl Model {
    /// `CanHaltOnEvent()` without the Security Extension [DDI0553 rB.z §E2.1.40 p.1939].
    pub(crate) fn can_halt_on_event(&self) -> bool {
        self.debug_config.debugen() && *self.run != Run::Halted
    }

    /// `CanPendMonitorOnEvent(-, checkPri = TRUE, checkEn = TRUE, -)` [DDI0553 rB.z §E2.1.41 p.1940].
    pub(crate) fn can_pend_monitor(&self) -> bool {
        !self.can_halt_on_event()
            && *self.run != Run::Halted
            && self.mon_en()
            && self.monitor_can_preempt()
    }

    /// `MonitorCanPreempt()` [DDI0553 rB.z §E2.1.305 p.2047].
    fn monitor_can_preempt(&self) -> bool {
        self.priority(ExcNum::DEBUG_MONITOR, true) < self.execution_priority()
    }

    /// Which step events `TopLevel()` allows after the event's own effect and before the exception
    /// transitions [DDI0553 rB.z §E2.1.407 p.2082-2083]: none unless instructions `ran` since the last event
    /// (a `Pending` event completes no step, core-machine.md "The core boundary"), no halting step right after leaving
    /// Debug state (no instruction ran; this takes the record of having left it), no `DebugMonitor` step while the
    /// execution priority keeps the `DebugMonitor` from preempting (so at least one instruction runs in a preemptable
    /// context before the `DebugMonitor` is entered again). The priority is compared only while `DEMCR.MON_STEP` is
    /// set, the one case in which a `DebugMonitor` step can follow (`stepping_debug`).
    pub(crate) fn take_stepping_allowed(&mut self, ran: bool) -> SteppingAllowed {
        let resumed = self.dcb.resumed;
        self.dcb.resumed = false;
        SteppingAllowed {
            halt: ran && !resumed,
            monitor: ran && self.mon_step() && self.monitor_can_preempt(),
        }
    }

    /// Execution reached an FPB breakpoint (`CoreEvent::Breakpoint`), the instruction not executed:
    /// `GenerateDebugEventResponse(FPB)` [DDI0553 rB.z §E2.1.185 p.2002]: halt, or pend the `DebugMonitor`
    /// (taken by the exception transitions that follow), or ignore it (pseudocode choice, debug.md §3.2). A
    /// pending exception that is taken comes first [DDI0553 rB.z §B13.4.1 p.323]: the breakpoint is reached
    /// again on the return.
    pub(crate) fn fpb_event(&mut self) {
        if self.pending_exception().is_some() {
            return;
        }
        if self.can_halt_on_event() {
            self.set_debug_status(DebugStatus::Bkpt);
            self.dcb.halt = Some(HaltCause::Event);
        } else if self.can_pend_monitor() {
            self.set_debug_status(DebugStatus::Bkpt);
            self.set_pending(ExcNum::DEBUG_MONITOR, true);
        }
    }

    /// `Halt()` when `C_HALT` is set and halting is allowed [DDI0553 rB.z §E2.1.192 p.2011]: a sleep or
    /// lockup ends (the program counter stays where it is). A halt request is reported in `DFSR.HALTED` when
    /// it halts the PE [DDI0553 rB.z §B13.4.1 p.321-322].
    pub(crate) fn enter_debug_state(&mut self) {
        if self.dcb.halt.is_some() && self.can_halt_on_event() {
            *self.run = Run::Halted;
            if self.dcb.halt == Some(HaltCause::Request) {
                self.set_debug_status(DebugStatus::Halted);
                self.dcb.halt = Some(HaltCause::Event);
            }
        }
    }

    /// `VectorCatchDebug()` after entering the handler of `n` [DDI0553 rB.z §E2.1.427 p.2091-2092]: the
    /// sticky fault status bits decide, not the cause of this entry.
    fn vector_catch(&mut self, n: ExcNum) {
        let caught = CATCHES.iter().any(|&(e, vc, status)| {
            e == n && self.vector_catch_enabled(vc) && self.catch_status(status)
        });
        if self.debug_config.debugen() && caught {
            self.dcb.halt = Some(HaltCause::Event);
            self.set_debug_status(DebugStatus::VCatch);
        }
    }

    /// The reset vector catch at the end of `TakeReset()` [DDI0553 rB.z §E2.1.402 p.2081]: halt before the
    /// reset handler's first instruction.
    pub(crate) fn reset_catch(&mut self) {
        if self.debug_config.debugen() && self.vector_catch_enabled(VectorCatch::CoreReset) {
            self.dcb.halt = Some(HaltCause::Event);
            self.set_debug_status(DebugStatus::VCatch);
            self.enter_debug_state();
        }
    }
}

impl Pe<'_> {
    /// `BKPT`: `GenerateDebugEventResponse(BKPT)` [DDI0553 rB.z §E2.1.185 p.2002]: halt, or a synchronous
    /// `DebugMonitor` that escalates to `HardFault` (`HFSR.DEBUGEVT`) when it cannot be taken
    /// (u585-core-config.md §1). `DFSR.BKPT` is set in every case (simulator choice, as the pseudocode).
    pub(crate) fn breakpoint_instruction(&mut self) {
        self.set_debug_status(DebugStatus::Bkpt);
        if self.can_halt_on_event() {
            self.dcb.halt = Some(HaltCause::Event);
            return;
        }
        let info = self.create_exception(ExcNum::DEBUG_MONITOR, true);
        self.handle_exception(info);
    }

    /// The debug events before the next instruction, in `TopLevel()` order [DDI0553 rB.z §E2.1.407
    /// p.2082-2083]: a step that completed (`allowed` as `TopLevel()` computes it, [`SteppingAllowed::ALL`]
    /// when an exception was taken in this exit), then the vector catch of the handler entered (`taken`;
    /// none when the entry locked up), then entry to Debug state if it is pending. A step into a caught
    /// handler reports both (`DFSR.HALTED` and `VCATCH`).
    pub(crate) fn debug_events(
        &mut self,
        allowed: SteppingAllowed,
        taken: bool,
        bus: &mut dyn CoreBus,
    ) {
        self.stepping_debug(allowed, bus);
        if let (true, Run::Running, Mode::Handler(n)) = (taken, *self.run, self.mode()) {
            self.vector_catch(n);
        }
        self.enter_debug_state();
    }

    /// `SteppingDebug(-, -, haltAllowed, monitorAllowed)` [DDI0553 rB.z §E2.1.396 p.2077-2078]: after a
    /// halting step the PE halts (`DFSR.HALTED`); after a `DebugMonitor` step below its priority it pends the
    /// `DebugMonitor` (unless `MON_PEND` is set already), which is then taken [DDI0553 rB.z §B13.4.2 p.328]
    /// [DDI0553 rB.z §B13.4.2 p.331].
    fn stepping_debug(&mut self, allowed: SteppingAllowed, bus: &mut dyn CoreBus) {
        let halt = allowed.halt && self.can_halt_on_event() && self.debug_config.step;
        if halt && self.dcb.halt.is_none() {
            self.dcb.halt = Some(HaltCause::Event);
            self.set_debug_status(DebugStatus::Halted);
        } else if allowed.monitor
            && self.can_pend_monitor()
            && self.mon_step()
            && !self.exc.is_pending(ExcNum::DEBUG_MONITOR)
        {
            self.set_debug_status(DebugStatus::Halted);
            self.set_pending(ExcNum::DEBUG_MONITOR, true);
            self.handle_exception_transitions(None, bus);
        }
    }
}

#[cfg(test)]
#[path = "debug/tests.rs"]
mod tests;
