//! The Data Watchpoint and Trace unit as far as v1 models it: `DWT_CTRL` (with the configured comparator count)
//! and the cycle counter `DWT_CYCCNT`, the counter `cyccnt` on the processor clock while `CYCCNTENA` and
//! `DEMCR.TRCENA` are set [DDI0553 rB.z §B14.2.8 p.372-373]. Comparators, profiling counters and trace are not
//! modeled (no watchpoints in v1; their offsets follow the unmapped policy).

use sim_periph::time::{ClockEnable, Counter};

use super::Model;

impl Model {
    /// The form of `DWT_CYCCNT`: the processor clock's cycles while `DWT_CTRL.CYCCNTENA` and `DEMCR.TRCENA` are
    /// set, wrapping at 2^32 [DDI0553 rB.z §D1.2.59 p.1566]; an enable write keeps the count.
    pub(crate) fn cycle_counter(&self) -> Counter {
        let on = self.cyccntena() && self.trcena();
        Counter::on(self.processor_clock.gate(ClockEnable::from(on)))
    }
}
