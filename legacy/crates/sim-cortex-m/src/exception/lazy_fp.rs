//! The FP check of the first FP instruction of a block (specs/architecture/fp-and-stack-limit.md "First FP
//! instruction of a block"): `CheckDecodeFaults` (NOCP), `ExecuteFPCheck` with `PreserveFPState` and
//! `TakePreserveFPException`, and the condition `fp_ready` stands for. Without the Security Extension `FPCCR.S`
//! does not exist and NSACR is ignored.

use sim_isa_thumb::{FpCheckKind, Trap, UsageFault};
use sim_periph::model::Effects;
use sim_types::{AccessKind, CoreBus};

use super::super::exceptions::ExcNum;
use super::super::{CoreWarning, Pe, Run};
use super::{ExcInfo, FaultStatus, FpccrFlag, FpccrUpdate, NO_FAULT, word};
use crate::registers::FPCA;

/// The proof that the `FpCheck` helper ran to its end: the only way to set `fp_ready`
/// ([`crate::registers::CortexMRegisters::set_fp_ready`]). The field is private to this module. `fp_ready` = 1
/// stands for: CP10 permits the current privilege, `FPCCR.LSPACT` = 0, and `CONTROL.FPCA` = 1 or
/// `FPCCR.ASPEN` = 0, so that `CheckDecodeFaults` and `ExecuteFPCheck` would do nothing (fp-and-stack-limit.md
/// "First FP instruction of a block"); every setter of those inputs clears it.
pub(crate) struct FpChecked(());

impl Pe<'_> {
    /// The `FpCheck` helper: NOCP if CP10 denies the current privilege; for [`FpCheckKind::Execute`] then
    /// `ExecuteFPCheck` [DDI0553 rB.z §E2.1.127 p.1977-1978]: a pending lazy preservation, a new FP context
    /// (`FPCCR.ASPEN` with `CONTROL.FPCA` = 0: FPCA := 1, FPSCR := FPDSCR), and `fp_ready` := 1.
    ///
    /// # Errors
    /// `UsageFault` NOCP (UFSR.NOCP is set by its `on_event`), or [`Trap::Abandoned`] when the preservation
    /// pended a fault that ends the instruction (`termInst`): LSPACT stays set, FPCA and FPSCR are unchanged and
    /// `fp_ready` stays 0, so the instruction runs the check again when it is executed again.
    pub(crate) fn fp_check(
        &mut self,
        fx: &mut Effects<'_>,
        kind: FpCheckKind,
        bus: &mut dyn CoreBus,
    ) -> Result<(), Trap> {
        if !self.cp10_allows(self.privileged()) {
            return Err(Trap::Usage(UsageFault::NoCp));
        }
        if kind == FpCheckKind::CpOnly {
            return Ok(());
        }
        if self.fpccr_flag(FpccrFlag::Lspact) && self.preserve_fp_state(fx, bus) {
            return Err(Trap::Abandoned);
        }
        if self.fpccr_flag(FpccrFlag::Aspen) && !self.fpca() {
            self.set_control(FPCA, true);
            self.regs.fpscr = self.fpdscr();
        }
        self.regs.set_fp_ready(FpChecked(()));
        Ok(())
    }

    /// `PreserveFPState()` [DDI0553 rB.z §E2.1.331 p.2058-2059]: S0-S15 and FPSCR to the frame `UpdateFPCCR`
    /// reserved (FPCAR), with the privilege recorded then (`FPCCR.USER`); none with `FPCCR.SPLIMVIOL`. The
    /// "No MVE VPR mem access" choice is the one of `PushStack` (the 0x44 slot is not accessed). A fault goes to
    /// [`Pe::take_preserve_fp_exception`]; returns its `termInst`. Without one LSPACT is cleared. The stacking
    /// checks with `ExecutionPriority()` taken as -1 for `FPCCR.HFRDY` = 0 concern only MPU checks, which v1 does
    /// not enforce. The UNPREDICTABLE *RDY combinations (one set with HFRDY clear) are followed as written, with
    /// a warning to `fx` (fp-and-stack-limit.md "First FP instruction of a block").
    fn preserve_fp_state(&mut self, fx: &mut Effects<'_>, bus: &mut dyn CoreBus) -> bool {
        let others = [
            FpccrFlag::Monrdy,
            FpccrFlag::Bfrdy,
            FpccrFlag::Ufrdy,
            FpccrFlag::Mmrdy,
        ];
        if !self.fpccr_flag(FpccrFlag::Hfrdy) && others.into_iter().any(|f| self.fpccr_flag(f)) {
            fx.warn(CoreWarning::FpccrRdyWithoutHfrdy);
        }
        let privileged = !self.fpccr_flag(FpccrFlag::User);
        let mut exc = self.check_cp_enabled(privileged);
        if exc.fault.is_none() && !self.fpccr_flag(FpccrFlag::Splimviol) {
            exc = self.lazy_stores(privileged, bus);
        }
        let term_inst = exc.fault.is_some() && self.take_preserve_fp_exception(exc);
        if !term_inst {
            self.set_fpccr_flag(FpccrUpdate::Lspact, false);
        }
        term_inst
    }

    /// The stores of `PreserveFPState`: S0-S15 at FPCAR + 4i and FPSCR at FPCAR + 0x40, stopping at the first
    /// bus fault (BFSR.LSPERR).
    fn lazy_stores(&mut self, privileged: bool, bus: &mut dyn CoreBus) -> ExcInfo {
        let frame = self.fpcar();
        let mut words = [0; 17];
        words[..16].copy_from_slice(&self.regs.s[..16]);
        words[16] = self.regs.fpscr;
        for (i, &w) in (0u32..).zip(&words) {
            let access = word(frame.wrapping_add(4 * i), AccessKind::Stack, privileged);
            if bus.write(access, w).is_err() {
                self.set_fault_status(FaultStatus::LspErr);
                return self.create_exception(ExcNum::BUS_FAULT, true);
            }
        }
        NO_FAULT
    }

    /// `TakePreserveFPException(excInfo)` [DDI0553 rB.z §E2.1.401 p.2079-2080]: the original fault, escalated
    /// to `HardFault` where its *RDY bit is clear (a `DebugMonitor` with MONRDY clear is ignored), pends; it
    /// ends the instruction if it preempts, or as a lockup with `FPCCR.HFRDY` = 0. Returns `termInst`.
    pub(super) fn take_preserve_fp_exception(&mut self, info: ExcInfo) -> bool {
        let Some(fault) = info.orig_fault else {
            return false;
        };
        let ready = |flag: FpccrFlag| self.fpccr_flag(flag);
        let escalate = match fault {
            ExcNum::MEM_MANAGE => !ready(FpccrFlag::Mmrdy),
            ExcNum::BUS_FAULT => !ready(FpccrFlag::Bfrdy),
            ExcNum::USAGE_FAULT => !ready(FpccrFlag::Ufrdy),
            ExcNum::DEBUG_MONITOR if !ready(FpccrFlag::Monrdy) => return false,
            _ => false,
        };
        let exc = if escalate { ExcNum::HARD_FAULT } else { fault };
        let preempts =
            self.exception_enabled(exc) && self.priority(exc, true) < self.execution_priority();
        if !preempts && !ready(FpccrFlag::Hfrdy) {
            self.enter_lockup();
            return true;
        }
        if escalate {
            self.set_fault_status(FaultStatus::Forced);
        }
        self.set_pending(exc, true);
        preempts
    }

    /// `on_event` of [`Trap::Abandoned`]: the instruction has no effect of its own. The machine set the PC to
    /// the abandoned instruction; a lockup the preservation entered keeps the lockup address.
    pub(crate) fn abandoned(&mut self) {
        if *self.run == Run::LockedUp {
            self.enter_lockup();
        }
    }
}

#[cfg(test)]
#[path = "lazy_fp/tests.rs"]
mod tests;
