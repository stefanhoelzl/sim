//! `SysTick`, the system timer [DDI0553 rB.z §B11.1 p.290-291]: `SYST_CVR` is the counter `cvr`, down from `SYST_RVR`
//! on the clock CLKSOURCE selects (the processor clock, or the reference clock: IMPLEMENTATION DEFINED, HCLK/8 on the
//! U585) while ENABLE is set. The framework continues it across every change of that form (a frequency change, a
//! clock that stops, an RVR write, a CLKSOURCE or ENABLE write), so none needs an action: a reload value written while
//! counting applies at the next wrap. COUNTFLAG is the latch `countflag` over the counter's steps into 0 since its last
//! clear, and the trigger `systick_zero` pends the exception at those steps while TICKINT is set.

use sim_periph::time::{ClockEnable, Counter, Direction};
use sim_types::SimDuration;

use super::Model;

/// The width of `SYST_CVR` and `SYST_RVR` [DDI0553 rB.z §D1.2.242 p.1858].
const CVR_BITS: u32 = 24;

impl Model {
    /// The form of `SYST_CVR`: the clock CLKSOURCE selects, gated by ENABLE, counted down from `SYST_RVR` with
    /// a reload on the step after 0; `SYST_RVR` = 0 holds it at 0 [DDI0553 rB.z §B11.1 p.290].
    pub(crate) fn systick_counter(&self) -> Counter {
        let enable = ClockEnable::from(self.syst_enable());
        let clock = if self.syst_clksource() {
            self.processor_clock.gate(enable)
        } else {
            self.reference_clock.gate(enable)
        };
        Counter::on(clock)
            .wrap(self.syst_rvr())
            .direction(Direction::Down)
            .width(CVR_BITS)
    }

    /// A `SYST_CSR` read whose COUNTFLAG is `set` (`countflag` at the read's instant): the flag it returns; a read
    /// that returns COUNTFLAG = 1 clears it [DDI0553 rB.z §D1.2.241 p.1855]. The read returns the flag with the step
    /// into 0 of its own instant (a timeline's value at an instant includes its change there), so its clear takes
    /// the hardware's place of the instant (`record_after(ZERO)`): it clears the step it returned, and the flag is
    /// reported once.
    pub(crate) fn countflag_read(&mut self, set: bool) -> bool {
        if set {
            self.countflag_cleared.record_after(SimDuration::ZERO);
        }
        set
    }

    /// A `SYST_CVR` write: the counter and COUNTFLAG clear [DDI0553 rB.z §B11.1 p.290]. The load of 0 is no step
    /// into 0, so it pends nothing.
    pub(crate) fn syst_cvr_written(&mut self) {
        self.cvr_mut().load(0);
        self.countflag_cleared.record();
    }
}

#[cfg(test)]
#[path = "systick/tests.rs"]
mod tests;
