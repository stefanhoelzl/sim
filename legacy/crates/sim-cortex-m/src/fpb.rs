//! The Flash Patch and Breakpoint unit (FPB v2, the M33's "BPU"): instruction address comparators only, no
//! remapping (crates/sim-cortex-m/spec/ref/debug.md §4), with the configured comparator count (the U585 has 8,
//! u585-core-config.md §8). The enabled comparators are the core's breakpoints (`Cpu::breakpoints`, computed from
//! the comparators at each call): the machine ends translated blocks before them and reaching one is
//! `CoreEvent::Breakpoint` (debug.md "Breakpoints"). Comparators and `FP_CTRL.ENABLE` keep their values over a Warm
//! reset (debug.md §7: the register list's `survives(Warm)` marks).

use super::Model;

impl Model {
    /// The enabled FPB breakpoint addresses at the current instant (`FPB_CheckMatchAddress` [DDI0553 rB.z §E2.1.144
    /// p.1984]): `BPADDR` of each configured comparator with `BE` set while `ENABLE` is set, in comparator order.
    /// While `ENABLE` is clear the set is empty after one field read.
    pub(crate) fn fpb_breakpoints(&self) -> impl Iterator<Item = u32> + '_ {
        let comparators = if self.fpb_enabled() {
            self.comparators()
        } else {
            0
        };
        (0..comparators)
            .filter(|&n| self.fp_comp_enabled(n))
            .map(|n| self.fp_comp_address(n))
    }

    /// The configured number of comparators.
    pub(crate) fn comparators(&self) -> usize {
        usize::from(self.spec.fpb_comparators())
    }
}

#[cfg(test)]
#[path = "fpb/tests.rs"]
mod tests;
