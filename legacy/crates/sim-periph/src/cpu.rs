//! The [`Cpu`] trait: what the machine needs of a core beyond the neutral `CoreModel` contract
//! (specs/architecture/core-machine.md "The core boundary"): `on_event` and the helper calls as core methods with
//! the model's effects ([`Effects`]), its instruction set and the translation inputs, breakpoints, and the few
//! neutral accessors the run loop uses (program counter, privilege, the exit conventions of its instruction set), and
//! the port rule that picks the core's master port for an address.
//! Architecture knowledge stays in the implementation (`sim-cortex-m` for `CortexM`).

use crate::Halted;
use crate::middleware::MasterPorts;
use crate::model::Effects;
use sim_ir::{TrapId, WaitKind};
use sim_isa::InstructionSet;
use sim_types::{ActiveSet, CoreBus, CoreEvent, CoreModel, Cycles, WaitFor};

/// The translation configuration of `C`'s instruction set.
pub type ConfigOf<C> = <<C as Cpu>::Isa as InstructionSet>::Config;
/// The block entry state of `C`'s instruction set.
pub type EntryOf<C> = <<C as Cpu>::Isa as InstructionSet>::Entry;
/// The helper calls of `C`'s instruction set.
pub type HelperOf<C> = <<C as Cpu>::Isa as InstructionSet>::Helper;

/// A helper call of translated code, as [`Cpu::helper`] gets it: the helper `id` of the instruction set (a
/// [`HelperOf`] of the core) and its arguments.
///
/// ```
/// use sim_periph::HelperCall;
///
/// let call = HelperCall { id: 3_u8, args: &[1, 2] };
/// assert_eq!((call.id, call.args), (3, &[1, 2][..]));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HelperCall<'a, H> {
    /// The helper.
    pub id: H,
    /// Its arguments.
    pub args: &'a [u64],
}

/// How a run of instructions ended, as [`Cpu::run_ended`] gets it: whether an `on_event` follows.
///
/// ```
/// use sim_periph::RunEnd;
///
/// assert_ne!(RunEnd::Stopped, RunEnd::Retry);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunEnd {
    /// The run stopped for an `on_event`, which comes next: its instructions resume where that call leaves them.
    Stopped,
    /// The run ended in a translate error: no `on_event` follows, and the run that tries again resumes the
    /// instructions at this run's end.
    Retry,
}

/// A CPU core the machine runs: a `CoreModel` (guest registers beside it, `run_mode`) with an instruction set and
/// its calls (`on_event`, the helpers).
///
/// It is a master ([`MasterPorts`]) that picks the master port of each access by its address ([`Cpu::port_of`]).
/// A `#[model(core)]` model implements it; the trait doesn't require [`ModelDef`](crate::model::ModelDef), so
/// the machine's code names both bounds. Its trap, translation configuration and entry state are `Send`, so the
/// machine running it is (its executor keeps them).
pub trait Cpu: CoreModel<Trap: Send> + MasterPorts {
    /// The instruction set the core executes, with its cost table.
    type Isa: InstructionSet<Trap = Self::Trap, Config: Send, Entry: Send>;

    /// The core's own window in the address map: base address and size.
    const WINDOW: (u32, u32);

    /// The instruction set.
    fn instruction_set(&self) -> &Self::Isa;

    /// The rarely changing state translation depends on, with the guest registers `regs` (a change flushes the
    /// code cache, §9).
    fn translation_config(&self, regs: &Self::Registers) -> ConfigOf<Self>;

    /// The state the next block is entered in beyond the PC, with the guest registers `regs` (part of the block
    /// key, §9).
    fn entry_state(&self, regs: &Self::Registers) -> EntryOf<Self>;

    /// Handles `ev` and whatever the core has due then (a reset sequence, an exception to take, a wakeup, a
    /// debug event) on the guest registers `regs`: the core decides it from its own state, the machine never
    /// asks. A warning goes to `fx` and reaches the machine's warnings in order with the models'. Returns the
    /// cycles the core spent beyond the instructions (exception entry, return, tail chain, fault entry), which the
    /// machine adds to the core's time.
    fn on_event(
        &mut self,
        fx: &mut Effects<'_>,
        regs: &mut Self::Registers,
        ev: CoreEvent<Self::Trap>,
        bus: &mut dyn CoreBus,
    ) -> Cycles;

    /// The helper call `call` of translated code, a core method on the guest registers
    /// `regs`; the block ends after it if it may make work due (`InstructionSet::helper_may_make_work_due`). A
    /// warning goes to `fx`, as in [`Cpu::on_event`].
    ///
    /// # Errors
    /// The id of the trap the call raises (handed to `on_event` as `CoreEvent::Trap` of the instruction
    /// set's trap with that id).
    fn helper(
        &mut self,
        fx: &mut Effects<'_>,
        regs: &mut Self::Registers,
        call: HelperCall<'_, HelperOf<Self>>,
        bus: &mut dyn CoreBus,
    ) -> Result<u64, TrapId>;

    /// Completes the register transfers a debugger access to the core's window requested (Arm `DCRSR`), on the
    /// guest registers of the halted core: called after every debugger access while the core is halted (the
    /// [`Halted`] token exists only then), so a transfer is done before the debugger's next access.
    fn debug_transfer(&mut self, regs: Halted<'_, Self::Registers>);

    /// The enabled breakpoint addresses at the current instant, computed from the core's registers (FPB:
    /// `FP_CTRL.ENABLE`, each configured `FP_COMPn` with `BE`).
    fn breakpoints(&self) -> impl Iterator<Item = u32> + '_;

    /// How often the core left Debug state (wrapping), the resume token: the first instruction that runs after
    /// a new count runs even at a breakpoint (debug.md "Breakpoints": no re-hit on resume).
    fn debug_restarts(&self) -> u32;

    /// The exceptions active now (running or preempted), for the profiler (profiling.md "Roots"): read twice per
    /// core event while a profiling window is open, never otherwise.
    fn active_set(&self) -> ActiveSet;

    /// The run ended after `cycles` cycles of instructions (0: none ran), at the instant of the hook's operation, the
    /// time of the CPU position: the core counts them as retired. The machine calls it after every run except one
    /// the JIT refuses, which ran nothing, and calls no hook at a run's start: a run starts at the CPU position that
    /// the last `on_event` left (that call's instant and the cycles it returned), or, after a run that ended
    /// [`RunEnd::Retry`], at that run's end.
    fn run_ended(&mut self, fx: &mut Effects<'_>, cycles: u64, end: RunEnd);

    /// The program counter in `registers` (where execution continues).
    fn pc(registers: &Self::Registers) -> u32;

    /// Sets the program counter in `registers` after a run, as `CoreEvent` documents for the event.
    fn set_pc(registers: &mut Self::Registers, pc: u32);

    /// Whether the core's accesses are privileged now, with the guest registers `regs` (the machine's bus
    /// attributes).
    fn privileged(&self, regs: &Self::Registers) -> bool;

    /// The master port the core issues an access at `addr` on, by its port rule, a function of the address alone;
    /// `None` for an address in the core's private part, which the core reaches without a master port. The
    /// debugger's accesses take the same rule.
    fn port_of(addr: u32) -> Option<Self::Port>;

    /// Whether an indirect branch to `target` leaves translated code for the core (e.g. Arm `EXC_RETURN`). A
    /// function of the core type, not of its state: the engine takes it when it is created (the answer for a PC
    /// is fixed for the engine's lifetime, `Engine::with_exit_targets`).
    fn is_exit_target(target: u32) -> bool;

    /// Where `on_event` expects the program counter for `trap` raised by the instruction at `pc` (as
    /// `CoreEvent` documents per trap).
    fn trap_resume(trap: Self::Trap, pc: u32) -> u32;

    /// What the wait instruction `wait` at `pc` waits for, and the next instruction (where `on_event` expects
    /// the program counter).
    fn wait_exit(wait: WaitKind, pc: u32) -> (WaitFor, u32);
}

#[cfg(test)]
mod tests {
    use super::HelperCall;
    use std::collections::BTreeSet;

    #[test]
    fn a_helper_call_compares_orders_and_hashes_by_its_helper_and_arguments() {
        let call = HelperCall {
            id: 1_u8,
            args: &[7],
        };
        let copy = call;
        assert_eq!(copy, call.clone());
        assert!(call < HelperCall { id: 2, args: &[] });
        assert_eq!(call.cmp(&copy), std::cmp::Ordering::Equal);
        let set: BTreeSet<_> = [call, copy].into();
        assert_eq!(set.len(), 1);
        let hash = |c: HelperCall<'_, u8>| {
            let mut h = std::hash::DefaultHasher::new();
            std::hash::Hash::hash(&c, &mut h);
            std::hash::Hasher::finish(&h)
        };
        assert_eq!(hash(call), hash(copy));
        assert_eq!(format!("{call:?}"), "HelperCall { id: 1, args: [7] }");
    }
}
