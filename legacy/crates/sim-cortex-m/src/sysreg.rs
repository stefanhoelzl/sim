//! Special-register instructions MRS, MSR and CPS: helper calls from generated code into the core
//! (core-machine.md), so the core keeps its interrupt state in step with the mask registers. `SYSm` map and
//! privilege rules: crates/sim-cortex-m/spec/ref/registers-and-modes.md §5. Reserved `SYSm` values are UNPREDICTABLE;
//! simulator choice: MRS reads 0, MSR has no effect.

use super::{Pe, Stack};
use crate::registers::{FPCA, NPRIV, SPSEL};

impl Pe<'_> {
    /// `MRS <Rd>, <spec_reg>` [DDI0553 rB.z §C2.4.125 p.755-757].
    #[must_use]
    pub(crate) fn mrs(&self, sysm: u8) -> u32 {
        let privileged = self.privileged();
        match sysm {
            0..=3 | 5..=7 => self.mrs_xpsr(sysm),
            8..=11 | 16..=19 if !privileged => 0,
            8 => self.sp(Stack::Main),
            9 => self.sp(Stack::Process),
            10 => self.regs.msplim(),
            11 => self.regs.psplim(),
            16 => u32::from(self.regs.masks().primask),
            17 | 18 => u32::from(self.regs.masks().basepri),
            19 => u32::from(self.regs.masks().faultmask),
            20 => u32::from(self.regs.control() & self.control_bits()),
            _ => 0,
        }
    }

    /// The `xPSR` views: `IPSR` when `SYSm[0]` and privileged, `EPSR` reads as zero, `APSR` unless `SYSm[2]`.
    fn mrs_xpsr(&self, sysm: u8) -> u32 {
        let ipsr = if sysm & 1 != 0 && self.privileged() {
            u32::from(self.mode().ipsr())
        } else {
            0
        };
        let apsr = if sysm & 4 == 0 { self.regs.apsr() } else { 0 };
        ipsr | apsr
    }

    /// The implemented CONTROL bits: nPRIV, SPSEL, and FPCA with the FPU.
    fn control_bits(&self) -> u8 {
        if self.spec.fpu() {
            NPRIV | SPSEL | FPCA
        } else {
            NPRIV | SPSEL
        }
    }

    /// `MSR <spec_reg>, <Rn>` with the `mask` field [DDI0553 rB.z §C2.4.126 p.760-763]. MSR to the stack
    /// pointers and limits is not limit-checked.
    pub(crate) fn msr(&mut self, sysm: u8, mask: u8, value: u32) {
        if sysm <= 7 {
            self.msr_apsr(sysm, mask, value);
            return;
        }
        if !self.privileged() {
            return;
        }
        match sysm {
            8 => self.set_sp(Stack::Main, value),
            9 => self.set_sp(Stack::Process, value),
            10 => self.set_limit(Stack::Main, value),
            11 => self.set_limit(Stack::Process, value),
            16..=19 => self.msr_mask(sysm, value),
            20 => self.msr_control(value),
            _ => {}
        }
    }

    fn msr_apsr(&mut self, sysm: u8, mask: u8, value: u32) {
        if sysm & 4 != 0 {
            return;
        }
        let mut psr = self.regs.xpsr(0);
        if mask & 2 != 0 {
            psr = (psr & !0xF800_0000) | (value & 0xF800_0000);
        }
        if mask & 1 != 0 {
            psr = (psr & !0x000F_0000) | (value & 0x000F_0000);
        }
        self.regs.set_xpsr_flags(psr);
    }

    /// PRIMASK, BASEPRI (low bits RAZ/WI, [DDI0553 rB.z §D1.2.5 p.1465]), `BASEPRI_MAX` (only raises the
    /// priority), FAULTMASK (set only above priority -1).
    fn msr_mask(&mut self, sysm: u8, value: u32) {
        let [low, ..] = value.to_le_bytes();
        let byte = low & self.spec.priority_mask();
        let bit = value & 1 != 0;
        let above_minus_one = self.execution_priority() > -1;
        let mut m = self.regs.masks();
        match sysm {
            16 => m.primask = bit,
            17 => m.basepri = byte,
            18 if byte != 0 && (byte < m.basepri || m.basepri == 0) => m.basepri = byte,
            19 if above_minus_one || !bit => m.faultmask = bit,
            _ => {}
        }
        self.set_masks(m);
    }

    /// CONTROL: nPRIV, SPSEL and (with FP) FPCA; the change applies at once, a permitted outcome
    /// ([DDI0553 rB.z §B3.4 p.73], registers-and-modes.md §1).
    fn msr_control(&mut self, value: u32) {
        let bit = |b: u8| value & u32::from(b) != 0;
        self.set_control(NPRIV, bit(NPRIV));
        self.set_control(SPSEL, bit(SPSEL));
        if self.spec.fpu() {
            self.set_control(FPCA, bit(FPCA));
        }
    }

    /// `CPSIE`/`CPSID` with the I (PRIMASK) and F (FAULTMASK) flags; unprivileged it has no effect
    /// [DDI0553 rB.z §C2.4.43 p.606-607].
    pub(crate) fn cps(&mut self, disable: bool, primask: bool, faultmask: bool) {
        if !self.privileged() {
            return;
        }
        let mut m = self.regs.masks();
        if primask {
            m.primask = disable;
        }
        if faultmask && (!disable || self.execution_priority() > -1) {
            m.faultmask = disable;
        }
        self.set_masks(m);
    }
}
