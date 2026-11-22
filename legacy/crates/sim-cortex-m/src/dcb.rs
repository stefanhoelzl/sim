//! The Debug Control Block (`DHCSR`, `DCRSR`, `DCRDR`, `DEMCR`; crates/sim-cortex-m/spec/ref/debug.md §1): the debug
//! configuration and the register transfer between `DCRDR` and the core's registers. A debugger's `DCRSR`
//! write completes the transfer at once (`S_REGRDY` reads 1; allowed, debug.md §1.2), so `DCRDR` is valid on
//! the next read (debug.md "Run control"). Debugger-only rules are plain checks of the access's attributes.
//!
//! The state sits in three cells by its reset behavior: `debug_config` (`C_DEBUGEN`, `C_MASKINTS`, `C_STEP`) keeps
//! its value over a Warm reset (debug.md §7), `restarts` over every reset, and `dcb` (the rest) over none.

use serde::{Deserialize, Serialize};
use sim_periph::RunEnd;
use sim_periph::model::Effects;
use sim_periph::time::{Step, Timeline, TimelineExt};

use super::{CortexMDcrsrWritten, CortexMDhcsrWritten, Model, Pe, Run, Stack};
use crate::registers::{FPCA, Masks, NPRIV, SPSEL};

/// `DHCSR.DBGKEY` [DDI0553 rB.z §D1.2.39 p.1531]: the upper half of a write, where a read has its status fields,
/// so the register list has no field for it.
const DBGKEY: u32 = 0xA05F;

/// Why `DHCSR.C_HALT` is set: a halt request not yet reported (`DFSR.HALTED` when it halts the PE), or a
/// debug event (reported already) or a halt in progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum HaltCause {
    Request,
    Event,
}

/// The debug configuration of `DHCSR` that a Warm reset keeps (debug.md §7): `C_DEBUGEN` and `C_MASKINTS`, and
/// `C_STEP` as the PE holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DebugConfig {
    /// `C_DEBUGEN`: halting debug enabled.
    debugen: bool,
    /// `C_MASKINTS`.
    maskints: bool,
    /// `C_STEP`.
    pub(crate) step: bool,
}

impl DebugConfig {
    /// `C_DEBUGEN`: halting debug enabled.
    pub(crate) const fn debugen(self) -> bool {
        self.debugen
    }

    /// `C_MASKINTS` as written.
    pub(crate) const fn maskints(self) -> bool {
        self.maskints
    }

    /// `DebugCanMaskInts()`: `C_DEBUGEN` and `C_MASKINTS` [DDI0553 rB.z §E2.1.93 p.1954].
    pub(crate) const fn can_mask_ints(self) -> bool {
        self.debugen && self.maskints
    }
}

/// A register transfer a debugger's `DCRSR` write requested [DDI0553 rB.z §D1.2.34 p.1513]: the register
/// `REGSEL` selects, written from `DCRDR` with `REGWnR`, else read into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Transfer {
    regsel: u8,
    write: bool,
}

impl From<CortexMDcrsrWritten> for Transfer {
    fn from(w: CortexMDcrsrWritten) -> Self {
        Self {
            regsel: w.regsel(),
            write: w.regwnr(),
        }
    }
}

/// The rest of the `DHCSR` state, which every reset clears: `C_HALT` as the PE holds it (it sets `C_HALT` on debug
/// events), the sticky status bits, whether Debug state was just left (no step event before one instruction ran,
/// [DDI0553 rB.z §E2.1.407 p.2083]), the retired-instruction count, where the core's instructions resume, and a
/// register transfer due.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Dcb {
    /// `C_HALT` with its cause.
    pub(crate) halt: Option<HaltCause>,
    /// Debug state was left and no `on_event` since (the `TopLevel` call that leaves it takes no step).
    pub(crate) resumed: bool,
    /// `S_RESET_ST`: a reset since the last `DHCSR` read.
    reset_st: bool,
    /// `S_RESTART_ST`: Debug state left since the last `DHCSR` read.
    restart_st: bool,
    /// Cycles of instructions the machine's runs executed so far: the retired-instruction count's measure (an
    /// instruction costs at least one cycle), added when a run ends, so it does not depend on how runs are split.
    retired: u64,
    /// The count as the last `DHCSR` read saw it: `retired` plus the cycles of the running run up to the read.
    retire_seen: u64,
    /// The processor clock's count where the core's instructions resume ([`Model::resume_after`], and
    /// [`Model::end_run`] at a run's end after a translate error), `None` while it
    /// doesn't execute: the edges since then are the cycles the running run retired before an access.
    pub(crate) resume: Option<u64>,
    /// A debugger's `DCRSR` write in Debug state whose register transfer is due: the write method has no path to
    /// the guest registers (core-machine.md "Registers in place"), so the transfer completes right after the
    /// access, before the debugger's next one ([`Pe::debug_transfer`]).
    pub(crate) transfer: Option<Transfer>,
}

impl Dcb {
    /// Instruction cycles that retired (a run's, or those of a branch the core handled as a plain one).
    pub(crate) const fn retire(&mut self, cycles: u64) {
        self.retired = self.retired.wrapping_add(cycles);
    }

    /// After a reset: no halt, `S_RESET_ST` set (a Warm reset sets it, and so every reset, debug.md §1.1).
    pub(crate) const fn new() -> Self {
        Self {
            halt: None,
            resumed: false,
            reset_st: true,
            restart_st: false,
            retired: 0,
            retire_seen: 0,
            resume: None,
            transfer: None,
        }
    }
}

impl Model {
    /// Whether every instruction must run on its own, with `on_event` after it: halting or `DebugMonitor`
    /// stepping is enabled.
    pub(crate) fn stepping(&self) -> bool {
        let config = &*self.debug_config;
        (config.debugen() && config.step) || (self.mon_en() && self.mon_step())
    }

    /// The run ended after `cycles` cycles of instructions (`Cpu::run_ended`): they retired. After a run that
    /// stopped for `on_event` no run is going until that call ([`Model::resume_after`]); after a translate error,
    /// which no `on_event` follows, the instructions resume at the run's end. One write of the block.
    pub(crate) fn end_run(&mut self, fx: &Effects<'_>, cycles: u64, end: RunEnd) {
        let resume = match end {
            RunEnd::Stopped => None,
            RunEnd::Retry => self.resume_point(fx, 0),
        };
        let d = &mut *self.dcb;
        d.retire(cycles);
        d.resume = resume;
    }

    /// After `on_event` at the instant of `fx`, which spent `cycles` processor cycles beyond the instructions: if
    /// the core runs, its instructions resume at the CPU position, the processor clock's count `cycles` after the
    /// call's (core-machine.md "The core boundary"); otherwise no run is going. The machine makes no call while the
    /// core is held, so the run state alone says whether it executes. The count is an untracked read at the call's
    /// instant (`Effects::instant`): no result of the call expires with the clock's next edge.
    pub(crate) fn resume_after(&mut self, fx: &Effects<'_>, cycles: u64) {
        self.dcb.resume = self.resume_point(fx, cycles);
    }

    /// Where the core's instructions resume after a call of the machine at the instant of `fx` that spent `cycles`
    /// processor cycles beyond the instructions, if the core runs ([`Model::resume_after`]).
    fn resume_point(&self, fx: &Effects<'_>, cycles: u64) -> Option<u64> {
        (*self.run == Run::Running)
            .then(|| (self.processor_clock.value_at(fx.instant())).saturating_add(cycles))
    }

    /// Power-off: the core executes nothing until power-on, so no run is going.
    pub(crate) fn power_off(&mut self) {
        self.dcb.resume = None;
    }

    /// `DHCSR.S_RETIRE_ST` over time: set if instructions retired since the last `DHCSR` read
    /// [DDI0553 rB.z §D1.2.39 p.1532]. The retired-instruction count at an instant is `retired` plus, while the core
    /// executes, the processor clock's edges since its instructions resumed ([`Model::run_cycles`]); an instruction
    /// costs at least a cycle, so the bit sets once the count passes the one the read saw. A finished run adds the
    /// cycles it ran, the edges it counted, to `retired`, so the count does not depend on how the runs are split.
    pub(crate) fn retire_st(&self) -> impl Timeline<Value = bool> {
        let d = &self.dcb;
        match (d.resume, d.retire_seen.checked_sub(d.retired)) {
            (Some(start), Some(seen)) => {
                let passed = start.saturating_add(seen).saturating_add(1);
                Step::now(false)
                    .then_at_count(*self.processor_clock, passed, true)
                    .right()
            }
            _ => Step::now(d.retired != d.retire_seen).left(),
        }
    }

    /// The processor clock's edges since the core's instructions resumed at the instant of `fx`, the cycles the
    /// running run retired so far; 0 before they resume and while the core doesn't execute.
    pub(crate) fn run_cycles(&self, fx: &mut Effects<'_>) -> u64 {
        (self.dcb.resume).map_or(0, |start| {
            fx.value(&*self.processor_clock).saturating_sub(start)
        })
    }

    /// A `DHCSR` read whose `S_RETIRE_ST` is `retired` (`retire_st` at the read's instant), `ran` cycles into the
    /// running run ([`Model::run_cycles`]): `retired`, and the read clears `S_RETIRE_ST`
    /// [DDI0553 rB.z §D1.2.39 p.1532].
    pub(crate) fn retire_st_read(&mut self, retired: bool, ran: u64) -> bool {
        self.dcb.retire_seen = self.dcb.retired.wrapping_add(ran);
        retired
    }

    /// A `DHCSR` read of `S_RESET_ST`: its value, and the read clears it [DDI0553 rB.z §D1.2.39 p.1532].
    pub(crate) fn reset_st_read(&mut self) -> bool {
        let set = self.dcb.reset_st;
        self.dcb.reset_st = false;
        set
    }

    /// A `DHCSR` read of `S_RESTART_ST`: its value, and the read clears it [DDI0553 rB.z §D1.2.39 p.1532].
    pub(crate) fn restart_st_read(&mut self) -> bool {
        let set = self.dcb.restart_st;
        self.dcb.restart_st = false;
        set
    }

    /// A `DHCSR` write of `w`, by a debugger if `debug`: only with `DBGKEY` [DDI0553 rB.z §D1.2.39
    /// p.1531-1532]. `C_DEBUGEN` is debugger read/write and ignores software writes [DDI0553 rB.z §D1.2.39 p.1537]
    /// (debug.md §1.1); software may set the others (a software halt request while `C_DEBUGEN` is set halts,
    /// [DDI0553 rB.z §B13.4.1 p.323]). The run state may change: the block ends.
    pub(crate) fn dhcsr_written(&mut self, debug: bool, w: CortexMDhcsrWritten) {
        if w.bits() >> 16 != DBGKEY {
            return;
        }
        let config = &mut *self.debug_config;
        if debug {
            config.debugen = w.c_debugen();
        }
        config.maskints = w.c_maskints();
        self.control(w.c_halt(), w.c_step());
    }

    /// A `DCRSR` write of `w`, by a debugger if `debug`: debugger-only (RES0 to software, debug.md §1.2) and
    /// ignored outside Debug state [DDI0553 rB.z §D1.2.34 p.1513]; the register transfer it requests is due
    /// ([`Pe::debug_transfer`] right after the access).
    pub(crate) fn dcrsr_written(&mut self, debug: bool, w: CortexMDcrsrWritten) {
        if debug && *self.run == Run::Halted {
            self.dcb.transfer = Some(Transfer::from(w));
        }
    }

    /// `DHCSR.C_HALT` and `C_STEP` written: setting `C_HALT` is a halt request, which halts at the next
    /// exit once halting is allowed; clearing it in Debug state leaves Debug state (no step event before one
    /// instruction ran; `S_RESTART_ST` set) [DDI0553 rB.z §B13.4.1 p.322-325] [DDI0553 rB.z §E2.1.407 p.2083],
    /// and counts in `restarts` (the instruction it resumes at is not checked against the breakpoints,
    /// debug.md "Run control").
    pub(crate) fn control(&mut self, halt: bool, step: bool) {
        self.dcb.halt = match (halt, self.dcb.halt) {
            (false, _) => None,
            (true, None) => Some(HaltCause::Request),
            (true, held) => held,
        };
        self.debug_config.step = step;
        if !halt && *self.run == Run::Halted {
            *self.run = Run::Running;
            self.dcb.resumed = true;
            *self.restarts = self.restarts.wrapping_add(1);
            self.dcb.restart_st = true;
        }
    }
}

impl Pe<'_> {
    /// The register transfer a debugger's `DCRSR` write in Debug state requested, if one is due: register
    /// `REGSEL` to `DCRDR`, or `DCRDR` to it with `REGWnR`, so it is complete before the debugger's next access
    /// (`S_REGRDY` reads 1) [DDI0553 rB.z §B13.5 p.337].
    pub(crate) fn debug_transfer(&mut self) {
        let Some(Transfer { regsel, write }) = self.dcb.transfer.take() else {
            return;
        };
        if write {
            self.write_debug_register(regsel, self.dcrdr());
        } else {
            let value = self.read_debug_register(regsel);
            self.write_dcrdr(value);
        }
    }

    /// The register `regsel` selects; reserved selections read 0 (DCRDR UNKNOWN, simulator choice)
    /// [DDI0553 rB.z §D1.2.34 p.1514-1517] [DDI0553 rB.z §E2.1.95 p.1954-1959].
    fn read_debug_register(&self, regsel: u8) -> u32 {
        let s = &*self.regs;
        let fp = self.spec.fpu();
        match regsel {
            0..=15 => s.r[usize::from(regsel)],
            0x10 => s.xpsr(self.mode().ipsr()),
            0x11 => self.sp(Stack::Main),
            0x12 => self.sp(Stack::Process),
            0x14 => {
                let m = s.masks();
                u32::from_le_bytes([
                    u8::from(m.primask),
                    m.basepri,
                    u8::from(m.faultmask),
                    s.control(),
                ])
            }
            0x1E => s.msplim(),
            0x1F => s.psplim(),
            0x21 if fp => s.fpscr,
            0x40..=0x5F if fp => s.s[usize::from(regsel - 0x40)],
            _ => 0,
        }
    }

    /// Writes register `regsel` from `DCRDR`: the SP without a limit check, the return address with bit 0
    /// ignored, the XPSR's APSR and EPSR (not IPSR); reserved selections are ignored
    /// [DDI0553 rB.z §E2.1.95 p.1954-1959] [DDI0553 rB.z §B13.5 p.337-338].
    fn write_debug_register(&mut self, regsel: u8, v: u32) {
        let fp = self.spec.fpu();
        match regsel {
            0..=12 | 14 => self.regs.r[usize::from(regsel)] = v,
            13 => self.set_sp(self.current_stack(), v),
            15 => self.regs.r[15] = v & !1,
            0x10 => self.regs.set_xpsr_flags(v),
            0x11 => self.set_sp(Stack::Main, v),
            0x12 => self.set_sp(Stack::Process, v),
            0x14 => self.write_special_bytes(v),
            0x1E => self.set_limit(Stack::Main, v),
            0x1F => self.set_limit(Stack::Process, v),
            0x21 if fp => self.regs.fpscr = v,
            0x40..=0x5F if fp => self.regs.s[usize::from(regsel - 0x40)] = v,
            _ => {}
        }
    }

    /// `{CONTROL, FAULTMASK, BASEPRI, PRIMASK}` from one word; the debugger may set FAULTMASK where MSR
    /// could not [DDI0553 rB.z §B13.5 p.338].
    fn write_special_bytes(&mut self, v: u32) {
        let [primask, basepri, faultmask, control] = v.to_le_bytes();
        self.set_masks(Masks {
            primask: primask & 1 != 0,
            faultmask: faultmask & 1 != 0,
            basepri: basepri & self.spec.priority_mask(),
        });
        let fpca = if self.spec.fpu() { FPCA } else { 0 };
        for bit in [NPRIV, SPSEL, fpca].into_iter().filter(|&b| b != 0) {
            self.set_control(bit, control & bit != 0);
        }
    }
}

#[cfg(test)]
#[path = "dcb/tests.rs"]
mod tests;
