//! The Armv8-M exception model, transcribed from the pseudocode (DDI0553 Part E; paraphrased in
//! crates/sim-cortex-m/spec/ref/exception-model.md). Function names follow the pseudocode; the Security Extension is
//! absent (crates/sim-cortex-m/spec/ref/tzen0.md), so Secure-only branches are left out.
//!
//! Simulator choices for UNKNOWN values (exception-model.md §4): registers the architecture makes UNKNOWN
//! keep their old values; the FP registers made UNKNOWN by stacking keep their values.

use sim_isa_thumb::{ItState, UsageFault};
use sim_types::{AccessKind, Addr, Attrs, BusFault, BusFaultKind, CoreAccess, CoreBus, Size};

use super::exceptions::{ExcNum, Mode};
use super::{Model, Pe, Run, Stack};
use crate::registers::{CortexMRegisters, FPCA, Masks, SPSEL};

/// Exception processing cycles (crates/sim-cortex-m/spec/ref/timing-notes.md §5): the M33 TRM publishes none, so
/// these are the Cortex-M4 values with zero-wait-state memory, `approx:m4` [100166 r0p1-04 §3.9.2 p.3-48]: entry
/// 12 cycles from the interrupt to the first handler instruction, 29 with an active FP context stacked without
/// lazy stacking; return 10 cycles, 27 with an FP frame unstacked; tail chaining 6 cycles.
const ENTRY_CYCLES: u64 = 12;
/// The extra entry cycles of stacking the FP context (29 - 12).
const FP_STACKING_CYCLES: u64 = 29 - ENTRY_CYCLES;
/// Exception return cycles (see [`ENTRY_CYCLES`]).
const RETURN_CYCLES: u64 = 10;
/// The extra return cycles of unstacking the FP context (27 - 10).
const FP_UNSTACKING_CYCLES: u64 = 27 - RETURN_CYCLES;
/// Tail-chaining cycles (see [`ENTRY_CYCLES`]).
const TAIL_CHAIN_CYCLES: u64 = 6;

/// The lockup address [DDI0553 rB.z §E2.1.274 p.2035].
pub(crate) const LOCKUP_PC: u32 = 0xEFFF_FFFE;

/// A fault status flag the core sets ([`Model::set_fault_status`]): of `BFSR` [DDI0553 rB.z §D1.2.7 p.1467-1469]
/// and `UFSR` [DDI0553 rB.z §D1.2.270 p.1897-1899] in `CFSR`, or of `HFSR` [DDI0553 rB.z §D1.2.123 p.1671-1672].
/// The `MMFSR` flags have no variant: the core enforces no MPU region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FaultStatus {
    /// `BFSR.IBUSERR`: an instruction fetch fault.
    IBusErr,
    /// `BFSR.PRECISERR`: a precise data fault.
    PreciseErr,
    /// `BFSR.UNSTKERR`: a fault on unstacking.
    UnstkErr,
    /// `BFSR.STKERR`: a fault on stacking.
    StkErr,
    /// `BFSR.LSPERR`: a fault of the lazy FP state preservation.
    LspErr,
    /// `BFSR.BFARVALID`: `BFAR` holds the faulting address.
    BfarValid,
    /// `UFSR.UNDEFINSTR`: an UNDEFINED instruction.
    UndefInstr,
    /// The `UFSR` flag of a `UsageFault` cause.
    Usage(UsageFault),
    /// `HFSR.VECTTBL`: a fault of a vector fetch.
    VectTbl,
    /// `HFSR.FORCED`: a fault escalated to `HardFault`.
    Forced,
    /// `HFSR.DEBUGEVT`: a debug event escalated to `HardFault`.
    DebugEvt,
}

/// An `FPCCR` bit the hardware writes ([`Pe::set_fpccr_flag`]): `UpdateFPCCR` sets or clears each, and the
/// exception return and the lazy preservation clear `LSPACT` [DDI0553 rB.z §D1.2.100 p.1633-1638]
/// [DDI0553 rB.z §E2.1.418 p.2086-2087].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FpccrUpdate {
    /// `FPCCR.LSPACT`: a lazy FP frame is reserved.
    Lspact,
    /// `FPCCR.USER`: the frame was reserved unprivileged.
    User,
    /// `FPCCR.THREAD`: the frame was reserved in Thread mode.
    Thread,
    /// `FPCCR.HFRDY`: a `HardFault` could be pended.
    Hfrdy,
    /// `FPCCR.MMRDY`: a `MemManage` fault could be pended.
    Mmrdy,
    /// `FPCCR.BFRDY`: a `BusFault` could be pended.
    Bfrdy,
    /// `FPCCR.MONRDY`: a `DebugMonitor` exception could be pended.
    Monrdy,
    /// `FPCCR.SPLIMVIOL`: the reserved frame violates the stack limit.
    Splimviol,
    /// `FPCCR.UFRDY`: a `UsageFault` could be pended.
    Ufrdy,
}

/// An `FPCCR` bit the core reads ([`Model::fpccr_flag`]) [DDI0553 rB.z §D1.2.100 p.1633-1638].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FpccrFlag {
    /// `FPCCR.LSPACT`: a lazy FP frame is reserved.
    Lspact,
    /// `FPCCR.USER`: the frame was reserved unprivileged.
    User,
    /// `FPCCR.HFRDY`: a `HardFault` could be pended.
    Hfrdy,
    /// `FPCCR.MMRDY`: a `MemManage` fault could be pended.
    Mmrdy,
    /// `FPCCR.BFRDY`: a `BusFault` could be pended.
    Bfrdy,
    /// `FPCCR.MONRDY`: a `DebugMonitor` exception could be pended.
    Monrdy,
    /// `FPCCR.SPLIMVIOL`: the reserved frame violates the stack limit.
    Splimviol,
    /// `FPCCR.UFRDY`: a `UsageFault` could be pended.
    Ufrdy,
    /// `FPCCR.CLRONRET`: the exception return clears the FP caller-saved registers.
    Clronret,
    /// `FPCCR.LSPEN`: the exception entry reserves the FP frame for lazy preservation.
    Lspen,
    /// `FPCCR.ASPEN`: an FP instruction sets `CONTROL.FPCA`.
    Aspen,
}

/// `FPCCR` reset value: ASPEN (bit 31) and LSPEN (bit 30) [DDI0553 rB.z §D1.2.100 p.1633-1634]
/// [100230 r1p0-08 §6.3.1 p.52] (system-registers.md §6).
pub(crate) const FPCCR_RESET: u32 = 1 << 31 | 1 << 30;

/// `ExcInfo` [DDI0553 rB.z §E2.1.124 p.1975]; `None` is `NoFault`.
#[expect(
    clippy::struct_excessive_bools,
    reason = "transcribes the pseudocode's ExcInfo record field by field"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ExcInfo {
    pub(crate) fault: Option<ExcNum>,
    orig_fault: Option<ExcNum>,
    derived_from: Option<ExcNum>,
    is_terminal: bool,
    in_exc_taken: bool,
    pub(crate) lockup: bool,
    term_inst: bool,
}

/// `DefaultExcInfo()` [DDI0553 rB.z §E2.1.100 p.1960].
const NO_FAULT: ExcInfo = ExcInfo {
    fault: None,
    orig_fault: None,
    derived_from: None,
    is_terminal: false,
    in_exc_taken: false,
    lockup: false,
    term_inst: true,
};

/// `IgnoreFaultsType` of `ExceptionTaken`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IgnoreFaults {
    None,
    Stack,
    All,
}

/// `EXC_RETURN` [DDI0553 rB.z §D1.2.96 p.1628-1629].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ExcReturn(pub(crate) u32);

impl ExcReturn {
    const FTYPE: u32 = 1 << 4;
    const MODE: u32 = 1 << 3;
    const SPSEL: u32 = 1 << 2;

    /// Without the Security Extension S, ES and DCRS other than 0, 0, 1 are UNPREDICTABLE; simulator
    /// choice (tzen0.md §2): those bits are ignored. `FType = 0` without FP is likewise taken as 1.
    fn normalized(self, fpu: bool) -> Self {
        let v = (self.0 & !(1 << 6 | 1)) | 1 << 5;
        Self(if fpu { v } else { v | Self::FTYPE })
    }

    fn basic_frame(self) -> bool {
        self.0 & Self::FTYPE != 0
    }

    /// Thread, or Handler (as `HardFault`: the `IPSR` value a lockup on return leaves).
    fn mode(self) -> Mode {
        if self.0 & Self::MODE != 0 {
            Mode::Thread
        } else {
            Mode::Handler(ExcNum::HARD_FAULT)
        }
    }

    fn spsel(self) -> bool {
        self.0 & Self::SPSEL != 0
    }
}

/// A word access of the core's own at `addr` for `kind` with privilege `privileged` (the machine sets the
/// master).
const fn word(addr: u32, kind: AccessKind, privileged: bool) -> CoreAccess {
    CoreAccess {
        addr: Addr::new(addr),
        size: Size::Word,
        attrs: Attrs {
            kind,
            ..Attrs::software(privileged)
        },
    }
}

impl Model {
    // ---------------------------------------------------------------- creating and handling faults

    /// `ExceptionDetails(exception, -, isSynchronous)` → `(escalateToHf, termInst)`
    /// [DDI0553 rB.z §E2.1.117 p.1969-1970].
    fn exception_details(&self, exception: ExcNum, sync: bool) -> (bool, bool) {
        let e = |n| self.exc.fault_enabled(n);
        let bus = e(ExcNum::BUS_FAULT);
        let (term_inst, can_pend, can_escalate) = match exception {
            ExcNum::HARD_FAULT => (true, true, true),
            ExcNum::MEM_MANAGE => (true, e(ExcNum::MEM_MANAGE), true),
            ExcNum::BUS_FAULT => (sync, bus, sync || !bus),
            ExcNum::USAGE_FAULT => (true, e(ExcNum::USAGE_FAULT), true),
            ExcNum::SVCALL => (false, true, true),
            ExcNum::DEBUG_MONITOR => (true, self.can_pend_monitor(), true),
            _ => (false, false, false),
        };
        let exec = self.execution_priority();
        let escalate = can_escalate && (self.priority(exception, true) >= exec || !can_pend);
        (escalate, term_inst)
    }

    /// `CreateException(exception, -, -, isSynchronous)` [DDI0553 rB.z §E2.1.78 p.1949-1950].
    pub(crate) fn create_exception(&self, exception: ExcNum, sync: bool) -> ExcInfo {
        let (mut escalate, term_inst) = self.exception_details(exception, sync);
        let mut info = ExcInfo {
            fault: Some(exception),
            orig_fault: Some(exception),
            term_inst,
            ..NO_FAULT
        };
        if escalate && exception != ExcNum::HARD_FAULT {
            info.fault = Some(ExcNum::HARD_FAULT);
            escalate = self.exception_details(ExcNum::HARD_FAULT, sync).0;
        }
        info.lockup = escalate && sync && info.fault == Some(ExcNum::HARD_FAULT);
        info
    }

    /// Whether `CPACR.CP10` lets code of privilege `privileged` use the FPU: 0b11 full access, 0b01
    /// privileged only, 0b00 (and 0b10, reserved) denied; a core without an FPU has no CP10
    /// [DDI0553 rB.z §D1.2.14 p.1483].
    fn cp10_allows(&self, privileged: bool) -> bool {
        let cp10 = self.cp10();
        self.spec.fpu() && (cp10 == 3 || (cp10 == 1 && privileged))
    }

    /// `MergeExcInfo(a, b)` without "Overridden exceptions pended" (IMPLEMENTATION DEFINED; simulator
    /// choice: not pended) [DDI0553 rB.z §E2.1.303 p.2046].
    fn merge(&self, a: ExcInfo, b: ExcInfo) -> ExcInfo {
        let (Some(fa), Some(fb)) = (a.fault, b.fault) else {
            return if b.fault.is_none() { a } else { b };
        };
        if a.is_terminal != b.is_terminal {
            return if a.is_terminal { a } else { b };
        }
        let key = |f: ExcNum| (self.priority(f, false), f);
        if key(fa) <= key(fb) { a } else { b }
    }
}

impl Pe<'_> {
    /// `HandleException(excInfo)` [DDI0553 rB.z §E2.1.195 p.2011]: an escalated `DebugMonitor` sets
    /// `HFSR.DEBUGEVT`, any other escalation `HFSR.FORCED`; ending the instruction is the machine's (the trap
    /// already stopped it).
    pub(crate) fn handle_exception(&mut self, info: ExcInfo) {
        let Some(fault) = info.fault else { return };
        if info.lockup {
            self.enter_lockup();
            return;
        }
        if fault == ExcNum::HARD_FAULT && info.orig_fault != Some(ExcNum::HARD_FAULT) {
            let debug = info.orig_fault == Some(ExcNum::DEBUG_MONITOR);
            self.set_fault_status(if debug {
                FaultStatus::DebugEvt
            } else {
                FaultStatus::Forced
            });
        }
        self.set_pending(fault, true);
    }

    /// `CallSupervisor()`: `SVCall`, which may escalate but does not end the instruction
    /// [DDI0553 rB.z §E2.1.38 p.1939].
    pub(crate) fn call_supervisor(&mut self) {
        let info = self.create_exception(ExcNum::SVCALL, true);
        self.handle_exception(info);
    }

    /// An UNDEFINED instruction: `UsageFault` UNDEFINSTR.
    pub(crate) fn raise_undefined(&mut self) {
        self.set_fault_status(FaultStatus::UndefInstr);
        self.raise_usage_fault();
    }

    /// A `UsageFault` of generated code.
    pub(crate) fn raise_usage(&mut self, cause: UsageFault) {
        self.set_fault_status(FaultStatus::Usage(cause));
        self.raise_usage_fault();
    }

    /// `CreateException` + `HandleException` of a `UsageFault` whose `UFSR` flag the caller set.
    fn raise_usage_fault(&mut self) {
        let info = self.create_exception(ExcNum::USAGE_FAULT, true);
        self.handle_exception(info);
    }

    /// A bus fault of generated code: fault status per kind, then `CreateException` + `HandleException`
    /// (`MemA_with_priv_security`, [DDI0553 rB.z §E2.1.294 p.2047-2048]). A precise data fault records BFAR
    /// and is ignored at negative priority with `CCR.BFHFNMIGN`; a vector fetch fault is a `HardFault`
    /// with `HFSR.VECTTBL` [DDI0553 rB.z §E2.1.426 p.2091].
    /// An ignored fault completes the instruction: the program counter moves past it ([`Pe::skip_instruction`]).
    pub(crate) fn raise_bus_fault(&mut self, fault: BusFault, bus: &mut dyn CoreBus) {
        let exception = match fault.kind {
            BusFaultKind::Data => {
                self.write_bfar(fault.addr.get());
                self.set_fault_status(FaultStatus::BfarValid);
                self.set_fault_status(FaultStatus::PreciseErr);
                if self.req_exc_pri_neg() && self.bfhfnmign() && self.skip_instruction(bus) {
                    return;
                }
                ExcNum::BUS_FAULT
            }
            BusFaultKind::Fetch => {
                self.set_fault_status(FaultStatus::IBusErr);
                ExcNum::BUS_FAULT
            }
            BusFaultKind::Stack => {
                self.set_fault_status(FaultStatus::StkErr);
                ExcNum::BUS_FAULT
            }
            BusFaultKind::VectorFetch => {
                self.set_fault_status(FaultStatus::VectTbl);
                ExcNum::HARD_FAULT
            }
        };
        let info = self.create_exception(exception, true);
        self.handle_exception(info);
    }

    /// Completes the faulting instruction of an ignored precise bus fault (the program counter is at it):
    /// the instruction length comes from its first halfword (`0b11101`, `0b1111x`: 32-bit) and `ITSTATE`
    /// advances. A load leaves its destination unchanged: the loaded value is UNKNOWN on a bus error with
    /// `BFHFNMIGN` [DDI0553 rB.z §E2.1.294 p.2047-2048], so that is a valid choice. DEVIATION: base write-back
    /// (`LDR r0,[r1],#4`) and the later beats of LDM/POP/STM are skipped too, since the event cannot resume
    /// mid-instruction (seam decision pending). False when the halfword cannot be read: the fault is then taken.
    fn skip_instruction(&mut self, bus: &mut dyn CoreBus) -> bool {
        let pc = self.regs.r[15];
        let access = word(pc & !3, AccessKind::Fetch, self.privileged());
        let Ok(value) = bus.read(access) else {
            return false;
        };
        let first = (value >> (8 * (pc & 2))) & 0xFFFF;
        let len = if matches!(first >> 11, 0b11101..=0b11111) {
            4
        } else {
            2
        };
        self.regs.r[15] = pc.wrapping_add(len);
        self.regs.it = ItState::new(self.regs.it).advance().bits();
        true
    }

    /// `Lockup(termInst)` [DDI0553 rB.z §E2.1.274 p.2035].
    pub(crate) fn enter_lockup(&mut self) {
        *self.run = Run::LockedUp;
        self.regs.r[15] = LOCKUP_PC;
    }

    // ---------------------------------------------------------------- stack accesses

    /// `_SP(spreg, TRUE, FALSE, value)` on exception entry: a value below the stack limit sets the stack
    /// pointer to the limit and raises STKOF [DDI0553 rB.z §E2.1.12 p.1931-1932]. (Instruction writes to
    /// SP are checked by translated code: `Helper::StackCheck` raises the same STKOF, fp-and-stack-limit.md
    /// "Stack limits".)
    fn write_sp_on_entry(&mut self, which: Stack, value: u32) -> ExcInfo {
        if !self.violates_limit(which, value) {
            self.set_sp(which, value);
            return NO_FAULT;
        }
        self.set_sp(which, self.limit(which));
        self.set_fault_status(FaultStatus::Usage(UsageFault::StackOverflow));
        self.create_exception(ExcNum::USAGE_FAULT, true)
    }

    /// `Stack(frameptr, offset, spreg, mode, value)` (assignment form): stores below the stack limit are
    /// skipped; when the frame pointer violates the limit, "Push non-violating locations" is
    /// IMPLEMENTATION DEFINED, simulator choice: no stores [DDI0553 rB.z §E2.1.394 p.2077]. `PushStack` passes
    /// the current mode [DDI0553 rB.z §E2.1.335 p.2061-2062], so the stores have the privilege of the
    /// interrupted context (the current one: nothing has changed it yet). `(floor, privileged)` is what
    /// [`Pe::frame_stores`] computes once per frame: the stack's limit floor and the privilege of the stores;
    /// [`Pe::push_words`] checks the frame pointer against the floor once per frame, this the word's `address`.
    fn push(
        &mut self,
        address: u32,
        (floor, privileged): (u32, bool),
        value: u32,
        bus: &mut dyn CoreBus,
    ) -> ExcInfo {
        if address < floor {
            return NO_FAULT;
        }
        let access = word(address, AccessKind::Stack, privileged);
        if bus.write(access, value).is_ok() {
            return NO_FAULT;
        }
        self.set_fault_status(FaultStatus::StkErr);
        self.create_exception(ExcNum::BUS_FAULT, true)
    }

    /// `Stack(frameptr, offset, spreg, mode)` (load form) with the privilege of `mode` [DDI0553 rB.z §E2.1.394
    /// p.2077]: `PopStack` passes the mode it returns to [DDI0553 rB.z §E2.1.330 p.2056], so unstacking into
    /// unprivileged Thread mode reads unprivileged (`privileged`: of that mode, computed once per frame).
    #[expect(
        clippy::map_err_ignore,
        reason = "the BFSR bit and the exception follow from the access kind; the bus fault's payload adds nothing"
    )]
    fn pop(
        &mut self,
        (frameptr, privileged): (u32, bool),
        offset: u32,
        bus: &mut dyn CoreBus,
    ) -> Result<u32, ExcInfo> {
        let address = frameptr.wrapping_add(offset);
        let access = word(address, AccessKind::Stack, privileged);
        bus.read(access).map_err(|_| {
            self.set_fault_status(FaultStatus::UnstkErr);
            self.create_exception(ExcNum::BUS_FAULT, true)
        })
    }

    /// `Vector[n]`: a privileged read; a fault is terminal and sets `HFSR.VECTTBL` [DDI0553 rB.z §E2.1.426
    /// p.2091] [DDI0553 rB.z §E2.1.294 p.2047].
    #[expect(
        clippy::map_err_ignore,
        reason = "a vector fetch fault is terminal and sets HFSR.VECTTBL whatever the bus fault's payload"
    )]
    fn vector(&mut self, n: ExcNum, bus: &mut dyn CoreBus) -> Result<u32, ExcInfo> {
        let addr = self.vtor().wrapping_add(4 * u32::from(n.0));
        bus.read(word(addr, AccessKind::VectorFetch, true))
            .map_err(|_| {
                self.set_fault_status(FaultStatus::VectTbl);
                ExcInfo {
                    is_terminal: true,
                    ..self.create_exception(ExcNum::HARD_FAULT, true)
                }
            })
    }

    /// `CheckCPEnabled(10)` with privilege `privileged` (`cp10_allows`); a denial sets UFSR.NOCP
    /// [DDI0553 rB.z §E2.1.45 p.1941].
    fn check_cp_enabled(&mut self, privileged: bool) -> ExcInfo {
        if self.cp10_allows(privileged) {
            return NO_FAULT;
        }
        self.set_fault_status(FaultStatus::Usage(UsageFault::NoCp));
        self.create_exception(ExcNum::USAGE_FAULT, true)
    }

    // ---------------------------------------------------------------- entry

    /// `ExceptionEntry(exceptionType, -)` [DDI0553 rB.z §E2.1.119 p.1971].
    fn exception_entry(&mut self, n: ExcNum, bus: &mut dyn CoreBus) -> (ExcInfo, ExcReturn) {
        *self.spent += ENTRY_CYCLES;
        let (exc, partial) = self.push_stack(bus);
        if exc.fault.is_some() {
            return (exc, partial);
        }
        self.exception_taken(n, IgnoreFaults::None, partial, bus)
    }

    /// `PushStack()` [DDI0553 rB.z §E2.1.335 p.2061-2062].
    fn push_stack(&mut self, bus: &mut dyn CoreBus) -> (ExcInfo, ExcReturn) {
        let fpca = self.fpca();
        let framesize = if fpca { 0x20 + 0x48 } else { 0x20 };
        let which = self.current_stack();
        let sp = self.regs.r[13];
        let align = sp >> 2 & 1;
        let frameptr = sp.wrapping_sub(framesize) & !4;
        let retpsr = self.regs.xpsr(self.mode().ipsr()) | align << 9;
        let thread = self.mode() == Mode::Thread;
        let r = &self.regs.r;
        let words = [r[0], r[1], r[2], r[3], r[12], r[14], r[15], retpsr];
        let mut exc = self.push_words((frameptr, which), 0, &words, bus);
        if fpca {
            exc = self.push_fp((frameptr, which), exc, bus);
        }
        let sp_exc = self.write_sp_on_entry(which, frameptr);
        exc = self.merge(exc, sp_exc);
        let partial = 0xFFFF_FFA0 | u32::from(!fpca) << 4 | u32::from(thread) << 3;
        (exc, ExcReturn(partial))
    }

    /// The limit floor of stack `which` ([`Pe::limit_floor`]) and the privilege of the stores of a frame on it:
    /// the same for every word of the frame (the stores change neither the limits, the masks, `CCR` nor the
    /// mode).
    fn frame_stores(&self, which: Stack) -> (u32, bool) {
        (self.limit_floor(which), self.privileged())
    }

    /// Stores `words` at `frame + offset` onward, stopping at the first fault; none where the frame pointer
    /// violates the stack limit ([`Pe::push`]).
    fn push_words(
        &mut self,
        frame: (u32, Stack),
        offset: u32,
        words: &[u32],
        bus: &mut dyn CoreBus,
    ) -> ExcInfo {
        let (frameptr, which) = frame;
        let stores = self.frame_stores(which);
        if frameptr < stores.0 {
            return NO_FAULT;
        }
        for (i, &w) in (0u32..).zip(words) {
            let address = frameptr.wrapping_add(offset + 4 * i);
            let exc = self.push(address, stores, w, bus);
            if exc.fault.is_some() {
                return exc;
            }
        }
        NO_FAULT
    }

    /// The FP part of `PushStack`: stacked now (`FPCCR.LSPEN` = 0) or reserved for lazy preservation
    /// [DDI0553 rB.z §E2.1.335 p.2061-2062]. The VPR slot is not accessed ("No MVE VPR mem access" is
    /// IMPLEMENTATION DEFINED, simulator choice).
    fn push_fp(&mut self, frame: (u32, Stack), exc: ExcInfo, bus: &mut dyn CoreBus) -> ExcInfo {
        if self.fpccr_flag(FpccrFlag::Lspen) {
            self.update_fpccr(frame.0.wrapping_add(0x20), frame.1);
            return exc;
        }
        if exc.fault.is_some() {
            return exc;
        }
        let exc = self.check_cp_enabled(self.privileged());
        if exc.fault.is_some() {
            return exc;
        }
        let mut words = [0; 17];
        words[..16].copy_from_slice(&self.regs.s[..16]);
        words[16] = self.regs.fpscr;
        *self.spent += FP_STACKING_CYCLES;
        self.push_words(frame, 0x20, &words, bus)
    }

    /// `UpdateFPCCR(frameptr, TRUE)`: reserve the lazy FP frame and record who may take faults
    /// [DDI0553 rB.z §E2.1.418 p.2086-2087]; MONRDY is `CanPendMonitorOnEvent(.., TRUE, TRUE, ..)`.
    fn update_fpccr(&mut self, frameptr: u32, which: Stack) {
        let exec = self.execution_priority();
        let ready = |e: ExcNum| self.exc.fault_enabled(e) && exec > self.priority(e, false);
        let flags = [
            (FpccrUpdate::Lspact, true),
            (FpccrUpdate::Splimviol, self.violates_limit(which, frameptr)),
            (FpccrUpdate::User, !self.privileged()),
            (FpccrUpdate::Thread, self.mode() == Mode::Thread),
            (FpccrUpdate::Hfrdy, exec > -1),
            (FpccrUpdate::Bfrdy, ready(ExcNum::BUS_FAULT)),
            (FpccrUpdate::Mmrdy, ready(ExcNum::MEM_MANAGE)),
            (FpccrUpdate::Ufrdy, ready(ExcNum::USAGE_FAULT)),
            (FpccrUpdate::Monrdy, self.can_pend_monitor()),
        ];
        for (flag, on) in flags {
            self.set_fpccr_flag(flag, on);
        }
        self.write_fpcar(frameptr & !7);
    }

    /// `ExceptionTaken(n, doTailChain, -, ignoreFaults, excReturn)` [DDI0553 rB.z §E2.1.122 p.1973-1974].
    fn exception_taken(
        &mut self,
        n: ExcNum,
        ignore: IgnoreFaults,
        exc_return: ExcReturn,
        bus: &mut dyn CoreBus,
    ) -> (ExcInfo, ExcReturn) {
        let spsel = u32::from(self.regs.control() & SPSEL != 0) << 2;
        let exc_return = ExcReturn((exc_return.0 & !(ExcReturn::SPSEL | 1)) | spsel);
        self.regs.r[14] = exc_return.0;
        let vector = self.vector(n, bus);
        if vector.is_ok() || ignore == IgnoreFaults::All {
            self.activate_exception(n);
            self.regs.excl_valid = 0;
            *self.event = true;
            let start = vector.unwrap_or(0);
            self.regs.t = u8::from(start & 1 == 1);
            self.regs.r[15] = start & !1;
        }
        match vector {
            Ok(_) => (NO_FAULT, exc_return),
            Err(exc) => (
                ExcInfo {
                    in_exc_taken: true,
                    derived_from: Some(n),
                    ..exc
                },
                exc_return,
            ),
        }
    }

    /// `ActivateException(n, -)` [DDI0553 rB.z §E2.1.16 p.1932-1933].
    fn activate_exception(&mut self, n: ExcNum) {
        self.set_control(SPSEL | FPCA, false);
        self.set_mode(Mode::Handler(n));
        self.regs.it = 0;
        self.set_pending(n, false);
        self.set_active(n, true);
    }

    /// `TailChain(n, -, excReturn)` [DDI0553 rB.z §E2.1.400 p.2079].
    fn tail_chain(
        &mut self,
        n: ExcNum,
        exc_return: ExcReturn,
        bus: &mut dyn CoreBus,
    ) -> (ExcInfo, ExcReturn) {
        *self.spent += TAIL_CHAIN_CYCLES;
        let ftype = if self.spec.fpu() { 0 } else { ExcReturn::FTYPE };
        let exc_return = ExcReturn(exc_return.0 | ftype | 0xFF00_0000);
        self.exception_taken(n, IgnoreFaults::None, exc_return, bus)
    }

    /// `DerivedLateArrival(..)` [DDI0553 rB.z §E2.1.103 p.1962-1963].
    fn derived_late_arrival(
        &mut self,
        de: ExcInfo,
        oe: ExcNum,
        exc_return: ExcReturn,
        bus: &mut dyn CoreBus,
    ) {
        let Some(de_fault) = de.fault else { return };
        let oe_pri = self.priority(oe, false);
        let de_wins = (self.priority(de_fault, false), de_fault) < (oe_pri, oe);
        let target = if de_wins {
            de_fault
        } else if de.is_terminal || de.lockup {
            let _ = self.exception_taken(oe, IgnoreFaults::All, exc_return, bus);
            self.enter_lockup();
            return;
        } else {
            oe
        };
        if de_fault == ExcNum::HARD_FAULT && de.orig_fault != Some(ExcNum::HARD_FAULT) {
            self.set_fault_status(FaultStatus::Forced);
        }
        self.set_pending(de_fault, true);
        let (exc, exc_return) = self.exception_taken(target, IgnoreFaults::Stack, exc_return, bus);
        if exc.fault.is_some() {
            self.derived_late_arrival(exc, target, exc_return, bus);
        }
    }

    // ---------------------------------------------------------------- return

    /// `BranchReturn` / `IsReturn`: in Handler mode a branch to a value with prefix 0xFF pends an exception
    /// return; otherwise it is a plain branch [DDI0553 rB.z §B3.22 p.118].
    /// A plain branch completes, so the cycles of the instruction (`stop_cycles`, which the run left out) retire.
    pub(crate) fn branch_return(&mut self, target: u32, stop_cycles: u64) -> Option<u32> {
        if self.mode() != Mode::Thread && target >> 24 == 0xFF {
            return Some(target);
        }
        self.dcb.retire(stop_cycles);
        self.regs.t = u8::from(target & 1 == 1);
        self.regs.r[15] = target & !1;
        None
    }

    /// `ValidateExceptionReturn(excReturn, n)` [DDI0553 rB.z §E2.1.420 p.2089-2090].
    fn validate_exception_return(&mut self, exc_return: ExcReturn, n: ExcNum) -> ExcInfo {
        if self.exc.is_active(n) {
            return NO_FAULT;
        }
        self.set_fault_status(FaultStatus::Usage(UsageFault::InvPc));
        self.deactivate(n);
        self.set_control(SPSEL, exc_return.spsel());
        self.create_exception(ExcNum::USAGE_FAULT, true)
    }

    /// `DeActivate(n, -)` [DDI0553 rB.z §E2.1.91 p.1953-1954].
    fn deactivate(&mut self, n: ExcNum) {
        let raw = self.raw_execution_priority();
        let target = match raw {
            -1 => ExcNum::HARD_FAULT,
            -2 => ExcNum::NMI,
            _ => n,
        };
        self.set_active(target, false);
        if raw >= 0 {
            let masks = Masks {
                faultmask: false,
                ..self.regs.masks()
            };
            self.set_masks(masks);
        }
    }

    /// `ExceptionReturn(excReturn)` → `(excInfo, excReturn, tailChainedException)`
    /// [DDI0553 rB.z §E2.1.121 p.1972-1973]. Sleep-on-exit happens after the unstacking (a later point is
    /// permitted).
    fn exception_return(
        &mut self,
        exc_return: ExcReturn,
        bus: &mut dyn CoreBus,
    ) -> (ExcInfo, ExcReturn, bool) {
        let exc_return = exc_return.normalized(self.spec.fpu());
        let returning = ExcNum(self.mode().ipsr());
        let exc = self.validate_exception_return(exc_return, returning);
        if exc.fault.is_some() {
            return (exc, exc_return, false);
        }
        self.set_control(SPSEL, exc_return.spsel());
        self.deactivate(returning);
        // CLRONRET: `CheckCPEnabled(10)` precedes the clear only `if HasArchVersion(Armv8p1)`
        // [DDI0553 rB.z §E2.1.121 p.1972-1973]; the Cortex-M33 is Armv8.0-M, so the registers are cleared
        // without the access check (LSPACT/SecureFault is Security Extension only).
        if self.fpca() && self.fpccr_flag(FpccrFlag::Clronret) {
            self.regs.s[..16].fill(0);
            self.regs.fpscr = 0;
        }
        if let Some(n) = self.pending_exception() {
            let (exc, exc_return) = self.tail_chain(n, exc_return, bus);
            return (exc, exc_return, true);
        }
        let sleep =
            exc_return.mode() == Mode::Thread && self.sleeponexit() && self.exc.active_count() == 0;
        *self.spent += RETURN_CYCLES;
        let exc = self.pop_stack(exc_return, bus);
        if exc.fault.is_none() {
            self.regs.excl_valid = 0;
            *self.event = true;
            if sleep {
                *self.run = Run::Sleeping(sim_types::WaitFor::Interrupt);
            }
        }
        (exc, exc_return, false)
    }

    /// `PopStack(excReturn)` [DDI0553 rB.z §E2.1.330 p.2056-2058]. A frame pointer that is not 8-byte
    /// aligned is CONSTRAINED UNPREDICTABLE; the raw value is used (simulator choice, [DDI0553 rB.z §B3.8
    /// p.78]).
    fn pop_stack(&mut self, exc_return: ExcReturn, bus: &mut dyn CoreBus) -> ExcInfo {
        let mode = exc_return.mode();
        let which = self.stack_for(mode);
        let frameptr = self.sp(which);
        let privileged = self.privileged_in(mode);
        let mut words = [0; 8];
        for (i, w) in (0u32..).zip(&mut words) {
            match self.pop((frameptr, privileged), 4 * i, bus) {
                Ok(v) => *w = v,
                Err(exc) => return exc,
            }
        }
        let [r0, r1, r2, r3, r12, lr, pc, psr] = words;
        self.regs.r[..4].copy_from_slice(&[r0, r1, r2, r3]);
        (self.regs.r[12], self.regs.r[14], self.regs.r[15]) = (r12, lr, pc & !1);
        if (mode == Mode::Thread) == (psr & 0x1FF != 0) {
            self.set_fault_status(FaultStatus::Usage(UsageFault::InvPc));
            return self.create_exception(ExcNum::USAGE_FAULT, true);
        }
        let exc = self.pop_fp(exc_return, frameptr, bus);
        if exc.fault.is_none() {
            self.consume_frame(exc_return, which, psr >> 9 & 1);
        }
        self.regs.set_xpsr_flags(psr);
        self.set_mode(Mode::from_ipsr((psr & 0x1FF) as u16));
        exc
    }

    /// The FP part of `PopStack` [DDI0553 rB.z §E2.1.330 p.2057-2058].
    fn pop_fp(&mut self, exc_return: ExcReturn, frameptr: u32, bus: &mut dyn CoreBus) -> ExcInfo {
        if !self.spec.fpu() {
            return NO_FAULT;
        }
        let mut exc = NO_FAULT;
        if !exc_return.basic_frame() {
            exc = self.pop_fp_words(exc_return, frameptr, bus);
        }
        self.set_control(FPCA, !exc_return.basic_frame());
        exc
    }

    fn pop_fp_words(
        &mut self,
        exc_return: ExcReturn,
        frameptr: u32,
        bus: &mut dyn CoreBus,
    ) -> ExcInfo {
        if self.fpccr_flag(FpccrFlag::Lspact) {
            self.set_fpccr_flag(FpccrUpdate::Lspact, false);
            return NO_FAULT;
        }
        let mode = exc_return.mode();
        let privileged = self.privileged_in(mode);
        let exc = self.check_cp_enabled(privileged);
        if exc.fault.is_some() {
            return exc;
        }
        *self.spent += FP_UNSTACKING_CYCLES;
        let mut words = [0; 17];
        for (i, w) in (0u32..).zip(&mut words) {
            match self.pop((frameptr, privileged), 0x20 + 4 * i, bus) {
                Ok(v) => *w = v,
                Err(exc) => return exc,
            }
        }
        self.regs.s[..16].copy_from_slice(&words[..16]);
        self.regs.fpscr = words[16];
        NO_FAULT
    }

    /// `ConsumeExcStackFrame(excReturn, fourByteAlign)` [DDI0553 rB.z §E2.1.62 p.1947]; not limit-checked
    /// [DDI0553 rB.z §B3.21 p.116].
    fn consume_frame(&mut self, exc_return: ExcReturn, which: Stack, align: u32) {
        let framesize = if exc_return.basic_frame() { 0x20 } else { 0x68 };
        let sp = self.sp(which).wrapping_add(framesize) | align << 2;
        self.set_sp(which, sp);
    }

    // ---------------------------------------------------------------- transitions

    /// `HandleExceptionTransitions()` [DDI0553 rB.z §E2.1.196 p.2011-2013]; returns whether an exception was
    /// taken (by a tail-chain of the exception return or as the pending exception).
    pub(crate) fn handle_exception_transitions(
        &mut self,
        pending_return: Option<u32>,
        bus: &mut dyn CoreBus,
    ) -> bool {
        let mut frame_present = None;
        let mut tail_chained = false;
        if let Some(value) = pending_return {
            let (info, exc_return, chained) = self.exception_return(ExcReturn(value), bus);
            tail_chained = chained;
            if info.fault.is_some() {
                frame_present = self.return_fault(info, exc_return);
            }
        }
        let Some(n) = self.pending_exception() else {
            return tail_chained;
        };
        let (info, exc_return) = match frame_present {
            Some(exc_return) => self.tail_chain(n, exc_return, bus),
            None => self.exception_entry(n, bus),
        };
        if info.fault.is_some() {
            self.derived_late_arrival(info, n, exc_return, bus);
        }
        true
    }

    /// A fault during exception return: lock up or pend it; returns the `EXC_RETURN` of the stack frame
    /// still present, if any [DDI0553 rB.z §E2.1.196 p.2011-2012].
    fn return_fault(&mut self, info: ExcInfo, exc_return: ExcReturn) -> Option<ExcReturn> {
        if !info.lockup {
            self.handle_exception(info);
            let lr = ExcReturn(self.regs.r[14]);
            return Some(if info.in_exc_taken { lr } else { exc_return });
        }
        if let Some(n) = info.derived_from.filter(|_| info.in_exc_taken) {
            self.set_pending(n, false);
            self.set_active(n, true);
            self.enter_lockup();
            return Some(ExcReturn(self.regs.r[14]));
        }
        // R0-R12, LR, XPSR UNKNOWN (kept); the frame is consumed with SPREALIGN taken as 0; IPSR from
        // EXC_RETURN.Mode (Thread, or HardFault).
        let which = self.stack_for(exc_return.mode());
        self.consume_frame(exc_return, which, 0);
        self.set_mode(exc_return.mode());
        if self.spec.fpu() {
            self.set_control(FPCA, !exc_return.basic_frame());
        }
        self.enter_lockup();
        None
    }

    // ---------------------------------------------------------------- reset

    /// `TakeReset()` [DDI0553 rB.z §E2.1.402 p.2080-2081], the reset sequence a power-on or a released reset
    /// left pending (the core's own state is at its reset values already): the registers, then the vector
    /// fetches through the core's own `VTOR`. R0-R12 and S0-S31 are UNKNOWN: they keep their values (PSP 0), or
    /// after a power-on (a Cold reset) take the register block's power-on value first. With `C_DEBUGEN` and
    /// `DEMCR.VC_CORERESET` the core halts before the reset handler [DDI0553 rB.z §E2.1.402 p.2081].
    pub(crate) fn take_reset(&mut self, bus: &mut dyn CoreBus) {
        *self.reset_pending = false;
        if *self.cold {
            *self.cold = false;
            *self.regs = CortexMRegisters::default();
        }
        self.set_mode(Mode::Thread);
        self.regs.reset_stacks();
        let r = &mut *self.regs;
        r.r[14] = 0xFFFF_FFFF;
        r.it = 0;
        r.excl_valid = 0;
        *self.stack_limits = false;
        self.set_masks(Masks::default());
        let sp = self.vector(ExcNum(0), bus);
        let start = self.vector(ExcNum::RESET, bus);
        let (Ok(sp), Ok(start)) = (sp, start) else {
            self.set_active(ExcNum::HARD_FAULT, true);
            self.enter_lockup();
            return;
        };
        self.regs.r[13] = sp & !3;
        self.regs.t = u8::from(start & 1 == 1);
        self.regs.r[15] = start & !1;
        self.reset_catch();
    }
}

#[path = "exception/lazy_fp.rs"]
pub(crate) mod lazy_fp;

#[cfg(test)]
#[path = "exception/tests.rs"]
mod tests;
