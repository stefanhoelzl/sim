//! The System Control Block registers (crates/sim-cortex-m/spec/ref/system-registers.md §3): the configuration the
//! core reads (`VTOR`, `CCR`, `SCR`, `CPACR`), and the registers that show and change the exception state
//! (`ICSR`, `AIRCR.PRIGROUP`, `SHPR1-3`, `SHCSR`). The read and write methods of their fields are the core's
//! (`core.rs`); the helpers they share are here. The fault status registers are fields of the register list: the
//! core sets a flag by assignment (`exception`), and a bus write of 1 clears it (`w1c`).

use super::Model;
use super::exceptions::ExcNum;

/// `AIRCR.VECTKEY` [DDI0553 rB.z §D1.2.3 p.1458].
const AIRCR_VECTKEY: u16 = 0x05FA;

impl Model {
    /// `ICSR.VECTPENDING` [DDI0553 rB.z §D1.2.126 p.1677]: the pending state is the one a read sees, with the
    /// interrupt lines the core's next step pends (`exc_view`).
    pub(crate) fn icsr_vectpending(&self) -> u16 {
        let (irqs, maskints) = (self.spec.irqs(), self.debug_can_mask_ints());
        self.exc_view().vectpending(irqs, maskints)
    }

    /// `ICSR.ISRPREEMPT` [DDI0553 rB.z §D1.2.126 p.1678]: UNKNOWN outside Debug state, it shows whether the pending
    /// exception would be taken (simulator choice), with the pending state a read sees (`exc_view`).
    pub(crate) fn icsr_isrpreempt(&self) -> bool {
        let (irqs, maskints) = (self.spec.irqs(), self.debug_can_mask_ints());
        (self.exc_view())
            .pending_exception(self.masks.get(), irqs, maskints)
            .is_some()
    }

    /// ICSR SET/CLR bits as written, per exception `(set, clr, n)`; writing SET and CLR together leaves the state
    /// UNKNOWN [DDI0553 rB.z §D1.2.126 p.1676]: SET is applied first, then CLR (simulator choice).
    pub(crate) fn icsr_written(&mut self, bits: [(bool, bool, ExcNum); 3]) {
        for (set, clr, n) in bits {
            if set {
                self.set_pending(n, true);
            }
            if clr {
                self.set_pending(n, false);
            }
        }
    }

    /// AIRCR written with `vectkey`, `prigroup` and `sysresetreq`: only writes with VECTKEY = 0x05FA take effect:
    /// PRIGROUP, and SYSRESETREQ as a request to the reset controller (`sysresetreq`); VECTCLRACTIVE only acts in
    /// Debug state (not modeled) [DDI0553 rB.z §D1.2.3 p.1458-1462].
    pub(crate) fn aircr_written(&mut self, vectkey: u16, prigroup: u8, sysresetreq: bool) {
        if vectkey != AIRCR_VECTKEY {
            return;
        }
        self.exc.set_prigroup(prigroup);
        if sysresetreq {
            self.sysresetreq.push(());
        }
    }

    /// The priority bytes of exceptions `first..first + 4` in the written lanes `lanes` of `value` (`SHPRn`,
    /// `NVIC_IPRn`).
    pub(crate) fn priorities_written(&mut self, first: usize, lanes: u32, value: u32) {
        let bytes = value.to_le_bytes().into_iter().zip(lanes.to_le_bytes());
        for (k, (byte, lane)) in bytes.enumerate() {
            if lane != 0 {
                self.set_priority_field(first + k, byte);
            }
        }
    }
}

#[cfg(test)]
#[path = "scb/tests.rs"]
mod tests;
