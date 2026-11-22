//! The [`Cpu`] implementation for the Cortex-M core: what the machine needs of it beyond the neutral
//! `CoreModel` contract (core-machine.md "The core boundary").

use super::{CorePort, CortexM, ISA, Model, Pe};
use crate::CortexMRegisters;
use sim_ir::{TrapId, WaitKind};
use sim_isa_thumb::{Config, Helper, ItState, Thumb, Trap, Wait};
use sim_periph::model::Effects;
use sim_periph::{Cpu, Halted, HelperCall, RunEnd};
use sim_types::{ActiveSet, CoreBus, CoreEvent, Cycles, WaitFor};

impl Cpu for Model {
    type Isa = Thumb;

    const WINDOW: (u32, u32) = (CortexM::BASE, CortexM::SIZE);

    fn instruction_set(&self) -> &Thumb {
        &ISA
    }

    fn translation_config(&self, regs: &CortexMRegisters) -> Config {
        Self::translation_config(self, regs)
    }

    fn entry_state(&self, regs: &CortexMRegisters) -> ItState {
        Self::entry_state(regs)
    }

    /// `Pe::on_event` of the core with `regs`; the core's instructions resume after the cycles it spent
    /// (`Model::resume_after`).
    fn on_event(
        &mut self,
        fx: &mut Effects<'_>,
        regs: &mut CortexMRegisters,
        ev: CoreEvent<Trap>,
        bus: &mut dyn CoreBus,
    ) -> Cycles {
        let cycles = Pe::new(self, regs).on_event(ev, bus);
        self.resume_after(fx, cycles.get());
        cycles
    }

    /// The FP check stores a lazily preserved FP context through `bus`; its warning goes to `fx`.
    fn helper(
        &mut self,
        fx: &mut Effects<'_>,
        regs: &mut CortexMRegisters,
        call: HelperCall<'_, Helper>,
        bus: &mut dyn CoreBus,
    ) -> Result<u64, TrapId> {
        Pe::new(self, regs).helper(fx, call, bus).map_err(Trap::id)
    }

    /// The `DCRSR` transfer a debugger's write requested.
    fn debug_transfer(&mut self, regs: Halted<'_, CortexMRegisters>) {
        Pe::new(self, regs.registers()).debug_transfer();
    }

    fn breakpoints(&self) -> impl Iterator<Item = u32> + '_ {
        self.fpb_breakpoints()
    }

    fn debug_restarts(&self) -> u32 {
        *self.restarts
    }

    fn active_set(&self) -> ActiveSet {
        self.exc.active_set()
    }

    fn run_ended(&mut self, fx: &mut Effects<'_>, cycles: u64, end: RunEnd) {
        self.end_run(fx, cycles, end);
    }

    fn pc(registers: &CortexMRegisters) -> u32 {
        registers.r[15]
    }

    fn set_pc(registers: &mut CortexMRegisters, pc: u32) {
        registers.r[15] = pc;
    }

    #[inline]
    fn privileged(&self, regs: &CortexMRegisters) -> bool {
        Self::privileged(self, regs)
    }

    fn port_of(addr: u32) -> Option<CorePort> {
        CorePort::of(addr)
    }

    /// `EXC_RETURN` candidates (prefix 0xFF): the core decides between an exception return and a plain
    /// branch [DDI0553 rB.z §B3.22 p.118].
    fn is_exit_target(target: u32) -> bool {
        target >> 24 == 0xFF
    }

    /// `SVC` returns to the next instruction (`Trap::Svc`: the trapping PC + 2), every other trap to the
    /// trapping instruction.
    fn trap_resume(trap: Trap, pc: u32) -> u32 {
        if trap == Trap::Svc {
            pc.wrapping_add(2)
        } else {
            pc
        }
    }

    fn wait_exit(wait: WaitKind, pc: u32) -> (WaitFor, u32) {
        let (wait, width) = match Wait::of_own_id(wait) {
            Wait::Interrupt(width) => (WaitFor::Interrupt, width),
            Wait::Event(width) => (WaitFor::Event, width),
        };
        (wait, pc.wrapping_add(width.bytes()))
    }
}
