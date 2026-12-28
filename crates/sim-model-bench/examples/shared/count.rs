//! The count of a window for the example `instructions`: the guest's cycles, those in which no instruction runs, and its
//! instructions, one run of the core per clock period.
//!
//! A run to one picosecond after the core's now executes what starts at now and nothing else, since everything costs a
//! cycle at least and a run leaves out the first instruction that starts at its end or later. So a run is one
//! instruction, the entry of an exception, the return from one, or a cycle of a sleeping core, and the core's state
//! before and after it says which.

use sim::time::Instant;
use sim_arch_armv8m::{Armv8mState, ExecutionState};
use sim_model_bench::BenchMachine;
use sim_model_cortex_m::CortexM;

/// The lowest `EXC_RETURN` value [DDI0553 rB.z §D1.2.96 p.1628], in Handler mode the pc of a return.
const EXC_RETURN: u32 = 0xFF00_0000;

/// What a window holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Count {
    /// Its cycles, those of the instruction that stops the core included.
    pub(crate) cycles: u64,
    /// Those asleep and in the entries of exceptions and the returns from them.
    pub(crate) idle: u64,
    /// The instructions, but the one that stops the core. One whose condition fails counts, as QEMU and Renode count it.
    pub(crate) instructions: u64,
}

/// The parts of the core's state at a boundary that say what runs from it.
#[derive(Clone, Copy, Debug)]
struct Boundary {
    pc: u32,
    ipsr: u32,
    asleep: bool,
}

impl Boundary {
    fn of(state: &Armv8mState) -> Self {
        Self {
            pc: state.pc,
            ipsr: state.ipsr,
            asleep: state.execution_state == u32::from(ExecutionState::Sleeping),
        }
    }

    /// Whether the run from here to `after` held no instruction. An entry changes IPSR, but one that chains into the
    /// handler just left doesn't; a return and the entry it chains into both start at the return's `EXC_RETURN` value. No
    /// instruction runs between two sleeps: a masked `WFI` wakes by a pending interrupt, which ends the next `WFI` at once,
    /// and a `WFE` there would never end.
    fn idle_until(self, after: Self) -> bool {
        let slept = self.asleep && after.asleep;
        let returns = self.ipsr != 0 && self.pc >= EXC_RETURN;
        slept || returns || self.ipsr != after.ipsr
    }
}

/// Runs `core`, whose now is `now`, to its next stop, and counts what it runs.
pub(crate) fn count_to_stop(core: &mut CortexM<BenchMachine>, mut now: Instant) -> Count {
    let start = core.cycles().get();
    let mut count = Count::default();
    let mut before = Boundary::of(core.state());
    loop {
        let cycles = count.cycles;
        now = core.run_until(Instant::from_ps(now.as_ps() + 1));
        count.cycles = core.cycles().get() - start;
        if core.stop().is_some() {
            return count;
        }
        let after = Boundary::of(core.state());
        if before.idle_until(after) {
            count.idle += count.cycles - cycles;
        } else {
            count.instructions += 1;
        }
        before = after;
    }
}
